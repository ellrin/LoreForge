//! Deterministic LaTeX table layout solver and content density analyzer.
//!
//! Encodes journal typography rules (Springer Nature / JIIM, AMA / JAMA /
//! Radiology, IEEE, Elsevier) with a hard 7 pt (`\scriptsize`) readability
//! floor, exact `pt`-budget column sizing, short-pure-numeric right-alignment,
//! bold headers, inter-row breathing gaps (`\\[4pt]`) on wrapped rows, and
//! structured diagnostics for high-word-count tables (bloated `Notes` columns,
//! cells > 45 chars / > 3 lines, unexplained internal slugs, transpose / split
//! / `longtable` triggers).

use crate::textable::{Measured, TexTable};
use serde::{Deserialize, Serialize};

/// Hard typography limits (pt and visible character counts).
pub const FONT_SMALL: &str = "small"; // 9 pt
pub const FONT_DEFAULT: &str = "footnotesize"; // 8 pt
pub const FONT_FLOOR: &str = "scriptsize"; // 7 pt absolute floor (never \tiny)

pub const CHAR_PT_9: f64 = 4.85;
pub const CHAR_PT_8: f64 = 4.35;
pub const CHAR_PT_7: f64 = 3.85;

pub const SOFT_CELL_CHARS: usize = 30;
pub const HARD_CELL_CHARS: usize = 45;
pub const BLOATED_COL_CHARS: usize = 35;
pub const MAX_HEADER_CHARS: usize = 18;
pub const MAX_CELL_LINES: usize = 3;
pub const MAX_PORTRAIT_ROWS: usize = 22;
pub const MAX_LANDSCAPE_COLS: usize = 10;

/// Journal footnote marker convention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootnoteStyle {
    /// Lowercase superscript letters: `$^a, ^b, ^c$` (Springer Nature, Elsevier, IEEE).
    Letters,
    /// AMA symbol sequence: `$^*, ^\dagger, ^\ddagger, ^\S, ^\P, ^\#$` (JAMA, Radiology).
    AmaSymbols,
}

/// Page geometry for a LaTeX document class (all widths in TeX points).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocGeometry {
    pub doc_class: String,
    pub single_pt: f64,
    pub wide_pt: f64,
    pub landscape_pt: f64,
    pub two_col: bool,
    /// Springer Nature `sn-jnl` resets font size inside `tabular` unless injected into `>{...}p{...}`.
    pub resets_tabular_font: bool,
    pub footnote_style: FootnoteStyle,
}

impl DocGeometry {
    pub fn for_class(doc_class: &str) -> Self {
        let lower = doc_class.to_ascii_lowercase();
        if lower.contains("sn-jnl") || lower.contains("springer") {
            Self {
                doc_class: "sn-jnl".into(),
                single_pt: 372.0,
                wide_pt: 372.0,
                landscape_pt: 620.0,
                two_col: false,
                resets_tabular_font: true,
                footnote_style: FootnoteStyle::Letters,
            }
        } else if lower.contains("ieeetran") || lower.contains("ieee") {
            Self {
                doc_class: "IEEEtran".into(),
                single_pt: 252.0,
                wide_pt: 516.0,
                landscape_pt: 640.0,
                two_col: true,
                resets_tabular_font: false,
                footnote_style: FootnoteStyle::Letters,
            }
        } else if lower.contains("elsarticle") {
            let two_col = lower.contains("5p") || lower.contains("twocolumn");
            Self {
                doc_class: "elsarticle".into(),
                single_pt: if two_col { 222.0 } else { 468.0 },
                wide_pt: 468.0,
                landscape_pt: 640.0,
                two_col,
                resets_tabular_font: false,
                footnote_style: FootnoteStyle::Letters,
            }
        } else if lower.contains("jama") || lower.contains("radiology") || lower.contains("ama") {
            Self {
                doc_class: doc_class.to_string(),
                single_pt: 390.0,
                wide_pt: 516.0,
                landscape_pt: 640.0,
                two_col: false,
                resets_tabular_font: false,
                footnote_style: FootnoteStyle::AmaSymbols,
            }
        } else {
            let two_col = lower.contains("twocolumn");
            Self {
                doc_class: if doc_class.trim().is_empty() { "article".into() } else { doc_class.to_string() },
                single_pt: if two_col { 240.0 } else { 390.0 },
                wide_pt: if two_col { 504.0 } else { 390.0 },
                landscape_pt: 620.0,
                two_col,
                resets_tabular_font: false,
                footnote_style: FootnoteStyle::Letters,
            }
        }
    }

    /// Detect class and options from a paper's `main.tex` preamble.
    pub fn from_main_tex(main_tex: &str) -> Self {
        for line in main_tex.lines() {
            let t = line.trim();
            if t.starts_with('%') {
                continue;
            }
            if let Some(rest) = t.strip_prefix("\\documentclass") {
                let mut opts = String::new();
                let mut after = rest.trim_start();
                if let Some(r) = after.strip_prefix('[') {
                    if let Some((o, rem)) = r.split_once(']') {
                        opts = o.to_string();
                        after = rem.trim_start();
                    }
                }
                if let Some(r) = after.strip_prefix('{') {
                    if let Some((cls, _)) = r.split_once('}') {
                        let combined = if opts.is_empty() {
                            cls.trim().to_string()
                        } else {
                            format!("{}[{}]", cls.trim(), opts.trim())
                        };
                        return Self::for_class(&combined);
                    }
                }
            }
        }
        Self::for_class("article")
    }

    /// Override default widths with real `pdflatex` measurements when available.
    pub fn with_measured(&self, m: &Measured) -> Self {
        let mut g = self.clone();
        if m.columnwidth > 100.0 {
            g.single_pt = m.columnwidth;
        }
        if m.textwidth > 100.0 {
            g.wide_pt = m.textwidth;
            g.two_col = m.textwidth > m.columnwidth * 1.3;
        }
        if m.textheight > 200.0 {
            g.landscape_pt = m.textheight;
        }
        g
    }
}

/// Cell-level density issue detected by the analyzer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LongCell {
    pub row: usize,
    pub col: usize,
    pub chars: usize,
    pub est_lines: usize,
}

/// Structured diagnostic & layout solution returned by [`analyze`] and [`apply_layout`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayoutReport {
    pub doc_class: String,
    pub env: String,
    pub font: String,
    pub font_pt: u8,
    pub avail_pt: f64,
    pub used_pt: f64,
    pub colsep_pt: f64,
    pub stretch: f64,
    pub row_gap_pt: f64,
    pub max_cell_lines: usize,
    pub max_header_lines: usize,
    pub col_widths_pt: Vec<f64>,
    pub col_numeric: Vec<bool>,
    pub needs_compression: bool,
    pub bloated_cols: Vec<usize>,
    pub long_cells: Vec<LongCell>,
    pub unexplained_slugs: Vec<String>,
    pub should_transpose: bool,
    pub should_split: bool,
    pub should_longtable: bool,
    pub advice: Vec<String>,
}

/// Approximate visible character length of a LaTeX cell (stripping simple formatting macros).
pub fn visible_len(s: &str) -> usize {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            let cmd: String = chars[start..i].iter().collect();
            if cmd.is_empty() && i < chars.len() {
                // Escaped punctuation like \% or \_ counts as 1 visible char.
                out.push(chars[i]);
                i += 1;
                continue;
            }
            match cmd.as_str() {
                // Formatting wrappers: keep their brace contents.
                "textbf" | "textit" | "emph" | "textrm" | "textsf" | "texttt" | "mathrm"
                | "mathbf" | "text" | "underline" => {}
                // Math symbols that render as ~1 visible glyph.
                "pm" | "mp" | "times" | "cdot" | "approx" | "sim" | "le" | "leq" | "ge" | "geq"
                | "ne" | "neq" | "to" | "rightarrow" | "leftarrow" | "Delta" | "delta" | "alpha"
                | "beta" | "gamma" | "mu" | "sigma" | "cup" | "cap" | "dagger" | "ddagger"
                | "checkmark" => out.push('X'),
                // Superscript markers are narrow.
                "footnotemark" | "tnote" => {
                    if i < chars.len() && (chars[i] == '[' || chars[i] == '{') {
                        let close = if chars[i] == '[' { ']' } else { '}' };
                        while i < chars.len() && chars[i] != close {
                            i += 1;
                        }
                        if i < chars.len() {
                            i += 1;
                        }
                    }
                    out.push('a');
                }
                _ => {}
            }
        } else if c == '{' || c == '}' || c == '$' || c == '^' {
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").chars().count()
}

/// True ONLY for short, pure numeric/interval/percent cells suitable for right alignment.
/// Rejects compound multi-part results (`;`, `/`, `vs`, prose words) so they left-align cleanly.
pub fn is_short_pure_numeric(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed == "---" || trimmed == "--" || trimmed == "—" || trimmed == "–" || trimmed == "999" || trimmed == "N/A" || trimmed == "NA" {
        return true;
    }
    let vis = visible_len(trimmed);
    if vis > 14 {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains(';') || trimmed.contains('/') || lower.contains(" vs ") || lower.contains("per ") || lower.contains(" to ") {
        return false;
    }
    let stripped = trimmed
        .replace("\\textbf{", "")
        .replace("\\textit{", "")
        .replace("\\emph{", "")
        .replace("\\ensuremath{", "")
        .replace("\\pm", "")
        .replace("\\approx", "")
        .replace("\\le", "")
        .replace("\\leq", "")
        .replace("\\ge", "")
        .replace("\\geq", "")
        .replace("\\%", "%")
        .replace(['$', '{', '}', '^'], "");
    let has_digit = stripped.chars().any(|c| c.is_ascii_digit());
    if !has_digit {
        return false;
    }
    stripped.chars().all(|c| {
        c.is_ascii_digit()
            || matches!(
                c,
                '.' | ',' | '-' | '+' | '–' | '—' | '%' | '(' | ')' | '[' | ']' | ' ' | '<' | '>' | '=' | '±' | '≤' | '≥' | '≈' | '*' | '†' | '‡' | 'a' | 'b' | 'c' | 'd'
            )
    })
}

/// Detect internal script/experiment slugs (e.g. `ptx_adj`, `a2_in22k`, `fb_in22k`) that should
/// be translated into reader-facing terminology.
pub fn detect_unexplained_slugs(s: &str) -> Vec<String> {
    let mut found = Vec::new();
    for raw in s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '\\')) {
        let tok = raw.replace("\\_", "_");
        if tok.contains('_') && !tok.starts_with('\\') && tok.len() >= 4 {
            // Skip LaTeX math subscripts like `F_1` or `p_0` (single char before `_`).
            if let Some((left, right)) = tok.split_once('_') {
                if left.len() >= 2 && right.len() >= 2 && !found.contains(&tok) {
                    found.push(tok);
                }
            }
        }
    }
    found
}

fn char_pt(font: &str) -> f64 {
    match font {
        FONT_SMALL => CHAR_PT_9,
        FONT_FLOOR => CHAR_PT_7,
        _ => CHAR_PT_8,
    }
}

fn font_pt_num(font: &str) -> u8 {
    match font {
        FONT_SMALL => 9,
        FONT_FLOOR => 7,
        _ => 8,
    }
}

fn is_notes_header(h: &str) -> bool {
    let l = h.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "note" | "notes" | "comment" | "comments" | "remark" | "remarks" | "details" | "explanation" | "caveat" | "caveats"
    )
}

fn colsep_for(ncols: usize, font: &str) -> f64 {
    if font == FONT_FLOOR {
        3.0
    } else if ncols <= 4 {
        5.0
    } else if ncols == 5 {
        4.0
    } else {
        3.5
    }
}

fn stretch_for(font: &str) -> f64 {
    if font == FONT_FLOOR { 1.20 } else { 1.25 }
}

/// Estimate proportional `p{...}` column widths and maximum wrapped lines for a given
/// `(avail_pt, font, colsep_pt)`.
fn budget_columns(
    rows: &[Vec<String>],
    col_numeric: &[bool],
    avail_pt: f64,
    font: &str,
    colsep_pt: f64,
) -> (Vec<f64>, usize, usize) {
    let ncols = col_numeric.len();
    if ncols == 0 {
        return (vec![], 0, 0);
    }
    let cpt = char_pt(font);
    let safety = 4.0;
    let total_colsep = (2 * ncols) as f64 * colsep_pt;
    let usable = (avail_pt - total_colsep - safety).max(60.0);

    // Compute natural desired width per column (pt), capping runaway prose columns so they wrap
    // rather than starving short numeric columns.
    let mut header_lens = vec![4usize; ncols];
    let mut header_max_word = vec![4usize; ncols];
    let mut data_max_lens = vec![4usize; ncols];
    let mut p90_lens = vec![4usize; ncols];
    let max_word = |s: &str| -> usize {
        s.split(|c: char| c.is_whitespace() || c == '/' || c == '-')
            .map(visible_len)
            .max()
            .unwrap_or(4)
    };
    for c in 0..ncols {
        if let Some(first) = rows.first().and_then(|r| r.get(c)) {
            header_lens[c] = visible_len(first).max(4);
            header_max_word[c] = max_word(first).max(4);
        }
        let mut lens: Vec<usize> = rows
            .iter()
            .skip(1)
            .filter_map(|r| r.get(c))
            .map(|s| visible_len(s))
            .collect();
        if !lens.is_empty() {
            lens.sort_unstable();
            data_max_lens[c] = (*lens.last().unwrap_or(&4)).max(4);
            let idx = ((lens.len() as f64 * 0.90).ceil() as usize).saturating_sub(1).min(lens.len() - 1);
            p90_lens[c] = lens[idx].max(4);
        }
    }

    let mut desired = vec![0.0f64; ncols];
    let mut min_w = vec![0.0f64; ncols];
    for c in 0..ncols {
        // Bold headers are ~10% wider than body glyphs; ensure no single header word overflows.
        let word_floor = (header_max_word[c] as f64 * cpt * 1.12 + 5.0).clamp(36.0, 92.0);
        if col_numeric[c] {
            let need_chars = data_max_lens[c].max((header_lens[c] + 1) / 2).max(header_max_word[c]).max(5);
            desired[c] = (need_chars as f64 * cpt * 1.10 + 6.0).max(word_floor).clamp(40.0, 100.0);
            min_w[c] = (data_max_lens[c].max(4) as f64 * cpt + 4.0).max(word_floor).clamp(36.0, 92.0);
        } else {
            // Aim for <= 2 lines for typical text cells.
            let target_chars = ((p90_lens[c] as f64 / 2.0).ceil() as usize)
                .max((header_lens[c] as f64 / 2.0).ceil() as usize)
                .clamp(10, 34);
            desired[c] = (target_chars as f64 * cpt + 6.0).max(word_floor).clamp(48.0, 180.0);
            min_w[c] = word_floor.max(44.0);
        }
    }

    let sum_desired: f64 = desired.iter().sum();
    let mut widths = if sum_desired <= usable {
        // Distribute spare width gently across non-numeric columns (or proportionally if all numeric).
        let spare = usable - sum_desired;
        let text_cols: Vec<usize> = (0..ncols).filter(|&c| !col_numeric[c]).collect();
        let mut w = desired.clone();
        if !text_cols.is_empty() {
            let text_sum: f64 = text_cols.iter().map(|&c| w[c]).sum::<f64>().max(1.0);
            for c in text_cols {
                w[c] += spare * (w[c] / text_sum);
            }
        } else {
            for item in &mut w {
                *item += spare / ncols as f64;
            }
        }
        w
    } else {
        // Scale down proportionally while respecting minimum widths.
        let mut w = vec![0.0; ncols];
        let sum_min: f64 = min_w.iter().sum();
        if sum_min >= usable {
            let k = usable / sum_min.max(1.0);
            for c in 0..ncols {
                w[c] = (min_w[c] * k).max(24.0);
            }
        } else {
            let extra_avail = usable - sum_min;
            let extra_want: f64 = (0..ncols).map(|c| (desired[c] - min_w[c]).max(0.0)).sum::<f64>().max(1.0);
            for c in 0..ncols {
                w[c] = min_w[c] + extra_avail * ((desired[c] - min_w[c]).max(0.0) / extra_want);
            }
        }
        w
    };

    // Round to 0.5 pt and ensure exact sum <= usable.
    for item in &mut widths {
        *item = (*item * 2.0).floor() / 2.0;
    }

    // Estimate max wrapped lines in header and data rows.
    let est_lines = |len: usize, w_pt: f64| -> usize {
        if len == 0 {
            return 1;
        }
        let chars_per_line = (w_pt / cpt).floor().max(4.0);
        ((len as f64) / chars_per_line).ceil() as usize
    };

    let mut max_header_lines = 1usize;
    let mut max_cell_lines = 1usize;
    for c in 0..ncols {
        max_header_lines = max_header_lines.max(est_lines(header_lens[c], widths[c]));
        for row in rows.iter().skip(1) {
            if let Some(cell) = row.get(c) {
                max_cell_lines = max_cell_lines.max(est_lines(visible_len(cell), widths[c]));
            }
        }
    }
    (widths, max_header_lines, max_cell_lines)
}

/// Analyze a [`TexTable`] against journal geometry and hard readability constraints without
/// mutating it.
pub fn analyze(t: &TexTable, geom: &DocGeometry, measured: Option<&Measured>) -> LayoutReport {
    let g = match measured {
        Some(m) => geom.with_measured(m),
        None => geom.clone(),
    };
    let ncols = t.cols.len().max(t.rows.first().map(|r| r.len()).unwrap_or(0));
    let raw_rows: Vec<Vec<String>> = t
        .rows
        .iter()
        .map(|row| row.iter().map(|c| c.text.clone()).collect())
        .collect();
    let data_rows = raw_rows.len().saturating_sub(1);

    // Determine which columns are short pure numeric (right-alignable).
    let mut col_numeric = vec![false; ncols];
    for c in 0..ncols {
        if c == 0 {
            col_numeric[c] = false; // First stub column is always left-aligned.
            continue;
        }
        let cells: Vec<&str> = raw_rows
            .iter()
            .skip(1)
            .filter_map(|r| r.get(c).map(String::as_str))
            .filter(|s| !s.trim().is_empty())
            .collect();
        col_numeric[c] = !cells.is_empty() && cells.iter().all(|s| is_short_pure_numeric(s));
    }

    // Detect bloated prose columns (e.g. `Notes`) and unexplained slugs.
    let mut bloated_cols = Vec::new();
    let mut unexplained_slugs = Vec::new();
    for c in 0..ncols {
        let header = raw_rows.first().and_then(|r| r.get(c)).map(String::as_str).unwrap_or("");
        let mut long_count = 0usize;
        let mut non_empty = 0usize;
        for row in raw_rows.iter().skip(1) {
            if let Some(cell) = row.get(c) {
                if !cell.trim().is_empty() {
                    non_empty += 1;
                    if visible_len(cell) > BLOATED_COL_CHARS {
                        long_count += 1;
                    }
                }
                for slug in detect_unexplained_slugs(cell) {
                    if !unexplained_slugs.contains(&slug) {
                        unexplained_slugs.push(slug);
                    }
                }
            }
        }
        for slug in detect_unexplained_slugs(header) {
            if !unexplained_slugs.contains(&slug) {
                unexplained_slugs.push(slug);
            }
        }
        if (is_notes_header(header) && non_empty > 0 && long_count > 0)
            || (non_empty > 0 && long_count * 2 >= non_empty && !col_numeric[c] && c > 0)
        {
            bloated_cols.push(c);
        }
    }

    // Escalation ladder:
    // 1) Portrait `table` @ 8pt (`footnotesize`)
    // 2) Portrait `table` @ 7pt (`scriptsize`, hard floor)
    // 3) Two-column `table*` @ 8pt -> 7pt (when two-col class)
    // 4) Landscape `sidewaystable` @ 8pt -> 7pt
    let mut candidates: Vec<(&str, f64, &str)> = vec![
        ("table", g.single_pt, FONT_DEFAULT),
        ("table", g.single_pt, FONT_FLOOR),
    ];
    if g.two_col && g.wide_pt > g.single_pt + 20.0 {
        candidates.push(("table*", g.wide_pt, FONT_DEFAULT));
        candidates.push(("table*", g.wide_pt, FONT_FLOOR));
    }
    candidates.push(("sidewaystable", g.landscape_pt, FONT_DEFAULT));
    candidates.push(("sidewaystable", g.landscape_pt, FONT_FLOOR));

    let mut chosen = ("table", g.single_pt, FONT_DEFAULT, 5.0, vec![], 1usize, 1usize);
    let mut picked = false;
    for (env, avail_pt, font) in &candidates {
        let colsep = colsep_for(ncols, font);
        let (widths, max_hl, max_cl) = budget_columns(&raw_rows, &col_numeric, *avail_pt, font, colsep);
        let max_cols_ok = match (*env, *font) {
            ("table", FONT_DEFAULT) => ncols <= 5,
            ("table", FONT_FLOOR) => ncols <= 6,
            ("table*", _) => ncols <= 8,
            _ => ncols <= MAX_LANDSCAPE_COLS,
        };
        if max_cols_ok && max_cl <= MAX_CELL_LINES && max_hl <= 3 {
            chosen = (*env, *avail_pt, *font, colsep, widths, max_hl, max_cl);
            picked = true;
            break;
        }
        // Keep last candidate as fallback if nothing satisfies <= 3 lines.
        chosen = (*env, *avail_pt, *font, colsep, widths, max_hl, max_cl);
    }

    let (env, avail_pt, font, colsep_pt, widths, max_header_lines, max_cell_lines) = chosen;
    let stretch = stretch_for(font);
    let row_gap_pt = if max_cell_lines >= 2 {
        if font == FONT_FLOOR { 3.0 } else { 4.0 }
    } else {
        0.0
    };
    let used_pt = widths.iter().sum::<f64>() + (2 * ncols) as f64 * colsep_pt;

    // Identify individual long cells under the chosen column widths.
    let cpt = char_pt(font);
    let mut long_cells = Vec::new();
    for (ri, row) in raw_rows.iter().enumerate() {
        for (ci, cell) in row.iter().enumerate() {
            let len = visible_len(cell);
            let w = widths.get(ci).copied().unwrap_or(80.0);
            let lines = ((len as f64) / (w / cpt).floor().max(4.0)).ceil() as usize;
            let over = if ri == 0 {
                len > MAX_HEADER_CHARS * 2 || lines > 2
            } else {
                len > HARD_CELL_CHARS || lines > MAX_CELL_LINES
            };
            if over {
                long_cells.push(LongCell {
                    row: ri,
                    col: ci,
                    chars: len,
                    est_lines: lines,
                });
            }
        }
    }

    let should_transpose = ncols >= 6 && data_rows >= 2 && ncols > data_rows * 2;
    let should_split = !picked || ncols > MAX_LANDSCAPE_COLS;
    let should_longtable = data_rows > MAX_PORTRAIT_ROWS;
    let needs_compression = !bloated_cols.is_empty()
        || !long_cells.is_empty()
        || !unexplained_slugs.is_empty()
        || !picked
        || max_cell_lines > MAX_CELL_LINES;

    let mut advice = Vec::new();
    if !bloated_cols.is_empty() {
        let names: Vec<String> = bloated_cols
            .iter()
            .filter_map(|&c| raw_rows.first().and_then(|r| r.get(c)).cloned())
            .collect();
        advice.push(format!(
            "偵測到長說明欄（{}），建議改用上標註腳（$^a, ^b$）下放至 tablenotes",
            names.join("、")
        ));
    }
    if !long_cells.is_empty() {
        advice.push(format!(
            "有 {} 個儲存格超過 {} 字元或超過 {} 行，建議使用標準簡稱與表底 Abbreviations 註腳",
            long_cells.len(),
            HARD_CELL_CHARS,
            MAX_CELL_LINES
        ));
    }
    if !unexplained_slugs.is_empty() {
        advice.push(format!(
            "偵測到未轉換的內部代號（{}），建議改寫為讀者可懂的臨床／方法學名詞",
            unexplained_slugs.join(", ")
        ));
    }
    if env == "sidewaystable" {
        advice.push("直排在 7pt 底線下仍過寬，已升級為橫排 sidewaystable".into());
    } else if env == "table*" {
        advice.push("單欄寬度不足，已升級為跨雙欄 table*".into());
    }
    if should_transpose {
        advice.push("欄數遠多於列數，建議考慮行列轉置（Transpose）".into());
    }
    if should_split {
        advice.push("即使橫排 7pt 底線仍超標，建議拆分為 Table Xa / Xb 或將輔助細節移至 Supplementary Table".into());
    }
    if should_longtable {
        advice.push(format!("資料列達 {} 列（超過 {} 列上限），建議改用 longtable 跨頁排表", data_rows, MAX_PORTRAIT_ROWS));
    }

    LayoutReport {
        doc_class: g.doc_class,
        env: env.to_string(),
        font: font.to_string(),
        font_pt: font_pt_num(font),
        avail_pt,
        used_pt,
        colsep_pt,
        stretch,
        row_gap_pt,
        max_cell_lines,
        max_header_lines,
        col_widths_pt: widths,
        col_numeric,
        needs_compression,
        bloated_cols,
        long_cells,
        unexplained_slugs,
        should_transpose,
        should_split,
        should_longtable,
        advice,
    }
}

/// Apply the deterministic layout solution onto `t` in-place:
/// - enforces 8pt default / 7pt hard floor (never `\tiny` or `\resizebox`),
/// - injects `>{\footnotesize\raggedright\arraybackslash}p{...pt}` / `\raggedleft` column specs,
/// - bolds header cells,
/// - sets `\tabcolsep`, `\arraystretch`, and `\\[4pt]` / `\\[3pt]` row breathing gaps when rows wrap.
pub fn apply_layout(t: &mut TexTable, geom: &DocGeometry, measured: Option<&Measured>) -> LayoutReport {
    let report = analyze(t, geom, measured);
    if t.rows.is_empty() || report.col_widths_pt.is_empty() {
        return report;
    }

    // 1. Environment & font (never \tiny; never \resizebox).
    t.env = report.env.clone();
    if t.env == "sidewaystable" {
        t.placement = None;
    } else if t.placement.is_none() {
        t.placement = Some("t".into());
    }
    t.font = Some(report.font.clone());
    t.width = None;
    t.fill = false;
    t.before.retain(|l| {
        let s = l.trim();
        !s.contains("\\resizebox")
            && !s.contains("\\tiny")
            && !s.contains("\\scriptsize")
            && !s.contains("\\footnotesize")
            && !s.contains("\\tabcolsep")
            && s != "{"
            && s != "}"
    });

    // 2. Spacing & row breathing gaps.
    t.stretch = Some(format!("{:.2}", report.stretch));
    t.colsep = Some(format!("{:.1}pt", report.colsep_pt).replace(".0pt", "pt"));
    t.gaps = vec![None; t.rows.len()];
    if report.row_gap_pt > 0.0 && t.rows.len() > 2 {
        let gap = format!("{:.0}pt", report.row_gap_pt);
        for r in 1..(t.rows.len() - 1) {
            t.gaps[r] = Some(gap.clone());
        }
    }

    // 3. Bold header row (row 0) unless already bolded.
    if let Some(header) = t.rows.first_mut() {
        for cell in header.iter_mut() {
            let trimmed = cell.text.trim();
            if !trimmed.is_empty() && !trimmed.starts_with("\\textbf{") {
                cell.text = format!("\\textbf{{{trimmed}}}");
            }
        }
    }

    // 4. Column specs with explicit pt budgets + font injection (safe on sn-jnl.cls).
    let size_cmd = format!("\\{}", report.font);
    t.cols = report
        .col_widths_pt
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let align = if report.col_numeric.get(i).copied().unwrap_or(false) {
                "\\raggedleft"
            } else {
                "\\raggedright"
            };
            format!(">{{{size_cmd}{align}\\arraybackslash}}p{{{w:.1}pt}}")
        })
        .collect();

    report
}

/// Format left-aligned `tablenotes` lines for `TexTable::after` (works in `sn-jnl` and `threeparttable`).
pub fn format_tablenotes(
    footnotes: &[(String, String)],
    abbreviations_line: Option<&str>,
    general_notes: &[String],
) -> Vec<String> {
    if footnotes.is_empty() && abbreviations_line.is_none() && general_notes.is_empty() {
        return vec![];
    }
    let mut lines = vec![
        "\\begin{tablenotes}[flushleft]".to_string(),
        "\\footnotesize".to_string(),
    ];
    for note in general_notes {
        let n = note.trim();
        if !n.is_empty() {
            lines.push(format!("\\item {n}"));
        }
    }
    for (mark, body) in footnotes {
        let m = mark.trim();
        let b = body.trim();
        if b.is_empty() {
            continue;
        }
        if m.is_empty() {
            lines.push(format!("\\item {b}"));
        } else {
            let formatted_mark = if m.starts_with('$') {
                m.to_string()
            } else {
                format!("$^{{{m}}}$")
            };
            lines.push(format!("\\item[{formatted_mark}] {b}"));
        }
    }
    if let Some(abbrev) = abbreviations_line {
        let a = abbrev.trim();
        if !a.is_empty() {
            let cleaned = a
                .strip_prefix("Abbreviations:")
                .or_else(|| a.strip_prefix("Abbreviation:"))
                .map(str::trim)
                .unwrap_or(a);
            let label = if cleaned.contains(';') {
                "Abbreviations:"
            } else {
                "Abbreviation:"
            };
            lines.push(format!("\\item \\textit{{{label}}} {cleaned}"));
        }
    }
    lines.push("\\end{tablenotes}".to_string());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::textable::{self, Cell, Rule};

    fn make_table(headers: &[&str], rows: &[&[&str]]) -> TexTable {
        let mut t = TexTable {
            env: "table".into(),
            cols: vec!["l".into(); headers.len()],
            ..Default::default()
        };
        let to_cells = |r: &[&str]| {
            r.iter()
                .map(|s| Cell {
                    text: (*s).into(),
                    colspan: 1,
                    rowspan: 1,
                    covered: false,
                    align: None,
                })
                .collect()
        };
        t.rows.push(to_cells(headers));
        for r in rows {
            t.rows.push(to_cells(r));
        }
        t.rules = vec![vec![]; t.rows.len() + 1];
        t.rules[0].push(Rule { kind: "toprule".into(), from: None, to: None, trim: None });
        t.rules[1].push(Rule { kind: "midrule".into(), from: None, to: None, trim: None });
        let last = t.rules.len() - 1;
        t.rules[last].push(Rule { kind: "botrule".into(), from: None, to: None, trim: None });
        t
    }

    #[test]
    fn never_drops_below_7pt_floor_and_escalates_to_sidewaystable() {
        let geom = DocGeometry::for_class("sn-jnl");
        let headers = ["Model", "PTX", "HTX", "Rib", "Clav", "Ext1", "Ext2", "FROC"];
        let rows: &[&[&str]] = &[
            &["Ark+ @768", "0.912", "0.884", "0.841", "0.903", "0.895", "0.870", "0.45"],
            &["RAD-DINO", "0.850", "0.812", "0.790", "0.840", "0.820", "0.800", "0.42"],
        ];
        let mut t = make_table(&headers, rows);
        let rep = apply_layout(&mut t, &geom, None);
        assert_eq!(rep.env, "sidewaystable");
        assert!(rep.font_pt >= 7, "font must never drop below 7pt floor");
        assert_ne!(rep.font, "tiny");
        assert!(rep.used_pt <= rep.avail_pt + 0.5);
    }

    #[test]
    fn compound_results_stay_left_aligned_and_wrapped_rows_get_gaps() {
        let geom = DocGeometry::for_class("sn-jnl");
        let headers = ["Analysis", "Dataset", "Metric", "Recorded Result"];
        let rows: &[&[&str]] = &[
            &["Alert burden (Stage C)", "CGMH val", "Any-of-4 alert rate; alerts per 100 CXRs", "89.5\\%; 273 per 100 CXRs"],
            &["Pneumothorax validity", "ptx\\_adj (n = 182)", "No CXR evidence", "41.7\\% / 31.7\\% / 56.6\\%"],
            &["Cohort age shift", "Locked test vs cal", "Proportion aged 65 years", "27.9\\% vs 19.7\\%"],
        ];
        let mut t = make_table(&headers, rows);
        let rep = apply_layout(&mut t, &geom, None);
        assert_eq!(rep.env, "table");
        assert_eq!(rep.font, "footnotesize");
        assert!(!rep.col_numeric[3], "compound result column must be left-aligned");
        assert!(t.cols[3].contains("\\raggedright"));
        assert!(rep.row_gap_pt >= 3.0, "wrapped rows must get vertical breathing gap");
        assert_eq!(t.gaps[1].as_deref(), Some("4pt"));
        assert!(rep.unexplained_slugs.contains(&"ptx_adj".to_string()));
        // Must round-trip through textable::render + textable::parse cleanly.
        let rendered = textable::render(&t);
        assert!(textable::parse(&rendered).is_ok(), "rendered table must parse back cleanly: {rendered}");
    }

    #[test]
    fn detects_bloated_notes_column_for_footnote_offloading() {
        let geom = DocGeometry::for_class("sn-jnl");
        let headers = ["Model", "AUROC", "Notes"];
        let rows: &[&[&str]] = &[
            &["Ark+", "0.912", "Pretraining corpus includes VinDr; excluded from external validation"],
            &["Frozen arm (i)", "0.620", "Significant drop after CGMH hemothorax endpoint fine-tuning"],
        ];
        let t = make_table(&headers, rows);
        let rep = analyze(&t, &geom, None);
        assert!(rep.needs_compression);
        assert_eq!(rep.bloated_cols, vec![2]);
        assert!(rep.col_numeric[1], "pure AUROC column should be right-aligned");
    }

    #[test]
    fn formats_left_aligned_tablenotes_with_abbreviations() {
        let lines = format_tablenotes(
            &[("a".into(), "Excluded from external validation.".into())],
            Some("AUROC, area under the ROC curve; PTX, pneumothorax."),
            &["Values marked 999 denote pending unblinded results.".into()],
        );
        let joined = lines.join("\n");
        assert!(joined.contains("\\begin{tablenotes}[flushleft]"));
        assert!(joined.contains("\\item[$^{a}$] Excluded from external validation."));
        assert!(joined.contains("\\item \\textit{Abbreviations:} AUROC"));
    }
}
