//! Automatic float & table materialization for L-Paper drafts.
//!
//! Bridges structured experiment data in `draft/session.json` (`sess.tables`, `sess.figures`,
//! `sess.experiments`, `sess.pending`) into publication-ready LaTeX floats:
//!
//! 1. **Deterministic Auto-Table Builder** ([`render_planned_table`]): matches planned tables to
//!    structured `ResultTable`s (`R1..Rn`), converts pending cells to `999`, applies the journal's
//!    table style (e.g. `springer-nature` for JIIM, caption above tabular, never `\resizebox`),
//!    and wraps wide tables (`>= 6` columns) in `{\scriptsize\setlength{\tabcolsep}{2.5pt} ...}`.
//! 2. **Caption Upgrader** ([`upgrade_existing_captions`]): upgrades terse 1–3 word slug captions
//!    (e.g. `workflow`, `dev comparison`, `test`) in `sections/*.tex` to the full English captions
//!    stored in `sess.figures`.
//! 3. **Headless Auto-Figure Materializer** ([`materialize_figures`]):
//!    - `table`: builds structured LaTeX tables from `sess.tables` (or keeps a `tabular`-wrapped
//!      placeholder so `sn-jnl.cls`'s `threeparttable` never drops `\caption`/`\label`).
//!    - `flow`: generates a `FlowSpec` via `lore-flow`'s LLM pipeline, renders print-size SVG in
//!      pure Rust, exports vector PDF, and writes `figures/<stem>.pdf` + `<stem>.flow.json`.
//!    - `plot` (with numeric data): proposes a `lore_plot::Spec` via `plot-propose`, renders SVG
//!      headlessly via Chrome + `plot.js`, exports vector PDF, and writes `figures/<stem>.pdf` +
//!      `<stem>.plot.json`.
//!    - `image` or unblinded-only `plot` (no numeric data yet): never fabricates data; keeps a
//!      clean publication-grade placeholder with the full English `FigurePlan` caption.

use super::*;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use pc_core::draft::card::RecordCard;
use pc_core::draft::figures::{self as dfig, PlannedFloat};
use pc_core::draft::pending::{self as pd, PendingItem};
use pc_core::draft::session::{ResultTable, Session};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Outcome of a batch float/table materialization pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MaterializeReport {
    pub tables_built: Vec<String>,
    pub figures_built: Vec<String>,
    pub placeholders_kept: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_duplicates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

// ── LLM bridges (same routing as flow.rs & plot.rs) ─────────────────────────

struct AutoFlowLlm(Arc<crate::llm::Llm>);

#[async_trait::async_trait]
impl lore_flow::llm::Llm for AutoFlowLlm {
    async fn complete_json(&self, task: &str, req: lore_llm::LlmRequest) -> Result<(Value, String), String> {
        let route = self.0.route(task, None).await?;
        let req = route.apply(req);
        let v = lore_llm::complete_json(route.provider.as_ref(), &req)
            .await
            .map_err(|e| format!("模型沒有回答：{e}"))?;
        let id = route.provider.id();
        lore_llm::shared::record_used(task, &id);
        Ok((v, id))
    }
}

struct AutoPlotLlm(Shared);

#[async_trait::async_trait]
impl lore_plot::propose::Llm for AutoPlotLlm {
    async fn complete_json(&self, task: &str, req: lore_llm::LlmRequest) -> Result<(Value, String), String> {
        let route = self.0.llm.route(task, None).await?;
        let req = route.apply(req);
        let mut v = lore_llm::complete_json(route.provider.as_ref(), &req)
            .await
            .map_err(|e| format!("模型沒有回答：{e}"))?;
        if let Some(c) = v.get("caption").and_then(|c| c.as_str()).map(str::to_string) {
            let g = crate::workspace_guard(&self.0).await;
            v["caption"] = Value::String(g.fix(&c));
        }
        let id = route.provider.id();
        lore_llm::shared::record_used(task, &id);
        Ok((v, id))
    }
}

// ── Text & caption helpers ──────────────────────────────────────────────────

fn normalize_ascii_punct(s: &str) -> String {
    s.replace('–', "--")
        .replace('—', "---")
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace('\u{2026}', "...")
        .replace('\u{00A0}', " ")
}

fn clean_english_latex(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let converted = lore_notation::unicode::prose_to_latex(&normalize_ascii_punct(trimmed));
    let out = converted.trim();
    if !out.is_empty() && out.is_ascii() {
        Some(out.to_string())
    } else {
        None
    }
}

fn is_missing_cell(raw: &str) -> bool {
    let t = raw.trim();
    if matches!(t, "?" | "？" | "待補") {
        return true;
    }
    let low = t.to_ascii_lowercase();
    matches!(low.as_str(), "tbd" | "pending" | "to be determined" | "unblinded" | "n/a (pending)")
        || t.starts_with("\\pending")
}

fn tokenize(s: &str) -> BTreeSet<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "from", "table", "tab", "fig", "figure", "of", "in", "on", "to", "by", "at", "is",
        "are", "as", "an", "or", "all", "across", "using", "based", "set", "results", "summary",
    ];
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 2 && !STOP.contains(w))
        .map(str::to_string)
        .collect()
}

fn match_result_table<'a>(
    sess: &'a Session,
    label: &str,
    caption: &str,
    evidence: &[String],
) -> Option<&'a ResultTable> {
    // with a 公版紀錄 a table comes from its own card or not at all
    if record_card(sess).is_some() {
        return None;
    }
    let candidates: Vec<&ResultTable> = sess
        .tables
        .iter()
        .filter(|t| !t.columns.is_empty() && !t.rows.is_empty())
        .collect();
    if candidates.is_empty() {
        return None;
    }

    // Collect evidence IDs from both the caller and any matching FigurePlan entry.
    let mut ev_ids: Vec<String> = evidence.iter().map(|e| e.trim().to_string()).filter(|e| !e.is_empty()).collect();
    let plan_item = sess.figures.as_ref().and_then(|p| p.items.iter().find(|i| i.label == label));
    if let Some(pf) = plan_item {
        for e in &pf.evidence {
            let e = e.trim();
            if !e.is_empty() && !ev_ids.iter().any(|x| x.eq_ignore_ascii_case(e)) {
                ev_ids.push(e.to_string());
            }
        }
    }

    // 1. Direct ID match by evidence (e.g. "R1", case-insensitive).
    for ev in &ev_ids {
        if let Some(t) = candidates.iter().find(|t| !t.id.is_empty() && t.id.eq_ignore_ascii_case(ev)) {
            return Some(t);
        }
    }

    // Never fuzzy-borrow another split's ResultTable into a planned table that is still
    // awaiting locked/pending data and did not explicitly cite any R* table.
    let has_waiting_pending = plan_item.is_some_and(|pf| {
        pf.pending.iter().any(|pid| {
            sess.pending
                .iter()
                .any(|p| p.id.eq_ignore_ascii_case(pid.trim()) && p.status == PendingStatus::Waiting)
        })
    }) || ev_ids.iter().any(|ev| {
        sess.pending
            .iter()
            .any(|p| p.id.eq_ignore_ascii_case(ev) && p.status == PendingStatus::Waiting)
    });
    if has_waiting_pending {
        return None;
    }

    // Do not let fuzzy token overlap steal a ResultTable already explicitly claimed by another
    // kept planned table.
    let claimed_by_other: BTreeSet<String> = sess
        .figures
        .iter()
        .flat_map(|p| p.items.iter())
        .filter(|i| i.label != label && i.kind == "table" && i.kept())
        .flat_map(|i| i.evidence.iter())
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| e.starts_with('r'))
        .collect();
    let fuzzy_candidates: Vec<&ResultTable> = candidates
        .into_iter()
        .filter(|t| t.id.is_empty() || !claimed_by_other.contains(&t.id.to_ascii_lowercase()))
        .collect();
    if fuzzy_candidates.is_empty() {
        return None;
    }

    // 2. Token overlap between caption + label slug (+ FigurePlan caption) and t.caption (+ headers).
    let label_slug = label.split_once(':').map(|(_, n)| n).unwrap_or(label).replace('-', " ");
    let mut query_text = format!("{caption} {label_slug}");
    if let Some(pf) = plan_item {
        query_text.push(' ');
        query_text.push_str(&pf.caption);
    }
    let q_tokens = tokenize(&query_text);
    if q_tokens.is_empty() {
        return None;
    }

    let mut scored: Vec<(usize, f64, &ResultTable)> = fuzzy_candidates
        .iter()
        .map(|&t| {
            let mut cand_tokens = tokenize(&t.caption);
            for col in &t.columns {
                cand_tokens.extend(tokenize(col));
            }
            let overlap = q_tokens.intersection(&cand_tokens).count();
            let union = q_tokens.union(&cand_tokens).count().max(1);
            let jaccard = overlap as f64 / union as f64;
            (overlap, jaccard, t)
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
    });

    let (best_ov, best_jac, best_t) = scored[0];
    if best_ov >= 2 {
        return Some(best_t);
    }
    if best_ov == 1 && best_jac >= 0.2 {
        let tied = scored.get(1).is_some_and(|s| s.0 == best_ov && (s.1 - best_jac).abs() < 1e-6);
        if !tied {
            return Some(best_t);
        }
    }
    None
}

pub(super) fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{4E00}'..='\u{9FFF}').contains(&c)
            || ('\u{3400}'..='\u{4DBF}').contains(&c)
            || ('\u{3000}'..='\u{303F}').contains(&c)
            || ('\u{FF00}'..='\u{FFEF}').contains(&c)
    })
}

/// Deterministic fallback sanitizer so English `pdflatex` never crashes on leftover CJK cells.
fn sanitize_cjk_fallback(s: &str) -> String {
    if !has_cjk(s) {
        return s.to_string();
    }
    let mut out = s
        .replace('（', " (")
        .replace('）', ")")
        .replace('，', ", ")
        .replace('、', ", ")
        .replace('；', "; ")
        .replace('：', ": ")
        .replace("無法判定", "Inconclusive")
        .replace("待解封", "Pending unblinding")
        .replace("待解盲", "Pending unblinding")
        .replace("待醫師判讀", "Pending expert review")
        .replace("僅描述", "Descriptive only")
        .replace("外部驗證最高", "Highest external validation")
        .replace("未列入外部驗證", "excluded from external validation")
        .replace("預訓練語料含", "Pretraining corpus includes ")
        .replace("現成內科分類器", "Off-the-shelf medical classifier")
        .replace("顯著下降", " dropped markedly")
        .replace("端點微調後", " after endpoint fine-tuning")
        .replace("微調", " fine-tuning")
        .replace("未經", "Without ")
        .replace("同解析度對照", " matched-resolution control")
        .replace("與凍結", "Matched to frozen ")
        .replace("選模", "model selection ")
        .replace("不同", " differed")
        .replace("與", " and ")
        .replace('無', "None")
        .replace('有', "Yes");
    if has_cjk(&out) {
        out = out
            .chars()
            .filter(|c| {
                !(('\u{4E00}'..='\u{9FFF}').contains(c)
                    || ('\u{3400}'..='\u{4DBF}').contains(c)
                    || ('\u{3000}'..='\u{303F}').contains(c)
                    || ('\u{FF00}'..='\u{FFEF}').contains(c))
            })
            .collect();
    }
    let cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() || cleaned == "()" {
        "---".into()
    } else {
        cleaned
    }
}

/// Returns `true` when a column represents raw internal per-seed trial values (e.g. `Seed Deltas`,
/// `Seed 1`, `Seed 2`, `Per-Seed Δ`, or a `Seed` column holding slash/comma-separated raw run
/// numbers like `+0.005 / -0.023 / +0.043`) that belong in a lab notebook rather than a journal
/// results table.
fn is_internal_seed_column(header: &str, values: &[&str]) -> bool {
    let h = header.trim().to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    let explicit_per_seed_header = h.contains("seed delta")
        || h.contains("seed deltas")
        || h.contains("per-seed")
        || h.contains("per seed")
        || h.contains("individual seed")
        || h.contains("raw seed")
        || h == "seed"
        || h == "seeds"
        || (h.starts_with("seed") && h[4..].trim().chars().all(|c| c.is_ascii_digit() || c == '#'));
    if explicit_per_seed_header {
        return true;
    }
    // Also catch any column mentioning "seed" whose cells are raw multi-run slash arrays.
    if h.contains("seed") && !h.contains("mean") && !h.contains("ci") && !h.contains("sd") {
        let multi_slash = values
            .iter()
            .filter(|v| v.matches('/').count() >= 2 && v.chars().any(|c| c.is_ascii_digit()))
            .count();
        if multi_slash > 0 && multi_slash * 2 >= values.len().max(1) {
            return true;
        }
    }
    false
}

/// Normalize lab-notebook `"seed"` phrasing in table headers/cells into formal academic wording
/// (e.g. `"3-seed mean"` -> `"Mean (3 runs)"`, `"Three-seed"` -> `"Multi-run"`).
fn clean_seed_jargon(s: &str) -> String {
    let mut out = s.to_string();
    for (pat, rep) in [
        ("3-seed mean", "Mean (3 runs)"),
        ("3-Seed Mean", "Mean (3 runs)"),
        ("three-seed mean", "Mean (3 runs)"),
        ("Three-seed mean", "Mean (3 runs)"),
        ("Three-Seed Mean", "Mean (3 runs)"),
        ("3-seed", "3-run"),
        ("3-Seed", "3-Run"),
        ("three-seed", "multi-run"),
        ("Three-seed", "Multi-run"),
        ("Three-Seed", "Multi-Run"),
        ("across three random seeds", "across three independent runs"),
        ("across three seeds", "across three independent runs"),
        ("random seeds", "independent runs"),
        ("Random seeds", "Independent runs"),
        ("Seed stability", "Run-to-run stability"),
        ("seed stability", "run-to-run stability"),
    ] {
        if out.contains(pat) {
            out = out.replace(pat, rep);
        }
    }
    out
}

/// Convert a [`ResultTable`] to TSV, substituting `999` for any pending/missing cell (`?`, `TBD`,
/// `pending`, `\pending...`, or covered by a waiting [`PendingItem`] `Hole`), dropping raw
/// lab-notebook per-seed columns, and ensuring ASCII English cells safe for `pdflatex`.
pub(crate) fn table_to_tsv_999(t: &ResultTable, pending: &[PendingItem]) -> String {
    // Replace bare `|` with ` / ` because OT1-encoded pdflatex renders raw `|` as an em-dash.
    let clean_field = |s: &str| {
        clean_seed_jargon(&sanitize_cjk_fallback(&normalize_ascii_punct(s)))
            .replace('|', " / ")
            .replace(['\t', '\r', '\n'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let ncols = t.columns.len().max(t.rows.iter().map(Vec::len).max().unwrap_or(0));
    let keep_cols: Vec<usize> = (0..ncols)
        .filter(|&c| {
            let hdr = t.columns.get(c).map(String::as_str).unwrap_or("");
            let vals: Vec<&str> = t.rows.iter().map(|r| r.get(c).map(String::as_str).unwrap_or("")).collect();
            !is_internal_seed_column(hdr, &vals)
        })
        .collect();
    let active_cols: Vec<usize> = if keep_cols.len() >= 2 { keep_cols } else { (0..ncols).collect() };
    let header: Vec<String> = active_cols
        .iter()
        .map(|&c| clean_field(t.columns.get(c).map(String::as_str).unwrap_or("")))
        .collect();
    let mut lines = vec![header.join("\t")];
    for (r, row) in t.rows.iter().enumerate() {
        let cells: Vec<String> = active_cols
            .iter()
            .map(|&c| {
                if pd::cell_item(t, pending, r, c).is_some() {
                    return "999".to_string();
                }
                let raw = row.get(c).map(String::as_str).unwrap_or("");
                if is_missing_cell(raw) {
                    "999".to_string()
                } else {
                    clean_field(raw)
                }
            })
            .collect();
        lines.push(cells.join("\t"));
    }
    lines.join("\n")
}

fn is_numeric_cell(s: &str) -> bool {
    let t = s.trim().trim_matches('$').trim();
    if t.is_empty() || matches!(t, "-" | "--" | "—" | "N/A" | "n/a") {
        return false;
    }
    let stripped = t
        .trim_start_matches("\\textbf{")
        .trim_start_matches("\\ensuremath{-}")
        .trim_start_matches("\\ensuremath{\\pm}")
        .trim_start_matches("\\ensuremath{<}")
        .trim_start_matches("\\ensuremath{>}")
        .trim();
    stripped.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
}

fn visible_len(cell: &str) -> usize {
    pc_core::text::strip_latex(cell).chars().count()
}

fn configure_columns(table: &mut pc_core::textable::TexTable, dir: &Path) {
    let main_tex = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
    let geom = pc_core::table_layout::DocGeometry::from_main_tex(&main_tex);
    pc_core::table_layout::apply_layout_with(table, &geom, None, &super::table_loop::paper_policy(dir));
}

// in points from the paper's sizes: a named size is larger than the body under some classes
fn wrap_wide_tabular(rendered: String, ncols: usize, total_chars: usize, policy: &pc_core::table_compliance::TableTypePolicy) -> String {
    if (ncols < 6 && total_chars < 76) || rendered.contains("\\tabcolsep") || rendered.contains("\\resizebox") {
        return rendered;
    }
    let (open_tag, close_tag) = if rendered.contains("\\begin{tabular*}") {
        ("\\begin{tabular*}", "\\end{tabular*}")
    } else {
        ("\\begin{tabular}", "\\end{tabular}")
    };
    if let (Some(start), Some(end_idx)) = (rendered.find(open_tag), rendered.rfind(close_tag)) {
        let end = end_idx + close_tag.len();
        let steps = pc_core::table_layout::size_ladder(policy.body);
        let (pt, pad) = if ncols >= 6 || total_chars >= 92 {
            (policy.body.min_pt, "2.5pt")
        } else {
            (steps.get(1).copied().unwrap_or(policy.body.min_pt), "3.5pt")
        };
        let size_cmd = format!("\\{}", pc_core::textable::size_command(pt));
        return format!(
            "{}{{{size_cmd}\\setlength{{\\tabcolsep}}{{{pad}}}\n{}\n}}{}",
            &rendered[..start],
            &rendered[start..end],
            &rendered[end..]
        );
    }
    rendered
}

pub(super) fn choose_table_style(dir: &Path, journal: Option<&str>) -> (&'static str, pc_core::textable::Style) {
    let main = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
    let meta_journal = pc_core::meta::read_meta(dir).journal;
    let effective_journal = journal.or(meta_journal.as_deref());
    let style_id = if effective_journal.is_some_and(|j| {
        let low = j.to_ascii_lowercase();
        low.contains("jiim") || low.contains("springer") || low.contains("sn-jnl")
    }) {
        "springer-nature"
    } else {
        crate::journal_table_style(&main, effective_journal)
    };
    let style = crate::find_style(style_id)
        .or_else(|| crate::find_style("booktabs"))
        .expect("booktabs style");
    (style_id, style)
}

#[path = "table_headings.rs"]
mod table_headings;

/// The session's 公版紀錄, when there is one (being built, or built).
fn record_card(sess: &Session) -> Option<&RecordCard> {
    sess.record_card.as_ref().filter(|r| super::card::applies(r))
}

/// The job's warning when a card's table had to be turned.
pub(crate) fn rotated_note(label: &str, table: &str) -> Option<String> {
    table.contains("\\begin{sidewaystable}").then(|| format!("{label} · 直式仍放不下，這張表已轉成橫向"))
}

/// Deterministically render a planned table from matching structured [`ResultTable`] data in
/// `sess.tables`. Returns `None` when no matching `ResultTable` exists so the caller can fall back to
/// [`pc_core::draft::figures::placeholder`], and always with a 公版紀錄: a card's table is set, measured
/// and written by [`super::table_loop`] only.
pub(crate) fn render_planned_table(
    dir: &Path,
    journal: Option<&str>,
    sess: &Session,
    label: &str,
    caption: &str,
    evidence: &[String],
) -> Option<String> {
    // a second printer beside the loop would put an unmeasured table into the paper
    if record_card(sess).is_some() {
        return None;
    }
    let rt = match_result_table(sess, label, caption, evidence)?;
    let tsv = metrics::project(rt, &table_to_tsv_999(rt, &sess.pending));
    let mut grid = pc_core::textable::parse_grid(&tsv);
    if grid.is_empty() {
        return None;
    }
    pc_core::textable::strip_dangling_numeric_refs(&mut grid);

    let ncols = grid.iter().map(Vec::len).max().unwrap_or(0);
    if ncols == 0 {
        return None;
    }

    let (style_id, style) = choose_table_style(dir, journal);

    if let Some(layout) = table_layouts::lookup(rt) {
        layout.terms(&mut grid);
        if style_id == "springer-nature" && !layout.panels.is_empty() {
            let main = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
            let geom = pc_core::table_layout::DocGeometry::from_main_tex(&main);
            if let Some((rendered, packages)) = layout.render(&grid, label, &style, &geom, &super::table_loop::paper_policy(dir)) {
                if dir.join("main.tex").is_file() {
                    let _ = pc_core::paper::ensure_packages(dir, &packages);
                }
                return Some(rendered);
            }
        }
    }

    // Prefer the richer English caption between the FigurePlan/caller caption and rt.caption.
    let plan_cap = clean_english_latex(caption);
    let rt_cap = clean_english_latex(&rt.caption);
    let chosen_caption = clean_seed_jargon(&match (plan_cap, rt_cap) {
        (Some(p), Some(r)) => {
            if p.split_whitespace().count() >= r.split_whitespace().count() {
                p
            } else {
                r
            }
        }
        (Some(p), None) => p,
        (None, Some(r)) => r,
        (None, None) => dfig::best_caption(sess, label, &rt.caption),
    });

    let mut table = pc_core::textable::from_grid(&grid, &chosen_caption, label, &style);
    if style_id == "springer-nature" {
        table.caption_below = false;
        table.placement = Some("t".into());
    }
    let headings = table_headings::for_print(&grid[0], &chosen_caption, &rt.note);
    if headings.is_none() {
        configure_columns(&mut table, dir);
    }

    // Protect "999" pending cells and reference-only/excluded rows (e.g. "not external validation")
    // so bold_best_metric_cells never highlights a placeholder or excluded comparator.
    let mut masked_cells: Vec<(usize, usize, String)> = Vec::new();
    let mut has_pending_999 = false;
    for (r, row) in table.rows.iter_mut().enumerate().skip(1) {
        let row_excluded = row.iter().any(|cell| {
            let low = cell.text.to_ascii_lowercase();
            low.contains("not external") || low.contains("excluded") || low.contains("reference only")
        });
        for (c, cell) in row.iter_mut().enumerate() {
            if cell.text.trim() == "999" {
                has_pending_999 = true;
                masked_cells.push((r, c, cell.text.clone()));
                cell.text = "-".into();
            } else if row_excluded && c > 0 && is_numeric_cell(&cell.text) {
                masked_cells.push((r, c, cell.text.clone()));
                cell.text = "-".into();
            }
        }
    }
    pc_core::textable::bold_best_metric_cells(&mut table);
    for (r, c, orig) in masked_cells {
        if let Some(cell) = table.rows.get_mut(r).and_then(|row| row.get_mut(c)) {
            cell.text = orig;
        }
    }

    // Resolve metrics on the original labels, then size the actual printed words.
    if let Some(headings) = headings {
        let display = pc_core::textable::from_grid(&[headings], "", "", &style);
        table.rows[0] = display.rows.into_iter().next()?;
        configure_columns(&mut table, dir);
    }

    // Append concise left-aligned English note (skip CJK-only notes so pdflatex never fails).
    let mut note_parts: Vec<String> = Vec::new();
    if let Some(en_note) = clean_english_latex(&rt.note) {
        let cleaned_note = en_note.replace("marked with ?", "marked with 999");
        note_parts.push(cleaned_note);
    }
    if has_pending_999 && !note_parts.iter().any(|n| n.contains("999")) {
        note_parts.push("Values marked 999 denote pending unblinded results.".into());
    }
    let policy = super::table_loop::paper_policy(dir);
    if !note_parts.is_empty() {
        let note_text = note_parts.join(" ");
        // the note's size, never larger than the table's own
        let body = table.font.as_deref().and_then(pc_core::textable::explicit_pt).unwrap_or(policy.body.preferred_pt);
        let size = pc_core::textable::size_command(policy.note.preferred_pt.min(body));
        if style_id == "springer-nature" {
            table.after.push(format!("\\begin{{tablenotes}}[flushleft]\n\\{size}\\item {note_text}\n\\end{{tablenotes}}"));
        } else {
            table.after.push(format!("\\smallskip\\{size}\\textit{{Note:}} {note_text}"));
        }
    }

    let total_chars: usize = (0..ncols)
        .map(|c| {
            table
                .rows
                .iter()
                .map(|row| row.get(c).map(|x| visible_len(&x.text)).unwrap_or(0))
                .max()
                .unwrap_or(0)
        })
        .sum();

    let mut pkgs: Vec<String> = style.packages.clone();
    pkgs.extend(pc_core::textable::needed_packages(&table));
    if table.cols.iter().any(|c| c.contains("\\arraybackslash")) {
        pkgs.push("array".into());
    }
    pkgs.sort();
    pkgs.dedup();
    if dir.join("main.tex").is_file() {
        let _ = pc_core::paper::ensure_packages(dir, &pkgs);
    }

    let rendered = pc_core::textable::render(&table).trim_end().to_string();
    Some(wrap_wide_tabular(rendered, ncols, total_chars, &policy))
}

// ── Caption Upgrader ────────────────────────────────────────────────────────

fn brace_arg_span(s: &str, open_brace: usize) -> Option<(usize, usize)> {
    if s.as_bytes().get(open_brace) != Some(&b'{') {
        return None;
    }
    let mut depth = 0usize;
    let mut prev = '\0';
    for (rel, c) in s[open_brace..].char_indices() {
        if prev != '\\' {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open_brace + 1, open_brace + rel));
                    }
                }
                _ => {}
            }
        }
        prev = if prev == '\\' && c == '\\' { '\0' } else { c };
    }
    None
}

fn last_label_in(p: &str) -> Option<String> {
    let mut out = None;
    let mut idx = 0;
    while let Some(rel) = p[idx..].find("\\label{") {
        let start = idx + rel + "\\label".len();
        if let Some((a, b)) = brace_arg_span(p, start) {
            out = Some(p[a..b].trim().to_string());
            idx = b + 1;
        } else {
            break;
        }
    }
    out
}

/// A caption can survive a simplified drawing. Flag unmatched steps for review
/// without editing the author's list, the drawing, or the surrounding paragraph.
pub(crate) fn flow_wording(draft: &Path, sections: &[pc_core::paper::Section]) -> Vec<String> {
    let mut warnings = vec![];
    for (label, saved) in flow_list::all(draft) {
        if !saved.confirmed || !saved.drawn { continue; }
        let figure = saved.list.text().to_ascii_lowercase();
        let cites = [format!("\\ref{{{label}}}"), format!("\\autoref{{{label}}}"), format!("\\cref{{{label}}}")];
        let tag = format!("\\label{{{label}}}");
        for section in sections {
            for (at, raw) in section.paragraphs.iter().enumerate() {
                let p = pc_core::front::masked(raw);
                let mut inspect = |part: &str, line: &str| {
                    // This is a vocabulary mismatch, never proof that the procedure was not used.
                    let lower = line.to_ascii_lowercase();
                    let missing: Vec<_> = [("calibrat", "calibration"), ("threshold", "threshold"),
                        ("external", "external"), ("subgroup", "subgroup"), ("bootstrap", "bootstrap")]
                        .into_iter().filter_map(|(stem, name)| {
                            let has = |text: &str| text.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.starts_with(stem));
                            (has(&lower) && !has(&figure)).then_some(name)
                        }).collect();
                    if !missing.is_empty() {
                        warnings.push(format!("{label}（{} ¶{}）{part}提到 {}，流程圖確認清單未列出，請核對圖文範圍。", section.file, at + 1, missing.join("、")));
                    }
                };
                if p.contains(&tag) && p.contains("\\begin{figure") {
                    if let Some((a,b)) = last_caption_span(&p) { inspect("圖說", &p[a..b]); }
                } else if cites.iter().any(|r| p.contains(r)) {
                    for line in pc_core::text::sentences(&p) {
                        if cites.iter().any(|r| line.contains(r)) { inspect("引用句", &line); }
                    }
                }
            }
        }
    }
    warnings
}

fn last_caption_span(p: &str) -> Option<(usize, usize)> {
    let mut found = None;
    let mut i = 0;
    while let Some(rel) = p[i..].find("\\caption") {
        let at = i + rel;
        let after = &p[at + "\\caption".len()..];
        if !after.starts_with("of") && !after.starts_with("setup") && !after.starts_with("width") {
            let mut j = at + "\\caption".len();
            // Skip optional whitespace and optional [short title]
            while p.as_bytes().get(j).is_some_and(|b| b.is_ascii_whitespace()) {
                j += 1;
            }
            if p.as_bytes().get(j) == Some(&b'[') {
                if let Some(close) = p[j + 1..].find(']') {
                    j += close + 2;
                    while p.as_bytes().get(j).is_some_and(|b| b.is_ascii_whitespace()) {
                        j += 1;
                    }
                }
            }
            if let Some(span) = brace_arg_span(p, j) {
                found = Some(span);
            }
        }
        i = at + "\\caption".len();
    }
    found
}

fn is_float_block(p: &str) -> bool {
    let t = p.trim_start();
    ["\\begin{figure", "\\begin{table", "\\begin{sidewaysfigure", "\\begin{sidewaystable"]
        .iter()
        .any(|k| t.starts_with(k))
}

/// Scan `sections/*.tex` for any figure or table float whose `\label{...}` matches a `PlannedFloat`
/// in `sess.figures` and whose current `\caption{...}` is a terse slug (<= 3 words, e.g.
/// `workflow`, `dev comparison`, `test`), upgrading it cleanly to the rich English `FigurePlan`
/// caption. Returns the list of upgraded labels.
pub(crate) fn upgrade_existing_captions(dir: &Path, sess: &Session) -> Vec<String> {
    let Some(plan) = sess.figures.as_ref() else {
        return vec![];
    };
    let rich_map: BTreeMap<String, String> = plan
        .items
        .iter()
        .filter_map(|it| {
            let cap = clean_english_latex(&it.caption)?;
            (cap.split_whitespace().count() > 2).then(|| (it.label.clone(), cap))
        })
        .collect();
    if rich_map.is_empty() {
        return vec![];
    }

    let mut upgraded = Vec::new();
    for mut sec in pc_core::open::sections(dir) {
        let mut dirty = false;
        for para in &mut sec.paragraphs {
            if !is_float_block(para) {
                continue;
            }
            let Some(label) = last_label_in(para) else { continue };
            let Some(rich) = rich_map.get(&label) else { continue };
            let Some((a, b)) = last_caption_span(para) else { continue };
            let cur = para[a..b].trim();
            // A compact data-driven caption can be only three words. Never
            // re-expand it, or a directly edited plot, on subsequent passes.
            let stem = lore_plot::figure::stem_of(label.split_once(':').map_or(&label[..], |(_, name)| name));
            if dir.join("figures").join(format!("{stem}.plot.json")).is_file() {
                continue;
            }
            let cur_words = cur.split_whitespace().count();
            let rich_words = rich.split_whitespace().count();
            if cur_words <= 3 && cur != rich.as_str() && rich_words > cur_words {
                para.replace_range(a..b, rich);
                dirty = true;
                if !upgraded.contains(&label) {
                    upgraded.push(label);
                }
            }
        }
        if dirty {
            let _ = pc_core::open::write_section(dir, &sec);
        }
    }
    upgraded
}

// ── Plot table extraction from session data ─────────────────────────────────

/// Parse a numeric value from common scientific table cell formats:
/// `"0.892"`, `"85.2%"`, `"0.85 ± 0.03"`, `"0.892 (0.850–0.931)"`, `"0.890 [0.875, 0.904]"`,
/// bare numeric intervals `"1–1"`, `"2–4"`, `"4-7"`, `"0.78–0.85"`, `"[2, 4]"`,
/// and `"+0.005 / -0.023 / +0.043; +0.008 [-0.067, +0.083]"`.
/// Returns `(value, optional_sd_or_half_ci)`.
fn parse_metric_cell(raw: &str) -> Option<(f64, Option<f64>)> {
    let t = raw.trim().trim_matches('$').trim();
    if t.is_empty() || is_missing_cell(t) || t == "999" {
        return None;
    }
    // Semicolon-separated multi-part summary (e.g. "seed1 / seed2 / seed3; mean [lo, hi]"):
    // prefer the summary segment that carries a CI or single metric.
    if t.contains(';') {
        for part in t.split(';').rev() {
            if let Some(parsed) = parse_metric_cell(part) {
                return Some(parsed);
            }
        }
    }
    let norm_compact = t.replace(['−', '–', '—'], "-");

    // Pattern 1: "val ± sd" or "val +/- sd"
    if let Some((a, b)) = norm_compact.split_once('±').or_else(|| norm_compact.split_once("+/-")) {
        let v = parse_simple_num(&a.replace(',', ""))?;
        let sd = parse_simple_num(&b.replace(',', ""));
        return Some((v, sd));
    }

    // Pattern 2: "val [lo, hi]" or "val (lo-hi)" or "val (lo, hi)" or "val [lo to hi]"
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some((head, tail)) = norm_compact.split_once(open) {
            if let Some(v) = parse_simple_num(&head.replace(',', "")) {
                let inside = tail.split(close).next().unwrap_or("").trim();
                let ci = parse_interval_half_width(v, inside);
                return Some((v, ci));
            }
        }
    }

    // Pattern 3: bare numeric interval such as "1–1", "2–4", "4-7", "0.78–0.85", "[2, 4]", "(0.78-0.85)"
    if let Some((lo, hi)) = parse_bare_interval(&norm_compact) {
        let mid = (lo + hi) / 2.0;
        let half = (hi - lo) / 2.0;
        return Some((mid, Some(half)));
    }

    // Pattern 4: plain number (optionally with trailing `%` or footnote marker)
    parse_simple_num(&norm_compact.replace(',', "")).map(|v| (v, None))
}

/// Parse a bare numeric interval (`"1-1"`, `"2-4"`, `"4-7"`, `"0.78-0.85"`, `"[2, 4]"`, `"(0.78-0.85)"`)
/// into `(lo, hi)` where `lo <= hi`.
fn parse_bare_interval(norm_compact: &str) -> Option<(f64, f64)> {
    let mut s = norm_compact.trim();
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            if !inner.contains(open) && !inner.contains(close) {
                s = inner.trim();
                break;
            }
        }
    }
    let pair = s
        .split_once(',')
        .or_else(|| s.split_once(" to "))
        .or_else(|| {
            let start = usize::from(s.starts_with(['+', '-']));
            s[start..].find('-').map(|k| (&s[..start + k], &s[start + k + 1..]))
        });
    let (lo_s, hi_s) = pair?;
    let lo_s = lo_s.trim();
    let hi_s = hi_s.trim();
    if lo_s.is_empty() || hi_s.is_empty() {
        return None;
    }
    let lo = parse_simple_num(&lo_s.replace(',', ""))?;
    let hi = parse_simple_num(&hi_s.replace(',', ""))?;
    if hi < lo {
        return None;
    }
    Some((lo, hi))
}

/// Only return a symmetric half-width when `[lo, hi]` is genuinely symmetric around `val`
/// (rejects strongly skewed ratio CIs like `0.634 [0.35, 4.89]` so symmetric error bars never
/// render mathematically impossible negative ratios).
fn parse_interval_half_width(val: f64, inside: &str) -> Option<f64> {
    let s = inside.trim();
    // Try comma, " to ", or hyphen (skipping a leading negative sign on the lower bound).
    let pair = s
        .split_once(',')
        .or_else(|| s.split_once(" to "))
        .or_else(|| {
            let start = usize::from(s.starts_with(['+', '-']));
            s[start..].find('-').map(|k| (&s[..start + k], &s[start + k + 1..]))
        });
    let (lo, hi) = pair?;
    let a = parse_simple_num(&lo.replace(',', ""))?;
    let b = parse_simple_num(&hi.replace(',', ""))?;
    if b <= a {
        return None;
    }
    let width = b - a;
    let half = width / 2.0;
    let upper = b - val;
    let lower = val - a;
    if upper < 0.0 || lower < 0.0 {
        return None;
    }
    if (upper - lower).abs() > 0.25 * width {
        return None;
    }
    if a >= 0.0 && (val - half) < 0.0 {
        return None;
    }
    Some(half)
}

fn parse_simple_num(s: &str) -> Option<f64> {
    let cleaned = s
        .trim()
        .trim_end_matches(['%', '†', '‡', '*', '\\', '§', 'ᵃ', 'ᵇ', 'ᶜ', '¹', '²', '³'])
        .trim();
    if cleaned.is_empty() {
        return None;
    }
    if let Value::Number(n) = lore_plot::data::cell(cleaned) {
        return n.as_f64().filter(|v| v.is_finite());
    }
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Convert a [`ResultTable`] into a numeric [`lore_plot::Table`], dropping pending cells/rows and
/// splitting `±` / CI ranges into companion `_sd` columns. Returns `None` if fewer than 2 real
/// numeric values remain (e.g. an unblinded-only test table).
fn result_table_to_plot_table(t: &ResultTable, pending: &[PendingItem]) -> Option<lore_plot::Table> {
    if t.columns.len() < 2 || t.rows.is_empty() {
        return None;
    }
    let ncols = t.columns.len();
    // Inspect each column > 0 to see if it has error values (SD / CI half-width).
    let mut parsed_rows: Vec<Vec<Option<(f64, Option<f64>)>>> = Vec::with_capacity(t.rows.len());
    let mut col_has_err = vec![false; ncols];
    let mut numeric_count = 0usize;

    let omitted = metrics::omit(t);
    let mut col_numeric_counts = vec![0usize; ncols];
    for (r, row) in t.rows.iter().enumerate() {
        let mut parsed_row = vec![None; ncols];
        for c in 0..ncols {
            if omitted.contains(&c) || pd::cell_item(t, pending, r, c).is_some() {
                continue;
            }
            let raw = row.get(c).map(String::as_str).unwrap_or("");
            if let Some((v, err)) = parse_metric_cell(raw) {
                parsed_row[c] = Some((v, err));
                col_numeric_counts[c] += 1;
                if c > 0 {
                    numeric_count += 1;
                    if err.is_some() {
                        col_has_err[c] = true;
                    }
                }
            }
        }
        parsed_rows.push(parsed_row);
    }

    if numeric_count < 2 {
        return None;
    }

    // Pick the best text category column for the X-axis: if column 0 has duplicate values
    // (e.g. "arm (iii)" repeated 3 times) and column 1 is a non-numeric text column with more
    // unique descriptive labels (e.g. "Model / Initialization"), prefer column 1.
    let mut label_col = 0usize;
    let unique_in = |col: usize| -> usize {
        t.rows
            .iter()
            .filter_map(|row| row.get(col).map(|s| s.trim()).filter(|s| !s.is_empty()))
            .collect::<BTreeSet<_>>()
            .len()
    };
    let u0 = unique_in(0);
    if u0 < t.rows.len() {
        for c in 1..ncols {
            if col_numeric_counts[c] == 0 && unique_in(c) > u0 {
                label_col = c;
                break;
            }
        }
    }

    let numeric_cols: Vec<usize> = (0..ncols)
        .filter(|&c| {
            if c == label_col || col_numeric_counts[c] == 0 {
                return false;
            }
            let hdr = t.columns.get(c).map(String::as_str).unwrap_or("");
            let vals: Vec<&str> = t.rows.iter().map(|r| r.get(c).map(String::as_str).unwrap_or("")).collect();
            !is_internal_seed_column(hdr, &vals)
        })
        .collect();
    if numeric_cols.is_empty() {
        return None;
    }

    let mut columns = vec![if t.columns[label_col].trim().is_empty() {
        "Method".into()
    } else {
        t.columns[label_col].trim().to_string()
    }];
    for &c in &numeric_cols {
        let name = if t.columns[c].trim().is_empty() { format!("col{c}") } else { t.columns[c].trim().to_string() };
        columns.push(name.clone());
        if col_has_err[c] {
            columns.push(format!("{name}_sd"));
        }
    }

    // Avoid mixing incompatible units on a single y-axis (e.g. %, ratio, log2, ΔAUROC, per-100
    // counts in a heterogeneous summary table): classify each row by unit family and keep only the
    // dominant coherent unit family when a Metric/Analysis column mixes families.
    let metric_col = t.columns.iter().position(|c| {
        let lc = c.to_ascii_lowercase();
        lc.contains("metric") || lc.contains("measure") || lc.contains("endpoint")
    });
    let row_unit_family = |r: usize| -> &'static str {
        let m = metric_col
            .and_then(|mc| t.rows[r].get(mc))
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let val_raw = numeric_cols
            .first()
            .and_then(|&c| t.rows[r].get(c))
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if m.contains("log2") || m.contains("log_") || m.contains("log ") {
            "log2"
        } else if m.contains("ratio") || m.contains("odds") || m.contains("fold") {
            "ratio"
        } else if val_raw.contains('%') || m.contains('%') || m.contains("rate") || m.contains("proportion") || m.contains("evidence") || m.contains("occult") {
            "pct"
        } else if m.contains("per 100") || m.contains("per 1,000") || m.contains("alerts/") {
            "count"
        } else if m.contains("auroc") || m.contains("auc") || m.contains("froc") || m.contains("delta") || m.contains("diff") || m.contains('δ') || metric_col.and_then(|mc| t.rows[r].get(mc)).is_some_and(|s| s.contains('Δ')) {
            "auroc"
        } else {
            "other"
        }
    };
    let dominant_family: Option<&'static str> = if metric_col.is_some() {
        let mut counts: std::collections::BTreeMap<&'static str, usize> = std::collections::BTreeMap::new();
        for r in 0..t.rows.len() {
            if numeric_cols.iter().any(|&c| parsed_rows[r][c].is_some()) {
                *counts.entry(row_unit_family(r)).or_insert(0) += 1;
            }
        }
        if counts.len() > 1 {
            counts
                .into_iter()
                .max_by_key(|&(fam, cnt)| (cnt, usize::from(fam == "auroc" || fam == "pct")))
                .filter(|&(_, cnt)| cnt >= 2)
                .map(|(fam, _)| fam)
        } else {
            None
        }
    } else {
        None
    };

    let mut out_rows: Vec<Vec<Value>> = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        if numeric_cols.iter().all(|&c| parsed_rows[r][c].is_none()) {
            continue; // skip rows with zero real numeric values (e.g. unblinded rows)
        }
        if let Some(fam) = dominant_family
            && row_unit_family(r) != fam
        {
            continue; // never mix incompatible unit families (ratio, log2, %, ΔAUROC) on one y-axis
        }
        let mut out_row = Vec::with_capacity(columns.len());
        let label_txt = row.get(label_col).map(|s| s.trim()).unwrap_or("");
        out_row.push(Value::String(sanitize_cjk_fallback(label_txt)));
        for &c in &numeric_cols {
            match parsed_rows[r][c] {
                Some((v, err)) => {
                    out_row.push(serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null));
                    if col_has_err[c] {
                        out_row.push(err.and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null));
                    }
                }
                None => {
                    out_row.push(Value::Null);
                    if col_has_err[c] {
                        out_row.push(Value::Null);
                    }
                }
            }
        }
        out_rows.push(out_row);
    }

    if out_rows.is_empty() {
        return None;
    }

    Some(lore_plot::Table {
        name: if t.id.is_empty() { t.caption.clone() } else { format!("{}: {}", t.id, t.caption) },
        columns,
        rows: out_rows,
    })
}

// Review the values that survived conversion, not the number of source rows,
// the venue quota, or the number of options a model proposed.
fn review_tables(tables: &BTreeMap<String, lore_plot::Table>) -> Option<String> {
    if tables.is_empty() {
        return Some("缺少可繪製的實測資料，暫留在素材清單".into());
    }
    tables.iter().find_map(|(key,t)| lore_plot::publication::comparison(t).err().map(|e|format!("{key} · {e}")))
}

pub(super) fn review_plots(sess: &mut Session) {
    let Some(plan)=sess.figures.as_ref() else {return};
    let decisions:Vec<_>=plan.items.iter().map(|item|{
        if item.tool!="plot" || !item.existing.is_empty() || item.status==dfig::Status::Removed {return None}
        let tables=plot_tables_for(sess,item);
        let reason=review_tables(&tables);
        let raw=sess.tables.iter().filter(|t|tables.contains_key(&t.id)).any(|t|
            t.columns.iter().enumerate().any(|(i,name)|{
                let v:Vec<_>=t.rows.iter().filter_map(|r|r.get(i).map(String::as_str)).collect();
                is_internal_seed_column(name,&v) && v.iter().any(|s|s.chars().any(|c|c.is_ascii_digit()))
            }));
        if raw && (reason.is_some() || ["seed","replicate","種子","逐次"].iter().any(|w|
            format!("{} {} {}",item.supports,item.caption,item.rendering()).to_lowercase().contains(w))){
            return Some("逐次結果未進入繪圖資料，平均值無法呈現方向是否一致。請改用配對點圖保留各次量測，或在正文報告差值和區間".into())
        }
        reason
    }).collect();
    for (it,reason) in sess.figures.iter_mut().flat_map(|p|&mut p.items).zip(decisions){
        it.plot_review=reason;
    }
}

fn plot_tables_for(sess: &Session, it: &PlannedFloat) -> BTreeMap<String, lore_plot::Table> {
    let mut map = BTreeMap::new();
    // with a 公版紀錄: that card's grid, never another table
    if let Some(rc) = record_card(sess) {
        if let Some((head, rows)) = rc.grids.get(&it.label).and_then(|g| g.split_first()) {
            let caption = rc.card(&it.label).map(|c| c.caption.clone()).unwrap_or_default();
            let t = ResultTable { id: it.label.clone(), caption, columns: head.clone(), rows: rows.to_vec(), ..Default::default() };
            if let Some(pt) = result_table_to_plot_table(&t, &[]) {
                map.insert(t.id, pt);
            }
        }
        return map;
    }
    let mut picked_ids: Vec<String> = Vec::new();

    // 1. Tables explicitly named in evidence (R1..Rn).
    for ev in &it.evidence {
        if let Some(t) = sess.tables.iter().find(|t| !t.id.is_empty() && t.id.eq_ignore_ascii_case(ev.trim())) {
            if let Some(pt) = result_table_to_plot_table(t, &sess.pending) {
                let key = t.id.clone();
                picked_ids.push(key.clone());
                map.insert(key, pt);
            }
        }
    }

    // A cited table with no usable observations is not an invitation to
    // substitute a different experiment with similar caption words.
    if map.is_empty() && it.evidence.iter().any(|ev|sess.tables.iter().any(|t|
        !t.id.is_empty() && t.id.eq_ignore_ascii_case(ev.trim()))) {
        return map;
    }
    // 2. If none explicitly matched (or evidence pointed to experiments E1..), match by caption/label or t.from.
    if map.is_empty() {
        if let Some(t) = match_result_table(sess, &it.label, &it.caption, &it.evidence) {
            if let Some(pt) = result_table_to_plot_table(t, &sess.pending) {
                let key = if t.id.is_empty() { "t1".into() } else { t.id.clone() };
                picked_ids.push(key.clone());
                map.insert(key, pt);
            }
        }
    }

    if map.is_empty() && !it.evidence.is_empty() {
        for t in &sess.tables {
            if t.from.iter().any(|e| it.evidence.iter().any(|x| x.eq_ignore_ascii_case(e))) {
                if let Some(pt) = result_table_to_plot_table(t, &sess.pending) {
                    let key = if t.id.is_empty() { format!("t{}", map.len() + 1) } else { t.id.clone() };
                    if !picked_ids.contains(&key) {
                        picked_ids.push(key.clone());
                        map.insert(key, pt);
                    }
                }
            }
        }
    }

    // 3. Synthesize a compact table from matching experiments if still empty (even if some cells are
    // pending, draw all concrete recorded values so quantitative figures never degrade to empty boxes).
    if map.is_empty() {
        let mut exp_rows: Vec<Vec<Value>> = Vec::new();
        for e in &sess.experiments {
            if !it.evidence.is_empty() && !it.evidence.iter().any(|x| x.eq_ignore_ascii_case(&e.id)) {
                continue;
            }
            if let Some((v, _)) = parse_metric_cell(&e.result) {
                exp_rows.push(vec![
                    Value::String(if e.title.trim().is_empty() { e.id.clone() } else { e.title.trim().to_string() }),
                    serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null),
                ]);
            }
        }
        if exp_rows.len() >= 2 {
            map.insert(
                "experiments".into(),
                lore_plot::Table {
                    name: "Experiments".into(),
                    columns: vec!["Experiment".into(), "Metric".into()],
                    rows: exp_rows,
                },
            );
        }
    }

    // Split heterogeneous summary tables into homogeneous unit/scale buckets so a single bar chart
    // never mixes unitless ratios/AUROCs (<= 2.5), percentages (2.5..=100), and raw counts (> 100),
    // and never forces unrelated metrics onto the same y-axis across multi-panel plots.
    let mut split_map: BTreeMap<String, lore_plot::Table> = BTreeMap::new();
    for (k, pt) in map {
        let is_metric_kv = pt.columns.len() <= 3
            && pt.columns.first().is_some_and(|c| {
                let l = c.to_ascii_lowercase();
                l.contains("metric") || l.contains("analysis") || l.contains("item")
            })
            && pt.rows.len() >= 4;
        if !is_metric_kv {
            split_map.insert(k, pt);
            continue;
        }
        let mut pct_rows = Vec::new();
        let mut count_rows = Vec::new();
        let mut small_rows = Vec::new();
        for row in &pt.rows {
            let label = row.first().and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
            let val = row.get(1).and_then(Value::as_f64).unwrap_or(0.0);
            if val.abs() > 100.0 || label.contains("per 100") || label.contains("count") {
                count_rows.push(row.clone());
            } else if val.abs() > 2.5 || label.contains('%') || label.contains("rate") || label.contains("evidence") || label.contains("proportion") {
                pct_rows.push(row.clone());
            } else {
                small_rows.push(row.clone());
            }
        }
        let non_empty_buckets = [!pct_rows.is_empty(), !count_rows.is_empty(), !small_rows.is_empty()]
            .into_iter()
            .filter(|b| *b)
            .count();
        if non_empty_buckets <= 1 {
            split_map.insert(k, pt);
            continue;
        }
        // Keep only buckets whose rows overlap the figure's label/caption topic when possible.
        let fig_tokens = tokenize(&format!("{} {} {}", it.label, it.caption, it.supports));
        let relevance = |rows: &[Vec<Value>]| -> usize {
            rows.iter()
                .map(|r| {
                    let lbl = r.first().and_then(Value::as_str).unwrap_or("");
                    tokenize(lbl).intersection(&fig_tokens).count()
                })
                .sum()
        };
        let mut buckets: Vec<(&str, &str, Vec<Vec<Value>>, usize)> = vec![
            ("pct", "Proportions & Rates (%)", pct_rows, 0),
            ("count", "Alert Counts (per 100 CXRs)", count_rows, 0),
            ("metric", "Ratios & AUROC Gaps", small_rows, 0),
        ];
        for b in &mut buckets {
            b.3 = relevance(&b.2);
        }
        let any_rel = buckets.iter().any(|b| !b.2.is_empty() && b.3 > 0);
        for (suffix, title, rows, rel) in buckets {
            if rows.is_empty() {
                continue;
            }
            if any_rel && rel == 0 && rows.len() < 2 {
                continue;
            }
            // For figures specifically about epoch selection / stratification, exclude unrelated alert/validity % buckets
            let fig_low = format!("{} {}", it.label, it.caption).to_ascii_lowercase();
            if (fig_low.contains("epoch") || fig_low.contains("stratification"))
                && suffix != "metric"
                && rel == 0
            {
                continue;
            }
            split_map.insert(
                format!("{k}_{suffix}"),
                lore_plot::Table {
                    name: format!("{}: {title}", pt.name),
                    columns: pt.columns.clone(),
                    rows,
                },
            );
        }
    }

    split_map
}

// ── Section placement & inspection helpers ──────────────────────────────────

fn figure_caption_above(ws: Option<&Path>, dir: &Path) -> bool {
    let Some(ws) = ws else { return false };
    let Some(j) = pc_core::meta::read_meta(dir).journal else { return false };
    let Some(journal) = pc_core::journal::load(&ws.join("publishers"), &j) else { return false };
    journal.meta.captions.figure.as_deref() == Some("above")
}

fn is_valid_pdf(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    bytes.len() > 256 && bytes.starts_with(b"%PDF")
}

fn included_graphic_paths(block: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in block.lines() {
        let code = line.split('%').next().unwrap_or("");
        let mut at = 0;
        while let Some(rel_idx) = code[at..].find("\\includegraphics") {
            let start = at + rel_idx + "\\includegraphics".len();
            let rest = &code[start..];
            let bytes = rest.as_bytes();
            let mut j = 0;
            while j < bytes.len() && (bytes[j] == b'*' || bytes[j].is_ascii_whitespace()) {
                j += 1;
            }
            if bytes.get(j) == Some(&b'[') {
                if let Some(close_br) = rest[j + 1..].find(']') {
                    j += close_br + 2;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                }
            }
            if bytes.get(j) == Some(&b'{') {
                if let Some((a, b)) = brace_arg_span(rest, j) {
                    paths.push(rest[a..b].trim().to_string());
                    at = start + b + 1;
                    continue;
                }
            }
            paths.push(String::new());
            at = start;
        }
    }
    paths
}

fn graphic_file_exists(dir: &Path, rel: &str) -> bool {
    if rel.is_empty() {
        return false;
    }
    let p = dir.join(rel);
    if p.is_file() && p.metadata().is_ok_and(|m| m.len() > 256) {
        return true;
    }
    for ext in ["pdf", "png", "jpg", "jpeg", "eps"] {
        let cand = dir.join(format!("{rel}.{ext}"));
        if cand.is_file() && cand.metadata().is_ok_and(|m| m.len() > 256) {
            return true;
        }
    }
    false
}

fn included_graphic_exists(dir: &Path, block: &str) -> bool {
    let paths = included_graphic_paths(block);
    if paths.is_empty() {
        return true; // tables or non-graphic blocks have no external file requirement
    }
    paths.iter().all(|rel| graphic_file_exists(dir, rel))
}

pub(super) fn paper_has_real_float(dir: &Path, label: &str) -> bool {
    let needle = format!("\\label{{{label}}}");
    let standin_labels: BTreeSet<String> = dfig::stand_ins(dir).into_iter().map(|s| s.label).collect();
    if standin_labels.contains(label) {
        return false;
    }
    pc_core::open::sections(dir)
        .iter()
        .any(|s| s.paragraphs.iter().any(|p| p.contains(&needle) && included_graphic_exists(dir, p)))
}

// A kept item explicitly assigned to a written paragraph can be lost
// when a small model omits its reference. Never invent a link in the prose.
fn missing_float_ref(report: &mut MaterializeReport, sess: &Session, label: &str) {
    let Some(sk) = &sess.skeleton else { return };
    if let Some(p) = sk.paras().find(|p| !p.text.trim().is_empty() && p.floats.iter().any(|l| l == label)) {
        report.warnings.push(format!("{label} · 骨架已指定於段落 {}，稿中找不到引用位置，請核對後插入。", p.id));
    }
}

fn paper_references_label(dir: &Path, label: &str) -> bool {
    let needle = format!("{{{label}}}");
    pc_core::open::sections(dir)
        .iter()
        .any(|s| s.paragraphs.iter().any(|p| p.contains(&needle)))
}

fn place_or_replace_float(dir: &Path, label: &str, block: &str) -> Result<String, String> {
    if let Ok(file) = dfig::replace_stand_in(dir, label, block) {
        return Ok(file);
    }
    // Replace an existing float block carrying `\label{label}` (e.g. after regenerating a deleted figure).
    let label_needle = format!("\\label{{{label}}}");
    for mut sec in pc_core::open::sections(dir) {
        if let Some(pi) = sec.paragraphs.iter().position(|p| p.contains(&label_needle) && is_float_block(p)) {
            sec.paragraphs[pi] = block.trim().to_string();
            pc_core::open::write_section(dir, &sec)?;
            return Ok(sec.file);
        }
    }
    // Insert right after the first paragraph that references `{label}` (e.g. `\ref{label}`).
    let needle = format!("{{{label}}}");
    for mut sec in pc_core::open::sections(dir) {
        if let Some(pi) = sec.paragraphs.iter().position(|p| p.contains(&needle) && !is_float_block(p)) {
            sec.paragraphs.insert(pi + 1, block.trim().to_string());
            pc_core::open::write_section(dir, &sec)?;
            return Ok(sec.file);
        }
    }
    Err(format!("論文裡找不到引用 {label} 的位置"))
}

fn collect_planned_floats(sess: &Session) -> Vec<PlannedFloat> {
    let mut items: Vec<PlannedFloat> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    if let Some(plan) = sess.figures.as_ref() {
        for it in plan.kept() {
            if sess.skeleton.as_ref().is_some_and(|s|s.inventory_set && s.inventory.iter().any(|i|i.label==it.label && !i.keep)){continue}
            if seen.insert(it.label.clone()) {
                items.push(it.clone());
            }
        }
    }

    if let Some(sk) = sess.skeleton.as_ref().filter(|k| k.exists()) {
        for inv in sk
            .inventory
            .iter()
            .filter(|i| i.keep && !i.label.is_empty() && matches!(i.kind.as_str(), "figure" | "flow" | "table"))
        {
            if seen.insert(inv.label.clone()) {
                let kind = if inv.kind == "table" { "table" } else { "figure" };
                let tool = if !inv.tool.trim().is_empty() {
                    inv.tool.trim().to_lowercase()
                } else if inv.kind == "flow" {
                    "flow".into()
                } else if inv.kind == "table" {
                    "table".into()
                } else {
                    "image".into()
                };
                items.push(PlannedFloat {
                    id: inv.id.clone(),
                    kind: kind.into(),
                    label: inv.label.clone(),
                    title: inv.title.clone(),
                    caption: dfig::best_caption(sess, &inv.label, &inv.title),
                    supports: inv.note.clone(),
                    evidence: inv.evidence.clone(),
                    tool,
                    pending: if inv.pending { vec!["pending".into()] } else { vec![] },
                    ..Default::default()
                });
            }
        }
    }

    items
}

// ── Headless generators (flow & plot) ───────────────────────────────────────

// Automatic figures use \linewidth in a regular figure. A two-column
// template's full text width would silently shrink labels on inclusion.
async fn figure_page(dir: &Path) -> crate::texmeasure::Page {
    if let Ok(page) = crate::texmeasure::page(dir).await {
        return page;
    }
    let main = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
    let geom = pc_core::table_layout::DocGeometry::from_main_tex(&main);
    crate::texmeasure::Page {
        column_mm: geom.single_pt * crate::texmeasure::PT_MM,
        text_mm: geom.wide_pt * crate::texmeasure::PT_MM,
        height_mm: 0.0, // unknown, use the proposal's normal height limit
    }
}

fn fit_plot_column(size: &mut lore_plot::Size, grid: &mut Value, count: usize, page: crate::texmeasure::Page) {
    let (Some(w), Some(h)) = (size.w, size.h) else { return };
    let target = page.column_mm;
    if count == 0 || !target.is_finite() || target < 60.0 || target >= w {
        return;
    }
    let cols = grid["cols"].as_u64().unwrap_or(1).clamp(1, count as u64) as usize;
    let gap = grid["gap"].as_f64().unwrap_or(8.0).max(0.0);
    let old_rows = count.div_ceil(cols);
    // Keep long ticks' vertical allowance. Reflow narrow panels only when
    // the additional rows still leave space for the caption on the page.
    let limit = if page.height_mm > 0.0 { page.height_mm * 0.8 } else { 225.0 };
    let row = (h + gap) / old_rows as f64 - gap;
    let preferred = ((target + gap) / (54.0 + gap)).floor().max(1.0) as usize;
    for n in preferred.min(cols)..cols {
        let rows = count.div_ceil(n);
        let height = (row + gap) * rows as f64 - gap;
        if height <= limit && grid.is_object() {
            grid["cols"] = serde_json::json!(n);
            grid["rows"] = serde_json::json!(rows);
            size.h = Some(height);
            break;
        }
    }
    size.w = Some(target);
}

/// What is known about the study, for the list the figure is drawn from: content only. Shapes,
/// lines and places are the program's ([`flow_list::FlowList::dsl`]).
fn flow_description(kv: &str, caption: &str, it: &PlannedFloat, sess: &Session, method_text: &str) -> String {
    let mut desc = String::new();
    if !kv.trim().is_empty() {
        desc += &format!("Paper core key value (the central thesis this figure must highlight): {}\n", kv.trim());
    }
    desc += &format!("Figure caption: {caption}\n");
    if !it.supports.trim().is_empty() {
        desc += &format!("Purpose: {}\n", it.supports.trim());
    }
    // the card's note informs the content; it is no list of stages to draw
    if let Some(c) = sess.record_card.as_ref().filter(|r| r.confirmed).and_then(|r| r.card(&it.label))
        && !c.reading.trim().is_empty()
    {
        desc += &format!("Background on the content only, not the list of steps (names in English): {}\n", c.reading.trim());
    }
    if !method_text.trim().is_empty() {
        let clip: String = method_text.chars().take(18000).collect();
        desc += &format!("\nPaper title, abstract, and methods:\n{clip}\n");
    } else if !sess.record_summary.trim().is_empty() {
        let clip: String = sess.record_summary.chars().take(8000).collect();
        desc += &format!("\nStudy summary:\n{clip}\n");
    }
    // the words a figure may not use, told up front: the record card's odd words, the lab side of
    // its terms, and each of their words alone
    if let Some(card) = &sess.record_card {
        let whole = card.odd.iter().map(|w| &w.word).chain(card.terms.iter().filter(|t| !t.plain).map(|t| &t.lab)).cloned();
        let forbidden: BTreeSet<String> = whole.filter(|w| !w.trim().is_empty()).chain(flow_list::barred(card)).collect();
        if !forbidden.is_empty() {
            desc += &format!("\nPaper wording only. No name may contain: {}.\n", forbidden.into_iter().collect::<Vec<_>>().join(", "));
        }
    }
    desc
}

/// The methods as the paper's files have them now.
fn methods_text(dir: &Path) -> String {
    let named = |t: &str| ["method", "materials", "方法"].iter().any(|w| t.to_lowercase().contains(w));
    pc_core::open::sections(dir).iter().filter(|s| named(&s.title)).map(|s| s.paragraphs.join("\n")).collect::<Vec<_>>().join("\n")
}

/// What a list of this paper would be drafted from now, as one hash.
fn flow_made_from(dir: &Path, draft_dir: &Path, sess: &Session) -> String {
    let card = super::card::block(draft_dir, sess).unwrap_or_default();
    flow_list::made_from(&card, &methods_text(dir), &format!("{}\n{}", pc_core::meta::read_meta(dir).key_value, sess.takeaway))
}

/// The author's preferences and own worked figures, so that the words of a list are theirs.
/// Block kinds and contracts need no prompt: the program applies them when it draws.
fn flow_habits(flow: &lore_flow::web::Flow, material: &str) -> String {
    let mut out = String::new();
    let prefs = flow.preferences();
    if !prefs.trim().is_empty() {
        out += &format!("\nThe author's own preferences for figures (for wording and for what is worth listing):\n{}\n", prefs.trim());
    }
    let knowledge = flow.knowledge();
    let cat = flow.catalogue_arc();
    let mut examples: Vec<String> = lore_flow::knowledge::pick_examples(material, &knowledge, 2).iter().map(|p| p.item.description.clone()).collect();
    examples.extend(flow.examples(&cat.library).into_iter().map(|(d, _)| d).take(1));
    for e in examples {
        let clip: String = e.chars().take(600).collect();
        out += &format!("\nOne of the author's own figures, another study (wording habits only, take no content from it):\n{clip}\n");
    }
    out
}

/// Fill the list for one planned figure (one call; a second one for coined words).
async fn draft_flow_list(
    s: &Shared,
    dir: &Path,
    draft_dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
    it: &PlannedFloat,
    again: &str,
    model: Option<&str>,
) -> Result<flow_list::Stored, String> {
    let caption = dfig::best_caption(sess, &it.label, &it.title);
    let dir_for_mat = dir.to_path_buf();
    let method_text = tokio::task::spawn_blocking(move || crate::flow::starting_material(&dir_for_mat))
        .await
        .unwrap_or_default();
    let kv = pc_core::meta::read_meta(dir).key_value;
    let mut material = flow_description(&kv, &caption, it, sess, &method_text);
    if let Some(card) = super::card::block(draft_dir, sess) {
        material += &card;
    }
    let habits = flow_habits(&crate::flow::build_flow(crate::loreforge_home()), &material);
    let none = Default::default();
    let card = sess.record_card.as_ref().unwrap_or(&none);
    let banned: Vec<String> = card.odd.iter().map(|w| w.word.clone()).collect();
    let barred = flow_list::barred(card);
    // where an architecture may come from: what is known of the study, and what the author typed
    let known = format!("{material}\n{}\n{again}", methods_text(dir));
    let parse = |reply: &str| {
        let mut list = pc_core::draft::prompts::json_in::<flow_list::FlowList>(reply)?.checked()?;
        // the words inside a figure are paper wording too
        let mut lab = pc_core::draft::card::lab_words(&list.text(), card, &banned);
        lab.extend(list.uses(&barred));
        if !lab.is_empty() {
            return Err(format!("lab words may not appear in the figure: {}", lab.join(", ")));
        }
        list.only_named_in(&known);
        Ok(list)
    };
    let engines = super::engines(s);
    let prompt = flow_list::prompt(&material, &habits, again);
    let (list, _) = super::engine::structured(&engines, flow_list::TASK, &prompt, flow_list::schema(), model, parse)
        .await
        .map_err(|e| format!("流程圖清單沒有出成：{e}"))?;
    if !list.cannot.is_empty() {
        return Err(format!("這篇畫不成流程圖：{}", list.cannot));
    }
    // a coined compound is asked about once; one that is left is shown to the author in the list
    let coined = ws.map_or_else(|| pc_core::draft::oddwords::coined(&list.text(), ""), |w| crate::guard::coined(w, dir, &list.text()));
    let mut wrong = if coined.is_empty() { String::new() } else { pc_core::draft::oddwords::coined_note(&coined) };
    // a list of words only catches the words on it: the reader's judgement is asked on these too
    let judge = |l: &flow_list::FlowList| {
        let text = l.text();
        let engines = super::engines(s);
        async move { super::card::odd_words(&engines, &[&text], &Default::default(), None).await }
    };
    let mut odd = judge(&list).await;
    if let Ok(found) = &odd {
        wrong += &pc_core::draft::oddwords::avoid_line(found);
    }
    // drawn once before it is asked: long names leave text too small to print, and are asked shorter
    let page = figure_page(dir).await;
    let width = page.text_mm / crate::texmeasure::PT_MM;
    let flow = crate::flow::build_flow(crate::loreforge_home());
    let notation = ws.map(|w| crate::notation::load(w, dir));
    let smallest = |l: &flow_list::FlowList| draw_flow(&flow, notation.as_ref(), l, width).map(|x| x.0.2);
    let pt = smallest(&list)?;
    if pt < lore_flow::fit::LANDSCAPE_MIN_PT {
        wrong += &format!("\nPrinted two columns wide the smallest text would be only {pt:.1} pt: make every name and reference one or two words. Keep what is listed.");
    }
    let (mut list, mut pt) = (list, pt);
    if !wrong.is_empty() {
        let retry = flow_list::prompt(&material, &habits, &format!("{again}\n{wrong}"));
        if let Ok((next, _)) = super::engine::structured(&engines, flow_list::TASK, &retry, flow_list::schema(), model, parse).await
            && next.cannot.is_empty()
            && let Ok(second) = smallest(&next)
            && second >= pt.min(lore_flow::fit::LANDSCAPE_MIN_PT)
        {
            (list, pt) = (next, second);
            odd = judge(&list).await;
        }
    }
    let mut notes = Vec::new();
    match &odd {
        Ok(found) if !found.is_empty() => notes.push(format!("讀者可能覺得怪的詞：{}。", found.iter().map(|w| format!("{}（可改成 {}）", w.word, w.instead)).collect::<Vec<_>>().join("、"))),
        Err(_) => notes.push("用詞沒有檢查完。".to_string()),
        _ => {}
    }
    if pt < lore_flow::fit::LANDSCAPE_MIN_PT {
        notes.push(format!("照這份畫，最小字只有 {:.1} pt（低於 7 pt），可以打字要我縮短名稱或少列幾項。", (pt * 10.0).floor() / 10.0));
    }
    let from = flow_made_from(dir, draft_dir, sess);
    Ok(flow_list::Stored { list, confirmed: false, note: notes.join("\n"), from, drawn: false })
}

/// The author typed something else than 「照這樣畫」: the list drafted again with their words.
pub(super) async fn redraft_flow_list(s: &Shared, c: &super::Ctx, sess: &Session, label: &str, again: &str, model: Option<&str>) -> Result<flow_list::Stored, String> {
    let sess = super::card::float_session(&c.draft_dir, sess);
    let it = collect_planned_floats(&sess).into_iter().find(|i| i.label == label).ok_or("找不到這張圖的規劃")?;
    let stored = draft_flow_list(s, &c.dir, &c.draft_dir, Some(&c.ws), &sess, &it, again, model).await?;
    flow_list::store(&c.draft_dir, label, stored.clone())?;
    Ok(stored)
}

/// The confirmed list of a figure, else the question asked (the list drafted when there is none)
/// and nothing: a figure is never drawn from a list its author has not confirmed.
async fn confirmed_flow_list(
    s: &Shared,
    dir: &Path,
    draft_dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
    it: &PlannedFloat,
) -> Result<Option<flow_list::FlowList>, String> {
    let now = flow_made_from(dir, draft_dir, sess);
    let (stored, drafted) = match flow_list::stored(draft_dir, &it.label).filter(|x| x.from == now) {
        Some(x) if x.confirmed => return Ok(Some(x.list)),
        Some(x) => (x, false),
        None => {
            let drafted = draft_flow_list(s, dir, draft_dir, ws, sess, it, "", None).await?;
            flow_list::store(draft_dir, &it.label, drafted.clone())?;
            (drafted, true)
        }
    };
    super::skeleton::with_sk(draft_dir, |sess| {
        let k = sess.skeleton.get_or_insert_with(Default::default);
        if drafted || !flow_list::asking(k, &it.label) {
            flow_list::ask(k, &it.label, &stored);
        }
        Ok(())
    })
    .await
    .map_err(|_| "流程圖的確認題沒有存進去".to_string())?;
    Ok(None)
}

// Each compared path keeps one of the theme's tints from model to prediction, so the eye follows
// it; what the paths share stays neutral.
const PATH_TINTS: [&str; 4] = ["blue", "orange", "green", "purple"];

/// The list drawn by rule, the author's object types and contracts applied: no model call.
fn draw_flow(
    flow: &lore_flow::web::Flow,
    notation: Option<&lore_notation::Notation>,
    list: &flow_list::FlowList,
    width: f64,
) -> Result<((lore_flow::figure::FlowSpec, lore_flow::Figure, f64), Vec<String>), String> {
    let cat = flow.catalogue_arc();
    let theme = if cat.themes.iter().any(|(id, _, _)| id == "lore-macaron") { "lore-macaron" } else { "" };
    let rules = lore_flow::contracts::Rules::read(flow.private_dir().as_deref())?;
    let colours = cat.theme(theme);
    let paths: Vec<(String, String)> = PATH_TINTS.iter().filter_map(|t| colours.tint(t)).collect();
    let [rw, rh] = list.ratio_pair();
    let mut spec = lore_flow::figure::FlowSpec {
        lore_flow: lore_flow::figure::VERSION,
        dsl: list.dsl(&paths),
        theme: theme.into(),
        // Match the 5-step workflow ratio (default 2:1) at full width so pre-check agrees with final rendering.
        page: Some(lore_flow::figure::PageSpec { width_pt: width, ratio: [rw, rh], arrangement: String::new() }),
        frame: Some([width, width * (rh as f64) / (rw as f64).max(1.0)]),
        ..Default::default()
    };
    // test data left, training above and below its model, one computation (lore-flow `columns`)
    spec.other.insert("columns_v1".into(), serde_json::Value::Bool(true));
    let mut g = spec.graph(&cat.library)?;
    if rules.prepare(&mut g, &cat.library, &colours, &list.text())? {
        spec.dsl = lore_flow::dsl::to_dsl(&g);
    }
    let (fig, graph) = lore_flow::figure::render(&spec, &cat, notation, &lore_flow::NoMath, spec.frame_rect(), 2)?;
    let pt = lore_flow::fit::measured(&spec, &fig, width).0;
    let issues = rules.inspect(&graph, &fig, &cat.library, &colours).issues;
    Ok(((spec, fig, pt), issues))
}

fn flow_height_pt(page: crate::texmeasure::Page) -> f64 {
    let mm = if page.height_mm > 0.0 { 0.8 * page.height_mm } else { 185.0 };
    mm / crate::texmeasure::PT_MM
}

fn fit_flow_column(
    spec: lore_flow::figure::FlowSpec,
    cat: &lore_flow::figure::Catalogue,
    notation: Option<&lore_notation::Notation>,
    page: crate::texmeasure::Page,
    wide: bool,
    policy: &lore_flow::fit::Policy,
) -> Result<(lore_flow::figure::FlowSpec, lore_flow::Figure), String> {
    let mm = crate::texmeasure::PT_MM;
    let width_mm = if wide && page.text_mm > page.column_mm { page.text_mm } else { page.column_mm };
    let width_pt = width_mm / mm;
    let max_h = flow_height_pt(page);
    // Honor the author-confirmed aspect ratio (e.g., default 2:1) across all typography/spacing
    // trials so the figure stays strictly 2:1 instead of silently stretching into a 1:1 square.
    if let Some([rx, ry]) = spec.page.as_ref().map(|p| p.ratio).filter(|&[x, y]| x > 0 && y > 0) {
        let h = width_pt * f64::from(ry) / f64::from(rx);
        if h <= max_h
            && let Ok((fitted_spec, fitted_fig, _pt)) =
                lore_flow::fit::landscape_with_ratio(&spec, cat, notation, width_pt, [rx, ry], policy)
        {
            return Ok((fitted_spec, fitted_fig));
        }
    }
    lore_flow::fit::column(spec, cat, notation, width_pt, max_h, policy)
}

fn flow_notice(info: &Value) -> Option<String> {
    let mut notes = Vec::new();
    if let Some(flags) = info["story"]["findings"].as_array().filter(|f| !f.is_empty()) {
        notes.push(format!("流程圖有 {} 項敘事疑點，請在編輯器核對連線與輸入輸出。", flags.len()));
    }
    notes.extend(review_notice(&info["review"]));
    (!notes.is_empty()).then(|| notes.join(" "))
}

fn review_notice(review: &Value) -> Option<String> {
    let issues = review["issues"].as_array()?;
    let count = issues.len();
    if let Some(ids) = issues.iter().find(|i| i["kind"] == "fork")
        .and_then(|i| i["claim"].as_str())
        .filter(|s| !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_ascii_alphanumeric() || " →,_-".contains(c)))
    {
        return Some(format!("本機核對有 {count} 項疑點。{ids} 單獨連到多個輸出，請核對其他分支是否也應參與。"));
    }
    let missing = review["incomplete"] == true;
    match (count, missing) {
        (0, false) => None,
        (0, true) => Some("本機核對的證據不足，請對照原文。".into()),
        (n, _) => Some(format!("本機查證模型提出 {n} 項疑點，請核對資料流與量測值。")),
    }
}

/// Build the five-step `lore-flow` brief from the paper context plus the author-confirmed
/// `FlowList` facts and block-level hygiene rules.
///
/// Respects the author's five-step workflow design:
/// 1. Aspect ratio (`2:1` landscape default)
/// 2. Module/panel count (2–3 semantic panels)
/// 3. Arrangement (`arrange` left-to-right or top-over-bottom)
/// 4. Semantic role of each module (e.g., pretraining, fine-tuning, evaluation)
/// 5. Objects inside each module following both `object-types.toml` / `contracts` AND
///    noun-block / verb-line / verified-fact / no-lab-word rules.
fn build_five_step_flow_brief(
    kv: &str,
    caption: &str,
    it: &PlannedFloat,
    sess: &Session,
    method_text: &str,
    list: &flow_list::FlowList,
) -> String {
    let mut desc = flow_description(kv, caption, it, sess, method_text);
    if !it.rendering().is_empty() {
        desc += &format!("\nRequested visual layout: {}\n", it.rendering());
    }
    let [rw, rh] = list.ratio_pair();
    let arrange_hint = list.arrange_directive();
    desc += &format!(
        "\n## Five-step flowchart architecture (MANDATORY — follow in order)\n\
1. Aspect ratio: design for the author-confirmed {rw}:{rh} landscape canvas.\n\
2. Modules (`panel`): divide the study into 2 (at most 3) distinct top-level `panel` modules. Never collapse the whole workflow into a single ungrouped flat grid, and never exceed 3 panels.\n\
3. Arrangement (`arrange`): use `{arrange_hint}` so the panels sit cleanly on the {rw}:{rh} canvas with balanced proportions (no oversized empty banner panel).\n\
4. Module semantic meaning & visual weight: allocate the main visual space to the study's true scientific focus and keep auxiliary setup (such as alternative initialization weights) compact.\n"
    );
    if !list.focus.is_empty() {
        desc += &format!("   - Author-confirmed scientific focus: {}\n", list.focus);
    }
    if !list.modules.is_empty() {
        desc += "   - Author-confirmed modules (follow these panels and roles):\n";
        for m in &list.modules {
            desc += &format!("     * panel {} \"{}\": {}\n", m.id, m.title, m.role);
        }
    }
    desc += &format!("5. Objects & rules inside every module (strict visual discipline):\n\
   - NEVER duplicate an identical pipeline across branches: when compared models share the same architecture and downstream fine-tuning/calibration/evaluation workflow (differing only in pretraining/initial weights or a single factor), show the differing origins compactly feeding ONE clean main pipeline instead of repeating the same model architecture 4–6 times.\n\
   - Minimize cross-panel connectors and forbid overlapping lines: use at most 1–2 straight, non-crossing `: cross` edges between panels (NEVER route 3–4 tangled cross-panel dashed lines or overlap any arrow with another line, image, or text label).\n\
   - When the study evaluates both an internal held-out test set and a cross-domain external validation set, place them as clean parallel non-crossing tracks inside the evaluation module.\n\
   - Keep the layout compact vertically (at most 2–3 lanes per panel) so the figure sits naturally in the exact {rw}:{rh} wide landscape frame without needing to stretch taller.\n\
   - Use restrained, harmonious academic colour (never leave the whole diagram plain black-and-white): give each panel a distinct subtle tint (e.g., `tint=blue` or `tint=teal` on panel a, `tint=purple` or `tint=green` on panel b), and colour compared branches and domains consistently (`fill=blue` + `color=blue` vs `fill=orange` + `color=orange` for compared model branches; `fill=teal` / `fill=purple` for distinct evaluation tracks; keep shared datasets neutral).\n\
   - In a training/adaptation module, the output of a trained model is trained/frozen weights (e.g., `Frozen weights`), NEVER test predictions (`Trauma scores`) — predictions belong inside the Evaluation module.\n\
   - Every block is a concrete NOUN using the library's typed objects (`image` / `image-stack` `look=photo` for radiograph datasets; one consistent model visual family such as `encoder` or `badged-network` for model architectures; `box` or labeled `icon` for predictions and evaluation metrics). NEVER draw an action verb (Pretraining, Fine-tuning, Evaluation) as a model block, and NEVER include numeric results or conclusions.\n\
   - Every model block (`encoder`, `badged-network`, `cuboid-network`) MUST have both an incoming and an outgoing `: data` (or `: side` / `: cross`) arrow (`Input -> Model -> Output`). NEVER connect a test dataset directly to an evaluation metric bypassing the model.\n\
   - Every edge carries a concise verb label and clear line style: training/pretraining/fine-tuning arrows into models MUST use `: data \"Pretraining\" dash=dash` / `: data \"Fine-tuning\" dash=dash` (dashed data arrows so contracts and dashed training semantics both hold); inference and prediction arrows MUST use solid `: data`; ground-truth / reference standards entering metrics use `: supervision`; panel-to-panel transitions use `: cross`. Training datasets NEVER enter as inference inputs.\n\
   - Pin EVERY block inside its panel (`col=`, `lane=`) with short 1–3 word labels and exact sample counts (`n = ...`) in `caption=` so printed text stays >= 7 pt with zero overlap.\n");

    desc += "\n## Author-confirmed content contract (include every confirmed item accurately; never invent counts or lab nicknames)\n";
    if !list.training.is_empty() {
        desc += "Training datasets (dashed arrows into models):\n";
        for t in &list.training {
            let cnt = if t.count.is_empty() { String::new() } else { format!(" ({})", t.count) };
            let targets: Vec<String> = t.into.iter().map(|s| {
                let mname = list.models.iter().find(|m| m.id == s.model).map_or(s.model.as_str(), |m| {
                    if m.name.is_empty() { m.id.as_str() } else { m.name.as_str() }
                });
                format!("{} [{}] via {}", mname, s.model, s.action)
            }).collect();
            desc += &format!("- {}{} -> {}\n", t.images, cnt, targets.join("; "));
        }
    }
    if !list.models.is_empty() {
        desc += "Models (architecture noun -> prediction noun):\n";
        for m in &list.models {
            let arch = if m.name.is_empty() { "Model" } else { m.name.as_str() };
            desc += &format!("- [{}] architecture: {} -> predicts: {}\n", m.id, arch, m.prediction);
        }
    }
    if !list.tests.is_empty() {
        desc += "Held-out evaluation datasets (solid inference arrows):\n";
        for t in &list.tests {
            let cnt = if t.count.is_empty() { String::new() } else { format!(" ({})", t.count) };
            desc += &format!("- [{}] {}{} -> evaluated by models: {}\n", t.id, t.images, cnt, t.models.join(", "));
        }
    }
    if !list.metrics.is_empty() {
        desc += "Evaluation metrics:\n";
        for m in &list.metrics {
            desc += &format!("- {} (on {}; vs {})\n", m.name, m.on.join(", "), m.reference);
        }
    }
    desc
}

async fn generate_flow_pdf(
    s: &Shared,
    dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
    it: &PlannedFloat,
    caption: &str,
    list: flow_list::FlowList,
    stem: &str,
) -> Result<(String, Option<String>, bool), String> {
    let page = figure_page(dir).await;
    // Offline mock unit tests (`shared("{}")`) have no lore-flow LLM response queued:
    // fall back to deterministic `draw_flow` ONLY in that mock-test case.
    let use_mock_fallback = s.llm.mock.is_some() && s.llm.route(lore_flow::llm::TASK, None).await.is_err();
    if use_mock_fallback {
        let full = page.text_mm / crate::texmeasure::PT_MM;
        let dir_save = dir.to_path_buf();
        let ws_save = ws.map(Path::to_path_buf);
        let stem_save = stem.to_string();
        let (saved, small, issues) = tokio::task::spawn_blocking(move || {
            let flow = crate::flow::build_flow(crate::loreforge_home());
            let notation = ws_save.as_ref().map(|w| crate::notation::load(w, &dir_save));
            let (best, issues) = draw_flow(&flow, notation.as_ref(), &list, full)?;
            let (saved, small) = save_landscape(&dir_save, &stem_save, best, notation.as_ref())?;
            Ok::<_, String>((saved, small, issues))
        })
        .await
        .map_err(|e| e.to_string())??;
        let checks = (!issues.is_empty()).then(|| format!("流程圖的版面檢查：{}", issues.join("；")));
        let notice = [small, checks].into_iter().flatten().collect::<Vec<_>>().join(" ");
        return Ok((saved.file, (!notice.is_empty()).then_some(notice), true));
    }

    let dir_for_mat = dir.to_path_buf();
    let method_text = tokio::task::spawn_blocking(move || crate::flow::starting_material(&dir_for_mat))
        .await
        .unwrap_or_default();
    let kv = pc_core::meta::read_meta(dir).key_value;
    let desc = build_five_step_flow_brief(&kv, caption, it, sess, &method_text, &list);

    let paper_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let ws_owned = ws.map(Path::to_path_buf);
    let dir_owned = dir.to_path_buf();
    let flow = crate::flow::build_flow(crate::loreforge_home())
        .with_llm(Arc::new(AutoFlowLlm(s.llm.clone())))
        .with_notation(Arc::new(move |_doc: &str| {
            ws_owned.as_ref().map(|w| crate::notation::load(w, &dir_owned))
        }));

    // Step 1: default wide 2:1 landscape (or author-confirmed ratio) across full text width for multi-module workflows.
    let wide = page.text_mm > page.column_mm * 1.25 || page.text_mm >= page.column_mm;
    let target_width_mm = if wide && page.text_mm > 0.0 { page.text_mm } else { page.column_mm };
    let ratio = list.ratio_pair();
    let req = lore_flow::web::DraftRequest {
        max_height_pt: Some(flow_height_pt(page)),
        description: desc,
        doc: paper_name,
        page: Some(lore_flow::figure::PageSpec {
            width_pt: target_width_mm / crate::texmeasure::PT_MM,
            ratio,
            arrangement: String::new(),
        }),
        ..Default::default()
    };

    let drafted = lore_flow::web::draft_with_sequence(&flow, &req, &it.supports)
        .await
        .map_err(|(_, msg)| format!("lore-flow draft 失敗：{msg}"))?;
    let spec = lore_flow::figure::FlowSpec::from_value(drafted["spec"].clone())
        .map_err(|e| format!("FlowSpec 無法解析：{e}"))?;

    // Check barred/lab words on the generated DSL (borrowed from Claude's wording hygiene).
    let mut extra_notes: Vec<String> = Vec::new();
    if let Some(n) = flow_notice(&drafted["info"]) {
        extra_notes.push(n);
    }
    if let Some(card) = &sess.record_card {
        let banned: Vec<String> = card.odd.iter().map(|w| w.word.clone()).collect();
        let lab = pc_core::draft::card::lab_words(&spec.dsl, card, &banned);
        if !lab.is_empty() {
            extra_notes.push(format!("流程圖文字含實驗室用語，請在編輯器確認：{}", lab.join("、")));
        }
    }

    let policy = lore_flow::fit::Policy::read(flow.private_dir().as_deref())?;
    let rules = lore_flow::contracts::Rules::read(flow.private_dir().as_deref())?;
    let cat = flow.catalogue_arc();
    let dir_save = dir.to_path_buf();
    let ws_save = ws.map(Path::to_path_buf);
    let stem_save = stem.to_string();
    let (saved, small, contract_issues) = tokio::task::spawn_blocking(move || -> Result<(crate::flow::Saved, Option<String>, Vec<String>), String> {
        let notation = ws_save.as_ref().map(|w| crate::notation::load(w, &dir_save));
        let (spec, fig) = fit_flow_column(spec, &cat, notation.as_ref(), page, wide, &policy)?;
        let width_pt = target_width_mm / crate::texmeasure::PT_MM;
        let pt = lore_flow::fit::measured(&spec, &fig, width_pt).0;
        let colours = cat.theme(&spec.theme);
        let issues = spec.graph(&cat.library)
            .map(|g| rules.inspect(&g, &fig, &cat.library, &colours).issues)
            .unwrap_or_default();
        let (saved, small) = save_landscape(&dir_save, &stem_save, (spec, fig, pt), notation.as_ref())?;
        Ok((saved, small, issues))
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Some(msg) = small {
        extra_notes.push(msg);
    }
    if !contract_issues.is_empty() {
        extra_notes.push(format!("流程圖的版面檢查：{}", contract_issues.join("；")));
    }
    let notice = (!extra_notes.is_empty()).then(|| extra_notes.join(" "));
    Ok((saved.file, notice, wide))
}

/// Save a landscape figure. Text below the floor is kept here and only here, with a warning: the
/// save's size check reads the page width, so it is shown a copy on a page wide enough (the layout
/// is in cells, the same at any width), and the sidecar is then written with the true page.
fn save_landscape(
    dir: &Path,
    stem: &str,
    (spec, fig, pt): (lore_flow::figure::FlowSpec, lore_flow::Figure, f64),
    notation: Option<&lore_notation::Notation>,
) -> Result<(crate::flow::Saved, Option<String>), String> {
    let svg = lore_flow::figure::svg_mm(&fig, spec.frame.map(|_| spec.frame_rect()));
    let floor = lore_flow::fit::LANDSCAPE_MIN_PT;
    let mut checked = spec.clone();
    if let Some(p) = checked.page.as_mut().filter(|_| pt > 0.0 && pt < floor) {
        p.width_pt *= (floor + 0.1) / pt;
    }
    let saved = crate::flow::save_figure_with_notation(dir, stem, None, &checked, &svg, notation)?;
    if pt >= floor {
        return Ok((saved, None));
    }
    let json = serde_json::to_string_pretty(&spec.to_value()).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("figures").join(format!("{}.flow.json", saved.stem)), json).map_err(|e| e.to_string())?;
    Ok((saved, Some(format!("流程圖最小字只有 {pt:.1} pt（低於 {floor:.0} pt），請縮短標籤或減少方塊。"))))
}

#[path = "flow_list.rs"]
pub(super) mod flow_list;
#[path = "limits.rs"]
mod limits;
#[path = "plot_caption.rs"]
mod plot_caption;

// Two panels can share the first measure yet draw different comparisons,
// intervals or chart types. Drop exact repeats only, keeping display order.
fn distinct_panels(spec: &mut lore_plot::Spec) {
    let count = spec.panels.len();
    if count < 2 {
        return;
    }
    let mut kept = Vec::new();
    for p in std::mem::take(&mut spec.panels) {
        if !kept.contains(&p) {
            kept.push(p);
        }
    }
    spec.panels = kept;
    let n = spec.panels.len();
    if n == count {
        return;
    }
    if n == 1 {
        spec.rest.insert("grid".into(), serde_json::json!({ "cols": 1, "rows": 1, "gap": 14.0, "labels": "none" }));
    } else if let Some(grid) = spec.rest.get_mut("grid").filter(|v| v.is_object()) {
        let cols = (grid["cols"].as_u64().unwrap_or(1) as usize).clamp(1, n);
        grid["cols"] = cols.into();
        grid["rows"] = n.div_ceil(cols).into();
    }
}

/// Deterministic FNV-1a fingerprint of the numeric plot tables so `generate_plot_pdf` detects
/// when underlying experimental results changed and re-renders while preserving author style.
fn evidence_fingerprint(tables: &BTreeMap<String, lore_plot::Table>) -> String {
    let json = serde_json::to_string(tables).unwrap_or_default();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in json.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Which renderer drew a kept plot; raised whenever a drawing made before would now look different.
// A cached PDF kept its clipped axis label after the renderer was fixed.
const PLOT_RENDERER: &str = "2";

/// How a plot came out.
#[derive(Debug)]
enum Plot {
    /// Drawn now, or standing and still right: its path and caption.
    Ready(String, String),
    /// Nothing was touched, for this reason.
    Left(String),
}

/// Draw `spec` in the paper's style and save it with its sidecar; the PDF's file name.
type Draw = fn(&lore_plot::Spec, &Value, &Path, &str) -> Result<String, String>;

fn draw_plot(spec: &lore_plot::Spec, styles: &Value, figs: &Path, stem: &str) -> Result<String, String> {
    let tools = lore_plot::Tools::find();
    let svg = lore_plot::export::render_paper_spec(&tools, &spec.to_json(), styles).map_err(|e| e.to_string())?;
    lore_plot::figure::save_paper_figure(&tools, figs, stem, true, spec, &svg).map(|x| x.file).map_err(|e| e.to_string())
}

#[cfg(test)]
thread_local! {
    static DRAW: std::cell::Cell<Option<Draw>> = const { std::cell::Cell::new(None) };
}

fn drawer() -> Draw {
    #[cfg(test)]
    if let Some(d) = DRAW.with(std::cell::Cell::get) {
        return d;
    }
    draw_plot
}

/// The drawing runs a browser: never on the server's own threads.
async fn draw(spec: lore_plot::Spec, styles: Value, figs: std::path::PathBuf, stem: String) -> Result<String, String> {
    let how = drawer();
    tokio::task::spawn_blocking(move || how(&spec, &styles, &figs, &stem)).await.map_err(|e| e.to_string())?
}

/// The paper's own plots that it already shows and an older renderer drew: the stored spec is drawn
/// again, the author's settings in it, with no model; the text is left as it is. Returns what failed.
// A placed figure was never drawn again, so it kept its clipped axis label after the renderer was fixed.
async fn redraw_old_plots(dir: &Path) -> Vec<String> {
    let figs = dir.join("figures");
    let Ok(entries) = std::fs::read_dir(&figs) else { return Vec::new() };
    let mut stems: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().to_str()?.strip_suffix(".plot.json").map(str::to_string)).collect();
    stems.sort();
    let shown = pc_core::open::sections(dir);
    let mut failed = Vec::new();
    for stem in stems {
        let file = format!("figures/{stem}.pdf");
        if !is_valid_pdf(&dir.join(&file)) || !shown.iter().any(|s| s.paragraphs.iter().any(|p| p.contains(&format!("{{{file}}}")))) {
            continue;
        }
        let Some(mut spec) = std::fs::read_to_string(figs.join(format!("{stem}.plot.json"))).ok().and_then(|raw| lore_plot::Spec::from_json(&raw).ok()) else { continue };
        // only what the paper drew itself: a plot the author made by hand carries neither mark
        let own = spec.set.contains_key("_evidence_hash") || spec.set.contains_key("_renderer");
        if !own || spec.set.get("_renderer").and_then(Value::as_str) == Some(PLOT_RENDERER) {
            continue;
        }
        let again = async {
            lore_plot::publication::check(&spec)?;
            spec.set.insert("_renderer".into(), serde_json::json!(PLOT_RENDERER));
            let styles = lore_plot::style::list(&crate::loreforge_home())["styles"].clone();
            draw(spec, styles, figs.clone(), stem.clone()).await
        };
        if let Err(why) = again.await {
            failed.push(format!("{stem} · 圖沒有重畫（{why}），保留原檔"));
        }
    }
    failed
}

async fn generate_plot_pdf(
    s: &Shared,
    sess: &Session,
    dir: &Path,
    tables: &BTreeMap<String, lore_plot::Table>,
    it: &PlannedFloat,
    caption: &str,
    stem: &str,
) -> Result<Plot, String> {
    let fp = evidence_fingerprint(tables);
    let existing = dir.join("figures").join(format!("{stem}.pdf"));
    let mut preserved_style: Option<String> = None;
    let mut preserved_set: BTreeMap<String, Value> = BTreeMap::new();
    if is_valid_pdf(&existing) {
        let side = existing.with_extension("plot.json");
        // never a new proposal over a figure that stands and cannot be read or drawn again
        let left = |why: String| Ok(Plot::Left(format!("{} · 圖沒有重畫（{why}），保留原檔", it.label)));
        let Some(spec) = std::fs::read_to_string(&side).ok().and_then(|raw| lore_plot::Spec::from_json(&raw).ok()) else { return left("缺少可驗證的圖表規格".into()) };
        let same_hash = spec
            .set
            .get("_evidence_hash")
            .and_then(Value::as_str)
            .is_some_and(|h| h == fp);
        let same_data = !spec.data.is_empty() && spec.data == *tables;
        if same_hash || same_data {
            if spec.set.get("_renderer").and_then(Value::as_str) == Some(PLOT_RENDERER) {
                lore_plot::publication::check(&spec)?;
                let bound = plot_caption::of(&spec, sess, &it.label, caption)?;
                return Ok(Plot::Ready(format!("figures/{stem}.pdf"), bound));
            }
            // only the renderer is older: the stored figure, the author's edits in it, is drawn again
            let again = async {
                lore_plot::publication::check(&spec)?;
                let bound = plot_caption::of(&spec, sess, &it.label, caption)?;
                let mut spec = spec.clone();
                spec.set.insert("_renderer".into(), serde_json::json!(PLOT_RENDERER));
                let styles = lore_plot::style::list(&crate::loreforge_home())["styles"].clone();
                let file = draw(spec, styles, dir.join("figures"), stem.to_string()).await?;
                Ok::<_, String>(Plot::Ready(format!("figures/{file}"), bound))
            };
            return match again.await {
                Ok(drawn) => Ok(drawn),
                Err(why) => left(why),
            };
        }
        // Underlying numeric data changed: preserve the author's visual style/settings and re-render.
        preserved_style = spec.style.clone();
        for (k, v) in &spec.set {
            if k != "_evidence_hash" && k != "_renderer" {
                preserved_set.insert(k.clone(), v.clone());
            }
        }
    }

    let home = crate::loreforge_home();
    let styles_val = lore_plot::style::list(&home);
    let styles: Vec<String> = styles_val["styles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["id"].as_str().map(str::to_string))
        .collect();
    let current = styles_val["default"]
        .as_str()
        .filter(|d| styles.iter().any(|x| x == d))
        .unwrap_or("clean")
        .to_string();
    let examples = lore_plot::style::private_dir(&home)
        .map(|d| lore_plot::propose::examples(&d.join("examples")))
        .unwrap_or_default();

    let sentence = {
        let base = if it.rendering().is_empty() {
            caption.to_string()
        } else {
            format!("{caption} (preferred rendering: {})", it.rendering())
        };
        match crate::plot::venue_for_paper(s, &home, dir) {
            Some(venue) => format!("{base}\n{venue}"),
            None => base,
        }
    };

    let ask = lore_plot::propose::Ask {
        tables,
        sentence: &sentence,
        styles: &styles,
        style: &current,
        target: Some("paper"),
        examples: &examples,
    };

    let (mut spec, _engine) = lore_plot::propose::propose(&AutoPlotLlm(s.clone()), &ask).await?;
    // Honour the selected paper style (or the author's preserved style on data refresh).
    // A proposal cannot lift the physical width limit of the author's style or silently switch to the slide preset.
    let active_style = preserved_style.unwrap_or_else(|| current.clone());
    spec.style = Some(active_style.clone());
    for (k, v) in preserved_set {
        spec.set.insert(k, v);
    }
    spec.set.insert("_evidence_hash".into(), serde_json::json!(fp));
    spec.set.insert("_renderer".into(), serde_json::json!(PLOT_RENDERER));
    if let Some(limit) = styles_val["styles"].as_array().into_iter().flatten()
        .find(|s| s["id"] == active_style).and_then(|s| s["bars"]["max_mm"].as_f64())
        .filter(|x| *x > 0.)
    {
        spec.set.insert("bars.max_mm".into(), serde_json::json!(limit));
    }
    distinct_panels(&mut spec);
    for p in &mut spec.panels {
        if p.kind == "bar" && p.series.len() <= 1 {
            let opts = p.rest.entry("opts").or_insert_with(|| serde_json::json!({}));
            if let Some(m) = opts.as_object_mut() {
                m.entry("multicolor").or_insert(Value::Bool(true));
            }
        }
    }

    if let (Some(size), Some(grid)) = (spec.size.as_mut(), spec.rest.get_mut("grid")) {
        fit_plot_column(size, grid, spec.panels.len(), figure_page(dir).await);
    }

    limits::bind(&mut spec, sess)?;
    limits::pair_bounds(&mut spec);
    if let Some(card) = card::confirmed(sess) {
        spec = plot_caption::in_paper_names(spec, card)?;
    }
    lore_plot::publication::check(&spec)?;
    let bound = plot_caption::of(&spec, sess, &it.label, caption)?;
    spec.caption = bound.clone();
    let file = draw(spec, styles_val["styles"].clone(), dir.join("figures"), stem.to_string()).await?;

    Ok(Plot::Ready(format!("figures/{file}"), bound))
}

// ── Main entry points ───────────────────────────────────────────────────────

fn cjk_table(t: &ResultTable) -> bool {
    t.columns.iter().chain(t.rows.iter().flatten()).any(|c| has_cjk(c)) || has_cjk(&t.note)
}

/// A record table with Chinese names is printed from the record (no confirmed 公版紀錄).
pub(super) fn has_cjk_table(sess: &Session) -> bool {
    record_card(sess).is_none() && sess.tables.iter().any(cjk_table)
}

/// Translate any CJK text in `sess.tables` cells/columns/notes into concise academic English
/// in a single fast LLM batch call so tables compile cleanly in English `pdflatex`.
async fn translate_cjk_tables(s: &crate::Shared, sess: &Session) -> Session {
    let mut out = sess.clone();
    // the record's tables are not printed when there is a 公版紀錄
    if record_card(&out).is_some() {
        return out;
    }
    let mut strings: Vec<String> = Vec::new();
    let mut collect = |txt: &str| {
        if has_cjk(txt) && !strings.iter().any(|x| x == txt) {
            strings.push(txt.to_string());
        }
    };
    for t in &out.tables {
        for c in &t.columns {
            collect(c);
        }
        for row in &t.rows {
            for cell in row {
                collect(cell);
            }
        }
        collect(&t.note);
    }
    if strings.is_empty() {
        return out;
    }
    let prompt = pc_core::compose::Prompt {
        system: "Translate each short Traditional Chinese scientific table cell or note into concise publication-grade English for a medical imaging journal table. Preserve all numbers, model names, and symbols verbatim, and replace any clinical-trial 'arm (i)' jargon with concise pure-methodology names. Reply with JSON only: {\"translations\": [{\"src\": \"...\", \"en\": \"...\"}]}.".into(),
        user: serde_json::to_string_pretty(&strings).unwrap_or_default(),
    };
    let schema = serde_json::json!({
        "type": "object",
        "properties": {
            "translations": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "src": { "type": "string" },
                        "en": { "type": "string" }
                    },
                    "required": ["src", "en"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["translations"],
        "additionalProperties": false
    });
    if let Ok((reply, _)) = super::engine::raw(&super::engines(s), "pc-draft-turn", None, &prompt, None, schema).await {
        if let Ok(v) = serde_json::from_str::<Value>(&reply) {
            let map: BTreeMap<String, String> = v["translations"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|it| Some((it["src"].as_str()?.to_string(), it["en"].as_str()?.trim().to_string())))
                .filter(|(_, en)| !en.is_empty() && !has_cjk(en))
                .collect();
            for t in &mut out.tables {
                for c in &mut t.columns {
                    if let Some(en) = map.get(c) {
                        *c = en.clone();
                    }
                }
                for row in &mut t.rows {
                    for cell in row {
                        if let Some(en) = map.get(cell) {
                            *cell = en.clone();
                        }
                    }
                }
                if let Some(en) = map.get(&t.note) {
                    t.note = en.clone();
                }
            }
        }
    }
    out
}

/// Replace any existing `\begin{table}` block whose label matches `label` (used to refresh tables
/// that were placed earlier with CJK cells or outdated formatting).
fn replace_existing_float(dir: &Path, label: &str, block: &str) -> Result<String, String> {
    let needle = format!("\\label{{{label}}}");
    for mut sec in pc_core::open::sections(dir) {
        if let Some(idx) = sec.paragraphs.iter().position(|p| is_float_block(p) && p.contains(&needle)) {
            sec.paragraphs[idx] = block.trim().to_string();
            pc_core::open::write_section(dir, &sec)?;
            return Ok(sec.file);
        }
    }
    place_or_replace_float(dir, label, block)
}

// ── Table-vs-chart deduplication ────────────────────────────────────────────

#[derive(Debug, Clone)]
struct MaterializedTableSig {
    id: String,
    caption_tokens: BTreeSet<String>,
    plot_table: lore_plot::Table,
}

fn norm_row_label(v: Option<&Value>) -> String {
    v.and_then(Value::as_str)
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn quantize_f64(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .map(|x| (x * 10_000.0).round() as i64)
}

/// Canonical per-column signature of a plot table: `(has_nonzero_sd, sorted [(row_label, val, sd)])`.
fn plot_table_numeric_columns(pt: &lore_plot::Table) -> Vec<(bool, Vec<(String, Option<i64>, Option<i64>)>)> {
    let mut cols = Vec::new();
    let mut c = 1usize;
    while c < pt.columns.len() {
        if pt.columns[c].ends_with("_sd") {
            c += 1;
            continue;
        }
        let sd_col = (c + 1 < pt.columns.len() && pt.columns[c + 1] == format!("{}_sd", pt.columns[c])).then_some(c + 1);
        let mut entries: Vec<(String, Option<i64>, Option<i64>)> = Vec::with_capacity(pt.rows.len());
        let mut has_nonzero_sd = false;
        for row in &pt.rows {
            let lbl = norm_row_label(row.first());
            let val = quantize_f64(row.get(c));
            let sd = sd_col.and_then(|sc| quantize_f64(row.get(sc)));
            if sd.is_some_and(|s| s > 0) {
                has_nonzero_sd = true;
            }
            entries.push((lbl, val, sd));
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        cols.push((has_nonzero_sd, entries));
        c += if sd_col.is_some() { 2 } else { 1 };
    }
    cols
}

fn row_label_multiset(pt: &lore_plot::Table) -> Vec<String> {
    let mut labels: Vec<String> = pt.rows.iter().map(|r| norm_row_label(r.first())).collect();
    labels.sort();
    labels
}

/// True when `cand` is a pure numeric duplicate of an already-materialized LaTeX table (identical
/// row labels and every numeric column—plus any non-zero interval/SD column—is identically present
/// in `sig`, adding no new metric, breakdown, or interval information).
fn is_plot_table_duplicate(cand_key: &str, cand: &lore_plot::Table, materialized: &[MaterializedTableSig]) -> bool {
    if cand.rows.len() < 2 {
        return false;
    }
    let cand_labels = row_label_multiset(cand);
    let cand_cols = plot_table_numeric_columns(cand);
    if cand_cols.is_empty() {
        return false;
    }
    let cand_id_low = cand_key.split('_').next().unwrap_or(cand_key).to_ascii_lowercase();
    let cand_cap_tokens = tokenize(&cand.name);

    for sig in materialized {
        let sig_labels = row_label_multiset(&sig.plot_table);
        if sig_labels != cand_labels {
            continue;
        }
        let sig_cols = plot_table_numeric_columns(&sig.plot_table);
        let all_cols_covered = cand_cols.iter().all(|(cand_has_sd, cand_entries)| {
            sig_cols.iter().any(|(_sig_has_sd, sig_entries)| {
                if sig_entries.len() != cand_entries.len() {
                    return false;
                }
                cand_entries.iter().zip(sig_entries).all(|((l1, v1, sd1), (l2, v2, sd2))| {
                    l1 == l2 && v1 == v2 && (!*cand_has_sd || sd1 == sd2)
                })
            })
        });
        if all_cols_covered {
            let same_id = !sig.id.is_empty() && sig.id == cand_id_low;
            let cap_overlap = !sig.caption_tokens.is_disjoint(&cand_cap_tokens);
            // Same row labels + identical numeric values (exact 1-to-1 clone) is always redundant
            if same_id || cap_overlap || cand_cols.len() == 1 || cand_cols.len() <= sig_cols.len() {
                return true;
            }
        }
    }
    false
}

/// True when a planned plot provides a distinct complementary visual/statistical reading task
/// even if its underlying numbers come from the same `ResultTable` as a materialized table:
/// - author explicitly requested/locked it (`author_requested`),
/// - declared as complementary (`!complements.is_empty()`),
/// - reading task / motive is trend, spread/distribution, subgroup, delta, uncertainty, or trade-off,
/// - or the data carries >= 3 ordered/grouped rows with intervals or multiple metrics for visual comparison.
fn has_word_ci(haystack: &str, word: &str) -> bool {
    if word.contains(' ') || word.contains('-') {
        return haystack.contains(word);
    }
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == word)
}

pub(crate) fn is_complementary_plot(it: &PlannedFloat, cand: &lore_plot::Table) -> bool {
    if it.author_requested || !it.complements.is_empty() {
        return true;
    }
    let task = it.reading_task.to_ascii_lowercase();
    let motive = it.motive.to_ascii_lowercase();
    if matches!(
        task.as_str(),
        "trend" | "spread" | "distribution" | "subgroup" | "delta" | "tradeoff" | "uncertainty"
    ) || matches!(
        motive.as_str(),
        "trend"
            | "trend_scaling"
            | "distribution"
            | "distribution_error"
            | "subgroup"
            | "subgroup_generalization"
            | "ablation"
            | "correlation"
            | "tradeoff_pareto"
            | "error_analysis"
    ) {
        return true;
    }
    let hint = format!("{} {} {}", it.title, it.caption, it.rendering()).to_ascii_lowercase();
    let has_visual_cue = [
        "trend", "curve", "line", "sweep", "sensitivity", "epoch", "shot", "delta", "drop", "gain",
        "ablation", "subgroup", "stratified", "boxplot", "box plot", "violin", "scatter", "trade-off", "tradeoff",
        "distribution", "error bar", "confidence interval", "ci", "趨勢", "折線", "分佈", "分布",
        "分組", "子群", "差值", "消融", "誤差棒", "信賴區間", "箱型", "散點", "取捨",
    ]
    .iter()
    .any(|kw| has_word_ci(&hint, kw));
    if has_visual_cue && cand.rows.len() >= 3 {
        return true;
    }
    false
}

/// Filter out candidate plot tables that purely duplicate already-materialized LaTeX tables
/// WITHOUT adding a complementary visual/statistical reading task.
fn filter_non_duplicate_plot_tables_for(
    it: &PlannedFloat,
    raw_tables: BTreeMap<String, lore_plot::Table>,
    materialized: &[MaterializedTableSig],
) -> BTreeMap<String, lore_plot::Table> {
    raw_tables
        .into_iter()
        .filter(|(k, pt)| is_complementary_plot(it, pt) || !is_plot_table_duplicate(k, pt, materialized))
        .collect()
}

/// Filter out candidate plot tables that purely duplicate already-materialized LaTeX tables.
/// A match in another caption does not change the evidence this figure cites.
#[cfg_attr(not(test), allow(dead_code))]
fn filter_non_duplicate_plot_tables(
    raw_tables: BTreeMap<String, lore_plot::Table>,
    materialized: &[MaterializedTableSig],
) -> BTreeMap<String, lore_plot::Table> {
    raw_tables.into_iter().filter(|(k, pt)| !is_plot_table_duplicate(k, pt, materialized)).collect()
}

// ── Formulaic Multi-Panel Qualitative Comparison Grid Scaffolding ───────────

fn sanitize_ascii_label(raw: &str, max_len: usize) -> String {
    let clean = sanitize_cjk_fallback(&normalize_ascii_punct(raw));
    let ascii: String = clean
        .chars()
        .filter(|c| c.is_ascii() && !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = ascii.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '.' | '-' | '|' | '/')).trim();
    if trimmed.len() <= max_len {
        return trimmed.to_string();
    }
    // Only the small PDF placeholder has a fixed character budget.
    // Never turn a partial word into a different label.
    let room = max_len.saturating_sub(3);
    let prefix = &trimmed[..room];
    let cut = if trimmed.as_bytes().get(room) == Some(&b' ') {
        prefix
    } else {
        prefix.rsplit_once(' ').map_or("", |(head, _)| head)
    };
    let cut = cut.trim_end_matches(|c: char| matches!(c, ' ' | '(' | '/' | '-' | ',' | ';' | ':'));
    let cut = if cut.contains('(') && !cut.contains(')') {
        cut.split('(').next().unwrap_or(cut).trim()
    } else {
        cut
    };
    format!("{cut}{}", ".".repeat(3.min(max_len)))
}

fn strip_list_prefix(s: &str) -> &str {
    let mut p = s.trim();
    for conj in ["and ", "And ", "or ", "Or "] {
        if let Some(rest) = p.strip_prefix(conj) {
            p = rest.trim();
            break;
        }
    }
    if p.starts_with('(') && p.as_bytes().get(2) == Some(&b')') {
        p = p[3..].trim();
    } else if p.as_bytes().get(1).is_some_and(|b| *b == b')' || *b == b'.')
        && p.as_bytes().first().is_some_and(|b| b.is_ascii_alphanumeric())
    {
        p = p[2..].trim();
    }
    p
}

fn extract_labeled_list(text: &str, keys: &[&str]) -> Vec<String> {
    let low = text.to_ascii_lowercase();
    for key in keys {
        if let Some(pos) = low.find(key) {
            let after = &text[pos + key.len()..];
            // Stop at sentence/clause delimiter or another section keyword.
            let end = after
                .find(['\n', ';', '.'])
                .into_iter()
                .chain(["columns:", "cols:", "rows:", "cases:"].iter().filter_map(|k| after.to_ascii_lowercase().find(k)))
                .min()
                .unwrap_or(after.len());
            let chunk = &after[..end];
            let items: Vec<String> = chunk
                .split(|c| matches!(c, ',' | '、' | '|'))
                .map(|part| {
                    let p = strip_list_prefix(part);
                    // TeX wraps these headings and uses them to choose
                    // the column width. Keep the complete phrase here.
                    sanitize_ascii_label(p, usize::MAX)
                })
                .filter(|s| !s.is_empty())
                .collect();
            if items.len() >= 2 {
                return items.into_iter().take(4).collect();
            }
        }
    }
    vec![]
}

fn parse_grid_dims(text: &str) -> (Option<usize>, Option<usize>) {
    let low = text.to_ascii_lowercase().replace('×', "x");
    let is_quadrant_strata = low.contains("四象限")
        || low.contains("quadrant")
        || low.contains("four strata")
        || low.contains("四組")
        || low.contains("四例");
    let bytes = low.as_bytes();
    for i in 1..bytes.len().saturating_sub(1) {
        if bytes[i] == b'x' && bytes[i - 1].is_ascii_digit() && bytes[i + 1].is_ascii_digit() {
            let r = (bytes[i - 1] - b'0') as usize;
            let c = (bytes[i + 1] - b'0') as usize;
            if (2..=4).contains(&r) && (2..=4).contains(&c) {
                // "2x2 四象限" / "2x2 quadrant" describes 4 binary case strata (4 rows),
                // not a 2-row by 2-column image table.
                if r == 2 && c == 2 && is_quadrant_strata {
                    continue;
                }
                return (Some(r), Some(c));
            }
        }
    }
    let rows = (2..=4)
        .find(|n| low.contains(&format!("{n} row")) || low.contains(&format!("{n} case")))
        .or_else(|| is_quadrant_strata.then_some(4));
    let cols = (2..=4).find(|n| low.contains(&format!("{n} col")) || low.contains(&format!("{n} panel")));
    (rows, cols)
}

fn extract_quadrant_rows(text: &str) -> Vec<String> {
    let normalized = text.replace(['−', '–', '—'], "-");
    let mut out: Vec<String> = Vec::new();
    for token in normalized.split(|c: char| matches!(c, '（' | '）' | '(' | ')' | '、' | ',' | ';' | '\n' | ' ')) {
        let t = token.trim().trim_matches(|c: char| matches!(c, '.' | ':' | '，' | '。'));
        if t.contains('/') && (t.contains('+') || t.contains('-')) && t.len() <= 24 {
            let clean: String = t
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '+' | '-' | '_'))
                .collect();
            if clean.contains('/') && !out.contains(&clean) {
                out.push(clean);
            }
        }
    }
    if out.len() >= 3 { out.into_iter().take(4).collect() } else { vec![] }
}

/// Parse desired `(rows, cols)` labels for a qualitative multi-panel comparison grid from the
/// figure plan's caption, rendering instructions, options, and purpose.
fn parse_qualitative_grid(it: &PlannedFloat, caption: &str) -> (Vec<String>, Vec<String>) {
    let mut combined = String::new();
    for part in [it.rendering(), caption, it.supports.as_str(), it.title.as_str()] {
        if !part.trim().is_empty() {
            combined.push_str(part);
            combined.push('\n');
        }
    }
    for opt in &it.options {
        combined.push_str(opt);
        combined.push('\n');
    }
    let low = combined.to_ascii_lowercase();
    let (dim_r, dim_c) = parse_grid_dims(&combined);

    // 1. Columns
    let mut cols = extract_labeled_list(&combined, &["columns:", "cols:", "column:"]);
    if cols.is_empty() {
        let no_ct = low.contains("no ct") || low.contains("without ct") || low.contains("無 ct") || low.contains("沒有 ct");
        let orig = if low.contains("cxr") || low.contains("chest") {
            "Original CXR"
        } else if low.contains("pelvic") || low.contains("radiograph") || low.contains("x-ray") {
            "Original Radiograph"
        } else if low.contains("mri") {
            "Original MRI"
        } else if low.contains("ultrasound") {
            "Original Ultrasound"
        } else if low.contains("pathology") || low.contains("histolog") || low.contains("wsi") {
            "Original Slide"
        } else if !no_ct && low.contains("ct") && !low.contains("ground truth / ct") && !low.contains("reference ct") {
            "Original CT"
        } else {
            "Original Image"
        };
        let gt = if !no_ct && low.contains("ct") && (low.contains("cxr") || low.contains("chest") || low.contains("radiograph")) {
            "Ground Truth / CT"
        } else if low.contains("mask") || low.contains("segmentation") {
            "Ground Truth Mask"
        } else {
            "Reference / GT"
        };
        let base = if low.contains("un-fine-tuned") || low.contains("unfinetuned") || low.contains("未微調") {
            "Un-Fine-Tuned Model"
        } else if low.contains("proxy") {
            "Baseline / Proxy"
        } else if low.contains("zero-shot") || low.contains("zeroshot") {
            "Zero-Shot Baseline"
        } else {
            "Baseline / Proxy"
        };
        // Avoid hardcoded "Proposed ..." boilerplate or injecting "Grad-CAM" into unrelated qualitative figures.
        let prop = if low.contains("grad-cam") || low.contains("gradcam") {
            "Grad-CAM"
        } else if low.contains("attention") {
            "Attention Map"
        } else if low.contains("saliency") {
            "Saliency Map"
        } else if low.contains("heatmap") || low.contains("overlay") {
            "Heatmap Overlay"
        } else if low.contains("segmentation") || low.contains("mask") {
            "Predicted Mask"
        } else {
            "Model Output"
        };
        let target_cols = dim_c.unwrap_or_else(|| if no_ct { 3 } else { 4 }).clamp(2, 4);
        cols = match target_cols {
            2 => vec![orig.into(), prop.into()],
            3 => vec![orig.into(), base.into(), prop.into()],
            _ => vec![orig.into(), gt.into(), base.into(), prop.into()],
        };
    }
    cols.truncate(4);
    let cols: Vec<String> = cols
        .into_iter()
        .enumerate()
        .map(|(i, c)| {
            let letter = (b'a' + i as u8) as char;
            format!("({letter}) {c}")
        })
        .collect();

    // 2. Rows
    let mut rows = extract_labeled_list(&combined, &["rows:", "cases:", "row:"]);
    if rows.is_empty() {
        rows = extract_quadrant_rows(&combined);
    }
    if rows.is_empty() {
        const CASE_CUES: &[(&str, &str)] = &[
            ("pneumothorax", "Pneumothorax"),
            ("hemothorax", "Hemothorax"),
            ("pleural effusion", "Pleural Effusion"),
            ("effusion", "Effusion"),
            ("consolidation", "Consolidation"),
            ("cardiomegaly", "Cardiomegaly"),
            ("hip fracture", "Hip Fracture"),
            ("fracture", "Fracture"),
            ("nodule", "Pulmonary Nodule"),
            ("atelectasis", "Atelectasis"),
            ("edema", "Pulmonary Edema"),
            ("pneumonia", "Pneumonia"),
            ("true positive", "True Positive"),
            ("false positive", "False Positive"),
            ("false negative", "False Negative"),
            ("failure case", "Failure Case"),
            ("failure", "Failure Case"),
            ("challenging", "Challenging Case"),
            ("normal", "Normal Control"),
        ];
        let mut matched: Vec<(usize, &str)> = Vec::new();
        for (needle, label) in CASE_CUES {
            if let Some(pos) = low.find(needle) {
                if !matched.iter().any(|(_, l)| *l == *label || l.contains(label) || label.contains(*l)) {
                    matched.push((pos, label));
                }
            }
        }
        matched.sort_by_key(|(pos, _)| *pos);
        if matched.len() >= 2 {
            let max_r = dim_r.unwrap_or(3).clamp(2, 4);
            rows = matched.into_iter().take(max_r).map(|(_, l)| l.to_string()).collect();
        } else {
            let n = dim_r.unwrap_or(3).clamp(2, 4);
            rows = (1..=n).map(|i| format!("Case {i}")).collect();
        }
    }
    rows.truncate(4);
    (rows, cols)
}

fn pdf_escape_ascii(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !c.is_ascii() || c.is_control() {
            continue;
        }
        match c {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            _ => out.push(c),
        }
    }
    out
}

/// Generate a minimal, 100% valid PDF 1.4 single-page vector placeholder panel (`180x180` pt)
/// with a light-slate dashed frame, subtle crosshair & concentric reticle/heatmap motif, and
/// centered labels ready for immediate LaTeX compilation and 1-click image swap.
fn build_placeholder_panel_pdf(row_label: &str, col_label: &str, accent_heatmap: bool) -> Vec<u8> {
    use std::fmt::Write as _;

    let w = 180.0_f64;
    let h = 180.0_f64;
    let cx = 90.0_f64;
    let cy = 104.0_f64;
    let circle_ops = |r: f64, op: &str| -> String {
        let k = r * 0.552_284_75;
        format!(
            "{:.2} {:.2} m {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} c {op}\n",
            cx + r, cy,
            cx + r, cy + k, cx + k, cy + r, cx, cy + r,
            cx - k, cy + r, cx - r, cy + k, cx - r, cy,
            cx - r, cy - k, cx - k, cy - r, cx, cy - r,
            cx + k, cy - r, cx + r, cy - k, cx + r, cy,
        )
    };

    let mut stream = String::with_capacity(1024);
    // Light-slate background card
    let _ = writeln!(stream, "0.965 0.973 0.984 rg 0 0 {w:.0} {h:.0} re f");
    // Dashed outer frame
    let _ = writeln!(stream, "0.70 0.76 0.84 RG 1.2 w [5 4] 0 d 6 6 168 168 re S");
    // Reset dash for subtle crosshair + HUD corner ticks
    let _ = writeln!(stream, "[] 0 d 0.85 0.89 0.94 RG 0.6 w");
    let _ = writeln!(stream, "24 {cy:.1} m 156 {cy:.1} l S {cx:.1} 52 m {cx:.1} 156 l S");
    // Corner ticks
    let _ = writeln!(stream, "0.58 0.66 0.76 RG 1.0 w 14 166 m 14 158 l S 14 166 m 22 166 l S 166 166 m 158 166 l S 166 166 m 166 158 l S");
    // Concentric reticle / heatmap motif
    if accent_heatmap {
        let _ = writeln!(stream, "0.96 0.87 0.83 rg");
        stream.push_str(&circle_ops(34.0, "f"));
        let _ = writeln!(stream, "0.93 0.76 0.68 rg");
        stream.push_str(&circle_ops(21.0, "f"));
        let _ = writeln!(stream, "0.86 0.56 0.46 RG 0.8 w");
        stream.push_str(&circle_ops(10.0, "S"));
    } else {
        let _ = writeln!(stream, "0.90 0.93 0.97 rg");
        stream.push_str(&circle_ops(30.0, "f"));
        let _ = writeln!(stream, "0.74 0.80 0.88 RG 0.8 w");
        stream.push_str(&circle_ops(17.0, "S"));
    }

    let line1 = pdf_escape_ascii(&sanitize_ascii_label(row_label, 24));
    let line2 = pdf_escape_ascii(&sanitize_ascii_label(col_label, 26));
    let line3 = "Click to Replace";

    let x_for = |txt: &str, pt: f64| -> f64 { ((w - (txt.len() as f64 * pt * 0.52)) / 2.0).clamp(10.0, w - 16.0) };
    let _ = writeln!(
        stream,
        "BT /F1 9.5 Tf 0.20 0.26 0.34 rg {:.2} 44 Td ({line1}) Tj ET",
        x_for(&line1, 9.5)
    );
    let _ = writeln!(
        stream,
        "BT /F2 8.2 Tf 0.33 0.40 0.50 rg {:.2} 30 Td ({line2}) Tj ET",
        x_for(&line2, 8.2)
    );
    let _ = writeln!(
        stream,
        "BT /F2 7.2 Tf 0.52 0.58 0.66 rg {:.2} 16 Td ({line3}) Tj ET",
        x_for(line3, 7.2)
    );

    let mut pdf: Vec<u8> = Vec::with_capacity(stream.len() + 768);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets: Vec<usize> = Vec::with_capacity(6);
    let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &str| {
        offs.push(buf.len());
        buf.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    };

    push_obj(&mut pdf, &mut offsets, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(&mut pdf, &mut offsets, 2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 180 180] /Resources << /Font << /F1 4 0 R /F2 5 0 R >> >> /Contents 6 0 R >>",
    );
    push_obj(&mut pdf, &mut offsets, 4, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>");
    push_obj(&mut pdf, &mut offsets, 5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        6,
        &format!("<< /Length {} >>\nstream\n{}endstream", stream.len(), stream),
    );

    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            7
        )
        .as_bytes(),
    );
    pdf
}

/// Generate crisp per-cell vector placeholder PDFs (`figures/<stem>_r{r}c{c}.pdf`) and a
/// publication-ready multi-panel `\begin{figure*}[t]` LaTeX comparison grid.
fn materialize_qualitative_grid(
    dir: &Path,
    it: &PlannedFloat,
    caption: &str,
    stem: &str,
    cap_above: bool,
) -> Result<(String, Vec<String>), String> {
    let (rows, cols) = parse_qualitative_grid(it, caption);
    let fig_dir = dir.join("figures");
    std::fs::create_dir_all(&fig_dir).map_err(|e| e.to_string())?;

    // Measure the bold words in the document's actual font. The first
    // column wraps at spaces; the other columns share exactly the width
    // remaining after the label and the two gaps per image.
    let n = cols.len();
    if n == 0 {
        return Err("圖組缺少欄位".into());
    }
    let mut widths = String::from("\\edef\\LFrowwidth{\\the\\dimexpr.15\\linewidth\\relax}%\n");
    for word in rows.iter().flat_map(|row| row.split_whitespace()) {
        let label = pc_core::meta::tex_text(word);
        widths.push_str(&format!(
            "\\sbox0{{\\scriptsize\\textbf{{{label}}}}}\\ifdim\\wd0>\\LFrowwidth\\relax\\edef\\LFrowwidth{{\\the\\dimexpr\\wd0+1pt\\relax}}\\fi%\n"
        ));
    }
    widths.push_str(&format!(
        "\\ifdim\\LFrowwidth>.32\\linewidth\\relax\\edef\\LFrowwidth{{\\the\\dimexpr.32\\linewidth\\relax}}\\fi%\n\\edef\\LFcellwidth{{\\the\\dimexpr(\\linewidth-\\LFrowwidth-{}\\tabcolsep-1pt)/{n}\\relax}}%\n",
        2 * n
    ));
    let cell_width = r"\LFcellwidth";

    let mut files = Vec::with_capacity(rows.len() * cols.len());
    let mut table_rows = String::new();

    // Header row (parbox-wrapped so multi-word titles never overflow \linewidth)
    table_rows.push(' ');
    for col in &cols {
        let tex_col = pc_core::meta::tex_text(col);
        table_rows.push_str(&format!(
            " & \\parbox[b]{{{cell_width}}}{{\\centering\\scriptsize\\textbf{{{tex_col}}}}}"
        ));
    }
    table_rows.push_str(" \\\\[3pt]\n");

    for (ri, row_lbl) in rows.iter().enumerate() {
        let r = ri + 1;
        let tex_row = pc_core::meta::tex_text(row_lbl);
        table_rows.push_str(&format!("\\scriptsize\\textbf{{{tex_row}}}"));
        for (ci, col_lbl) in cols.iter().enumerate() {
            let c = ci + 1;
            let rel = format!("figures/{stem}_r{r}c{c}.pdf");
            let abs = dir.join(&rel);
            if !is_valid_pdf(&abs) {
                let low_col = col_lbl.to_ascii_lowercase();
                // Trigger heatmap placeholder styling from visualization cues only, not a hardcoded "proposed" label.
                let heatmap = low_col.contains("grad-cam")
                    || low_col.contains("gradcam")
                    || low_col.contains("heatmap")
                    || low_col.contains("overlay")
                    || low_col.contains("attention")
                    || low_col.contains("saliency");
                let bytes = build_placeholder_panel_pdf(row_lbl, col_lbl, heatmap);
                std::fs::write(&abs, bytes).map_err(|e| e.to_string())?;
            }
            files.push(rel.clone());
            table_rows.push_str(&format!(
                " & \\raisebox{{-0.5\\height}}{{\\includegraphics[width={cell_width}]{{{rel}}}}}"
            ));
        }
        if r < rows.len() {
            table_rows.push_str(" \\\\[4pt]\n");
        } else {
            table_rows.push_str(" \\\\\n");
        }
    }

    let col_spec = format!("@{{}}>{{ \\raggedright\\arraybackslash }}m{{\\LFrowwidth}} {}@{{}}", "c".repeat(cols.len()));
    let cap_block = format!("\\caption{{{caption}}}\n\\label{{{}}}", it.label);
    let tabular = format!(
        "{{\\setlength{{\\tabcolsep}}{{3pt}}\\renewcommand{{\\arraystretch}}{{1.15}}%\n{widths}\\begin{{tabular}}{{{col_spec}}}\n{table_rows}\\end{{tabular}}}}"
    );
    let block = if cap_above {
        format!("\\begin{{figure*}}[t]\n\\centering\n{cap_block}\n{tabular}\n\\end{{figure*}}")
    } else {
        format!("\\begin{{figure*}}[t]\n\\centering\n{tabular}\n{cap_block}\n\\end{{figure*}}")
    };
    Ok((block, files))
}

/// Materialize planned tables and figures for a paper given its directory and optional workspace.
pub(crate) async fn materialize_figures_in(
    s: &crate::Shared,
    dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
    draft_dir: &Path,
    only: Option<&str>,
    decisions: &super::table_loop::TableDecisions,
) -> MaterializeReport {
    let mut report = MaterializeReport::default();
    let cjk_table_ids: BTreeSet<String> = sess
        .tables
        .iter()
        .filter(|t| cjk_table(t))
        .map(|t| t.id.clone())
        .collect();
    let mut translated=translate_cjk_tables(s,sess).await;
    // the names left in Chinese are printed as `---`: said, or the user finds it in the PDF
    if has_cjk_table(&translated) {
        report.warnings.push("表格裡有中文名稱沒翻成英文，先印成「---」，再按一次「放進論文」".into());
    }
    review_plots(&mut translated);
    let sess=&translated;
    for item in sess.figures.iter().flat_map(|p|&p.items){
        if let Some(reason)=&item.plot_review {
            report.warnings.push(format!("{} · {reason}",item.label));
            if dfig::stand_ins(dir).iter().any(|si|si.label==item.label){
                report.placeholders_kept.push(item.label.clone());
            }
        }
    }

    // First upgrade any terse slug captions (e.g. "workflow", "dev comparison", "test").
    let _ = upgrade_existing_captions(dir, sess);
    if only.is_none() {
        report.warnings.extend(redraw_old_plots(dir).await);
    }

    let journal = pc_core::meta::read_meta(dir).journal;
    let cap_above = figure_caption_above(ws, dir);
    let mut all_items = collect_planned_floats(sess);
    all_items.retain(|it| only.is_none_or(|label| it.label == label));
    // Process tables BEFORE figures so materialized table signatures are known when checking
    // candidate plot figures for 1-to-1 numeric duplication.
    let (table_items, figure_items): (Vec<PlannedFloat>, Vec<PlannedFloat>) = all_items
        .into_iter()
        .partition(|it| it.kind == "table" || it.tool == "table");

    let mut materialized_tables: Vec<MaterializedTableSig> = Vec::new();
    let mut record_materialized_table = |rt: &ResultTable| {
        if let Some(pt) = result_table_to_plot_table(rt, &sess.pending) {
            let id_low = rt.id.to_ascii_lowercase();
            if !materialized_tables.iter().any(|s| !id_low.is_empty() && s.id == id_low) {
                materialized_tables.push(MaterializedTableSig {
                    id: id_low,
                    caption_tokens: tokenize(&rt.caption),
                    plot_table: pt,
                });
            }
        }
    };

    // ── Pass 1: Tables (also refresh existing tables if their source ResultTable was translated from CJK) ──
    // a confirmed card's table is printed from its decision only, never from a record table
    let from_card = super::table_loop::confirmed_card(sess).is_some();
    for it in table_items {
        let standin_exists = dfig::stand_ins(dir).iter().any(|si| si.label == it.label);
        let real_exists = paper_has_real_float(dir, &it.label);
        let referenced = paper_references_label(dir, &it.label);

        let rich_caption = dfig::best_caption(sess, &it.label, &it.title);
        let mut enriched = it.clone();
        enriched.caption = rich_caption.clone();

        let matched_rt = match_result_table(sess, &it.label, &rich_caption, &it.evidence);
        let matched_rt_had_cjk = matched_rt.is_some_and(|rt| cjk_table_ids.contains(&rt.id));
        let needs_cjk_refresh = real_exists
            && (matched_rt_had_cjk
                || pc_core::open::sections(dir).iter().any(|sec| {
                    sec.paragraphs.iter().any(|p| p.contains(&format!("\\label{{{}}}", it.label)) && has_cjk(p))
                }));
        if real_exists && !needs_cjk_refresh {
            if let Some(rt) = matched_rt {
                record_materialized_table(rt);
            }
            continue;
        }
        if !standin_exists && !referenced && !needs_cjk_refresh {
            missing_float_ref(&mut report, sess, &it.label);
            continue;
        }
        if from_card {
            use super::table_loop::{self, Printing};
            // the card may have changed while TeX or a model worked: read it again under the lock
            let _g = super::LOCK.lock().await;
            let live = Session::load_in(draft_dir).unwrap_or_default();
            let (decision, placed) = match table_loop::printing(dir, ws, &live, decisions, &it.label) {
                Printing::Ready { latex, decision } => {
                    let res = if needs_cjk_refresh { replace_existing_float(dir, &it.label, &latex) } else { place_or_replace_float(dir, &it.label, &latex) };
                    let placed = res.is_ok();
                    match res {
                        Ok(_) => {
                            report.warnings.extend(decision.warnings.iter().cloned());
                            report.warnings.extend(table_loop::install(dir, &decision));
                            report.tables_built.push(it.label.clone());
                        }
                        Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                    }
                    (decision, placed)
                }
                Printing::Out { why, decision } => {
                    report.warnings.push(why);
                    if !real_exists {
                        match place_or_replace_float(dir, &it.label, &dfig::placeholder(&enriched)) {
                            Ok(_) => report.placeholders_kept.push(it.label.clone()),
                            Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                        }
                    }
                    (decision, false)
                }
            };
            report.warnings.extend(table_loop::keep(dir, &[(*decision, placed)], None));
            continue;
        }
        if let Some(table_tex) = render_planned_table(dir, journal.as_deref(), sess, &it.label, &rich_caption, &it.evidence) {
            let res = if needs_cjk_refresh {
                replace_existing_float(dir, &it.label, &table_tex)
            } else {
                place_or_replace_float(dir, &it.label, &table_tex)
            };
            match res {
                Ok(_) => {
                    report.warnings.extend(rotated_note(&it.label, &table_tex));
                    report.tables_built.push(it.label.clone());
                    if let Some(rt) = matched_rt {
                        record_materialized_table(rt);
                    }
                }
                Err(e) => report.errors.push(format!("{}: {e}", it.label)),
            }
        } else if !real_exists {
            let ph = dfig::placeholder(&enriched);
            let _ = place_or_replace_float(dir, &it.label, &ph);
            report.placeholders_kept.push(it.label.clone());
        }
    }

    // a full rebuild forgets the tables the card no longer has
    if from_card && only.is_none() {
        let _g = super::LOCK.lock().await;
        report.warnings.extend(super::table_loop::keep(dir, &[], super::table_loop::card_labels(sess).as_ref()));
    }

    // ── Pass 2: Figures ──
    for it in figure_items {
        let standin_exists = dfig::stand_ins(dir).iter().any(|si| si.label == it.label);
        let real_exists = paper_has_real_float(dir, &it.label);
        let referenced = paper_references_label(dir, &it.label);

        if real_exists {
            continue;
        }
        if !standin_exists && !referenced {
            missing_float_ref(&mut report, sess, &it.label);
            continue;
        }

        let rich_caption = dfig::best_caption(sess, &it.label, &it.title);
        let mut enriched = it.clone();
        enriched.caption = rich_caption.clone();

        let slug_src = it.label.split_once(':').map(|(_, n)| n).unwrap_or(&it.label);
        let stem = lore_plot::figure::stem_of(slug_src);

        // ── Case 1: Author real images (Grad-CAM, example scans, qualitative grids) ──
        if it.tool == "image" {
            match materialize_qualitative_grid(dir, &enriched, &rich_caption, &stem, cap_above) {
                Ok((block, _files)) => {
                    let _ = pc_core::paper::ensure_packages(dir, &["graphicx".to_string()]);
                    match place_or_replace_float(dir, &it.label, &block) {
                        Ok(_) => report.figures_built.push(it.label.clone()),
                        Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                    }
                }
                Err(e) => {
                    report.errors.push(format!("{} (image grid): {e}", it.label));
                    let ph = dfig::placeholder(&enriched);
                    let _ = place_or_replace_float(dir, &it.label, &ph);
                    report.placeholders_kept.push(it.label.clone());
                }
            }
            continue;
        }

        // ── Case 2: Flowcharts / architecture diagrams (lore-flow) ──
        if it.tool == "flow" {
            // a figure drawn before is placed as it is; a new one waits for its confirmed list
            let existing = dir.join("figures").join(format!("{stem}.pdf"));
            // (a figure no list was made for, or whose list and material are as they were: the
            // author may have edited it since)
            let listed = flow_list::stored(draft_dir, &it.label);
            let kept = is_valid_pdf(&existing) && listed.as_ref().is_none_or(|x| x.confirmed && x.drawn && x.from == flow_made_from(dir, draft_dir, sess));
            let drawn = if kept {
                Ok(Some((format!("figures/{stem}.pdf"), None, listed.is_some())))
            } else {
                match confirmed_flow_list(s, dir, draft_dir, ws, sess, &enriched).await {
                    Ok(Some(list)) => generate_flow_pdf(s, dir, ws, sess, &enriched, &rich_caption, list, &stem).await.and_then(|(file, notice, wide)| {
                        flow_list::mark_drawn(draft_dir, &it.label)?;
                        Ok(Some((file, notice, wide)))
                    }),
                    Ok(None) => Ok(None),
                    Err(e) => Err(e),
                }
            };
            match drawn {
                Ok(Some((rel_pdf, notice, wide))) => {
                    if let Some(msg) = notice {
                        report.warnings.push(format!("{} · {msg}", it.label));
                    }
                    let mut block = lore_plot::figure::figure_block(&rel_pdf, &rich_caption, &it.label, cap_above);
                    if wide {
                        block = block
                            .replacen("\\begin{figure}", "\\begin{figure*}", 1)
                            .replacen("\\end{figure}", "\\end{figure*}", 1);
                    }
                    let block = super::topaper::flow_placement(&block, &it.label);
                    let _ = pc_core::paper::ensure_packages(dir, &["graphicx".to_string()]);
                    match place_or_replace_float(dir, &it.label, &block) {
                        Ok(_) => report.figures_built.push(it.label.clone()),
                        Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                    }
                }
                Ok(None) => {
                    report.warnings.push(format!("{} · 流程圖等你在骨架頁確認清單，還沒畫。", it.label));
                    if !standin_exists {
                        let _ = place_or_replace_float(dir, &it.label, &dfig::placeholder(&enriched));
                    }
                    report.placeholders_kept.push(it.label.clone());
                }
                Err(e) => {
                    report.errors.push(format!("{} (flow): {e}", it.label));
                    let ph = dfig::placeholder(&enriched);
                    let _ = place_or_replace_float(dir, &it.label, &ph);
                    report.placeholders_kept.push(it.label.clone());
                }
            }
            continue;
        }

        // ── Case 3: Data plots (lore-plot) ──
        let raw_plot_tables = plot_tables_for(sess, &enriched);
        if raw_plot_tables.is_empty() {
            // Unblinded-only or no numeric data yet: never fabricate data!
            let ph = dfig::placeholder(&enriched);
            let _ = place_or_replace_float(dir, &it.label, &ph);
            report.placeholders_kept.push(it.label.clone());
            continue;
        }

        let plot_tables = filter_non_duplicate_plot_tables_for(&enriched, raw_plot_tables, &materialized_tables);
        if plot_tables.is_empty() {
            let msg = format!(
                "Skipping redundant plot {} — its data duplicates an already-materialized table with no additional metric/breakdown/interval.",
                it.label
            );
            eprintln!("[autofloats] warning: {msg}");
            report.warnings.push(msg);
            report.skipped_duplicates.push(it.label.clone());
            if standin_exists { report.placeholders_kept.push(it.label.clone()); }
            continue;
        }

        let reason = sess.figures.iter().flat_map(|p|&p.items)
            .find(|i|i.label==it.label).and_then(|i|i.plot_review.clone())
            .or_else(||review_tables(&plot_tables));
        if let Some(reason)=reason {
            report.warnings.push(format!("{} · {reason}",it.label));
            if standin_exists {report.placeholders_kept.push(it.label.clone());}
            continue;
        }
        match generate_plot_pdf(s, sess, dir, &plot_tables, &enriched, &rich_caption, &stem).await {
            Ok(Plot::Left(why)) => {
                report.warnings.push(why);
                // the old file stays; a paper that does not show it yet gets the usual stand-in
                if !paper_has_real_float(dir, &it.label) {
                    let _ = place_or_replace_float(dir, &it.label, &dfig::placeholder(&enriched));
                    report.placeholders_kept.push(it.label.clone());
                }
            }
            Ok(Plot::Ready(rel_pdf, bound)) => {
                let caption_tex = lore_notation::unicode::prose_to_latex(&bound);
                let block = lore_plot::figure::figure_block(&rel_pdf, &caption_tex, &it.label, cap_above);
                let _ = crate::paper::ensure_packages(dir, &["graphicx".to_string()]);
                match place_or_replace_float(dir, &it.label, &block) {
                    Ok(_) => report.figures_built.push(it.label.clone()),
                    Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                }
            }
            Err(e) => {
                report.errors.push(format!("{} (plot): {e}", it.label));
                let ph = dfig::placeholder(&enriched);
                let _ = place_or_replace_float(dir, &it.label, &ph);
                report.placeholders_kept.push(it.label.clone());
            }
        }
    }

    // Existing slugs were upgraded before selection. Do not put the plan back
    // over a newly bound comparison caption.
    report
}

/// Materialize planned tables and figures for a draft context (`draft.rs` / `topaper.rs`).
pub(super) async fn materialize_figures(s: &crate::Shared, c: &super::Ctx, sess: &Session) -> MaterializeReport {
    materialize(s, c, sess, None).await
}

/// `only`: one float (a flow figure whose list was just confirmed).
pub(super) async fn materialize(s: &crate::Shared, c: &super::Ctx, sess: &Session, only: Option<&str>) -> MaterializeReport {
    if let Err(e) = super::card::gate(sess) {
        return MaterializeReport { errors: vec![e.into()], ..Default::default() };
    }
    // one snapshot for laying out and writing; TeX and models run here, outside the write lock
    let floats = super::card::float_session(&c.draft_dir, sess);
    let (decisions, failed) = match super::table_loop::prepare_tables(s, c, &floats, &tables_to_print(&c.dir, &floats, only)).await {
        Ok(d) => (d, None),
        Err(e) => (Default::default(), Some(format!("表格沒有排版：{e}"))),
    };
    let mut report = materialize_figures_in(s, &c.dir, Some(&c.ws), &floats, &c.draft_dir, only, &decisions).await;
    report.warnings.extend(failed);
    report
}

/// The planned tables [`materialize_figures_in`] would write now.
fn tables_to_print(dir: &Path, sess: &Session, only: Option<&str>) -> Vec<String> {
    collect_planned_floats(sess)
        .into_iter()
        .filter(|it| (it.kind == "table" || it.tool == "table") && only.is_none_or(|label| it.label == label) && !paper_has_real_float(dir, &it.label))
        .filter(|it| paper_references_label(dir, &it.label) || dfig::stand_ins(dir).iter().any(|si| si.label == it.label))
        .map(|it| it.label)
        .collect()
}

/// Generate a single data plot PDF and return `(rel_pdf_path, latex_figure_block)` for the
/// multi-file result intake flow (`result_intake.rs`). Checks `renderable()` / `review_tables()`
/// and never fabricates numbers when no numeric table exists for the requested plot.
pub(crate) async fn generate_plot_block_for_intake(
    s: &Shared,
    sess: &Session,
    dir: &Path,
    it: &PlannedFloat,
    cap_above: bool,
) -> Result<(String, String), String> {
    super::card::gate(sess)?;
    if !it.renderable() {
        return Err("此圖目前為待補或尚未通過繪圖檢查".into());
    }
    let raw_tables = plot_tables_for(sess, it);
    if raw_tables.is_empty() {
        return Err("目前沒有可供繪圖的數值表格資料".into());
    }
    if let Some(reason) = review_tables(&raw_tables) {
        return Err(format!("資料尚未達繪圖門檻：{reason}"));
    }
    let slug_src = it.label.split_once(':').map_or(it.label.as_str(), |(_, n)| n);
    let stem = lore_plot::figure::stem_of(slug_src);
    let caption = if !it.caption.trim().is_empty() {
        it.caption.trim().to_string()
    } else if !it.title.trim().is_empty() {
        it.title.trim().to_string()
    } else {
        it.label.clone()
    };
    let (rel_pdf, bound) = match generate_plot_pdf(s, sess, dir, &raw_tables, it, &caption, &stem).await? {
        Plot::Ready(rel_pdf, bound) => (rel_pdf, bound),
        Plot::Left(why) => return Err(why),
    };
    let caption_tex = lore_notation::unicode::prose_to_latex(&bound);
    let block = lore_plot::figure::figure_block(&rel_pdf, &caption_tex, &it.label, cap_above);
    pc_core::paper::ensure_packages(dir, &["graphicx".to_string()])
        .map_err(|e| format!("補入 graphicx 套件失敗：{e}"))?;
    Ok((rel_pdf, block))
}

/// `POST /api/papers/{name}/draft/materialize-floats`: batch-materialize all planned tables and
/// figures for the current draft session.
pub(super) async fn materialize_floats_route(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    AxQuery(q): AxQuery<ChapterQuery>,
) -> Resp {
    let c = match ctx_scoped(&s, &name, q.chapter.as_deref()).await {
        Ok(v) => v,
        Err(r) => return r,
    };
    let sess = match load(&c.draft_dir) {
        Ok(v) => v,
        Err(r) => return r,
    };
    if let Err(e) = super::card::gate(&sess) {
        return bad(e);
    }
    let report = materialize_figures(&s, &c, &sess).await;
    Json(report).into_response()
}

#[cfg(test)]
pub(in crate::draft) mod tests {
    use super::*;
    use pc_core::draft::card::{Card, Measure};
    use pc_core::draft::figures::{FigurePlan, Status};
    use pc_core::draft::pending::{Hole, PendingStatus};
    use std::path::PathBuf;

    #[test]
    fn matching_first_series_does_not_erase_another_comparison() {
        let mut spec = lore_plot::Spec::from_value(serde_json::json!({
            "lore_plot": 1, "grid": {"rows":2, "cols":3,"gap":9},
            "data":{"A":{"columns":["index","a","b","c"],"rows":[[0,1,2,3]]}},
            "panels":[
                {"type":"bar","x":"index","series":[{"y":"a"},{"y":"b"}]},
                {"type":"bar","x":"index","series":[{"y":"a"},{"y":"c"}]},
                {"type":"line","x":"index","series":[{"y":"a"},{"y":"b"}]},
                {"type":"bar","x":"index","series":[{"y":"a"},{"y":"b"}]}
            ]
        })).unwrap();
        let first_three = spec.panels[..3].to_vec();
        distinct_panels(&mut spec);
        assert_eq!(spec.panels, first_three);
        assert_eq!(spec.rest["grid"], serde_json::json!({"rows":1,"cols":3,"gap":9}));
        spec.panels = vec![first_three[0].clone(); 2];
        distinct_panels(&mut spec);
        assert_eq!(spec.panels.len(), 1);
        assert_eq!(spec.rest["grid"]["labels"], "none");
    }

    #[test]
    fn a_proposed_chart_needs_real_comparisons_before_outline_and_inventory() {
        use pc_core::draft::skeleton::inventory;
        let mut s=Session::default();
        s.tables.push(ResultTable{id:"R1".into(),columns:vec!["Group".into(),"Value".into(),"95% CI".into()],
            rows:[["A","1","[0, 2]"],["B","2","[1, 3]"],["C","—","—"]].iter()
              .map(|r|r.iter().map(|x|x.to_string()).collect()).collect(),..Default::default()});
        let item=PlannedFloat{tool:"plot".into(),kind:"figure".into(),title:"Test".into(),
            label:"fig:result".into(),evidence:vec!["R1".into()],..Default::default()};
        s.figures=Some(dfig::FigurePlan{items:vec![item],..Default::default()});
        let before=serde_json::to_value(&s).unwrap();
        review_plots(&mut s);
        // Decoupled kept() vs renderable(): under-populated charts stay kept as pending awaiting
        // slots in inventory/outline instead of being silently dropped, while renderable() stays false.
        let plan_item = &s.figures.as_ref().unwrap().items[0];
        assert!(plan_item.kept() && !plan_item.renderable());
        let inv=inventory::fresh(&s,&[]);
        let f=&inv.iter().find(|(_,i)|i.label=="fig:result").unwrap().1;
        assert!(f.keep && f.pending && !f.note.is_empty());
        assert_eq!(before,serde_json::to_value(&s).unwrap());
        s.tables[0].rows[2][1]="4".into();
        review_plots(&mut s);
        assert!(!s.figures.as_ref().unwrap().items[0].renderable());
        s.tables[0].rows.push(vec!["D".into(),"5".into(),"[4, 6]".into()]);
        review_plots(&mut s);
        assert!(s.figures.as_ref().unwrap().items[0].renderable());
        assert!(dfig::outline_block(&s).contains("fig:result"));
        assert_eq!(collect_planned_floats(&s).len(),1);
    }

    #[test]
    fn new_plots_fit_the_actual_column_without_resizing_small_charts() {
        let page = crate::texmeasure::parse_page("PCW columnwidth 372pt\nPCW textwidth 372pt\nPCW textheight 650pt").unwrap();
        let mut size = lore_plot::Size { w: Some(175.0), h: Some(79.0) };
        let mut grid = serde_json::json!({"cols": 2, "rows": 1, "gap": 8, "labels": "a"});
        fit_plot_column(&mut size, &mut grid, 2, page);
        assert_eq!(size, lore_plot::Size { w: Some(130.7), h: Some(79.0) });
        assert_eq!(grid["cols"], 2);
        size.w = Some(95.0);
        fit_plot_column(&mut size, &mut grid, 1, page);
        assert_eq!(size.w, Some(95.0));
    }

    #[test]
    fn narrow_columns_stack_panels_only_if_the_caption_still_fits() {
        let page = crate::texmeasure::parse_page("PCW columnwidth 252pt\nPCW textwidth 516pt\nPCW textheight 650pt").unwrap();
        let mut size = lore_plot::Size { w: Some(172.0), h: Some(76.0) };
        let mut grid = serde_json::json!({"cols": 2, "rows": 1, "gap": 8, "labels": "a"});
        fit_plot_column(&mut size, &mut grid, 2, page);
        assert_eq!(size.w, Some(88.6));
        assert_eq!(size.h, Some(160.0));
        assert_eq!(grid, serde_json::json!({"cols": 1, "rows": 2, "gap": 8, "labels": "a"}));
        let mut grid = serde_json::json!({"cols": 3, "rows": 1, "gap": 8});
        let mut size = lore_plot::Size { w: Some(178.0), h: Some(85.0) };
        fit_plot_column(&mut size, &mut grid, 3, page);
        assert_eq!((grid["cols"].as_u64(), size.h), (Some(2), Some(178.0)));
    }

    #[test]
    fn workflow_review_localizes_unlisted_steps_to_the_caption_or_referring_sentence() {
        let d = tempfile::tempdir().unwrap();
        let list = flow_list::tests::two_starts();
        let mut entry = flow_list::Stored { list, confirmed: true, drawn: true, ..Default::default() };
        let save = |e: &flow_list::Stored| flow_list::store(d.path(), "fig:study", e.clone()).unwrap();
        save(&entry);
        let sections = [pc_core::paper::parse_section("design.tex", r"\section{Design}
Fig.~\ref{fig:study} shows calibration. We examined subgroups separately.

\begin{figure}
\caption[Steps]{Training and threshold selection.}
\label{fig:study}
\end{figure}

We also bootstrapped results in Fig.~\ref{fig:other}.")];
        let w = flow_wording(d.path(), &sections);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("引用句") && w[0].contains("calibration") && !w[0].contains("subgroup"));
        assert!(w[1].contains("圖說") && w[1].contains("threshold"));
        entry.list.metrics[0].name = "Calibration thresholds".into();
        save(&entry);
        assert!(flow_wording(d.path(), &sections).is_empty());
    }

    #[test]
    fn missing_references_point_to_the_written_paragraph_once() {
        use pc_core::draft::skeleton::{Block, Para, Section};
        let mut sess = Session::default();
        let mut report = MaterializeReport::default();
        let para = |id: &str, text: &str| Para {
            id: id.into(), text: text.into(), floats: vec!["tab:a".into()], ..Default::default()
        };
        sess.skeleton.get_or_insert_with(Default::default).sections.push(Section {
            blocks: vec![Block {
                paras: vec![para("p1", ""), para("p2", "A."), para("p3", "B.")], ..Default::default()
            }], ..Default::default()
        });
        missing_float_ref(&mut report, &sess, "tab:b");
        missing_float_ref(&mut report, &sess, "tab:a");
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("p2"));
    }

    #[test]
    fn a_landscape_below_the_floor_is_still_saved_and_says_so() {
        use lore_flow::figure::{Catalogue, FlowSpec};
        let spec = FlowSpec { lore_flow: 1, dsl: "fig t\nx: box \"Images\"\ny: box \"Scores\"\nx -> y".into(), ..Default::default() };
        let dir = tmp_paper("landscape");
        for (width, stem, small) in [(510.0, "wide", false), (40.0, "narrow", true)] {
            let fitted = lore_flow::fit::landscape(&spec, &Catalogue::builtin(), None, width, &Default::default()).unwrap();
            assert_eq!(fitted.2 < 7.0, small, "{}", fitted.2);
            let (saved, warning) = save_landscape(&dir, stem, fitted, None).unwrap();
            assert!(is_valid_pdf(&dir.join(&saved.file)));
            assert_eq!(warning.is_some_and(|w| w.contains("低於 7 pt")), small);
            let sidecar = std::fs::read_to_string(dir.join(format!("figures/{}.flow.json", saved.stem))).unwrap();
            let kept = FlowSpec::from_value(serde_json::from_str(&sidecar).unwrap()).unwrap();
            assert_eq!(kept.page.unwrap().width_pt, width, "the true page is kept");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tmp_paper(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pc-autofloats-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sections")).unwrap();
        std::fs::write(
            d.join("main.tex"),
            "\\documentclass[pdflatex,sn-mathphys-num]{sn-jnl}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n",
        )
        .unwrap();
        d
    }

    /// A 公版紀錄 card with a grid: what is printed and plotted is that grid, never a record table.
    #[tokio::test]
    async fn render_planned_table_and_plot_read_only_the_card_grid() {
        use pc_core::draft::card::{Card, RecordCard};
        let d = tmp_paper("card-grid");
        let grid = |rows: &[[&str; 3]]| rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect::<Vec<_>>()).collect::<Vec<_>>();
        let mut rc = RecordCard {
            cards: vec![Card { label: "tab:main".into(), kind: "table".into(), caption: "Accuracy and F1 score of the two methods".into(), ..Default::default() }],
            confirmed: true,
            ..Default::default()
        };
        rc.cards[0].grid = grid(&[["Method", "Accuracy", "F1_score {x}"], ["Method A", "0.91", "0.89"], ["Method B", "0.87", "0.84"]]);
        rc.grids.insert("tab:main".into(), rc.cards[0].grid.clone());
        let mut sess = Session {
            tables: vec![ResultTable { id: "R1".into(), caption: "Main comparison".into(), columns: vec!["Method".into(), "Accuracy".into()], rows: vec![vec!["A".into(), "0.11".into()], vec!["B".into(), "0.12".into()]], ..Default::default() }],
            record_card: Some(rc),
            ..Default::default()
        };
        let it = PlannedFloat { label: "tab:main".into(), evidence: vec!["R1".into()], ..Default::default() };

        // a card's table comes from the loop only: nothing else prints it
        assert!(render_planned_table(&d, None, &sess, "tab:main", "Another caption", &it.evidence).is_none());
        let tex = crate::draft::table_loop::tests::printed(&d, sess.record_card.as_ref().unwrap(), "tab:main").await.unwrap();
        assert!(tex.contains("0.91") && tex.contains("F1\\_score \\{x\\}") && !tex.contains("0.11") && !tex.contains("Another caption"), "{tex}");
        let plot = plot_tables_for(&sess, &it);
        assert_eq!(plot.len(), 1);
        let json = serde_json::to_string(&plot).unwrap();
        assert!(json.contains("0.91") && !json.contains("0.11"), "{json}");

        // no card for the label: nothing is borrowed, though a record table is cited
        let other = PlannedFloat { label: "tab:other".into(), evidence: vec!["R1".into()], ..Default::default() };
        assert!(render_planned_table(&d, None, &sess, "tab:other", "Main comparison", &other.evidence).is_none());
        assert!(plot_tables_for(&sess, &other).is_empty());
        // not confirmed: nothing is printed
        sess.record_card.as_mut().unwrap().confirmed = false;
        assert!(render_planned_table(&d, None, &sess, "tab:main", "", &it.evidence).is_none());
        assert!(crate::draft::table_loop::tests::printed(&d, sess.record_card.as_ref().unwrap(), "tab:main").await.is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A confirmed card with this grid, as the loop takes it.
    fn confirmed_card(mut card: pc_core::draft::card::Card, grid: &[Vec<String>]) -> pc_core::draft::card::RecordCard {
        card.kind = "table".into();
        card.grid = grid.to_vec();
        let label = card.label.clone();
        pc_core::draft::card::RecordCard { cards: vec![card], grids: [(label, grid.to_vec())].into(), confirmed: true, ..Default::default() }
    }

    async fn printed(d: &std::path::Path, card: &pc_core::draft::card::Card, grid: &[Vec<String>]) -> String {
        crate::draft::table_loop::tests::printed(d, &confirmed_card(card.clone(), grid), &card.label).await.unwrap()
    }

    // the reader must learn how the intervals were made, and must not be told of intervals that are not there
    #[tokio::test]
    async fn the_printed_table_says_the_interval_method_once_or_not_at_all() {
        let d = tmp_paper("card-sentence");
        for (value, own, said) in [("0.91 [0.88, 0.94]", "", 1), ("0.91", "", 0), ("0.91 [0.88, 0.94]", "Scores on the test set.", 1), ("0.91 [0.88, 0.94]", "Intervals are 95 percent percentile bootstrap.", 1)] {
            let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            let grid = vec![words(&["Method", "F1 score"]), words(&["Method A", value]), words(&["Method B", value])];
            let measure = Measure { interval: "95 percent percentile bootstrap".into(), ..Default::default() };
            let notes = if own.is_empty() { vec![] } else { vec![own.to_string()] };
            let card = pc_core::draft::card::Card { label: "tab:main".into(), caption: "Zorp models on wugs.".into(), measure, notes, ..Default::default() };
            let tex = printed(&d, &card, &grid).await;
            assert_eq!(tex.matches("percentile bootstrap").count(), said, "{value} {own}\n{tex}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn render_planned_table_builds_jiim_table_with_999_and_parses_in_textable() {
        let d = tmp_paper("tab-jiim");
        let mut sess = Session::default();
        sess.tables.push(ResultTable {
            id: "R1".into(),
            caption: "Development set performance".into(),
            columns: vec![
                "Model".into(),
                "AUROC".into(),
                "F1 (%)".into(),
                "Sensitivity".into(),
                "Specificity".into(),
                "Test AUROC".into(),
            ],
            rows: vec![
                vec!["U-Net [12]".into(), "0.841".into(), "78.2 ± 1.4".into(), "0.80".into(), "0.85".into(), "?".into()],
                vec!["ResNet_50".into(), "0.875".into(), "82.1 ± 1.1".into(), "0.84".into(), "0.88".into(), "TBD".into()],
                vec!["Ours (A & B)".into(), "0.912".into(), "86.5 ± 0.9".into(), "0.89".into(), "0.91".into(), "pending".into()],
            ],
            note: "All metrics computed on 5-fold cross-validation; p ≤ 0.01.".into(),
            from: vec!["E1".into()],
            inserted: false,
        });
        sess.pending.push(PendingItem {
            id: "P1".into(),
            what: "Unblinded test AUROC".into(),
            table: Some("R1".into()),
            cells: vec![Hole { row: None, col: Some(5) }],
            status: PendingStatus::Waiting,
            ..Default::default()
        });

        let tex = render_planned_table(
            &d,
            Some("jiim"),
            &sess,
            "tab:dev-perf",
            "Comparison of five-fold development performance across candidate architectures.",
            &["r1".into()],
        )
        .expect("should match R1 case-insensitively");

        assert!(tex.is_ascii(), "must be pure ASCII for pdflatex:\n{tex}");
        assert!(tex.contains("\\toprule") && tex.contains("\\midrule") && tex.contains("\\botrule"), "{tex}");
        assert!(!tex.contains("\\resizebox"), "never resizebox on sn-jnl:\n{tex}");
        assert!(tex.contains("\\setlength{\\tabcolsep}{5pt}") && !tex.contains("sidewaystable"), "six columns that fit stay upright at 8pt:\n{tex}");
        assert!(tex.find("\\caption{").unwrap() < tex.find("\\begin{tabular").unwrap(), "caption above tabular:\n{tex}");
        assert!(tex.contains("\\label{tab:dev-perf}"), "{tex}");
        assert!(!tex.contains("[12]"), "dangling numeric ref stripped:\n{tex}");
        assert!(tex.contains("ResNet\\_50") && tex.contains("A \\& B") && tex.contains("F1 (\\%)"), "{tex}");
        assert!(tex.contains("\\textbf{0.912}"), "best AUROC bolded:\n{tex}");
        assert!(tex.contains(" & 999 \\\\"), "pending cells rendered as 999:\n{tex}");
        assert!(!tex.contains("\\textbf{999}"), "999 placeholder must never be bolded:\n{tex}");
        assert!(tex.contains("\\begin{tablenotes}"), "English note preserved as left-aligned tablenotes:\n{tex}");
        assert!(pc_core::textable::parse(&tex).is_ok(), "table.js editor must parse it cleanly:\n{tex}");

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn render_planned_table_matches_by_caption_overlap_and_skips_chinese_notes() {
        let d = tmp_paper("tab-overlap");
        let mut sess = Session::default();
        sess.tables.push(ResultTable {
            id: "R2".into(),
            caption: "Cohort demographic characteristics across hospitals".into(),
            columns: vec!["Cohort".into(), "Patients".into(), "Age (years)".into()],
            rows: vec![
                vec!["Hospital A".into(), "420".into(), "61.2 ± 10.4".into()],
                vec!["Hospital B".into(), "185".into(), "63.0 ± 9.8".into()],
            ],
            note: "這是中文附註，不應該放進 pdflatex。".into(),
            ..Default::default()
        });

        let tex = render_planned_table(
            &d,
            Some("jiim"),
            &sess,
            "tab:cohort-demographics",
            "Demographic characteristics of the study cohort across participating hospitals.",
            &[],
        )
        .expect("should match R2 by token overlap");

        assert!(tex.is_ascii(), "Chinese-only note must be skipped:\n{tex}");
        assert!(!tex.contains("中文"), "{tex}");
        assert!(tex.contains("Hospital A") && tex.contains("\\label{tab:cohort-demographics}"), "{tex}");

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn upgrade_existing_captions_replaces_terse_slugs_with_figure_plan_captions() {
        let d = tmp_paper("cap-upgrade");
        std::fs::write(
            d.join("sections/results.tex"),
            "\\section{Results}\n\n\
\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/workflow.pdf}\n\\caption{workflow}\n\\label{fig:workflow}\n\\end{figure}\n\n\
\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/dev.pdf}\n\\caption{dev comparison}\n\\label{fig:dev-comp}\n\\end{figure}\n\n\
\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/keep.pdf}\n\\caption{Already a complete detailed English caption describing the ROC curve.}\n\\label{fig:keep}\n\\end{figure}\n",
        )
        .unwrap();

        let mut sess = Session::default();
        sess.figures = Some(FigurePlan {
            items: vec![
                PlannedFloat {
                    id: "F1".into(),
                    kind: "figure".into(),
                    label: "fig:workflow".into(),
                    caption: "End-to-end study workflow from data curation through model evaluation.".into(),
                    status: Status::Kept,
                    ..Default::default()
                },
                PlannedFloat {
                    id: "F4".into(),
                    kind: "figure".into(),
                    label: "fig:dev-comp".into(),
                    caption: "Development-set AUROC and F1 comparison across five candidate backbones.".into(),
                    status: Status::Kept,
                    ..Default::default()
                },
                PlannedFloat {
                    id: "F9".into(),
                    kind: "figure".into(),
                    label: "fig:keep".into(),
                    caption: "Shorter replacement that should not overwrite an already rich caption.".into(),
                    status: Status::Kept,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });

        let upgraded = upgrade_existing_captions(&d, &sess);
        assert_eq!(upgraded, vec!["fig:workflow".to_string(), "fig:dev-comp".to_string()]);
        let after = std::fs::read_to_string(d.join("sections/results.tex")).unwrap();
        assert!(after.contains("\\caption{End-to-end study workflow from data curation through model evaluation.}"), "{after}");
        assert!(after.contains("\\caption{Development-set AUROC and F1 comparison across five candidate backbones.}"), "{after}");
        assert!(after.contains("\\caption{Already a complete detailed English caption describing the ROC curve.}"), "{after}");

        // A short comparison with a plot sidecar is no longer a draft slug.
        let short = after.replace("Development-set AUROC and F1 comparison across five candidate backbones.", "Accuracy by group.");
        std::fs::create_dir_all(d.join("figures")).unwrap();
        std::fs::write(d.join("figures/dev-comp.plot.json"), "{}").unwrap();
        std::fs::write(d.join("sections/results.tex"), &short).unwrap();
        assert!(upgrade_existing_captions(&d, &sess).is_empty());
        assert_eq!(std::fs::read_to_string(d.join("sections/results.tex")).unwrap(), short);
        // Idempotent second run upgrades nothing.
        assert!(upgrade_existing_captions(&d, &sess).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn plot_table_extractor_parses_ci_and_skips_unblinded_only_tables() {
        let pending = vec![PendingItem {
            id: "P1".into(),
            what: "Test results".into(),
            table: Some("R4".into()),
            cells: vec![Hole { row: None, col: Some(1) }],
            status: PendingStatus::Waiting,
            ..Default::default()
        }];
        let unblinded = ResultTable {
            id: "R4".into(),
            caption: "External test set".into(),
            columns: vec!["Model".into(), "AUROC".into()],
            rows: vec![
                vec!["Baseline".into(), "?".into()],
                vec!["Ours".into(), "TBD".into()],
            ],
            ..Default::default()
        };
        assert!(result_table_to_plot_table(&unblinded, &pending).is_none(), "unblinded-only table must yield None");

        let dev = ResultTable {
            id: "R2".into(),
            caption: "Dev comparison".into(),
            columns: vec!["Model".into(), "AUROC (95% CI)".into(), "F1 (%)".into()],
            rows: vec![
                vec!["Baseline".into(), "0.840 (0.810–0.870)".into(), "78.5%".into()],
                vec!["Ours".into(), "0.910 (0.880–0.940)".into(), "86.2%".into()],
            ],
            ..Default::default()
        };
        let pt = result_table_to_plot_table(&dev, &[]).expect("numeric table extracted");
        assert_eq!(pt.columns, vec!["Model", "AUROC (95% CI)", "AUROC (95% CI)_sd", "F1 (%)"]);
        assert_eq!(pt.rows.len(), 2);
        assert!((pt.rows[0][1].as_f64().unwrap() - 0.84).abs() < 1e-6);
        assert!((pt.rows[0][2].as_f64().unwrap() - 0.03).abs() < 1e-6);
        assert!((pt.rows[1][3].as_f64().unwrap() - 86.2).abs() < 1e-6);
    }

    #[test]
    fn parse_metric_cell_parses_bare_intervals_and_preserves_rank_ci_columns() {
        let (v1, e1) = parse_metric_cell("1–1").expect("1–1");
        assert!((v1 - 1.0).abs() < 1e-6 && (e1.unwrap() - 0.0).abs() < 1e-6);

        let (v2, e2) = parse_metric_cell("2–4").expect("2–4");
        assert!((v2 - 3.0).abs() < 1e-6 && (e2.unwrap() - 1.0).abs() < 1e-6);

        let (v3, e3) = parse_metric_cell("4-7").expect("4-7");
        assert!((v3 - 5.5).abs() < 1e-6 && (e3.unwrap() - 1.5).abs() < 1e-6);

        let (v4, e4) = parse_metric_cell("0.78–0.85").expect("0.78–0.85");
        assert!((v4 - 0.815).abs() < 1e-6 && (e4.unwrap() - 0.035).abs() < 1e-6);

        // Non-numeric hyphenated strings remain None
        assert!(parse_metric_cell("ResNet-50").is_none());

        // Table with Rank 95% CI bare ranges preserves the column instead of dropping it
        let rt = ResultTable {
            id: "R3".into(),
            caption: "Bootstrap model rankings".into(),
            columns: vec!["Model".into(), "AUROC".into(), "Rank 95% CI".into()],
            rows: vec![
                vec!["Proposed".into(), "0.912".into(), "1–1".into()],
                vec!["Proxy".into(), "0.875".into(), "2–4".into()],
                vec!["Baseline".into(), "0.840".into(), "4-7".into()],
            ],
            ..Default::default()
        };
        let pt = result_table_to_plot_table(&rt, &[]).expect("rank CI table extracted");
        assert_eq!(pt.columns, vec!["Model", "AUROC", "Rank 95% CI", "Rank 95% CI_sd"]);
        assert!((pt.rows[1][2].as_f64().unwrap() - 3.0).abs() < 1e-6);
        assert!((pt.rows[1][3].as_f64().unwrap() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn table_vs_chart_deduplication_skips_exact_clones_and_keeps_complementary_tables() {
        let r2 = ResultTable {
            id: "R2".into(),
            caption: "Model AUROC comparison".into(),
            columns: vec!["Model".into(), "AUROC".into()],
            rows: vec![
                vec!["Baseline".into(), "0.840".into()],
                vec!["Proxy".into(), "0.875".into()],
                vec!["Proposed".into(), "0.912".into()],
            ],
            ..Default::default()
        };
        let r3 = ResultTable {
            id: "R3".into(),
            caption: "Per-finding AUROC breakdown".into(),
            columns: vec!["Finding".into(), "Baseline".into(), "Proposed".into()],
            rows: vec![
                vec!["Pneumothorax".into(), "0.810".into(), "0.920".into()],
                vec!["Hemothorax".into(), "0.790".into(), "0.895".into()],
            ],
            ..Default::default()
        };
        let r2_with_ci = ResultTable {
            id: "R2_ci".into(),
            caption: "Model AUROC with 95% CI".into(),
            columns: vec!["Model".into(), "AUROC".into()],
            rows: vec![
                vec!["Baseline".into(), "0.840 (0.810–0.870)".into()],
                vec!["Proxy".into(), "0.875 (0.850–0.900)".into()],
                vec!["Proposed".into(), "0.912 (0.890–0.934)".into()],
            ],
            ..Default::default()
        };

        let sig = MaterializedTableSig {
            id: "r2".into(),
            caption_tokens: tokenize(&r2.caption),
            plot_table: result_table_to_plot_table(&r2, &[]).unwrap(),
        };

        // 1. Exact 1-to-1 clone of R2 is detected as duplicate
        let mut sess = Session::default();
        sess.tables = vec![r2.clone()];
        let dup_fig = PlannedFloat {
            id: "F2".into(),
            kind: "figure".into(),
            label: "fig:auroc-bar".into(),
            caption: "Bar chart of model AUROCs.".into(),
            evidence: vec!["R2".into()],
            tool: "plot".into(),
            ..Default::default()
        };
        let raw = plot_tables_for(&sess, &dup_fig);
        assert_eq!(raw.len(), 1);
        let filtered = filter_non_duplicate_plot_tables(raw, &[sig.clone()]);
        assert!(filtered.is_empty(), "exact 1-to-1 numeric duplicate must be skipped: {filtered:?}");

        // 2. When figure also has a complementary table R3, R2 is dropped and R3 is kept
        sess.tables = vec![r2.clone(), r3.clone()];
        let multi_fig = PlannedFloat {
            evidence: vec!["R2".into(), "R3".into()],
            ..dup_fig.clone()
        };
        let raw_multi = plot_tables_for(&sess, &multi_fig);
        let filtered_multi = filter_non_duplicate_plot_tables(raw_multi, &[sig.clone()]);
        assert_eq!(filtered_multi.keys().collect::<Vec<_>>(), vec!["R3"]);

        // 3. A table adding an interval/CI column that the rendered table lacked is NOT a duplicate
        let pt_ci = result_table_to_plot_table(&r2_with_ci, &[]).unwrap();
        assert!(!is_plot_table_duplicate("R2_ci", &pt_ci, &[sig]));
    }

    #[test]
    fn qualitative_grid_keeps_the_complete_names_outside_compact_placeholders() {
        let names = extract_labeled_list(
            "Columns: (1) Input, (2) Previously un-fine-tuned comparison model, (3) Final output.",
            &["columns:"],
        );
        assert_eq!(names, ["Input", "Previously un-fine-tuned comparison model", "Final output"]);
        assert_eq!(sanitize_ascii_label(&names[1], 24), "Previously...");
        assert_eq!(sanitize_ascii_label("Raw input", 24), "Raw input");
        assert_eq!(sanitize_ascii_label("Output", 2), "..");
    }

    #[test]
    fn qualitative_grid_generates_valid_pdfs_latex_and_checks_all_panels() {
        let d = tmp_paper("qual-grid");
        let it = PlannedFloat {
            id: "F5".into(),
            kind: "figure".into(),
            label: "fig:gradcam-grid".into(),
            title: "定性熱圖比較".into(),
            caption: "Qualitative Grad-CAM comparison across Oak, Maple, and Failure cases on street photos.".into(),
            tool: "image".into(),
            options: vec![
                "Rows: Oak, Maple, Failure Case; Columns: Original Photo, Ground Truth / Map, Baseline / Proxy, Fine-tuned Grad-CAM".into(),
            ],
            ..Default::default()
        };

        let (block, files) = materialize_qualitative_grid(&d, &it, &it.caption, "gradcam-grid", false).unwrap();
        assert_eq!(files.len(), 12, "3x4 grid produces 12 panel PDFs");
        assert!(block.starts_with("\\begin{figure*}[t]") && block.contains("\\begin{tabular}"), "{block}");
        assert!(block.contains("\\label{fig:gradcam-grid}") && block.contains("\\caption{"), "{block}");
        assert!(block.contains("(a) Original Photo") && block.contains("(d) Fine-tuned Grad-CAM"), "{block}");
        assert!(block.contains("Oak") && block.contains("Maple") && block.contains("Failure Case"), "{block}");
        assert!(block.contains("\\includegraphics[width=\\LFcellwidth]{figures/gradcam-grid_r1c1.pdf}"), "{block}");
        assert!(block.contains("\\includegraphics[width=\\LFcellwidth]{figures/gradcam-grid_r3c4.pdf}"), "{block}");
        assert!(block.contains(r"\sbox0{\scriptsize\textbf{Oak}}"));
        assert!(block.contains(r"m{\LFrowwidth}"));
        assert!(block.contains(r"(\linewidth-\LFrowwidth-8\tabcolsep-1pt)/4"));
        assert!(block.contains(r"\parbox[b]{\LFcellwidth}"));
        assert!(!block.contains("\\fbox"), "must not use bare fbox: {block}");

        // Exercise the actual font metrics on a narrow page when TeX is installed.
        if std::process::Command::new("pdflatex").arg("--version").output().is_ok() {
            let tex = format!(
                "\\documentclass[12pt]{{article}}\n\\usepackage{{array,graphicx}}\n\
                 \\setlength{{\\textwidth}}{{330pt}}\n\\begin{{document}}\n{block}\n\\end{{document}}\n"
            );
            std::fs::write(d.join("width.tex"), tex).unwrap();
            let run = std::process::Command::new("pdflatex")
                .args(["-no-shell-escape", "-interaction=nonstopmode", "-halt-on-error", "width.tex"])
                .current_dir(&d)
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success() && !log.contains(r"Overfull \hbox"), "{log}");
        }

        // Every generated panel is a valid PDF 1.4 with xref & MediaBox
        for rel in &files {
            let p = d.join(rel);
            assert!(is_valid_pdf(&p), "valid PDF required: {rel}");
            let bytes = std::fs::read(&p).unwrap();
            let txt = String::from_utf8_lossy(&bytes);
            assert!(txt.starts_with("%PDF-1.4") && txt.contains("/MediaBox [0 0 180 180]") && txt.contains("xref") && txt.contains("%%EOF"), "{rel}");
        }

        // included_graphic_exists checks ALL \includegraphics paths (not just the first!)
        assert!(included_graphic_exists(&d, &block), "all 12 panels exist");
        let last_panel = d.join("figures/gradcam-grid_r3c4.pdf");
        std::fs::remove_file(&last_panel).unwrap();
        assert!(!included_graphic_exists(&d, &block), "removing the 12th panel must make included_graphic_exists return false");

        // Re-running regenerates only the missing panel and preserves any user-swapped panel
        let first_panel = d.join("figures/gradcam-grid_r1c1.pdf");
        let custom_pdf = format!("%PDF-1.4\n% USER CUSTOM IMAGE\n{}\n%%EOF\n", "x".repeat(400));
        std::fs::write(&first_panel, &custom_pdf).unwrap();
        let (_, files2) = materialize_qualitative_grid(&d, &it, &it.caption, "gradcam-grid", false).unwrap();
        assert_eq!(files2.len(), 12);
        assert!(is_valid_pdf(&last_panel), "missing panel regenerated");
        assert_eq!(std::fs::read_to_string(&first_panel).unwrap(), custom_pdf, "user-swapped panel must not be overwritten");
        assert!(included_graphic_exists(&d, &block));

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn locked_pending_table_never_steals_another_splits_result_table() {
        let mut sess = Session::default();
        sess.pending.push(PendingItem {
            id: "P1".into(),
            what: "Locked held-out test set results".into(),
            status: PendingStatus::Waiting,
            ..Default::default()
        });
        sess.tables.push(ResultTable {
            id: "R1".into(),
            caption: "Development validation comparison across nine model arms on registry split".into(),
            columns: vec!["Model".into(), "AUROC".into()],
            rows: vec![vec!["Proxy".into(), "0.780".into()]],
            ..Default::default()
        });
        sess.figures = Some(FigurePlan {
            items: vec![
                PlannedFloat {
                    id: "T1".into(),
                    kind: "table".into(),
                    label: "tab:main-test-comparison".into(),
                    title: "Formal test comparison".into(),
                    caption: "Primary matched comparison on locked held-out registry test stratum".into(),
                    evidence: vec!["E1".into(), "P1".into()],
                    pending: vec!["P1".into()],
                    tool: "table".into(),
                    status: Status::Proposed,
                    ..Default::default()
                },
                PlannedFloat {
                    id: "T2".into(),
                    kind: "table".into(),
                    label: "tab:dev-nine-arm".into(),
                    title: "Dev validation".into(),
                    caption: "Development validation comparison across nine model arms".into(),
                    evidence: vec!["R1".into()],
                    tool: "table".into(),
                    status: Status::Proposed,
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        assert!(
            match_result_table(&sess, "tab:main-test-comparison", "Primary matched comparison on registry split", &["E1".into(), "P1".into()]).is_none(),
            "pending locked test table must not borrow dev validation R1"
        );
        assert_eq!(
            match_result_table(&sess, "tab:dev-nine-arm", "Development validation", &["R1".into()]).map(|t| t.id.as_str()),
            Some("R1")
        );
    }

    #[test]
    fn qualitative_grid_parses_four_quadrant_strata_and_no_ct_columns() {
        let it = PlannedFloat {
            id: "F5".into(),
            kind: "figure".into(),
            label: "fig:gradcam-four-quadrant".into(),
            title: "驗證集交叉四組定性對照".into(),
            caption: "Qualitative Grad-CAM comparison of un-fine-tuned and fine-tuned models across four validation strata.".into(),
            tool: "image".into(),
            options: vec![
                "2×2 四象限多列組圖：依標籤（A+/B+、A+/B−、A−/B+、A−/B−）分為四組，並列原圖、未微調模型熱圖與微調模型熱圖，無 CT 對照。".into(),
            ],
            ..Default::default()
        };
        let (rows, cols) = parse_qualitative_grid(&it, &it.caption);
        assert_eq!(rows, vec!["A+/B+", "A+/B-", "A-/B+", "A-/B-"]);
        assert_eq!(cols.len(), 3, "no-CT 3-column comparison grid: {cols:?}");
        assert!(cols.iter().all(|c| !c.contains("CT")), "must not label a CT column when no CT exists: {cols:?}");
    }

    #[test]
    fn table_to_tsv_999_drops_raw_per_seed_columns_and_normalizes_seed_jargon() {
        let rt = ResultTable {
            id: "R3".into(),
            caption: "Paired AUROC differences across independent runs".into(),
            columns: vec![
                "Endpoint".into(),
                "Seed Deltas".into(),
                "3-seed mean Delta".into(),
                "95% CI".into(),
            ],
            rows: vec![
                vec!["Co-primary".into(), "+0.005 / -0.023 / +0.043".into(), "+0.008".into(), "[-0.067, +0.083]".into()],
                vec!["Rib fracture".into(), "-0.040 / -0.081 / -0.053".into(), "-0.058".into(), "[-0.109, -0.007]".into()],
            ],
            ..Default::default()
        };
        let tsv = table_to_tsv_999(&rt, &[]);
        assert!(!tsv.contains("Seed Deltas"), "raw Seed Deltas column must be dropped:\n{tsv}");
        assert!(!tsv.contains("+0.005"), "raw per-seed values must be dropped:\n{tsv}");
        assert!(!tsv.to_ascii_lowercase().contains("seed"), "seed jargon must be normalized:\n{tsv}");
        assert!(tsv.contains("Mean (3 runs) Delta") && tsv.contains("+0.008") && tsv.contains("[-0.067, +0.083]"), "{tsv}");

        let pt = result_table_to_plot_table(&rt, &[]).expect("plot table built");
        assert!(!pt.columns.iter().any(|c| c.to_ascii_lowercase().contains("seed deltas")), "{:?}", pt.columns);
    }

    #[test]
    fn complementary_plot_sharing_table_values_is_not_skipped() {
        let rt = ResultTable {
            id: "R1".into(),
            caption: "Subgroup Dice comparison".into(),
            columns: vec!["Group".into(), "Dice".into()],
            rows: vec![
                vec!["Small".into(), "0.80 ± 0.02".into()],
                vec!["Medium".into(), "0.86 ± 0.02".into()],
                vec!["Large".into(), "0.92 ± 0.02".into()],
            ],
            ..Default::default()
        };
        let pt = result_table_to_plot_table(&rt, &[]).unwrap();
        let mat = vec![MaterializedTableSig {
            id: "r1".into(),
            caption_tokens: tokenize(&rt.caption),
            plot_table: pt.clone(),
        }];
        let mut raw = BTreeMap::new();
        raw.insert("R1".into(), pt);

        // Plain duplicate with no complementary motive/task/author flag is still filtered
        let plain = PlannedFloat {
            id: "F9".into(),
            kind: "figure".into(),
            label: "fig:dup".into(),
            title: "重複數字".into(),
            tool: "plot".into(),
            ..Default::default()
        };
        assert!(filter_non_duplicate_plot_tables_for(&plain, raw.clone(), &mat).is_empty());

        // Complementary subgroup / trend / ablation plot sharing R1 is preserved
        let comp = PlannedFloat {
            id: "F2".into(),
            kind: "figure".into(),
            label: "fig:subgroup".into(),
            title: "病灶大小分組比較圖".into(),
            motive: "subgroup".into(),
            reading_task: "subgroup".into(),
            complements: vec!["tab:main".into()],
            tool: "plot".into(),
            ..Default::default()
        };
        let kept = filter_non_duplicate_plot_tables_for(&comp, raw.clone(), &mat);
        assert_eq!(kept.len(), 1, "complementary plot sharing R1 must survive deduplication");

        // Author-requested plot is never dropped
        let req = PlannedFloat { author_requested: true, ..plain };
        assert_eq!(filter_non_duplicate_plot_tables_for(&req, raw, &mat).len(), 1);
    }

    #[test]
    fn the_card_note_is_background_and_no_shape_is_told() {
        use pc_core::draft::card::{Card, OddWord, RecordCard};
        let it = PlannedFloat { label: "fig:flow".into(), ..Default::default() };
        let card = Card { label: "fig:flow".into(), reading: "zorp stages".into(), ..Default::default() };
        let odd = vec![OddWord { word: "wug".into(), instead: "model".into(), why: String::new() }];
        let sess = Session { record_card: Some(RecordCard { cards: vec![card], odd, confirmed: true, ..Default::default() }), ..Default::default() };
        let d = flow_description("Two starts are compared.", "Study design.", &it, &sess, "Methods.");
        assert!(d.contains("may contain: wug"), "{d}");
        assert!(d.contains("Background on the content only") && d.contains("zorp stages"), "{d}");
        assert!(!d.contains("this section alone decides") && !d.contains("lane="), "{d}");
    }

    #[test]
    fn flow_description_keeps_full_methods_architecture_beyond_5000_chars() {
        let it = PlannedFloat { label: "fig:flow".into(), ..Default::default() };
        let sess = Session::default();
        // A full journal Methods section (~1,500–2,000 words = 10,000–14,000 chars) often names
        // model architectures past char 5,000; flow_description must not truncate them away.
        let long_methods = format!("{}\nModels and Training: ConvNeXt-Tiny backbone.\n", "Data cohort setup. ".repeat(500));
        assert!(long_methods.len() > 9500);
        let d = flow_description("Compare pretraining.", "Workflow.", &it, &sess, &long_methods);
        assert!(d.contains("ConvNeXt-Tiny"), "architecture beyond char 5000/9000 must survive into flow prompt");
    }

    #[test]
    fn five_step_flow_brief_carries_ratio_modules_arrangement_and_block_rules() {
        use pc_core::draft::card::{OddWord, RecordCard};
        let it = PlannedFloat { label: "fig:flow".into(), ..Default::default() };
        let sess = Session {
            record_card: Some(RecordCard {
                odd: vec![OddWord { word: "wug".into(), instead: "model".into(), why: String::new() }],
                confirmed: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut list = flow_list::tests::two_starts();
        list.focus = "聚焦內科到外傷跨領域適應與雙層驗證".into();
        list.ratio = "2:1".into();
        list.arrangement = "left-to-right".into();
        list.modules = vec![
            flow_list::FlowModule { id: "a".into(), title: "a. Cross-Domain Adaptation".into(), role: "緊湊呈現起始權重並聚焦單一外傷微調主線".into() },
            flow_list::FlowModule { id: "b".into(), title: "b. Two-Level Evaluation".into(), role: "內部時間外推測試與外部內科驗證".into() },
        ];
        let brief = build_five_step_flow_brief("Two starts are compared.", "Study workflow.", &it, &sess, "Methods.", &list);
        assert!(brief.contains("2:1 landscape"), "step 1 ratio missing: {brief}");
        assert!(brief.contains("2 (at most 3) distinct top-level `panel` modules"), "step 2 panel count missing: {brief}");
        assert!(brief.contains("arrange a b"), "step 3 arrangement missing: {brief}");
        assert!(brief.contains("a. Cross-Domain Adaptation") && brief.contains("b. Two-Level Evaluation"), "step 4 confirmed modules missing: {brief}");
        assert!(brief.contains("NEVER duplicate an identical pipeline") && brief.contains("Minimize cross-panel connectors"), "universal anti-duplication/overlap rules missing: {brief}");
        assert!(brief.contains("exact 2:1 wide landscape frame") && brief.contains("harmonious academic colour") && brief.contains("trained/frozen weights"), "2:1 ratio, colour, and trained-weight semantics missing: {brief}");
        assert!(brief.contains("concrete NOUN") && brief.contains("dash=dash"), "step 5 block/edge rules missing: {brief}");
        assert!(brief.contains("Web photos (n = 90)") && brief.contains("Zorp") && brief.contains("AUROC"), "confirmed facts missing: {brief}");
        assert!(brief.contains("may contain: wug"), "barred lab words missing: {brief}");
        let q = list.question();
        assert!(q.contains("版面設計（五步驟）") && q.contains("比例：2:1｜排列：左右並排") && q.contains("a. Cross-Domain Adaptation"), "confirmation question must show 5-step plan: {q}");
    }

    #[test]
    fn a_confirmed_list_is_drawn_landscape_without_a_model() {
        use flow_list::tests::{one_method, three_methods, two_starts};
        // two starting points, each from its own data, then one set both learn from
        let mut both = two_starts();
        both.training.push(flow_list::Training { images: "Street photos".into(), count: String::new(), into: vec![flow_list::Step { model: "b".into(), action: "pretraining".into() }] });
        for (name, list) in [("both", both), ("two", two_starts()), ("one", one_method()), ("three", three_methods())] {
            let ((spec, fig, pt), issues) = draw_flow(&lore_flow::web::Flow::bare(), None, &list, 500.0).unwrap();
            assert_eq!(spec.page.as_ref().unwrap().ratio, [2, 1]);
            assert_eq!(spec.frame, Some([500.0, 250.0]));
            println!("{name}: {pt:.2} pt\n{}", spec.dsl);
            assert!(pt >= lore_flow::fit::LANDSCAPE_MIN_PT, "{name}: {pt} {}", list.dsl(&[]));
            // the object contracts hold as drawn, so the save does not refuse it
            assert!(issues.is_empty(), "{name}: {issues:?}");
            drawn_by_the_rules(name, &spec, &fig);
        }
    }

    /// The placing rules, read off the drawing itself.
    fn drawn_by_the_rules(name: &str, spec: &lore_flow::figure::FlowSpec, fig: &lore_flow::Figure) {
        let g = lore_flow::dsl::parse_with(&spec.dsl, &[]).unwrap();
        let (at, routes) = (&fig.layout.nodes, &fig.routes);
        let col = |i: usize| g.nodes[i].num("col").unwrap() as usize;
        let ix = |id: &str| g.node_index(id).unwrap();
        // left to right is inference: the test column holds test data only, and it is the first
        let first = (0..at.len()).filter(|&i| col(i) == 0).map(|i| at[i].art.right()).fold(0.0, f64::max);
        assert!((0..at.len()).filter(|&i| col(i) > 0).all(|i| at[i].art.x > first), "{name}");
        // no block lies on another
        for i in 0..at.len() {
            assert!((i + 1..at.len()).all(|j| !at[i].rect.overlaps(&at[j].rect)), "{name}: {}", g.nodes[i].id);
        }
        let mut shared_trunks = 0;
        for r in routes {
            let e = &g.edges[r.edge];
            let (a, b) = (ix(&e.from), ix(&e.to));
            // up and down is training: a straight dashed line to the neighbour
            if e.dash.is_some() && at[a].art.cy() != at[b].art.cy() && (at[a].art.cx() - at[b].art.cx()).abs() < at[b].art.w / 2.0 {
                // (three models and one shared set: the farthest is reached round the side)
                assert!(r.points.len() == 2 || name == "three", "{name}: {} -> {}", e.from, e.to);
                assert!(r.points.len() > 2 || r.points[0].0 == r.points[1].0);
            }
            assert!(!(e.dash.is_some() && r.to_side == lore_flow::route::Side::Left), "{name}: training never enters from the left");
            // the arrowhead reaches its block (a model's slanting side included)
            let end = r.points.last().unwrap();
            let near = at[b].art.inflate(1.0);
            assert!(end.0 >= near.x && end.0 <= near.right() && end.1 >= near.y && end.1 <= near.bottom(), "{name}: {} -> {}", e.from, e.to);
            shared_trunks += usize::from(e.label == "comparing");
            // no line runs through a block that is not one of its ends
            for (i, n) in at.iter().enumerate().filter(|(i, _)| *i != a && *i != b) {
                let b = n.art.inflate(-0.5);
                for w in r.points.windows(2) {
                    let (x0, x1, y0, y1) = (w[0].0.min(w[1].0), w[0].0.max(w[1].0), w[0].1.min(w[1].1), w[0].1.max(w[1].1));
                    assert!(x1 < b.x || x0 > b.right() || y1 < b.y || y0 > b.bottom(), "{name}: {} -> {} through {}", e.from, e.to, g.nodes[i].id);
                }
            }
        }
        // each action is written once on the shared part, and no word touches a block, a line or the edge
        let said: Vec<(&String, &[f64; 4])> = fig.layout.edge_labels.iter().collect();
        let once = |word: &str| routes.iter().filter(|r| g.edges[r.edge].label == word).filter(|r| fig.layout.said.as_ref().unwrap().contains_key(&r.edge)).count();
        assert_eq!(once("inference"), g.nodes.iter().filter(|n| n.id.starts_with('e')).count(), "{name}");
        assert_eq!(once("comparing"), g.nodes.iter().filter(|n| n.id.starts_with('r')).count().min(shared_trunks), "{name}");
        let frame = spec.frame_rect();
        for (key, [x, y, w, h]) in &said {
            assert!(*x >= 0.0 && *y >= 0.0 && x + w <= frame.w && y + h <= frame.h, "{name}: {key} leaves the page");
            let clear = |x0: f64, x1: f64, y0: f64, y1: f64| x1 < *x + 0.6 || x0 > x + w - 0.6 || y1 < *y + 0.6 || y0 > y + h - 0.6;
            for (other, [ox, oy, ow, oh]) in said.iter().filter(|o| o.0 != *key) {
                assert!(clear(*ox, ox + ow, *oy, oy + oh), "{name}: {key} on the words of {other}");
            }
            for (i, n) in at.iter().enumerate() {
                assert!(clear(n.art.x, n.art.right(), n.art.y, n.art.bottom()), "{name}: {key} on {}", g.nodes[i].id);
            }
            for r in routes {
                for s in r.points.windows(2) {
                    assert!(clear(s[0].0.min(s[1].0), s[0].0.max(s[1].0), s[0].1.min(s[1].1), s[0].1.max(s[1].1)), "{name}: {key} on a line of {}", g.edges[r.edge].from);
                }
            }
        }
    }

    #[test]
    fn the_authors_preferences_and_figures_reach_the_list_call() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("examples")).unwrap();
        std::fs::write(d.path().join("assist.md"), "Keep sample sizes.").unwrap();
        std::fs::write(d.path().join("examples/a.json"), r#"{"description":"A blorp study.","dsl":"fig a\nx: box \"X\""}"#).unwrap();
        let habits = flow_habits(&lore_flow::web::Flow::bare().with_dir(d.path().into()), "material");
        assert!(habits.contains("Keep sample sizes.") && habits.contains("A blorp study.") && habits.contains("take no content"), "{habits}");
    }

    // ── v17 17.3: behaviour that must survive the table loop ────

    // ── a plot drawn by an older renderer ────────────────

    fn pdf(word: &str) -> Vec<u8> {
        format!("%PDF-1.4 {word}{}", " ".repeat(300)).into_bytes()
    }

    fn draws(spec: &lore_plot::Spec, _: &Value, figs: &Path, stem: &str) -> Result<String, String> {
        // it runs off the test's thread: what it drew is noted beside the figure
        let mut drawn = std::fs::read_to_string(figs.join("drawn.log")).unwrap_or_default();
        drawn.push_str(&format!("{}\n", spec.to_json().replace('\n', " ")));
        std::fs::write(figs.join("drawn.log"), drawn).unwrap();
        std::fs::write(figs.join(format!("{stem}.pdf")), pdf("new")).unwrap();
        std::fs::write(figs.join(format!("{stem}.plot.json")), spec.to_json()).unwrap();
        Ok(format!("{stem}.pdf"))
    }

    fn fails(_: &lore_plot::Spec, _: &Value, _: &Path, _: &str) -> Result<String, String> {
        Err("Chrome 沒有畫出圖".into())
    }

    /// A figure drawn earlier, with the author's own bar width, and no renderer on record.
    fn kept_plot() -> (tempfile::TempDir, BTreeMap<String, lore_plot::Table>, PlannedFloat) {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("figures")).unwrap();
        let spec = serde_json::json!({"lore_plot": 1, "style": "clean", "set": {"bars.max_mm": 7},
            "data": {"R1": {"columns": ["model", "score"], "rows": [["Zorp", 0.5], ["Wug", 0.6], ["Blicket", 0.7], ["Dax", 0.8]]}},
            "panels": [{"type": "bar", "data": "R1", "x": "model", "series": [{"y": "score"}]}]});
        let spec = lore_plot::Spec::from_value(spec).unwrap();
        std::fs::write(d.path().join("figures/zorp.pdf"), pdf("old")).unwrap();
        std::fs::write(d.path().join("figures/zorp.plot.json"), spec.to_json()).unwrap();
        (d, spec.data.clone(), PlannedFloat { label: "fig:zorp".into(), ..Default::default() })
    }

    #[tokio::test]
    async fn renderer_upgrade_redraws_without_model() {
        DRAW.set(Some(draws));
        let (d, tables, it) = kept_plot();
        let s = shared("{}");
        for _ in 0..2 {
            let out = generate_plot_pdf(&s, &Default::default(), d.path(), &tables, &it, "Scores.", "zorp").await;
            assert!(matches!(&out, Ok(Plot::Ready(file, _)) if file == "figures/zorp.pdf"), "{out:?}");
        }
        // drawn once, then it is the current renderer's
        let drawn: Vec<String> = std::fs::read_to_string(d.path().join("figures/drawn.log")).unwrap().lines().map(str::to_string).collect();
        assert_eq!(drawn.len(), 1, "{drawn:?}");
        let spec = lore_plot::Spec::from_json(&drawn[0]).unwrap();
        assert_eq!((spec.set["bars.max_mm"].as_i64(), spec.set["_renderer"].as_str()), (Some(7), Some(PLOT_RENDERER)), "{:?}", spec.set);
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty(), "no model");
    }

    #[tokio::test]
    async fn a_plot_that_cannot_be_redrawn_keeps_its_file() {
        DRAW.set(Some(fails));
        let (d, tables, it) = kept_plot();
        // the data is the same, the renderer is not on record
        let s = shared("{}");
        let left = |out: Result<Plot, String>| match out {
            Ok(Plot::Left(why)) => why,
            other => panic!("{other:?}"),
        };
        let why = left(generate_plot_pdf(&s, &Default::default(), d.path(), &tables, &it, "Scores.", "zorp").await);
        assert!(why.starts_with("fig:zorp") && why.contains("Chrome"), "{why}");
        std::fs::remove_file(d.path().join("figures/zorp.plot.json")).unwrap();
        left(generate_plot_pdf(&s, &Default::default(), d.path(), &tables, &it, "Scores.", "zorp").await);
        assert_eq!(std::fs::read(d.path().join("figures/zorp.pdf")).unwrap(), pdf("old"));
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty(), "never a new proposal");
    }

    #[tokio::test]
    async fn a_placed_figure_of_an_old_renderer_is_redrawn() {
        DRAW.set(Some(draws));
        let (d, _, _) = kept_plot();
        // drawn by the paper (its evidence is on record), and one the author drew by hand
        let own = d.path().join("figures/zorp.plot.json");
        let mut spec = lore_plot::Spec::from_json(&std::fs::read_to_string(&own).unwrap()).unwrap();
        spec.set.insert("_evidence_hash".into(), serde_json::json!("earlier"));
        std::fs::write(&own, spec.to_json()).unwrap();
        spec.set.remove("_evidence_hash");
        std::fs::write(d.path().join("figures/wug.plot.json"), spec.to_json()).unwrap();
        std::fs::write(d.path().join("figures/wug.pdf"), pdf("old")).unwrap();
        std::fs::write(d.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        std::fs::create_dir_all(d.path().join("sections")).unwrap();
        let text = format!(
            "\\section{{Results}}\n\n{}\n\n{}\n",
            lore_plot::figure::figure_block("figures/zorp.pdf", "The caption the author rewrote.", "fig:zorp", false),
            lore_plot::figure::figure_block("figures/wug.pdf", "By hand.", "fig:wug", false),
        );
        std::fs::write(d.path().join("sections/results.tex"), &text).unwrap();
        let s = shared("{}");
        for _ in 0..2 {
            let report = materialize_figures_in(&s, d.path(), None, &Default::default(), &d.path().join("draft"), None, &Default::default()).await;
            assert!(report.errors.is_empty() && report.warnings.is_empty(), "{report:?}");
        }
        let drawn: Vec<String> = std::fs::read_to_string(d.path().join("figures/drawn.log")).unwrap().lines().map(str::to_string).collect();
        assert_eq!(drawn.len(), 1, "only the paper's own, and once: {drawn:?}");
        let spec = lore_plot::Spec::from_json(&drawn[0]).unwrap();
        assert_eq!((spec.set["bars.max_mm"].as_i64(), spec.set["_renderer"].as_str()), (Some(7), Some(PLOT_RENDERER)), "{:?}", spec.set);
        assert_eq!(std::fs::read(d.path().join("figures/zorp.pdf")).unwrap(), pdf("new"));
        assert_eq!(std::fs::read(d.path().join("figures/wug.pdf")).unwrap(), pdf("old"));
        assert_eq!(std::fs::read_to_string(d.path().join("sections/results.tex")).unwrap(), text, "the text is not touched");
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty(), "no model");

        DRAW.set(Some(fails));
        let mut spec = lore_plot::Spec::from_json(&std::fs::read_to_string(&own).unwrap()).unwrap();
        spec.set.remove("_renderer");
        std::fs::write(&own, spec.to_json()).unwrap();
        let report = materialize_figures_in(&s, d.path(), None, &Default::default(), &d.path().join("draft"), None, &Default::default()).await;
        assert!(report.warnings.iter().any(|w| w.starts_with("zorp") && w.contains("Chrome")), "{report:?}");
        assert_eq!(std::fs::read(d.path().join("figures/zorp.pdf")).unwrap(), pdf("new"));
    }

    /// Server state whose model calls are answered by `mock`: no config, profile, key or network.
    pub(in crate::draft) fn shared(mock: &str) -> Shared {
        let mut llm = crate::llm::Llm::new(crate::models::catalog(), crate::llm::Llm::task_table(None).unwrap(), None, crate::models::layout(), Default::default(), None);
        llm.mock = Some(std::sync::Arc::new(crate::llm::Scripted::parse(mock).unwrap()));
        std::sync::Arc::new(crate::AppState {
            loaded: tokio::sync::RwLock::new(crate::Loaded { profile: None, issues: vec![], error: None, path: PathBuf::new(), workspace: None, demo: false }),
            llm: std::sync::Arc::new(llm),
            models: std::sync::Arc::new(crate::models::Manager::with_runtime(None)),
            paths: crate::Paths::from_repo(),
            soft_cache: Default::default(),
            template_cache: Default::default(),
            venue_summary_cache: Default::default(),
            cancel_tokens: Default::default(),
        })
    }

    pub(in crate::draft) fn asked(s: &Shared, task: &str) -> Vec<String> {
        let mock = s.llm.mock.as_ref().unwrap();
        mock.asked.lock().unwrap().iter().filter(|x| x.0 == task).map(|x| x.1.clone()).collect()
    }

    /// A paper whose Methods cite every planned flow figure; the session is saved in its draft folder.
    fn flow_paper(labels: &[&str]) -> (tempfile::TempDir, PathBuf, Session) {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sections")).unwrap();
        std::fs::write(d.path().join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/methods}\n\\end{document}\n").unwrap();
        let cites: String = labels.iter().map(|l| format!(" The design is in Fig.~\\ref{{{l}}}.")).collect();
        std::fs::write(d.path().join("sections/methods.tex"), format!("\\section{{Methods}}\nTwo starts are compared.{cites}\n")).unwrap();
        let items = labels.iter().map(|l| PlannedFloat { id: l.to_string(), kind: "figure".into(), label: l.to_string(), tool: "flow".into(), caption: "Study design of the two compared starts.".into(), status: Status::Kept, ..Default::default() }).collect();
        let sess = Session { figures: Some(FigurePlan { items, ..Default::default() }), ..Default::default() };
        let draft_dir = d.path().join("draft");
        sess.save_in(&draft_dir).unwrap();
        (d, draft_dir, sess)
    }

    fn listed(dir: &Path, draft_dir: &Path, sess: &Session, label: &str, list: flow_list::FlowList, confirmed: bool) {
        let from = flow_made_from(dir, draft_dir, sess);
        flow_list::store(draft_dir, label, flow_list::Stored { list, confirmed, from, ..Default::default() }).unwrap();
    }

    fn methods_of(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("sections/methods.tex")).unwrap()
    }

    #[tokio::test]
    async fn preserves_unconfirmed_flow_placeholder() {
        let (d, draft_dir, sess) = flow_paper(&["fig:flow"]);
        listed(d.path(), &draft_dir, &sess, "fig:flow", flow_list::tests::two_starts(), false);
        let s = shared("{}");
        let report = materialize_figures_in(&s, d.path(), None, &sess, &draft_dir, None, &Default::default()).await;
        assert!(report.figures_built.is_empty() && report.errors.is_empty(), "{report:?}");
        assert_eq!(report.placeholders_kept, ["fig:flow"]);
        assert!(report.warnings.iter().any(|w| w.contains("fig:flow") && w.contains("確認清單")), "{report:?}");
        assert!(!d.path().join("figures/flow.pdf").exists());
        assert_eq!(methods_of(d.path()).matches("\\label{fig:flow}").count(), 1);
        let kept = Session::load_in(&draft_dir).unwrap();
        assert!(flow_list::asking(kept.skeleton.as_ref().unwrap(), "fig:flow"), "the question is asked");
        assert!(!flow_list::stored(&draft_dir, "fig:flow").unwrap().confirmed);
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty(), "a stored list is not drafted again");
    }

    #[tokio::test]
    async fn preserves_existing_author_flow_pdf() {
        let authored = format!("%PDF-1.4\n% drawn by hand\n{}\n", "x".repeat(400));
        // no list was made for it, or the list it was drawn from is as it was
        for list_made in [false, true] {
            let (d, draft_dir, sess) = flow_paper(&["fig:flow"]);
            std::fs::create_dir_all(d.path().join("figures")).unwrap();
            std::fs::write(d.path().join("figures/flow.pdf"), &authored).unwrap();
            if list_made {
                listed(d.path(), &draft_dir, &sess, "fig:flow", flow_list::tests::two_starts(), true);
                flow_list::mark_drawn(&draft_dir, "fig:flow").unwrap();
            }
            let s = shared("{}");
            let report = materialize_figures_in(&s, d.path(), None, &sess, &draft_dir, None, &Default::default()).await;
            assert_eq!(report.figures_built, ["fig:flow"], "{report:?}");
            assert_eq!(std::fs::read_to_string(d.path().join("figures/flow.pdf")).unwrap(), authored);
            assert!(!d.path().join("figures/flow.flow.json").exists());
            let m = methods_of(d.path());
            assert!(m.contains("figures/flow.pdf") && m.contains("\\label{fig:flow}"), "{m}");
            assert_eq!(m.contains("\\begin{figure*}"), list_made, "only a listed workflow spans both columns: {m}");
        }
    }

    #[tokio::test]
    async fn preserves_flow_only_materialization() {
        let (d, draft_dir, mut sess) = flow_paper(&["fig:flow", "fig:other"]);
        sess.figures.as_mut().unwrap().items.push(PlannedFloat { id: "T1".into(), kind: "table".into(), label: "tab:x".into(), tool: "table".into(), status: Status::Kept, ..Default::default() });
        let mut text = methods_of(d.path());
        text.push_str("\nTable~\\ref{tab:x} lists them.\n");
        std::fs::write(d.path().join("sections/methods.tex"), text).unwrap();
        for label in ["fig:flow", "fig:other"] {
            listed(d.path(), &draft_dir, &sess, label, flow_list::tests::two_starts(), true);
        }
        let s = shared("{}");
        let report = materialize_figures_in(&s, d.path(), None, &sess, &draft_dir, Some("fig:flow"), &Default::default()).await;
        assert_eq!((report.figures_built.clone(), report.tables_built.len(), report.placeholders_kept.len()), (vec!["fig:flow".to_string()], 0, 0), "{report:?}");
        assert!(d.path().join("figures/flow.pdf").is_file() && !d.path().join("figures/other.pdf").exists());
        let m = methods_of(d.path());
        assert!(m.contains("\\label{fig:flow}") && !m.contains("\\label{fig:other}") && !m.contains("\\label{tab:x}"), "{m}");
        assert!(flow_list::stored(&draft_dir, "fig:flow").unwrap().drawn && !flow_list::stored(&draft_dir, "fig:other").unwrap().drawn);
    }

    /// Long names: the figure still draws, with its smallest text under the floor.
    fn crowded() -> flow_list::FlowList {
        let mut list = flow_list::tests::three_methods();
        for (i, m) in list.models.iter_mut().enumerate() {
            m.prediction = format!("Extraordinarily Uncharacteristically Overcomplicated{i}");
        }
        for t in &mut list.training {
            t.images = format!("Internationalization Counterrevolutionary {}", t.images);
        }
        list.metrics[0].reference = "incomprehensibilities counterrevolutionaries disproportionately".into();
        list
    }

    #[tokio::test]
    async fn preserves_flow_layout_warnings() {
        let (d, draft_dir, sess) = flow_paper(&["fig:flow"]);
        listed(d.path(), &draft_dir, &sess, "fig:flow", crowded(), true);
        let report = materialize_figures_in(&shared("{}"), d.path(), None, &sess, &draft_dir, None, &Default::default()).await;
        assert_eq!(report.figures_built, ["fig:flow"], "{report:?}");
        assert!(report.warnings.iter().any(|w| w.starts_with("fig:flow · ") && w.contains("流程圖最小字只有")), "{report:?}");
    }

    fn list_json(list: &flow_list::FlowList) -> Value {
        serde_json::to_value(list).unwrap()
    }

    /// The list of `two_starts` with every architecture named in the Methods, `extra` on its images.
    fn replied(extra: &str) -> flow_list::FlowList {
        let mut list = flow_list::tests::two_starts();
        if !extra.is_empty() {
            list.training.iter_mut().for_each(|t| t.images = format!("{extra} {}", t.images));
        }
        list
    }

    async fn drafted(mock: Value) -> (Shared, flow_list::Stored, tempfile::TempDir) {
        let (d, draft_dir, mut sess) = flow_paper(&["fig:flow"]);
        sess.takeaway = "Zorp and Wug are compared.".into();
        let s = shared(&mock.to_string());
        let it = collect_planned_floats(&sess).remove(0);
        let stored = draft_flow_list(&s, d.path(), &draft_dir, None, &sess, &it, "Zorp Wug Fep", None).await.unwrap();
        assert!(!d.path().join("figures").exists(), "a trial drawing writes nothing");
        assert!(!stored.confirmed && !stored.drawn);
        (s, stored, d)
    }

    #[tokio::test]
    async fn preserves_preconfirmation_trial_render() {
        let fine = serde_json::json!({ "odd": [] });
        let (s, stored, _d) = drafted(serde_json::json!({ "pc-draft-flow-list": [list_json(&replied(""))], "pc-odd-words": [fine.clone()] })).await;
        assert!(stored.note.is_empty(), "{}", stored.note);
        assert_eq!(asked(&s, flow_list::TASK).len(), 1);
        let (s, stored, _d) = drafted(serde_json::json!({ "pc-draft-flow-list": [list_json(&crowded_reply())], "pc-odd-words": [fine] })).await;
        assert!(stored.note.contains("最小字只有") && stored.note.contains("低於 7 pt"), "{}", stored.note);
        let prompts = asked(&s, flow_list::TASK);
        assert_eq!(prompts.len(), 2);
        assert!(prompts[1].contains("Printed two columns wide"), "{}", prompts[1]);
    }

    /// A reply the rules accept (three words a name) that is too small to print.
    fn crowded_reply() -> flow_list::FlowList {
        let mut list = crowded();
        for t in &mut list.training {
            t.images = t.images.split(' ').take(3).collect::<Vec<_>>().join(" ");
        }
        list
    }

    #[tokio::test]
    async fn preserves_nonworsening_flow_retry() {
        let fine = serde_json::json!({ "odd": [] });
        let big = crowded_reply();
        let mut worse = big.clone();
        worse.models.iter_mut().for_each(|m| m.prediction = format!("{}incomprehensibilities{}", m.prediction, m.id));
        worse.tests.iter_mut().for_each(|t| t.images = format!("Disproportionately Incomprehensibilities {}", t.id));
        let smallest = |l: &flow_list::FlowList| draw_flow(&lore_flow::web::Flow::bare(), None, l, 345.0).unwrap().0.2;
        assert!(smallest(&worse) < smallest(&big) && smallest(&big) < lore_flow::fit::LANDSCAPE_MIN_PT, "{} {}", smallest(&worse), smallest(&big));
        let two = |a: &flow_list::FlowList, b: &flow_list::FlowList| serde_json::json!({ "pc-draft-flow-list": [list_json(a), list_json(b)], "pc-odd-words": [fine.clone()] });
        let (_, stored, _d) = drafted(two(&big, &worse)).await;
        assert_eq!(stored.list, big, "a retry that prints smaller is dropped");
        let better = replied("");
        let (_, stored, _d) = drafted(two(&big, &better)).await;
        assert_eq!(stored.list, better);
    }

    #[test]
    fn preserves_selected_flow_context() {
        use pc_core::draft::card::{Card, RecordCard};
        let card = |label: &str, reading: &str| Card { label: label.into(), reading: reading.into(), ..Default::default() };
        let cards = vec![card("fig:flow", "zorp first"), card("fig:other", "blorp second")];
        let sess = Session { record_card: Some(RecordCard { cards, confirmed: true, ..Default::default() }), record_summary: "Whole study summary.".into(), ..Default::default() };
        let it = PlannedFloat { label: "fig:flow".into(), supports: "Shows the two starts.".into(), ..Default::default() };
        let d = flow_description("Starts differ.", "Study design.", &it, &sess, "Methods text.");
        assert!(d.contains("Figure caption: Study design.") && d.contains("Purpose: Shows the two starts."), "{d}");
        assert!(d.contains("zorp first") && !d.contains("blorp second"), "{d}");
        // the summary stands in only when the paper has no methods
        assert!(!d.contains("Whole study summary."), "{d}");
        assert!(flow_description("", "Study design.", &it, &sess, "").contains("Whole study summary."));
    }

    #[test]
    fn preserves_macaron_theme_fallback() {
        let list = flow_list::tests::two_starts();
        let ((spec, ..), _) = draw_flow(&lore_flow::web::Flow::bare(), None, &list, 500.0).unwrap();
        assert_eq!(spec.theme, "");
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("themes")).unwrap();
        let theme = lore_flow::theme::CLASSIC_BW.replacen("id = \"classic-bw\"", "id = \"lore-macaron\"", 1);
        std::fs::write(d.path().join("themes/lore-macaron.toml"), theme).unwrap();
        let ((spec, ..), _) = draw_flow(&lore_flow::web::Flow::bare().with_dir(d.path().into()), None, &list, 500.0).unwrap();
        assert_eq!(spec.theme, "lore-macaron");
    }

    #[test]
    fn preserves_flow_hash_inputs() {
        use pc_core::draft::card::{Card, Entry, RecordCard};
        let (d, draft_dir, mut sess) = flow_paper(&["fig:flow"]);
        sess.record_card = Some(RecordCard {
            entries: vec![Entry { kind: "method".into(), text: "Two starts were compared.".into(), ..Default::default() }],
            cards: vec![Card { label: "fig:flow".into(), kind: "figure".into(), ..Default::default() }],
            confirmed: true,
            ..Default::default()
        });
        sess.takeaway = "Start matters.".into();
        let meta = |kv: &str| pc_core::meta::write_meta(d.path(), &pc_core::meta::PaperMeta { key_value: kv.into(), ..Default::default() }).unwrap();
        meta("Starts differ.");
        let base = flow_made_from(d.path(), &draft_dir, &sess);
        let methods = methods_of(d.path());
        let write = |t: &str| std::fs::write(d.path().join("sections/methods.tex"), t).unwrap();
        // placing a float in the methods asks nothing again
        write(&format!("{methods}\n\\begin{{figure}}[t]\n\\caption{{Study design.}}\\label{{fig:flow}}\n\\end{{figure}}\n"));
        assert_eq!(flow_made_from(d.path(), &draft_dir, &sess), base);
        write(&format!("{methods}\nA third start was added.\n"));
        assert_ne!(flow_made_from(d.path(), &draft_dir, &sess), base, "methods");
        write(&methods);
        meta("Starts agree.");
        assert_ne!(flow_made_from(d.path(), &draft_dir, &sess), base, "key value");
        meta("Starts differ.");
        let mut other = sess.clone();
        other.takeaway = "Start does not matter.".into();
        assert_ne!(flow_made_from(d.path(), &draft_dir, &other), base, "take home");
        let mut other = sess.clone();
        other.record_card.as_mut().unwrap().entries[0].text = "Three starts were compared.".into();
        assert_ne!(flow_made_from(d.path(), &draft_dir, &other), base, "card");
        assert_eq!(flow_made_from(d.path(), &draft_dir, &sess), base);
    }

    #[test]
    fn preserves_sparse_plot_data_rejection() {
        let plot = |rows: &[[&str; 2]]| {
            let t = ResultTable { id: "R1".into(), columns: vec!["Group".into(), "Value".into()], rows: rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect(), ..Default::default() };
            let item = PlannedFloat { label: "fig:result".into(), kind: "figure".into(), tool: "plot".into(), evidence: vec!["R1".into()], ..Default::default() };
            let mut sess = Session { tables: vec![t], figures: Some(FigurePlan { items: vec![item], ..Default::default() }), ..Default::default() };
            review_plots(&mut sess);
            sess.figures.unwrap().items.remove(0).plot_review
        };
        assert!(plot(&[["A", "1"], ["B", "—"]]).is_some(), "one observation");
        assert!(plot(&[["A", "1"], ["B", "2"]]).is_some(), "a single short series");
        assert!(plot(&[["A", "1"], ["B", "2"], ["C", "3"], ["D", "4"]]).is_none());
    }

    /// Too many wide columns for an upright page.
    fn wide_grid() -> Vec<Vec<String>> {
        let row = |cell: &dyn Fn(usize) -> String| (0..12).map(cell).collect::<Vec<_>>();
        vec![row(&|c| format!("Unabbreviatedmeasurement{c}")), row(&|c| format!("123456.789{c}")), row(&|c| format!("987654.321{c}"))]
    }

    #[tokio::test]
    async fn preserves_rotation_detection() {
        use pc_core::draft::card::{Card, RecordCard};
        assert!(rotated_note("tab:a", "\\begin{sidewaystable}x\\end{sidewaystable}").is_some_and(|w| w.starts_with("tab:a · ") && w.contains("橫向")));
        assert!(rotated_note("tab:a", "\\begin{table}x\\end{table}").is_none());
        let d = tmp_paper("rotation");
        std::fs::write(d.join("sections/results.tex"), "\\section{Results}\nTable~\\ref{tab:wide} shows it.\n").unwrap();
        let mut rc = RecordCard { cards: vec![Card { label: "tab:wide".into(), kind: "table".into(), caption: "Twelve measurements".into(), grid: wide_grid(), ..Default::default() }], confirmed: true, ..Default::default() };
        rc.grids.insert("tab:wide".into(), wide_grid());
        let item = PlannedFloat { id: "T1".into(), kind: "table".into(), label: "tab:wide".into(), tool: "table".into(), status: Status::Kept, ..Default::default() };
        let sess = Session { record_card: Some(rc), figures: Some(FigurePlan { items: vec![item], ..Default::default() }), ..Default::default() };
        // the background job says so too, from the decision its own layouts gave
        crate::draft::table_loop::tests::stand_ins(|_| (500.0, 100.0));
        std::fs::create_dir_all(d.join("draft")).unwrap();
        sess.save_in(&d.join("draft")).unwrap();
        let c = crate::draft::Ctx { dir: d.clone(), draft_dir: d.join("draft"), scope: pc_core::draft::session::DraftScope::Paper, ws: d.clone(), key_value: String::new() };
        let decisions = crate::draft::table_loop::prepare_tables(&shared("{}"), &c, &sess, &["tab:wide".to_string()]).await.unwrap();
        let report = materialize_figures_in(&shared("{}"), &d, None, &sess, &d.join("draft"), None, &decisions).await;
        assert_eq!(report.tables_built, ["tab:wide"], "{report:?}");
        assert!(report.warnings.iter().any(|w| w.contains("tab:wide") && w.contains("橫向")), "{report:?}");
        let tex = std::fs::read_to_string(d.join("sections/results.tex")).unwrap();
        assert!(tex.contains("\\begin{sidewaystable}"), "{tex}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Letters follow the order of the notes a heading points to, whatever numbers the card gave them.
    #[tokio::test]
    async fn preserves_note_relettering() {
        let d = tmp_paper("note-letters");
        let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let grid = vec![words(&["Method", "Accuracy^3", "Recall^1", "Score^9"]), words(&["Method A", "91.0% [88.0, 93.0]", "0.89", "0.70"])];
        let mut card = Card {
            label: "tab:main".into(),
            caption: "Two measures of one method".into(),
            notes: words(&["Recall at one threshold.", "Pointed at by no heading.", "Accuracy over all cases."]),
            ..Default::default()
        };
        let tex = printed(&d, &card, &grid).await;
        // letters follow the printed reading order; a note of the whole table has none and stands once
        for want in ["Accuracy (\\%)\\textsuperscript{a}", "Recall\\textsuperscript{b}", "\\item Pointed at by no heading.", "\\item[a] Accuracy over all cases.", "\\item[b] Recall at one threshold."] {
            assert!(tex.contains(want), "missing {want}\n{tex}");
        }
        assert!(tex.matches("Pointed at by no heading.").count() == 1, "{tex}");
        // a number with no note leaves no mark
        assert!(!tex.contains("Score\\textsuperscript") && !tex.contains("\\textsuperscript{c}"), "{tex}");

        // the level of the intervals goes over their values, never in front of an unrelated note
        card.measure = Measure { interval: "95% CI".into(), ..Default::default() };
        let tex = printed(&d, &card, &grid).await;
        for want in ["91.0 (88.0--93.0)", "Accuracy (\\%, 95\\% CI)\\textsuperscript{a}", "\\item Pointed at by no heading.", "\\item[a] Accuracy over all cases.", "Recall\\textsuperscript{b}"] {
            assert!(tex.contains(want), "missing {want}\n{tex}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A note that says the values are percentages lets the signs go, with nothing added.
    #[tokio::test]
    async fn preserves_percent_statement_drops_signs() {
        let d = tmp_paper("percent-said");
        let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let grid = vec![words(&["Method", "Sensitivity^1"]), words(&["Method A", "91.0% [88.0, 93.0]"])];
        for note in ["Sensitivity, %.", "Percentage (95% CI), patient level bootstrap."] {
            let card = Card { label: "tab:main".into(), caption: "One measure".into(), measure: Measure { interval: "95% CI".into(), ..Default::default() }, notes: words(&[note]), ..Default::default() };
            let tex = printed(&d, &card, &grid).await;
            assert!(tex.contains("91.0 (88.0--93.0)") && !tex.contains("Values are percentages."), "{note}\n{tex}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// `95% CI` names the interval, not the unit: a column that loses its signs still says its unit.
    #[tokio::test]
    async fn confidence_level_does_not_imply_percentage_values() {
        let d = tmp_paper("percent-unsaid");
        let words = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let grid = vec![words(&["Method", "Sensitivity^1"]), words(&["Method A", "91.0% [88.0, 93.0]"])];
        for note in ["Intervals are 95% CI.", "Thresholds give 90 % sensitivity.", "Patient level bootstrap."] {
            let card = Card { label: "tab:main".into(), caption: "One measure".into(), measure: Measure { interval: "95% CI".into(), ..Default::default() }, notes: words(&[note]), ..Default::default() };
            let tex = printed(&d, &card, &grid).await;
            assert!(tex.contains("91.0 (88.0--93.0)") && !tex.contains("Values are percentages"), "{note}\n{tex}");
            assert!(tex.contains("Sensitivity (\\%)\\textsuperscript{a"), "{note}\n{tex}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[tokio::test]
    async fn preserves_printed_table_notation_gate() {
        use pc_core::draft::card::{Card, RecordCard};
        let d = tmp_paper("notation-gate");
        let mut rc = RecordCard { cards: vec![Card { label: "tab:main".into(), kind: "table".into(), caption: "Accuracy, extending Table 1".into(), ..Default::default() }], confirmed: true, ..Default::default() };
        let grid = vec![vec!["Method".to_string(), "Accuracy".to_string()], vec!["A".to_string(), "0.91".to_string()]];
        rc.cards[0].grid = grid.clone();
        rc.grids.insert("tab:main".into(), grid);
        let why = crate::draft::table_loop::tests::printed(&d, &rc, "tab:main").await.unwrap_err();
        assert!(why.starts_with("tab:main · 表格沒有通過 LaTeX 檢查"), "{why}");
        rc.cards[0].caption = "Accuracy of the two methods".into();
        assert!(crate::draft::table_loop::tests::printed(&d, &rc, "tab:main").await.is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn qualitative_grid_columns_avoid_hardcoded_proposed_gradcam_boilerplate() {
        let gradcam = PlannedFloat {
            label: "fig:cam".into(),
            title: "Qualitative Grad-CAM examples".into(),
            ..Default::default()
        };
        let (_, cols) = parse_qualitative_grid(&gradcam, "Representative Grad-CAM visualizations.");
        assert!(cols.iter().any(|c| c.ends_with("Grad-CAM")), "{cols:?}");
        assert!(cols.iter().all(|c| !c.contains("Proposed")), "{cols:?}");

        let generic = PlannedFloat {
            label: "fig:qual".into(),
            title: "Qualitative comparison".into(),
            ..Default::default()
        };
        let (_, cols) = parse_qualitative_grid(&generic, "Representative qualitative examples.");
        assert!(cols.iter().any(|c| c.ends_with("Model Output")), "{cols:?}");
        assert!(cols.iter().all(|c| !c.contains("Proposed") && !c.contains("Grad-CAM")), "{cols:?}");
    }
}
