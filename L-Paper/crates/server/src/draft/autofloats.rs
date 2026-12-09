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
    let dejargon = trimmed
        .replace("nine model arms", "nine candidate models")
        .replace("Nine model arms", "Nine candidate models")
        .replace("model arms", "candidate models")
        .replace("Model arms", "Candidate models");
    let converted = lore_notation::unicode::prose_to_latex(&normalize_ascii_punct(&dejargon));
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

    let mut scored: Vec<(usize, f64, &ResultTable)> = candidates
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

fn has_cjk(s: &str) -> bool {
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

/// Convert a [`ResultTable`] to TSV, substituting `999` for any pending/missing cell (`?`, `TBD`,
/// `pending`, `\pending...`, or covered by a waiting [`PendingItem`] `Hole`) and ensuring ASCII
/// English cells safe for `pdflatex`.
pub(crate) fn table_to_tsv_999(t: &ResultTable, pending: &[PendingItem]) -> String {
    // Replace bare `|` with ` / ` because OT1-encoded pdflatex renders raw `|` as an em-dash.
    let clean_field = |s: &str| {
        sanitize_cjk_fallback(&normalize_ascii_punct(s))
            .replace('|', " / ")
            .replace(['\t', '\r', '\n'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let ncols = t.columns.len().max(t.rows.iter().map(Vec::len).max().unwrap_or(0));
    let header: Vec<String> = (0..ncols)
        .map(|c| clean_field(t.columns.get(c).map(String::as_str).unwrap_or("")))
        .collect();
    let mut lines = vec![header.join("\t")];
    for (r, row) in t.rows.iter().enumerate() {
        let cells: Vec<String> = (0..ncols)
            .map(|c| {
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
    pc_core::table_layout::apply_layout(table, &geom, None);
}

fn wrap_wide_tabular(rendered: String, ncols: usize, total_chars: usize) -> String {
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
        let (size_cmd, pad) = if ncols >= 6 || total_chars >= 92 {
            ("\\scriptsize", "2.5pt")
        } else {
            ("\\footnotesize", "3.5pt")
        };
        return format!(
            "{}{{{size_cmd}\\setlength{{\\tabcolsep}}{{{pad}}}\n{}\n}}{}",
            &rendered[..start],
            &rendered[start..end],
            &rendered[end..]
        );
    }
    rendered
}

fn choose_table_style(dir: &Path, journal: Option<&str>) -> (&'static str, pc_core::textable::Style) {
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

/// Deterministically render a planned table from matching structured [`ResultTable`] data in
/// `sess.tables`. Returns `None` when no matching `ResultTable` exists so the caller can fall back
/// to [`pc_core::draft::figures::placeholder`].
pub(crate) fn render_planned_table(
    dir: &Path,
    journal: Option<&str>,
    sess: &Session,
    label: &str,
    caption: &str,
    evidence: &[String],
) -> Option<String> {
    let rt = match_result_table(sess, label, caption, evidence)?;
    let tsv = table_to_tsv_999(rt, &sess.pending);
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

    // Prefer the richer English caption between the FigurePlan/caller caption and rt.caption.
    let plan_cap = clean_english_latex(caption);
    let rt_cap = clean_english_latex(&rt.caption);
    let chosen_caption = match (plan_cap, rt_cap) {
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
    };

    let mut table = pc_core::textable::from_grid(&grid, &chosen_caption, label, &style);
    if style_id == "springer-nature" {
        table.caption_below = false;
        table.placement = Some("t".into());
    }
    configure_columns(&mut table, dir);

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

    // Append concise left-aligned English note (skip CJK-only notes so pdflatex never fails).
    let mut note_parts: Vec<String> = Vec::new();
    if let Some(en_note) = clean_english_latex(&rt.note) {
        let cleaned_note = en_note.replace("marked with ?", "marked with 999");
        note_parts.push(cleaned_note);
    }
    if has_pending_999 && !note_parts.iter().any(|n| n.contains("999")) {
        note_parts.push("Values marked 999 denote pending unblinded results.".into());
    }
    if !note_parts.is_empty() {
        let note_text = note_parts.join(" ");
        if style_id == "springer-nature" {
            table.after.push(format!("\\begin{{tablenotes}}[flushleft]\n\\footnotesize\\item {note_text}\n\\end{{tablenotes}}"));
        } else {
            table.after.push(format!("\\smallskip\\footnotesize\\textit{{Note:}} {note_text}"));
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
    Some(wrap_wide_tabular(rendered, ncols, total_chars))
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
/// `"+0.005 / -0.023 / +0.043; +0.008 [-0.067, +0.083]"`.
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
    let norm = t.replace(['−', '–', '—'], "-").replace(',', " , ");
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

    // Pattern 3: plain number (optionally with trailing `%` or footnote marker)
    let _ = norm;
    parse_simple_num(&norm_compact.replace(',', "")).map(|v| (v, None))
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

    let mut col_numeric_counts = vec![0usize; ncols];
    for (r, row) in t.rows.iter().enumerate() {
        let mut parsed_row = vec![None; ncols];
        for c in 0..ncols {
            if pd::cell_item(t, pending, r, c).is_some() {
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
        .filter(|&c| c != label_col && col_numeric_counts[c] > 0)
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

    // Avoid mixing incompatible units on a single y-axis (e.g. ΔAUROC rows and Ratio rows in the
    // same table): if a "Metric" column exists and mixes Ratio with Δ/AUROC, keep the Δ/AUROC rows.
    let metric_col = t.columns.iter().position(|c| c.to_ascii_lowercase().contains("metric"));
    let has_delta_rows = metric_col.is_some_and(|mc| {
        t.rows.iter().any(|row| {
            let m = row.get(mc).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            m.contains('δ') || m.contains("delta") || m.contains("auroc") || m.contains("diff") || row.get(mc).is_some_and(|s| s.contains('Δ'))
        })
    });

    let mut out_rows: Vec<Vec<Value>> = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        if numeric_cols.iter().all(|&c| parsed_rows[r][c].is_none()) {
            continue; // skip rows with zero real numeric values (e.g. unblinded rows)
        }
        if has_delta_rows
            && let Some(mc) = metric_col
            && row.get(mc).is_some_and(|s| s.to_ascii_lowercase().contains("ratio"))
        {
            continue; // never squash ΔAUROC bars by mixing a positive Ratio row onto the same linear axis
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

fn plot_tables_for(sess: &Session, it: &PlannedFloat) -> BTreeMap<String, lore_plot::Table> {
    let mut map = BTreeMap::new();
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

fn included_graphic_exists(dir: &Path, block: &str) -> bool {
    let Some(idx) = block.find("\\includegraphics") else {
        return true; // tables or non-graphic blocks have no external file requirement
    };
    let rest = &block[idx..];
    let Some(open) = rest.find('{') else { return false };
    let after = &rest[open + 1..];
    let Some(close) = after.find('}') else { return false };
    let rel = after[..close].trim();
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

fn paper_has_real_float(dir: &Path, label: &str) -> bool {
    let needle = format!("\\label{{{label}}}");
    let standin_labels: BTreeSet<String> = dfig::stand_ins(dir).into_iter().map(|s| s.label).collect();
    if standin_labels.contains(label) {
        return false;
    }
    pc_core::open::sections(dir)
        .iter()
        .any(|s| s.paragraphs.iter().any(|p| p.contains(&needle) && included_graphic_exists(dir, p)))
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

async fn generate_flow_pdf(
    s: &Shared,
    dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
    it: &PlannedFloat,
    caption: &str,
    stem: &str,
) -> Result<String, String> {
    let existing = dir.join("figures").join(format!("{stem}.pdf"));
    if is_valid_pdf(&existing) {
        return Ok(format!("figures/{stem}.pdf"));
    }

    let dir_for_mat = dir.to_path_buf();
    let method_text = tokio::task::spawn_blocking(move || crate::flow::starting_material(&dir_for_mat))
        .await
        .unwrap_or_default();

    let mut desc = format!("Figure caption: {caption}\n");
    if !it.rendering().is_empty() {
        desc += &format!("Requested visual layout: {}\n", it.rendering());
    }
    if !it.supports.trim().is_empty() {
        desc += &format!("Purpose: {}\n", it.supports.trim());
    }
    if !method_text.trim().is_empty() {
        let clip: String = method_text.chars().take(5000).collect();
        desc += &format!("\nPaper title, abstract, and methods:\n{clip}\n");
    } else if !sess.record_summary.trim().is_empty() {
        let clip: String = sess.record_summary.chars().take(4000).collect();
        desc += &format!("\nStudy summary:\n{clip}\n");
    }

    let paper_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let ws_owned = ws.map(Path::to_path_buf);
    let dir_owned = dir.to_path_buf();
    let flow = crate::flow::build_flow(crate::loreforge_home())
        .with_llm(Arc::new(AutoFlowLlm(s.llm.clone())))
        .with_notation(Arc::new(move |_doc: &str| {
            ws_owned.as_ref().map(|w| crate::notation::load(w, &dir_owned))
        }));

    let req = lore_flow::web::DraftRequest {
        description: desc,
        doc: paper_name,
        page: Some(lore_flow::figure::PageSpec {
            // Match single-column journal textwidth (~372pt in JIIM/Springer) with a compact 2:1
            // aspect ratio so text stays legible after LaTeX scaling without excess vertical sky.
            width_pt: 372.0,
            ratio: [2, 1],
            arrangement: String::new(),
        }),
        ..Default::default()
    };

    let drafted = lore_flow::web::draft(&flow, &req)
        .await
        .map_err(|(_, msg)| format!("lore-flow draft 失敗：{msg}"))?;
    let spec = lore_flow::figure::FlowSpec::from_value(drafted["spec"].clone())
        .map_err(|e| format!("FlowSpec 無法解析：{e}"))?;

    let cat = flow.catalogue_arc();
    let dir_save = dir.to_path_buf();
    let ws_save = ws.map(Path::to_path_buf);
    let stem_save = stem.to_string();
    let saved = tokio::task::spawn_blocking(move || -> Result<crate::flow::Saved, String> {
        let notation = ws_save.as_ref().map(|w| crate::notation::load(w, &dir_save));
        let (fig, _) = lore_flow::figure::render(&spec, &cat, notation.as_ref(), &lore_flow::text::NoMath, spec.frame_rect(), 2)?;
        let svg = lore_flow::figure::svg_mm(&fig, spec.frame.map(|_| spec.frame_rect()));
        crate::flow::save_figure(&dir_save, &stem_save, None, &spec, &svg)
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(saved.file)
}

async fn generate_plot_pdf(
    s: &Shared,
    dir: &Path,
    tables: &BTreeMap<String, lore_plot::Table>,
    it: &PlannedFloat,
    caption: &str,
    stem: &str,
) -> Result<String, String> {
    let existing = dir.join("figures").join(format!("{stem}.pdf"));
    if is_valid_pdf(&existing) {
        return Ok(format!("figures/{stem}.pdf"));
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
        format!(
            "{base}. Align visual styling with published JIIM/Springer radiology figures and Lore palettes: use a cohesive colorblind-safe multi-color palette (`tol-muted` / `okabe-ito`) distinguishing model families or training regimes (medical foundation models, proxy-pretrained, ImageNet-pretrained, zero-shot), clean white background with subtle horizontal gridlines, crisp 3-decimal value labels (e.g. 0.911, 0.890, 0.620), and concise pure-methodology axis labels (never clinical-trial 'arm (i)' labels and never hospital names or acronyms). CRITICAL: If there are multiple panels, each panel MUST plot a distinct data table ID (never plot the exact same table in multiple panels); if only one data table is provided, output a single clean panel."
        )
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
    // Ensure a cohesive colorblind-safe publication palette (aligned with JIIM / Lore aesthetics)
    // when the style doesn't already specify an explicit palette override.
    if spec.set.get("colors.palette").is_none() {
        spec.set.insert(
            "colors.palette".into(),
            serde_json::json!(["#332288", "#44AA99", "#0072B2", "#E69F00", "#CC6677", "#88CCEE", "#117733", "#882255"]),
        );
    }
    // Deduplicate panels that accidentally reference the exact same table & x/y columns, and
    // enable distinct category palette coloring on single-series model comparison bar charts.
    if spec.panels.len() > 1 {
        let mut seen_sigs: BTreeSet<(String, String, String)> = BTreeSet::new();
        spec.panels.retain(|p| {
            let d_key = p.data.clone().unwrap_or_default();
            let x_key = p.x.clone().unwrap_or_default();
            let y_key = p.series.first().and_then(|s| s.y.clone()).or_else(|| p.y.clone()).unwrap_or_default();
            seen_sigs.insert((d_key, x_key, y_key))
        });
        if spec.panels.len() == 1 {
            spec.rest.insert("grid".into(), serde_json::json!({ "cols": 1, "rows": 1, "gap": 14.0, "labels": "none" }));
        }
    }
    for p in &mut spec.panels {
        if p.kind == "bar" && p.series.len() <= 1 {
            let opts = p.rest.entry("opts").or_insert_with(|| serde_json::json!({}));
            if let Some(m) = opts.as_object_mut() {
                m.entry("multicolor").or_insert(Value::Bool(true));
            }
        }
    }

    let figs = dir.join("figures");
    let stem_save = stem.to_string();
    let styles_arr = styles_val["styles"].clone();
    let saved = tokio::task::spawn_blocking(move || -> Result<lore_plot::figure::Saved, String> {
        let tools = lore_plot::Tools::find();
        let spec_json = spec.to_json();
        let svg = lore_plot::export::render_spec(&tools, &spec_json, &styles_arr).map_err(|e| e.to_string())?;
        lore_plot::figure::save_paper_figure(&tools, &figs, &stem_save, true, &spec, &svg).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(format!("figures/{}", saved.file))
}

// ── Main entry points ───────────────────────────────────────────────────────

/// Translate any CJK text in `sess.tables` cells/columns/notes into concise academic English
/// in a single fast LLM batch call so tables compile cleanly in English `pdflatex`.
async fn translate_cjk_tables(s: &crate::Shared, sess: &Session) -> Session {
    let mut out = sess.clone();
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

/// Materialize planned tables and figures for a paper given its directory and optional workspace.
pub(crate) async fn materialize_figures_in(
    s: &crate::Shared,
    dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
) -> MaterializeReport {
    let mut report = MaterializeReport::default();
    let cjk_table_ids: BTreeSet<String> = sess
        .tables
        .iter()
        .filter(|t| {
            t.columns.iter().any(|c| has_cjk(c))
                || t.rows.iter().any(|r| r.iter().any(|c| has_cjk(c)))
                || has_cjk(&t.note)
        })
        .map(|t| t.id.clone())
        .collect();
    let sess = &translate_cjk_tables(s, sess).await;

    // First upgrade any terse slug captions (e.g. "workflow", "dev comparison", "test").
    let _ = upgrade_existing_captions(dir, sess);

    let journal = pc_core::meta::read_meta(dir).journal;
    let cap_above = figure_caption_above(ws, dir);
    let items = collect_planned_floats(sess);

    for it in items {
        let standin_exists = dfig::stand_ins(dir).iter().any(|si| si.label == it.label);
        let real_exists = paper_has_real_float(dir, &it.label);
        let referenced = paper_references_label(dir, &it.label);

        let rich_caption = dfig::best_caption(sess, &it.label, &it.title);
        let mut enriched = it.clone();
        enriched.caption = rich_caption.clone();

        // ── Tables (also refresh existing tables if their source ResultTable was translated from CJK) ──
        if it.kind == "table" || it.tool == "table" {
            let matched_rt_had_cjk = match_result_table(sess, &it.label, &rich_caption, &it.evidence)
                .is_some_and(|rt| cjk_table_ids.contains(&rt.id));
            let needs_cjk_refresh = real_exists
                && (matched_rt_had_cjk
                    || pc_core::open::sections(dir).iter().any(|sec| {
                        sec.paragraphs.iter().any(|p| p.contains(&format!("\\label{{{}}}", it.label)) && has_cjk(p))
                    }));
            if real_exists && !needs_cjk_refresh {
                continue;
            }
            if !standin_exists && !referenced && !needs_cjk_refresh {
                continue;
            }
            if let Some(table_tex) = render_planned_table(dir, journal.as_deref(), sess, &it.label, &rich_caption, &it.evidence) {
                let res = if needs_cjk_refresh {
                    replace_existing_float(dir, &it.label, &table_tex)
                } else {
                    place_or_replace_float(dir, &it.label, &table_tex)
                };
                match res {
                    Ok(_) => report.tables_built.push(it.label.clone()),
                    Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                }
            } else if !real_exists {
                let ph = dfig::placeholder(&enriched);
                let _ = place_or_replace_float(dir, &it.label, &ph);
                report.placeholders_kept.push(it.label.clone());
            }
            continue;
        }

        if real_exists {
            continue;
        }
        if !standin_exists && !referenced {
            continue;
        }

        // ── Case 1: Author real images (Grad-CAM, example scans, photos) ──
        if it.tool == "image" {
            let ph = dfig::placeholder(&enriched);
            let _ = place_or_replace_float(dir, &it.label, &ph);
            report.placeholders_kept.push(it.label.clone());
            continue;
        }

        let slug_src = it.label.split_once(':').map(|(_, n)| n).unwrap_or(&it.label);
        let stem = lore_plot::figure::stem_of(slug_src);

        // ── Case 2: Flowcharts / architecture diagrams (lore-flow) ──
        if it.tool == "flow" {
            match generate_flow_pdf(s, dir, ws, sess, &enriched, &rich_caption, &stem).await {
                Ok(rel_pdf) => {
                    let block = lore_plot::figure::figure_block(&rel_pdf, &rich_caption, &it.label, cap_above);
                    let _ = pc_core::paper::ensure_packages(dir, &["graphicx".to_string()]);
                    match place_or_replace_float(dir, &it.label, &block) {
                        Ok(_) => report.figures_built.push(it.label.clone()),
                        Err(e) => report.errors.push(format!("{}: {e}", it.label)),
                    }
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
        let plot_tables = plot_tables_for(sess, &enriched);
        if plot_tables.is_empty() {
            // Unblinded-only or no numeric data yet: never fabricate data!
            let ph = dfig::placeholder(&enriched);
            let _ = place_or_replace_float(dir, &it.label, &ph);
            report.placeholders_kept.push(it.label.clone());
            continue;
        }

        match generate_plot_pdf(s, dir, &plot_tables, &enriched, &rich_caption, &stem).await {
            Ok(rel_pdf) => {
                let block = lore_plot::figure::figure_block(&rel_pdf, &rich_caption, &it.label, cap_above);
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

    // Final caption pass in case any float still carries a terse caption.
    let _ = upgrade_existing_captions(dir, sess);
    report
}

/// Materialize planned tables and figures for a draft context (`draft.rs` / `topaper.rs`).
pub(super) async fn materialize_figures(s: &crate::Shared, c: &super::Ctx, sess: &Session) -> MaterializeReport {
    materialize_figures_in(s, &c.dir, Some(&c.ws), sess).await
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
    let report = materialize_figures(&s, &c, &sess).await;
    Json(report).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::figures::{FigurePlan, Status};
    use pc_core::draft::pending::{Hole, PendingStatus};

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
        assert!(tex.contains("\\setlength{\\tabcolsep}{3pt}"), "wide 6-col table compact tabcolsep:\n{tex}");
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
}
