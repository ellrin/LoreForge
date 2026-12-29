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
    table_compliance::{resolve_table_type, TableTypePolicy},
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

/// The dialog's summary, after what the author has to know first.
fn told(warning: Option<String>, summary: String) -> String {
    warning.map_or_else(|| summary.clone(), |w| format!("{w}。{summary}"))
}

/// `t` in the size its layout starts from, so that it is measured at the sizes that will be tried.
fn sized(t: &TexTable, policy: &TableTypePolicy) -> TexTable {
    let start = table_layout::body_ladder(t, policy).first().map(|&pt| textable::size_command(pt));
    TexTable { font: start, ..t.clone() }
}

/// Core one-click table fix pipeline (also callable from `autofloats` or tests).
pub(crate) async fn run_table_fix(
    s: &Shared,
    paper_path: &Path,
    req: &FixRequest,
) -> Result<FixResponse, String> {
    let main_tex = std::fs::read_to_string(open::main_file(paper_path)).unwrap_or_default();
    let geom = DocGeometry::from_main_tex(&main_tex);
    // sizes in points from the paper's class; a class that cannot be measured gets the tool's own
    let (class, class_warning) = crate::draft::table_loop::class_sizes(paper_path, &main_tex).await;
    let policy = resolve_table_type(&crate::draft::table_loop::type_rules(s.loaded.read().await.workspace.as_deref(), paper_path), class)?;
    let measured = texmeasure::measure(paper_path, &sized(&req.table, &policy)).await.ok();
    let layout_before = table_layout::analyze_with(&req.table, &geom, measured.as_ref(), &policy);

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
        let layout_after = table_layout::apply_layout_with(&mut updated, &geom, measured.as_ref(), &policy);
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
            summary: told(class_warning, "已套用期刊版面規則（字體底線、欄寬分配、粗體表頭與列間呼吸距）。".into()),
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
        "You are an academic journal production editor.\n\
Your job is to refactor a LaTeX table so it meets publication typography limits AND stays 100% consistent with the paper's citing paragraphs, notation/variable registry, and equations.\n\
\n\
## Mandatory Table Compression & Formatting Rules\n\
1. **Hard Readability Floor**: Target 8 pt (\\footnotesize) default, 7 pt (\\scriptsize) absolute floor; NEVER use \\tiny or \\resizebox. Keep headers <= 18 chars (<= 2 lines) using AMA sentence-style capitalization; keep data cells concise (ideally <= 30 chars, hard cap <= 45 chars, <= 3 lines).\n\
2. Move shared units into column headers.\n\
3. Define nonstandard abbreviations alphabetically in `abbreviations`.\n\
4. **Superscript Footnote Offloading**: If the table has a verbose `Notes` / `Comments` / `Status` prose column (cells > 35 chars) or any cell with a long caveat (> 45 chars), DROP the verbose `Notes` column (or keep only a 1–2 word status tag like `Inconclusive`, `Pending`) and attach superscript markers to the relevant model/row name or value. {footnote_rule}\n\
5. Use concise, reader-facing terminology. Preserve measurements and their context.\n\
6. **Preserve Every Number & Pending Marker**: Numbers in the table are locked as `⟦1⟧`, `⟦2⟧`, …; keep every placeholder verbatim inside its cell and NEVER alter, drop, duplicate, round away, or invent any numeric result. Keep `999` pending markers intact and include a general note `Values marked 999 denote pending unblinded results.` if `999` appears.\n\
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
  \"abbreviations\": \"...\",\n\
  \"summary\": \"簡潔繁體中文摘要，說明做了哪些壓縮與一致性修正\",\n\
  \"term_changes\": [{{\"from\": \"old term\", \"to\": \"new term\", \"reason\": \"繁體中文原因\"}}],\n\
  \"paragraph_fixes\": [{{\"section_index\": 0, \"paragraph_index\": 1, \"old_snippet\": \"exact substring\", \"new_snippet\": \"replacement\", \"reason\": \"繁體中文原因\"}}],\n\
  \"notation_sync\": [{{\"kind\": \"abbrev|symbol|operator\", \"short\": \"...\", \"long\": \"...\", \"latex\": null, \"meaning\": null, \"status\": \"new|mismatch|consistent\", \"note\": \"繁體中文說明\"}}],\n\
  \"equation_checks\": [{{\"equation_label\": \"eq:1\", \"equation_snippet\": \"...\", \"symbol\": \"...\", \"table_form\": \"...\", \"equation_form\": \"...\", \"status\": \"consistent|mismatch|missing_in_notation\", \"suggestion\": \"繁體中文建議\"}}]\n\
}}"
    );

    // Serialize current table + diagnostics + notation + equations + citing paragraphs.
    // Lock every numeric token in table cells as ⟦1⟧, ⟦2⟧, … so local models cannot alter or round them.
    let mut num_slots: Vec<String> = Vec::new();
    let lock_cell = |cell: &str, slots: &mut Vec<String>| -> String {
        let cs: Vec<char> = cell.chars().collect();
        let (mut out, mut at) = (String::new(), 0);
        for (a, b) in lore_polish::lock::number_spans(cell) {
            out.extend(&cs[at..a]);
            let tok: String = cs[a..b].iter().collect();
            slots.push(tok);
            out.push_str(&lore_polish::lock::token(slots.len()));
            at = b;
        }
        out.extend(&cs[at..]);
        out
    };
    let current_headers: Vec<String> = req
        .table
        .rows
        .first()
        .map(|r| r.iter().map(|c| lock_cell(&c.text, &mut num_slots)).collect())
        .unwrap_or_default();
    let current_rows: Vec<Vec<String>> = req
        .table
        .rows
        .iter()
        .skip(1)
        .map(|r| r.iter().map(|c| lock_cell(&c.text, &mut num_slots)).collect())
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
    let mut parsed: LlmFixOutput = serde_json::from_str(json_str)
        .map_err(|e| format!("解析模型回傳失敗：{e}"))?;

    if parsed.headers.is_empty() || parsed.rows.is_empty() {
        return Err("模型回傳的表格缺少表頭或資料列".into());
    }

    // Restore ⟦n⟧ placeholders and verify the exact multiset of numeric values was preserved.
    restore_and_verify_table_numbers(&mut parsed.headers, &mut parsed.rows, &num_slots)?;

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

    // the widths of the table before the edit say nothing about the words it holds now
    let measured = texmeasure::measure(paper_path, &sized(&updated, &policy)).await.ok();
    // Apply deterministic layout solver (the policy's sizes, bold headers, alignment, gaps).
    let layout_after = table_layout::apply_layout_with(&mut updated, &geom, measured.as_ref(), &policy);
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
        summary: told(
            class_warning,
            if parsed.summary.trim().is_empty() { "已完成表格精簡、註腳下放與跨段落／變數一致性檢查。".into() } else { parsed.summary },
        ),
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

/// Restore `⟦n⟧` placeholders in table headers/rows and verify that the exact multiset of numeric
/// values matches `slots` (blocks altered, rounded, dropped, duplicated, or fabricated numbers).
fn restore_and_verify_table_numbers(headers: &mut [String], rows: &mut [Vec<String>], slots: &[String]) -> Result<(), String> {
    if slots.is_empty() {
        return Ok(());
    }
    let restore_cell = |cell: &mut String| -> Result<(), String> {
        for (idx, val) in slots.iter().enumerate() {
            let tok = lore_polish::lock::token(idx + 1);
            if cell.contains(&tok) {
                *cell = cell.replace(&tok, val);
            }
        }
        if cell.contains('⟦') || cell.contains('⟧') {
            return Err("模型回傳了無法還原的數字佔位符，沒有套用，請重試".into());
        }
        Ok(())
    };
    for h in headers.iter_mut() {
        restore_cell(h)?;
    }
    for r in rows.iter_mut() {
        for c in r.iter_mut() {
            restore_cell(c)?;
        }
    }
    let mut expected: Vec<String> = slots.to_vec();
    expected.sort();
    let mut actual: Vec<String> = headers
        .iter()
        .chain(rows.iter().flatten())
        .flat_map(|cell| lore_polish::lock::lock_numbers(cell).slots)
        .collect();
    actual.sort();
    if actual != expected {
        return Err("模型改動或遺漏了表格數字，沒有套用，請重試".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const TABLE: &str = "\\begin{table}\n\\caption{Widget accuracy}\\label{tab:main}\n\\begin{tabular}{ll}\n\\toprule\nMethod & Wug bank sorting accuracy \\\\\n\\midrule\nA & 0.91 \\\\\n\\botrule\n\\end{tabular}\n\\end{table}";

    /// A server state over a temporary workspace whose only engine is the script.
    fn state(ws: &Path, script: &serde_json::Value) -> (Shared, Arc<llm::Scripted>) {
        let script = Arc::new(llm::Scripted::parse(&script.to_string()).unwrap());
        let tasks = llm::Llm::task_table(None).unwrap();
        let layout = lore_llm::local::Layout::shared(&ws.join("models"));
        let mut llm = llm::Llm::new(lore_llm::catalog::Catalog::bundled(), tasks, None, layout, llm::EngineConfig { url: None, model: None }, None);
        llm.mock = Some(script.clone());
        let loaded = crate::Loaded { profile: None, issues: vec![], error: None, path: ws.join("profile"), workspace: Some(ws.to_path_buf()), demo: false };
        let state = Arc::new(crate::AppState {
            loaded: tokio::sync::RwLock::new(loaded),
            llm: Arc::new(llm),
            models: Arc::new(Default::default()),
            paths: crate::Paths::from_repo(),
            soft_cache: Default::default(),
            template_cache: Default::default(),
            venue_summary_cache: Default::default(),
            cancel_tokens: Default::default(),
        });
        (state, script)
    }

    // A term renamed in one table must reach the paragraphs, notation and equations of the whole paper.
    #[tokio::test]
    async fn preserves_tablefix_cross_table_consistency() {
        let root = tempfile::tempdir().unwrap();
        let ws = root.path().join("ws");
        let dir = ws.join("papers/P");
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/methods}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        std::fs::write(dir.join("notation.json"), r#"{"version":1,"entries":[{"id":"a1","kind":"abbrev","short":"WBS","long":"wug bank sorting"}]}"#).unwrap();
        let section = |file: &str, title: &str, paragraphs: &[&str]| pc_core::paper::Section { file: file.into(), title: title.into(), paragraphs: paragraphs.iter().map(|p| p.to_string()).collect(), tail: String::new() };
        let cited_methods = "The wug bank sorting score of Table~\\ref{tab:main} follows one definition.";
        let cited_results = "Table~\\ref{tab:main} lists the wug bank sorting accuracy of each method.";
        let uncited = "An unrelated remark about clamps.";
        let equation = "\\begin{equation}\\label{eq:acc}\nq = c / n\n\\end{equation}";
        open::write_section(&dir, &section("methods.tex", "Methods", &[cited_methods, equation, uncited])).unwrap();
        open::write_section(&dir, &section("results.tex", "Results", &[cited_results, TABLE])).unwrap();
        let sections = open::sections(&dir);
        let at = |text: &str| sections.iter().enumerate().find_map(|(si, s)| s.paragraphs.iter().position(|p| p == text).map(|pi| (si, pi))).unwrap();
        let ((ms, mp), (rs, rp), (ts, tp), (us, up)) = (at(cited_methods), at(cited_results), at(TABLE), at(uncited));

        let fix = |si: usize, pi: usize, old: &str, new: &str| json!({ "section_index": si, "paragraph_index": pi, "old_snippet": old, "new_snippet": new, "reason": "名稱一致" });
        let script = json!({ "pc-table-fix": [{
            "headers": ["Method", "WBS accuracy"],
            "rows": [["A", "0.91"]],
            "abbreviations": "WBS, wug bank sorting.",
            "term_changes": [{ "from": "Wug bank sorting accuracy", "to": "WBS accuracy", "reason": "縮寫" }],
            "paragraph_fixes": [
                fix(rs, rp, "wug bank sorting accuracy", "WBS accuracy"),
                fix(ms, mp, "words that are not there", "WBS"),
                fix(us, up, "clamps", "WBS")
            ],
            "notation_sync": [{ "kind": "abbrev", "short": "WBA", "long": "wug bank accuracy", "status": "new" }],
            "equation_checks": [{ "equation_label": "eq:acc", "symbol": "q", "status": "missing_in_notation" }]
        }] });
        let (s, script) = state(&ws, &script);
        let req = FixRequest { table: textable::parse(TABLE).unwrap(), section_index: Some(ts), paragraph_index: Some(tp), engine: None, mode: None };
        let done = run_table_fix(&s, &dir, &req).await.unwrap();

        // the model is shown everything the new names must agree with
        let asked = script.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        let (task, prompt) = &asked[0];
        assert_eq!(task, "pc-table-fix");
        for part in [cited_methods, cited_results, "q = c / n", "eq:acc", "wug bank sorting", "WBS", "tab:main"] {
            assert!(prompt.contains(part), "`{part}` is missing:\n{prompt}");
        }
        assert!(!prompt.contains(uncited), "{prompt}");

        // only a fix that quotes a citing paragraph is offered
        assert_eq!(done.paragraph_fixes.len(), 1, "{:?}", done.paragraph_fixes);
        let offered = &done.paragraph_fixes[0];
        assert_eq!((offered.section_index, offered.paragraph_index, offered.old_text.as_str()), (rs, rp, cited_results));
        assert_eq!(offered.new_text, "Table~\\ref{tab:main} lists the WBS accuracy of each method.");
        assert_eq!((done.term_changes.len(), done.notation_sync.len(), done.equation_checks.len()), (1, 1, 1));
        assert_eq!((done.table.label.as_deref(), done.table.caption.as_deref()), (Some("tab:main"), Some("Widget accuracy")));
        assert_eq!(open::sections(&dir)[rs].paragraphs[rp], cited_results, "nothing is written before the author applies it");

        // applying writes the table, the chosen paragraph and the registry; a paragraph edited meanwhile stays
        let stale = ParagraphFix { section_index: ms, section_file: "methods.tex".into(), section_title: "Methods".into(), paragraph_index: mp, old_text: "what the paragraph said before".into(), new_text: "overwritten".into(), reason: String::new() };
        let apply = ApplyFixRequest { section_index: ts, paragraph_index: tp, table: done.table.clone(), paragraph_fixes: vec![offered.clone(), stale], notation_sync: done.notation_sync.clone() };
        let reply = table_fix_apply(State(s.clone()), AxPath("P".into()), Json(apply)).await.into_response();
        assert_eq!(reply.status(), StatusCode::OK);
        let after = open::sections(&dir);
        assert_eq!(after[rs].paragraphs[rp], offered.new_text);
        assert_eq!(after[ms].paragraphs[mp], cited_methods);
        assert!(after[ts].paragraphs[tp].contains("WBS accuracy"), "{}", after[ts].paragraphs[tp]);
        let registry = Notation::load(&pc_core::paper::app_dir(&dir).join("notation.json")).unwrap();
        let shorts: Vec<_> = registry.entries.iter().filter_map(|e| e.short.as_deref()).collect();
        assert_eq!(shorts, ["WBS", "WBA"]);
    }

    fn paper_with(root: &Path) -> (std::path::PathBuf, std::path::PathBuf, (usize, usize)) {
        let ws = root.join("ws");
        let dir = ws.join("papers/P");
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        let cited = "Table~\\ref{tab:main} lists the wug bank sorting accuracy of each method.".to_string();
        open::write_section(&dir, &pc_core::paper::Section { file: "results.tex".into(), title: "Results".into(), paragraphs: vec![cited, TABLE.to_string()], tail: String::new() }).unwrap();
        let sections = open::sections(&dir);
        let at = sections.iter().enumerate().find_map(|(si, s)| s.paragraphs.iter().position(|p| p == TABLE).map(|pi| (si, pi))).unwrap();
        (ws, dir, at)
    }

    // The model's words are not the ones that were measured: the old widths would call a wider table fine.
    #[tokio::test]
    async fn edited_table_is_measured_after_the_edit() {
        assert!(texmeasure::pdflatex().is_some(), "NOT RUN: no pdflatex on this machine");
        let root = tempfile::tempdir().unwrap();
        let (ws, dir, (si, pi)) = paper_with(root.path());
        let long = "the share of synthetic wugs that the sorting bank put into the correct one of its many compartments on the first attempt (⟦1⟧)";
        let script = json!({ "pc-table-fix": [{ "headers": ["Method", "Accuracy"], "rows": [["A", long]] }] });
        let (s, _) = state(&ws, &script);
        // `article` has no `\botrule`: with it nothing is measured and the estimates answer instead
        let table = textable::parse(&TABLE.replace("\\botrule", "\\bottomrule")).unwrap();
        assert!(texmeasure::measure(&dir, &table).await.is_ok());
        let req = FixRequest { table, section_index: Some(si), paragraph_index: Some(pi), engine: None, mode: None };
        let done = run_table_fix(&s, &dir, &req).await.unwrap();
        assert!(done.table.rows[1][1].text.contains("compartments") && done.table.rows[1][1].text.contains("0.91"));
        assert!(done.layout_before.one_line, "{:?}", done.layout_before);
        assert!(!done.layout_after.one_line, "{:?}", done.layout_after);
    }

    #[tokio::test]
    async fn altered_table_number_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (ws, dir, (si, pi)) = paper_with(root.path());
        // local model alters 0.91 -> 0.95: refused before touching the table
        let script = json!({ "pc-table-fix": [{ "headers": ["Method", "Accuracy"], "rows": [["A", "0.95"]] }] });
        let (s, asked) = state(&ws, &script);
        let req = FixRequest { table: textable::parse(TABLE).unwrap(), section_index: Some(si), paragraph_index: Some(pi), engine: None, mode: None };
        let err = run_table_fix(&s, &dir, &req).await.unwrap_err();
        assert!(err.contains("表格數字"), "{err}");
        assert!(asked.asked.lock().unwrap()[0].1.contains("⟦1⟧"), "numbers must be sent as placeholders");
    }

    #[tokio::test]
    async fn legacy_tablefix_keeps_cross_table_context() {
        let root = tempfile::tempdir().unwrap();
        let (ws, dir, (si, pi)) = paper_with(root.path());
        let script = json!({ "pc-table-fix": [{ "headers": ["Method", "Accuracy"], "rows": [["A", "0.91"]] }] });
        let (s, script) = state(&ws, &script);
        // the manual button lays out without a model and keeps the author's words
        let mut req = FixRequest { table: textable::parse(TABLE).unwrap(), section_index: Some(si), paragraph_index: Some(pi), engine: None, mode: Some("layout_only".into()) };
        let laid = run_table_fix(&s, &dir, &req).await.unwrap();
        assert!(script.asked.lock().unwrap().is_empty());
        assert!(laid.tex.contains("Wug bank sorting accuracy") && laid.tex.contains("\\label{tab:main}"), "{}", laid.tex);
        // the model fix still sees the paragraphs that cite the table
        req.mode = None;
        run_table_fix(&s, &dir, &req).await.unwrap();
        let asked = script.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].1.contains("lists the wug bank sorting accuracy of each method"), "{}", asked[0].1);
    }

    // Under this class `\footnotesize` is 7 pt and `\scriptsize` 6 pt: a named size cannot keep the floor.
    #[tokio::test]
    async fn tablefix_never_sets_a_table_under_the_floor() {
        assert!(texmeasure::pdflatex().is_some(), "NOT RUN: no pdflatex on this machine");
        let root = tempfile::tempdir().unwrap();
        let (ws, dir, (si, pi)) = paper_with(root.path());
        std::fs::write(dir.join("synth.cls"), "\\ProvidesClass{synth}\n\\LoadClass{article}\n\\RequirePackage[T1]{fontenc}\n\\RequirePackage{lmodern}\n\\renewcommand\\footnotesize{\\fontsize{7}{8}\\selectfont}\n\\renewcommand\\scriptsize{\\fontsize{6}{7}\\selectfont}\n").unwrap();
        std::fs::write(dir.join("main.tex"), "\\documentclass{synth}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        let script = json!({ "pc-table-fix": [{ "headers": ["Method", "Accuracy"], "rows": [["A", "0.91"]], "footnotes": [{ "marker": "a", "text": "A synthetic note." }] }] });
        let (s, _) = state(&ws, &script);
        let table = textable::parse("\\begin{table}\n\\footnotesize\n\\begin{tabular}{ll}\n\\toprule\nMethod & Accuracy \\\\\n\\midrule\nA & 0.91 \\\\\n\\bottomrule\n\\end{tabular}\n\\begin{tablenotes}\n\\footnotesize\n\\item A synthetic note.\n\\end{tablenotes}\n\\end{table}").unwrap();
        for mode in [Some("layout_only".to_string()), None] {
            let req = FixRequest { table: table.clone(), section_index: Some(si), paragraph_index: Some(pi), engine: None, mode: mode.clone() };
            let done = run_table_fix(&s, &dir, &req).await.unwrap();
            let font_pt = done.table.font.as_deref().and_then(textable::explicit_pt).unwrap_or_else(|| panic!("{mode:?}: {}", done.tex));
            let mut packages = done.packages.clone();
            packages.push("threeparttable".into());
            // as LaTeX prints it
            let render = pc_core::table_compliance::RenderCandidate { id: "r".into(), candidate_id: "c".into(), label: String::new(), table: done.table.clone(), packages, font_pt, colsep_pt: 0.0 };
            let m = texmeasure::measure_batch(&dir, &[render]).await.unwrap().remove(0);
            assert!(m.body_pt >= 7.95 && m.note_pt.is_some_and(|n| n >= 6.95), "{mode:?} {m:?}\n{}", done.tex);
        }
    }

    // Sizes the class could not be asked for are the tool's own, and the author has to know.
    #[tokio::test]
    async fn unmeasured_class_sizes_are_told_to_the_author() {
        assert!(texmeasure::pdflatex().is_some(), "NOT RUN: no pdflatex on this machine");
        let root = tempfile::tempdir().unwrap();
        let (ws, dir, (si, pi)) = paper_with(root.path());
        std::fs::write(dir.join("main.tex"), "\\documentclass{nosuchclass}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        let (s, _) = state(&ws, &json!({}));
        let table = textable::parse("\\begin{table}\n\\begin{tabular}{ll}\nMethod & Accuracy \\\\\nA & 0.91 \\\\\n\\end{tabular}\n\\end{table}").unwrap();
        let req = FixRequest { table, section_index: Some(si), paragraph_index: Some(pi), engine: None, mode: Some("layout_only".into()) };
        let done = run_table_fix(&s, &dir, &req).await.unwrap();
        assert!(done.summary.contains("量不到期刊類別的表格字級"), "{}", done.summary);
    }
}
