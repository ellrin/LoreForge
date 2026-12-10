//! One-click AI table refactoring + cross-paper consistency checker.
//!
//! Given a [`TexTable`] in a paper:
//! 1. Runs [`pc_core::table_layout::analyze`] (with real `pdflatex` geometry when
//!    available) to diagnose width, font floor (8pt default / 7pt hard floor),
//!    bloated `Notes` columns, long cells (>45 chars / >3 lines), and internal
//!    script slugs.
//! 2. Collects all paragraphs in the paper that cite the table's `\label{...}`,
//!    all equations (`equation`, `align`, `gather`, `\[...\]`) in the paper, and
//!    the author's merged `notation.json` registry (變數 / 符號 / 縮寫 / 方程式).
//! 3. Calls `pc-table-fix` to rewrite the table per journal rules (unit factoring,
//!    standard abbreviations + alphabetical `Abbreviations:` line, superscript
//!    footnote offloading `$^a, ^b$` or AMA symbols, telegraphic phrasing) while
//!    checking term consistency across citing paragraphs, notation entries, and
//!    equations.
//! 4. Applies [`pc_core::table_layout::apply_layout`] deterministically so the
//!    final table is guaranteed 0 `Overfull \hbox`, ≥ 7pt font, bold headers,
//!    proper numeric vs compound alignment, and `\\[4pt]` row gaps.
//! 5. Runs `lore-notation` deterministic checks on the rewritten table and
//!    provides an atomic `/table-fix/apply` endpoint that saves the table,
//!    updates selected citing paragraphs, and syncs new/corrected entries into
//!    the paper's `notation.json`.

use axum::{
    extract::{Path as AxPath, State},
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use lore_notation::{Entry, Kind, Notation};
use pc_core::{
    compose::Prompt,
    open,
    table_layout::{self, DocGeometry, FootnoteStyle, LayoutReport},
    textable::{self, Cell, Rule, TexTable},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;

use crate::{llm, notation, paper_dir, texmeasure, Shared};

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/papers/{name}/table-fix", post(table_fix))
        .route("/api/papers/{name}/table-fix/apply", post(table_fix_apply))
}

#[derive(Debug, Deserialize)]
pub struct FixRequest {
    pub table: TexTable,
    #[serde(default)]
    pub section_index: Option<usize>,
    #[serde(default)]
    pub paragraph_index: Option<usize>,
    #[serde(default)]
    pub engine: Option<String>,
    /// `"full"` (default: AI rewrite + layout + consistency check) or `"layout_only"` (instant deterministic layout).
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TermChange {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParagraphFix {
    pub section_index: usize,
    pub section_file: String,
    pub section_title: String,
    pub paragraph_index: usize,
    pub old_text: String,
    pub new_text: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotationSyncItem {
    /// `"abbrev"`, `"symbol"`, or `"operator"`.
    #[serde(default = "default_abbrev_kind")]
    pub kind: String,
    #[serde(default)]
    pub short: Option<String>,
    #[serde(default)]
    pub long: Option<String>,
    #[serde(default)]
    pub latex: Option<String>,
    #[serde(default)]
    pub meaning: Option<String>,
    /// `"new"`, `"mismatch"`, or `"consistent"`.
    #[serde(default = "default_status_new")]
    pub status: String,
    #[serde(default)]
    pub note: String,
}

fn default_abbrev_kind() -> String {
    "abbrev".into()
}
fn default_status_new() -> String {
    "new".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EquationCheck {
    #[serde(default)]
    pub equation_label: String,
    #[serde(default)]
    pub equation_snippet: String,
    #[serde(default)]
    pub symbol: String,
    #[serde(default)]
    pub table_form: String,
    #[serde(default)]
    pub equation_form: String,
    /// `"consistent"`, `"mismatch"`, or `"missing_in_notation"`.
    #[serde(default = "default_eq_status")]
    pub status: String,
    #[serde(default)]
    pub suggestion: String,
}

fn default_eq_status() -> String {
    "consistent".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixResponse {
    pub table: TexTable,
    pub tex: String,
    pub layout_before: LayoutReport,
    pub layout_after: LayoutReport,
    pub packages: Vec<String>,
    pub summary: String,
    pub term_changes: Vec<TermChange>,
    pub paragraph_fixes: Vec<ParagraphFix>,
    pub notation_sync: Vec<NotationSyncItem>,
    pub equation_checks: Vec<EquationCheck>,
    pub notation_issues: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct ApplyFixRequest {
    pub section_index: usize,
    pub paragraph_index: usize,
    pub table: TexTable,
    #[serde(default)]
    pub paragraph_fixes: Vec<ParagraphFix>,
    #[serde(default)]
    pub notation_sync: Vec<NotationSyncItem>,
}

#[derive(Debug, Clone)]
struct CitingParagraph {
    section_index: usize,
    section_file: String,
    section_title: String,
    paragraph_index: usize,
    text: String,
}

#[derive(Debug, Clone)]
struct ExtractedEquation {
    section_title: String,
    label: String,
    body: String,
}

/// Find every paragraph across the paper that cites `label` (via `\ref{label}`,
/// `\autoref{label}`, `\cref{label}`, `\Cref{label}`, `\pageref{label}`).
fn find_citing_paragraphs(
    sections: &[pc_core::paper::Section],
    label: Option<&str>,
    skip_loc: Option<(usize, usize)>,
) -> Vec<CitingParagraph> {
    let Some(lbl) = label.map(str::trim).filter(|s| !s.is_empty()) else {
        return vec![];
    };
    let needle = format!("{{{lbl}}}");
    let mut out = Vec::new();
    for (si, sec) in sections.iter().enumerate() {
        for (pi, p) in sec.paragraphs.iter().enumerate() {
            if skip_loc == Some((si, pi)) {
                continue;
            }
            if p.contains(&needle)
                && (p.contains("\\ref{")
                    || p.contains("\\autoref{")
                    || p.contains("\\cref{")
                    || p.contains("\\Cref{")
                    || p.contains("\\nameref{"))
            {
                out.push(CitingParagraph {
                    section_index: si,
                    section_file: sec.file.clone(),
                    section_title: sec.title.clone(),
                    paragraph_index: pi,
                    text: p.clone(),
                });
            }
        }
    }
    out
}

/// Extract display equations (`equation`, `align`, `gather`, `\[...\]`) across all sections.
fn extract_equations(sections: &[pc_core::paper::Section]) -> Vec<ExtractedEquation> {
    let mut out = Vec::new();
    const ENVS: &[&str] = &["equation", "equation*", "align", "align*", "gather", "gather*", "eqnarray", "eqnarray*"];
    for sec in sections {
        for p in &sec.paragraphs {
            for env in ENVS {
                let start_tag = format!("\\begin{{{env}}}");
                let end_tag = format!("\\end{{{env}}}");
                let mut rest = p.as_str();
                while let Some(s) = rest.find(&start_tag) {
                    let after = &rest[s + start_tag.len()..];
                    let Some(e) = after.find(&end_tag) else { break };
                    let body = after[..e].trim();
                    let label = extract_label(body).unwrap_or_else(|| format!("({env})"));
                    let compact = body.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !compact.is_empty() {
                        out.push(ExtractedEquation {
                            section_title: sec.title.clone(),
                            label,
                            body: compact.chars().take(240).collect(),
                        });
                    }
                    rest = &after[e + end_tag.len()..];
                }
            }
            // Also check \[ ... \]
            let mut rest = p.as_str();
            while let Some(s) = rest.find("\\[") {
                let after = &rest[s + 2..];
                let Some(e) = after.find("\\]") else { break };
                let compact = after[..e].split_whitespace().collect::<Vec<_>>().join(" ");
                if !compact.is_empty() {
                    out.push(ExtractedEquation {
                        section_title: sec.title.clone(),
                        label: "(display)".into(),
                        body: compact.chars().take(240).collect(),
                    });
                }
                rest = &after[e + 2..];
            }
        }
    }
    out
}

fn extract_label(s: &str) -> Option<String> {
    let i = s.find("\\label{")?;
    let rest = &s[i + 7..];
    let end = rest.find('}')?;
    Some(rest[..end].trim().to_string())
}

#[derive(Debug, Deserialize)]
struct LlmFixOutput {
    #[serde(default)]
    caption: Option<String>,
    #[serde(default)]
    headers: Vec<String>,
    #[serde(default)]
    rows: Vec<Vec<String>>,
    #[serde(default)]
    footnotes: Vec<LlmFootnote>,
    #[serde(default)]
    general_notes: Vec<String>,
    #[serde(default)]
    abbreviations: Option<String>,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    term_changes: Vec<TermChange>,
    #[serde(default)]
    paragraph_fixes: Vec<LlmParagraphFix>,
    #[serde(default)]
    notation_sync: Vec<NotationSyncItem>,
    #[serde(default)]
    equation_checks: Vec<EquationCheck>,
}

#[derive(Debug, Deserialize)]
struct LlmFootnote {
    #[serde(default)]
    mark: String,
    #[serde(default)]
    text: String,
}

#[derive(Debug, Deserialize)]
struct LlmParagraphFix {
    section_index: usize,
    paragraph_index: usize,
    #[serde(default)]
    old_snippet: String,
    #[serde(default)]
    new_snippet: String,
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

/// Core one-click table fix pipeline (also callable from `autofloats` or tests).
pub(crate) async fn run_table_fix(
    s: &Shared,
    paper_path: &Path,
    req: &FixRequest,
) -> Result<FixResponse, String> {
    let main_tex = std::fs::read_to_string(open::main_file(paper_path)).unwrap_or_default();
    let geom = DocGeometry::from_main_tex(&main_tex);
    let measured = texmeasure::measure(paper_path, &req.table).await.ok();
    let layout_before = table_layout::analyze(&req.table, &geom, measured.as_ref());

    let workspace = s
        .loaded
        .read()
        .await
        .workspace
        .clone()
        .unwrap_or_else(|| paper_path.to_path_buf());
    let not = notation::load(&workspace, paper_path);
    let rw = notation::ref_words(&workspace, paper_path);
    let opt = notation::options(&workspace, paper_path);

    // Fast deterministic-only mode when explicitly requested.
    if req.mode.as_deref() == Some("layout_only") {
        let mut updated = req.table.clone();
        let layout_after = table_layout::apply_layout(&mut updated, &geom, measured.as_ref());
        let tex = textable::render(&updated);
        let checked = notation::check(paper_path, &not, &opt, &[], &tex);
        let mut issues = checked.blocking;
        issues.extend(checked.shown);
        return Ok(FixResponse {
            packages: textable::needed_packages(&updated),
            table: updated,
            tex,
            layout_before,
            layout_after,
            summary: "已套用期刊版面規則（字體底線、欄寬分配、粗體表頭與列間呼吸距）。".into(),
            term_changes: vec![],
            paragraph_fixes: vec![],
            notation_sync: vec![],
            equation_checks: vec![],
            notation_issues: issues,
        });
    }

    let sections = open::sections(paper_path);
    let skip_loc = match (req.section_index, req.paragraph_index) {
        (Some(si), Some(pi)) => Some((si, pi)),
        _ => None,
    };
    let citing = find_citing_paragraphs(&sections, req.table.label.as_deref(), skip_loc);
    let equations = extract_equations(&sections);

    // Build structured prompt for `pc-table-fix`.
    let footnote_rule = match geom.footnote_style {
        FootnoteStyle::Letters => "Use lowercase superscript letters ($^a$, $^b$, $^c$) in reading order (left-to-right, top-to-bottom). NEVER use numeric superscripts ($^1$, $^2$).",
        FootnoteStyle::AmaSymbols => "Use AMA symbol sequence ($^*$, $^\\dagger$, $^\\ddagger$, $^\\S$, $^\\P$, $^\\#$) in reading order. NEVER use numeric superscripts.",
    };

    let system = format!(
        "You are a senior academic journal production editor (Springer Nature / JIIM, AMA / Radiology, IEEE).\n\
Your job is to refactor a LaTeX table so it meets publication typography limits AND stays 100% consistent with the paper's citing paragraphs, notation/variable registry, and equations.\n\
\n\
## Mandatory Table Compression & Formatting Rules\n\
1. **Hard Readability Floor**: Target 8 pt (\\footnotesize) default, 7 pt (\\scriptsize) absolute floor; NEVER use \\tiny or \\resizebox. Keep headers <= 18 chars (<= 2 lines) using AMA sentence-style capitalization; keep data cells concise (ideally <= 30 chars, hard cap <= 45 chars, <= 3 lines).\n\
2. **Unit & Metric Factoring**: Pull repeated units or statistical descriptors (e.g., %, 95% CI, AUROC, ms) out of cells into the column header.\n\
3. **Standard Abbreviations + Mandatory Footnote**: Use standard academic/clinical abbreviations (e.g., AUROC, CI, CXR, PTX, HTX, Sens., Spec., Val., Ext., FT, ZS, FM, Ref.). Output an alphabetical `abbreviations` string defining EVERY non-standard abbreviation used in the table (e.g., `AUROC, area under the receiver operating characteristic curve; PTX, pneumothorax.`). Standard universal units/stats (SD, CI, IQR, OR, HR, n, %) need not be spelled out.\n\
4. **Superscript Footnote Offloading**: If the table has a verbose `Notes` / `Comments` / `Status` prose column (cells > 35 chars) or any cell with a long caveat (> 45 chars), DROP the verbose `Notes` column (or keep only a 1–2 word status tag like `Inconclusive`, `Pending`) and attach superscript markers to the relevant model/row name or value. {footnote_rule}\n\
5. **Telegraphic Style, Zero Internal Slugs & Zero Raw Seed Leakage**: Drop filler articles (`the`, `a`) and verbose verbs. Replace unexplained internal script/experiment slugs (e.g., `ptx_adj`, `a2_in22k`, `fb_in22k`, `E2`, `A3`) and misplaced clinical-trial jargon (`arm (i)/(ii)/(iii)`) with concise reader-facing descriptions. NEVER retain raw per-seed trial columns (`Seed Deltas`, `Seed 1/2/3`, `+0.005 / -0.023 / +0.043`) or lab-notebook `3-seed` / `random seed` wording in journal tables — DROP raw per-seed columns, keep only aggregated summary statistics (`Mean ± SD` or `Mean Δ [95% CI]`), rename `3-seed` to `3-run` / `Mean (3 runs)`, and state the run count once in a footnote if needed.\n\
6. **Preserve Every Number & Pending Marker**: NEVER alter, round away, or invent any numeric result. Keep `999` pending markers intact and include a general note `Values marked 999 denote pending unblinded results.` if `999` appears.\n\
7. **LaTeX Safety**: Escape `%` as `\\%` and `_` as `\\_` in text cells. Keep valid inline math (`$...$`, `$\\Delta$`, `$\\ge$`, `$\\approx$`, `Ark$^+$`). Do NOT wrap headers in `\\textbf{{...}}` (the deterministic layout solver handles bold headers).\n\
8. **Cross-Paper Consistency**:\n\
   - Match EVERY symbol, variable, and abbreviation to the paper's Notation Registry and Equations.\n\
   - Check every provided citing paragraph: if renaming a column, abbreviation, slug, or term in the table creates wording inconsistency with a citing paragraph, emit a minimal `paragraph_fixes` entry (`old_snippet` -> `new_snippet`, exact substring of that paragraph).\n\
   - Emit `notation_sync` for abbreviations/symbols introduced or mismatched with the Notation Registry.\n\
   - Emit `equation_checks` comparing symbols/metrics in the table against the extracted Equations (flag any mismatch or missing notation).\n\
\n\
Return ONLY a single valid JSON object matching this schema:\n\
{{\n\
  \"caption\": \"optional refined English caption (or null to keep original)\",\n\
  \"headers\": [\"Header 1\", \"Header 2\"],\n\
  \"rows\": [[\"cell 1\", \"cell 2\"]],\n\
  \"footnotes\": [{{\"mark\": \"a\", \"text\": \"Footnote explanation.\"}}],\n\
  \"general_notes\": [\"Values marked 999 denote pending unblinded results.\"],\n\
  \"abbreviations\": \"AUROC, ...; PTX, pneumothorax.\",\n\
  \"summary\": \"簡潔繁體中文摘要，說明做了哪些壓縮與一致性修正\",\n\
  \"term_changes\": [{{\"from\": \"old term\", \"to\": \"new term\", \"reason\": \"繁體中文原因\"}}],\n\
  \"paragraph_fixes\": [{{\"section_index\": 0, \"paragraph_index\": 1, \"old_snippet\": \"exact substring\", \"new_snippet\": \"replacement\", \"reason\": \"繁體中文原因\"}}],\n\
  \"notation_sync\": [{{\"kind\": \"abbrev|symbol|operator\", \"short\": \"PTX\", \"long\": \"pneumothorax\", \"latex\": null, \"meaning\": null, \"status\": \"new|mismatch|consistent\", \"note\": \"繁體中文說明\"}}],\n\
  \"equation_checks\": [{{\"equation_label\": \"eq:1\", \"equation_snippet\": \"...\", \"symbol\": \"...\", \"table_form\": \"...\", \"equation_form\": \"...\", \"status\": \"consistent|mismatch|missing_in_notation\", \"suggestion\": \"繁體中文建議\"}}]\n\
}}"
    );

    // Serialize current table + diagnostics + notation + equations + citing paragraphs.
    let current_headers: Vec<String> = req
        .table
        .rows
        .first()
        .map(|r| r.iter().map(|c| c.text.clone()).collect())
        .unwrap_or_default();
    let current_rows: Vec<Vec<String>> = req
        .table
        .rows
        .iter()
        .skip(1)
        .map(|r| r.iter().map(|c| c.text.clone()).collect())
        .collect();

    let mut user = format!(
        "## Document Class & Layout Diagnosis\n\
- Class: {} (single_pt={:.0}pt, avail_pt={:.0}pt, current_est_used={:.0}pt, font={}pt)\n\
- Label: {}\n\
- Caption: {}\n\
- Needs compression: {}\n\
- Diagnostics: {}\n\
\n\
## Current Table (JSON)\n\
{}\n\
\n\
## Existing Table Notes\n\
{}\n",
        geom.doc_class,
        geom.single_pt,
        layout_before.avail_pt,
        layout_before.used_pt,
        layout_before.font_pt,
        req.table.label.as_deref().unwrap_or("(none)"),
        req.table.caption.as_deref().unwrap_or("(none)"),
        layout_before.needs_compression,
        if layout_before.advice.is_empty() {
            "None".into()
        } else {
            layout_before.advice.join("; ")
        },
        serde_json::to_string_pretty(&json!({
            "headers": current_headers,
            "rows": current_rows,
        }))
        .unwrap_or_default(),
        req.table.after.join("\n"),
    );

    let notation_desc = notation::describe(&not, rw.as_ref());
    user.push_str(&notation_desc);

    if !equations.is_empty() {
        user.push_str("\n## Equations in This Paper\n");
        for eq in equations.iter().take(20) {
            user.push_str(&format!("- [{} | {}] {}\n", eq.section_title, eq.label, eq.body));
        }
    } else {
        user.push_str("\n## Equations in This Paper\n(No display equations found in sections.)\n");
    }

    if !citing.is_empty() {
        user.push_str("\n## Paragraphs Citing This Table\n");
        for cp in citing.iter().take(12) {
            user.push_str(&format!(
                "- [section_index={}, paragraph_index={}, section=\"{}\"]\n{}\n\n",
                cp.section_index, cp.paragraph_index, cp.section_title, cp.text
            ));
        }
    } else {
        user.push_str("\n## Paragraphs Citing This Table\n(No paragraphs citing this table label were found.)\n");
    }

    let prompt = Prompt { system, user };
    let choice = llm::EngineChoice::parse(req.engine.as_deref());
    let raw = s
        .llm
        .complete("pc-table-fix", choice, &prompt, None, None)
        .await?;
    let json_str = extract_json_object(&raw)
        .ok_or_else(|| "模型未回傳有效 JSON，請重試".to_string())?;
    let parsed: LlmFixOutput = serde_json::from_str(json_str)
        .map_err(|e| format!("解析模型回傳失敗：{e}"))?;

    if parsed.headers.is_empty() || parsed.rows.is_empty() {
        return Err("模型回傳的表格缺少表頭或資料列".into());
    }

    // Reconstruct TexTable preserving caption/label/booktabs rules.
    let ncols = parsed.headers.len();
    let mut updated = req.table.clone();
    if let Some(cap) = parsed.caption.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        updated.caption = Some(cap.to_string());
    }
    let to_row = |cells: &[String]| -> Vec<Cell> {
        let mut v: Vec<Cell> = cells
            .iter()
            .take(ncols)
            .map(|text| Cell {
                text: text.trim().to_string(),
                colspan: 1,
                rowspan: 1,
                covered: false,
                align: None,
            })
            .collect();
        while v.len() < ncols {
            v.push(Cell {
                text: String::new(),
                colspan: 1,
                rowspan: 1,
                covered: false,
                align: None,
            });
        }
        v
    };
    updated.rows = Vec::with_capacity(parsed.rows.len() + 1);
    updated.rows.push(to_row(&parsed.headers));
    for r in &parsed.rows {
        updated.rows.push(to_row(r));
    }
    updated.cols = vec!["l".into(); ncols];
    updated.vlines = vec![false; ncols + 1];

    // Standard booktabs rules (preserve botrule if original used botrule / sn-jnl).
    let use_botrule = geom.doc_class == "sn-jnl"
        || req
            .table
            .rules
            .iter()
            .flatten()
            .any(|r| r.kind == "botrule");
    updated.rules = vec![vec![]; updated.rows.len() + 1];
    updated.rules[0].push(Rule {
        kind: "toprule".into(),
        from: None,
        to: None,
        trim: None,
    });
    if updated.rows.len() > 1 {
        updated.rules[1].push(Rule {
            kind: "midrule".into(),
            from: None,
            to: None,
            trim: None,
        });
    }
    let last_r = updated.rules.len() - 1;
    updated.rules[last_r].push(Rule {
        kind: if use_botrule { "botrule" } else { "bottomrule" }.into(),
        from: None,
        to: None,
        trim: None,
    });

    // Build clean left-aligned tablenotes.
    let footnotes: Vec<(String, String)> = parsed
        .footnotes
        .iter()
        .map(|f| (f.mark.clone(), f.text.clone()))
        .collect();
    let has_999 = updated
        .rows
        .iter()
        .flatten()
        .any(|c| c.text.contains("999"));
    let mut general_notes = parsed.general_notes.clone();
    if has_999
        && !general_notes
            .iter()
            .any(|n| n.contains("999"))
    {
        general_notes.push("Values marked 999 denote pending unblinded results.".into());
    }
    updated.after = table_layout::format_tablenotes(
        &footnotes,
        parsed.abbreviations.as_deref(),
        &general_notes,
    );

    // Apply deterministic layout solver (8pt default / 7pt hard floor, bold headers, alignment, gaps).
    let layout_after = table_layout::apply_layout(&mut updated, &geom, measured.as_ref());
    let tex = textable::render(&updated);

    // Validate & materialize paragraph_fixes against actual citing paragraphs.
    let mut paragraph_fixes = Vec::new();
    for pf in parsed.paragraph_fixes {
        if pf.old_snippet.trim().is_empty() || pf.old_snippet == pf.new_snippet {
            continue;
        }
        if let Some(cp) = citing
            .iter()
            .find(|c| c.section_index == pf.section_index && c.paragraph_index == pf.paragraph_index)
        {
            if cp.text.contains(&pf.old_snippet) {
                let new_text = cp.text.replacen(&pf.old_snippet, &pf.new_snippet, 1);
                if new_text != cp.text {
                    paragraph_fixes.push(ParagraphFix {
                        section_index: cp.section_index,
                        section_file: cp.section_file.clone(),
                        section_title: cp.section_title.clone(),
                        paragraph_index: cp.paragraph_index,
                        old_text: cp.text.clone(),
                        new_text,
                        reason: pf.reason,
                    });
                }
            }
        }
    }

    // Run deterministic lore-notation checks on the rewritten table.
    let checked = notation::check(paper_path, &not, &opt, &[], &tex);
    let mut notation_issues = checked.blocking;
    notation_issues.extend(checked.shown);

    let mut packages = textable::needed_packages(&updated);
    if !updated.after.is_empty() && !geom.resets_tabular_font && !packages.contains(&"threeparttable".to_string()) {
        packages.push("threeparttable".into());
    }

    Ok(FixResponse {
        table: updated,
        tex,
        layout_before,
        layout_after,
        packages,
        summary: if parsed.summary.trim().is_empty() {
            "已完成表格精簡、註腳下放與跨段落／變數一致性檢查。".into()
        } else {
            parsed.summary
        },
        term_changes: parsed.term_changes,
        paragraph_fixes,
        notation_sync: parsed.notation_sync,
        equation_checks: parsed.equation_checks,
        notation_issues,
    })
}

async fn table_fix(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<FixRequest>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    match run_table_fix(&s, &dir, &req).await {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

/// Apply the rewritten table + selected citing-paragraph fixes + selected notation sync items.
async fn table_fix_apply(
    State(s): State<Shared>,
    AxPath(name): AxPath<String>,
    Json(req): Json<ApplyFixRequest>,
) -> impl IntoResponse {
    let dir = match paper_dir(&s, &name).await {
        Ok(d) => d,
        Err(r) => return r,
    };
    let mut sections = open::sections(&dir);
    if req.section_index >= sections.len()
        || req.paragraph_index >= sections[req.section_index].paragraphs.len()
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "找不到目標表格段落" })),
        )
            .into_response();
    }

    let rendered = textable::render(&req.table);
    let mut touched_sections: BTreeSet<usize> = BTreeSet::new();
    sections[req.section_index].paragraphs[req.paragraph_index] = rendered.clone();
    touched_sections.insert(req.section_index);

    let mut applied_paragraphs = 0usize;
    for pf in &req.paragraph_fixes {
        if pf.section_index < sections.len()
            && pf.paragraph_index < sections[pf.section_index].paragraphs.len()
        {
            let cur = &sections[pf.section_index].paragraphs[pf.paragraph_index];
            if cur == &pf.old_text && pf.new_text != pf.old_text {
                sections[pf.section_index].paragraphs[pf.paragraph_index] = pf.new_text.clone();
                touched_sections.insert(pf.section_index);
                applied_paragraphs += 1;
            }
        }
    }

    for si in &touched_sections {
        if let Err(e) = open::write_section(&dir, &sections[*si]) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("寫入章節失敗：{e}") })),
            )
                .into_response();
        }
    }

    // Sync selected notation entries into the paper's `notation.json`.
    let mut synced_notation = 0usize;
    if !req.notation_sync.is_empty() {
        let not_path = pc_core::paper::app_dir(&dir).join("notation.json");
        let mut doc_not = Notation::load(&not_path).unwrap_or_default();
        let workspace = s
            .loaded
            .read()
            .await
            .workspace
            .clone()
            .unwrap_or_else(|| dir.clone());
        let eff = notation::load(&workspace, &dir);
        for item in &req.notation_sync {
            match item.kind.as_str() {
                "abbrev" => {
                    let Some(short) = item.short.as_deref().map(str::trim).filter(|x| !x.is_empty()) else {
                        continue;
                    };
                    let exists = eff
                        .entries
                        .iter()
                        .any(|e| e.kind() == Kind::Abbrev && e.short.as_deref() == Some(short));
                    if exists && item.status == "consistent" {
                        continue;
                    }
                    let mut entry = Entry::new(&doc_not.free_id("a"), Kind::Abbrev);
                    entry.short = Some(short.to_string());
                    entry.long = item.long.clone().filter(|l| !l.trim().is_empty());
                    entry.tags = vec!["table-fix".into()];
                    doc_not.upsert(entry);
                    synced_notation += 1;
                }
                "symbol" | "operator" => {
                    let Some(latex) = item.latex.as_deref().map(str::trim).filter(|x| !x.is_empty()) else {
                        continue;
                    };
                    let kind = if item.kind == "operator" {
                        Kind::Operator
                    } else {
                        Kind::Symbol
                    };
                    let exists = eff.find_latex(latex).is_some();
                    if exists && item.status == "consistent" {
                        continue;
                    }
                    let prefix = if kind == Kind::Operator { "o" } else { "s" };
                    let mut entry = Entry::new(&doc_not.free_id(prefix), kind);
                    entry.latex = Some(latex.to_string());
                    entry.meaning_en = item.meaning.clone().filter(|m| !m.trim().is_empty());
                    entry.tags = vec!["table-fix".into()];
                    doc_not.upsert(entry);
                    synced_notation += 1;
                }
                _ => {}
            }
        }
        if synced_notation > 0 {
            if let Err(e) = doc_not.save(&not_path) {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("同步對照表失敗：{e}") })),
                )
                    .into_response();
            }
        }
    }

    Json(json!({
        "ok": true,
        "text": rendered,
        "applied_paragraphs": applied_paragraphs,
        "synced_notation": synced_notation,
        "sections": open::sections(&dir),
        "stamp": open::stamp(&dir),
    }))
    .into_response()
}
