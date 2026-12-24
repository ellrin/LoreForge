//! Deterministic LaTeX table layout solver and content density analyzer.
//!
//! Encodes journal typography rules (Springer Nature / JIIM, AMA / JAMA /
//! Radiology, IEEE, Elsevier) with type sizes in points from the paper's
//! [`TableTypePolicy`] (never a body under 8 pt: a class may set its named sizes
//! smaller), exact `pt`-budget column sizing, short-pure-numeric right-alignment,
//! bold headers, inter-row breathing gaps (`\\[4pt]`) on wrapped rows, and
//! structured diagnostics for high-word-count tables (bloated `Notes` columns,
//! cells > 45 chars / > 3 lines, unexplained internal slugs, transpose / split
//! / `longtable` triggers).

use crate::draft::card::{is_group_row, mid_sentence};
use crate::table_compliance::{Candidate, MeasuredLayout, NoteId, RenderCandidate, TableNote, TableTypePolicy, TypeRange};
use crate::textable::size_command;
use crate::textable::{Measured, TexTable};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;


// Columns are closed up step by step before a table is split or given a smaller size.
pub const COLUMN_SEPS_PT: [f64; 5] = [5.0, 4.0, 3.5, 3.0, 2.5];
// A table measured flush with the line can still overfull by rounding.
pub const WIDTH_RESERVE_PT: f64 = 1.0;
// TeX and PDF round a size differently; anything further off is another size.
pub const SIZE_TOLERANCE_PT: f64 = 0.05;

/// Hard typography limits (pt and visible character counts).
pub const FONT_SMALL: &str = "small"; // 9 pt
pub const FONT_DEFAULT: &str = "footnotesize"; // 8 pt
// Below 7 pt print is unreadable, and shrinking further only hides an overfull table.
pub const FONT_FLOOR: &str = "scriptsize"; // 7 pt absolute floor (never \tiny)

pub const CHAR_PT_9: f64 = 4.85;
pub const CHAR_PT_8: f64 = 4.35;
pub const CHAR_PT_7: f64 = 3.85;

pub const SOFT_CELL_CHARS: usize = 30;
pub const HARD_CELL_CHARS: usize = 45;
pub const BLOATED_COL_CHARS: usize = 35;
pub const MAX_HEADER_CHARS: usize = 18;
// Taller cells turn a table into paragraphs that cannot be compared across a row.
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
    /// Every cell, headings included, fits on one line at this environment, font and colsep.
    pub one_line: bool,
    pub advice: Vec<String>,
}

/// Approximate visible character length of a LaTeX cell (stripping simple formatting macros).
pub fn visible_len(s: &str) -> usize {
    visible(s).chars().count()
}

/// The printed characters of a LaTeX cell.
fn visible(s: &str) -> String {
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
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Width of a cell on one line in points, from Computer Modern's glyph widths (wider than Times,
/// so what fits here fits there).
fn text_pt(s: &str, font: &str) -> f64 {
    let pt = match font {
        FONT_SMALL => 9.0,
        FONT_FLOOR => 7.0,
        _ => crate::textable::explicit_pt(font).unwrap_or(8.0),
    };
    // the smaller design sizes of the font are drawn wider
    let scale = match pt {
        p if p >= 9.5 => 1.0,
        p if p >= 8.5 => 1.03,
        p if p >= 7.5 => 1.06,
        _ => 1.14,
    };
    let (mut s, mut em) = (s.replace("$-$", "−").replace("---", "—").replace("--", "–"), 0.0);
    // a footnote letter is small and raised
    while let Some(from) = s.find("\\textsuperscript{") {
        let Some(len) = s[from..].find('}') else { break };
        em += 0.4 * s[from + 17..from + len].chars().count() as f64;
        s.replace_range(from..=from + len, "");
    }
    em += s.matches("\\quad").count() as f64;
    for c in visible(&s).chars() {
        em += match c {
            '.' | ',' | ':' | ';' | '!' | '\'' | 'i' | 'l' | 'j' => 0.3,
            '(' | ')' | '[' | ']' | 'f' | 't' | 'r' | 'I' => 0.4,
            ' ' => 0.34,
            '%' | 'm' | 'M' | 'W' | '—' => 0.9,
            '−' | '+' | '=' | '<' | '>' | '±' => 0.78,
            'A'..='Z' | 'w' => 0.75,
            _ => 0.5,
        };
    }
    em * pt * scale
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
    // an estimate with its interval, `40.0 (30.0--50.0)`: long, but one number that must not wrap
    static INTERVAL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        let n = r"(?:\$-\$|[+\-−])?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+)(?:\\?%)?";
        regex::Regex::new(&format!(r"^{n} \({n}(?:--|–| to ){n}\)$")).unwrap()
    });
    if INTERVAL.is_match(trimmed) {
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
        .replace("\\leq", "")
        .replace("\\le", "")
        .replace("\\geq", "")
        .replace("\\ge", "")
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

/// Detect internal script/experiment slugs (e.g. `run_adj`, `run_base`, `run_alt`) that should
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
        _ => CHAR_PT_8 + (crate::textable::explicit_pt(font).unwrap_or(8.0) - 8.0) * (CHAR_PT_9 - CHAR_PT_8),
    }
}

fn font_pt_num(font: &str) -> u8 {
    match font {
        FONT_SMALL => 9,
        FONT_FLOOR => 7,
        _ => crate::textable::explicit_pt(font).map_or(8, |pt| pt.round() as u8),
    }
}

fn is_notes_header(h: &str) -> bool {
    let l = h.trim().to_ascii_lowercase();
    matches!(
        l.as_str(),
        "note" | "notes" | "comment" | "comments" | "remark" | "remarks" | "details" | "explanation" | "caveat" | "caveats"
    )
}

fn stretch_for(font: &str) -> f64 {
    if font == FONT_FLOOR { 1.20 } else { 1.25 }
}

/// Estimate proportional `p{...}` column widths and maximum wrapped lines for a given
/// `(avail_pt, font, colsep_pt)` and `seps` column separations. The two flags: every cell fits on
/// one line, and the narrowest widths (numbers unwrapped) fit.
fn budget_columns(
    rows: &[Vec<String>],
    col_numeric: &[bool],
    avail_pt: f64,
    font: &str,
    colsep_pt: f64,
    seps: usize,
) -> (Vec<f64>, usize, usize, bool, bool) {
    let ncols = col_numeric.len();
    if ncols == 0 {
        return (vec![], 0, 0, true, true);
    }
    let cpt = char_pt(font);
    let safety = 1.0;
    let total_colsep = seps as f64 * colsep_pt;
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
    let mut natural = 0.0;
    for c in 0..ncols {
        let head = rows.first().and_then(|r| r.get(c)).map(String::as_str).unwrap_or("");
        let data = rows.iter().skip(1).filter_map(|r| r.get(c)).map(|s| text_pt(s, font)).fold(0.0, f64::max);
        let one = data.max(text_pt(head, font));
        natural += one;
        if col_numeric[c] {
            // bold headings are ~12% wider; a number is never wrapped
            let word = head.split_whitespace().map(|w| text_pt(w, font) * 1.12).fold(0.0, f64::max);
            min_w[c] = data.max(word) + 1.0;
            desired[c] = min_w[c].max(one.min(100.0));
        } else {
            // Bold headers are ~10% wider than body glyphs; ensure no single header word overflows.
            let word_floor = (header_max_word[c] as f64 * cpt * 1.12 + 5.0).clamp(36.0, 92.0);
            // Aim for <= 2 lines for typical text cells.
            let target_chars = ((p90_lens[c] as f64 / 2.0).ceil() as usize)
                .max((header_lens[c] as f64 / 2.0).ceil() as usize)
                .clamp(10, 34);
            desired[c] = (target_chars as f64 * cpt + 6.0).max(word_floor).clamp(48.0, 180.0);
            if data_max_lens[c] <= SOFT_CELL_CHARS {
                desired[c] = desired[c].max(one + 1.0);
            }
            // no word is broken: the column holds its longest one, indent included
            let longest = rows
                .iter()
                .enumerate()
                .filter_map(|(r, row)| row.get(c).map(|s| (r, s)))
                .map(|(r, s)| {
                    let (indent, s) = s.strip_prefix("\\quad ").map_or((0.0, s.as_str()), |rest| (text_pt("\\quad", font), rest));
                    let word = s.split(|ch: char| ch.is_whitespace() || ch == '/' || ch == '-').map(|w| text_pt(w, font)).fold(0.0, f64::max);
                    (indent + word) * if r == 0 { 1.12 } else { 1.0 }
                })
                .fold(0.0, f64::max);
            min_w[c] = word_floor.max(44.0).max(longest + 1.0);
            desired[c] = desired[c].max(min_w[c]);
        }
    }
    let one_line = natural <= usable;
    let min_fits = min_w.iter().sum::<f64>() <= usable;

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
    (widths, max_header_lines, max_cell_lines, one_line, min_fits)
}

/// The sizes of a paper whose class and journal say nothing.
pub fn default_policy() -> TableTypePolicy {
    crate::table_compliance::resolve_table_type(&Default::default(), Default::default()).expect("the tool's own sizes do not conflict")
}

/// The body sizes a layout of `t` tries: from the policy's preferred one, or from the table's own explicit
/// size where the policy allows it, down to the smallest allowed.
pub fn body_ladder(t: &TexTable, policy: &TableTypePolicy) -> Vec<f64> {
    let own = t.font.as_deref().and_then(crate::textable::explicit_pt).map(|pt| pt.clamp(policy.body.min_pt, policy.body.max_pt));
    size_ladder(TypeRange { preferred_pt: own.unwrap_or(policy.body.preferred_pt), ..policy.body })
}

/// [`analyze_with`] in the tool's own sizes, for a caller that has no paper's policy.
pub fn analyze(t: &TexTable, geom: &DocGeometry, measured: Option<&Measured>) -> LayoutReport {
    analyze_with(t, geom, measured, &default_policy())
}

/// Analyze a [`TexTable`] against journal geometry and hard readability constraints without
/// mutating it. The size it settles on is in points.
pub fn analyze_with(t: &TexTable, geom: &DocGeometry, measured: Option<&Measured>, policy: &TableTypePolicy) -> LayoutReport {
    let g = match measured {
        Some(m) => geom.with_measured(m),
        None => geom.clone(),
    };
    let ncols = t.cols.len().max(t.rows.first().map(|r| r.len()).unwrap_or(0));
    // a group row (one cell across the table) sizes no column
    let group = |row: &Vec<crate::textable::Cell>| ncols > 1 && row.first().is_some_and(|c| c.colspan >= ncols);
    let raw_rows: Vec<Vec<String>> = t
        .rows
        .iter()
        .map(|row| row.iter().map(|c| if group(row) { String::new() } else { c.text.clone() }).collect())
        .collect();
    let data_rows = t.rows.iter().skip(1).filter(|r| !group(r)).count();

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

    // Escalation ladder, by width alone, in each environment: the column separation is tightened, then the
    // size goes down a step; the turned page is last, and only where the journal allows it.
    let sizes: Vec<String> = body_ladder(t, policy).into_iter().map(size_command).collect();
    let floor_pt = policy.body.min_pt;
    let mut envs = vec![("table", g.single_pt)];
    if g.two_col && g.wide_pt > g.single_pt + 20.0 {
        envs.push(("table*", g.wide_pt));
    }
    if policy.allow_rotation {
        envs.push(("sidewaystable", g.landscape_pt));
    }
    let seps = (2 * ncols).saturating_sub(t.trim_left as usize + t.trim_right as usize);
    // LaTeX's own widths, when the caller measured them, decide what fits on one line
    let probe_sep: f64 = t.colsep.as_deref().and_then(|c| c.trim_end_matches("pt").parse().ok()).unwrap_or(6.0);
    let mut tries = vec![];
    for &(env, avail_pt) in &envs {
        for font in &sizes {
            for &colsep in &COLUMN_SEPS_PT {
                let (widths, max_hl, max_cl, mut one_line, min_fits) = budget_columns(&raw_rows, &col_numeric, avail_pt, font, colsep, seps);
                let mut fits = min_fits && max_cl <= MAX_CELL_LINES && max_hl <= 3;
                if let Some(w) = measured.and_then(|m| m.widths.get(font)) {
                    one_line = w + seps as f64 * (colsep - probe_sep) <= avail_pt;
                    let prose = (0..ncols).any(|c| !col_numeric[c] && raw_rows.iter().any(|r| r.get(c).is_some_and(|s| visible_len(s) > SOFT_CELL_CHARS)));
                    fits = one_line || (prose && fits);
                }
                tries.push((env, avail_pt, font, colsep, widths, max_hl, max_cl, one_line, fits || one_line));
            }
        }
    }
    // upright before rotated; within each, everything on one line before wrapped text
    let rotated = |env: &str| env == "sidewaystable";
    let found = [false, true].into_iter().find_map(|side| {
        let here = |one: bool| tries.iter().position(|x| rotated(x.0) == side && if one { x.7 } else { x.8 });
        here(true).or_else(|| here(false))
    });
    let picked = found.is_some();
    // Keep the last candidate as fallback if nothing fits.
    let chosen = tries.swap_remove(found.unwrap_or(tries.len() - 1));

    let (env, avail_pt, font, colsep_pt, widths, max_header_lines, max_cell_lines, one_line, _) = chosen;
    let stretch = stretch_for(font);
    let row_gap_pt = if max_cell_lines >= 2 { 4.0 } else { 0.0 };
    let used_pt = widths.iter().sum::<f64>() + seps as f64 * colsep_pt;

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
        advice.push(format!("直排在 {floor_pt}pt 下限仍過寬，已升級為橫排 sidewaystable"));
    } else if env == "table*" {
        advice.push("單欄寬度不足，已升級為跨雙欄 table*".into());
    }
    if should_transpose {
        advice.push("欄數遠多於列數，建議考慮行列轉置（Transpose）".into());
    }
    if should_split {
        advice.push(format!("{floor_pt}pt 下限仍放不下，建議拆分為 Table Xa / Xb 或將輔助細節移至 Supplementary Table"));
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
        one_line,
        advice,
    }
}

/// [`apply_layout_with`] in the tool's own sizes, for a caller that has no paper's policy.
pub fn apply_layout(t: &mut TexTable, geom: &DocGeometry, measured: Option<&Measured>) -> LayoutReport {
    apply_layout_with(t, geom, measured, &default_policy())
}

/// Apply the deterministic layout solution onto `t` in-place:
/// - sizes in points from the policy (never `\tiny`, `\resizebox` or a named size),
/// - injects `>{\fontsize..\raggedright\arraybackslash}p{...pt}` / `\raggedleft` column specs,
/// - bolds header cells,
/// - sets `\tabcolsep`, `\arraystretch`, and `\\[4pt]` row breathing gaps when rows wrap.
pub fn apply_layout_with(t: &mut TexTable, geom: &DocGeometry, measured: Option<&Measured>, policy: &TableTypePolicy) -> LayoutReport {
    let report = analyze_with(t, geom, measured, policy);
    if t.rows.is_empty() || report.col_widths_pt.is_empty() {
        return report;
    }
    let body_pt = crate::textable::explicit_pt(&report.font).unwrap_or(policy.body.min_pt);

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
            && !(s.starts_with("\\fontsize{") && s.ends_with("\\selectfont"))
            && !s.contains("\\tabcolsep")
            && s != "{"
            && s != "}"
    });
    // whatever a line or a cell still sets for itself follows too
    for line in &mut t.before {
        *line = crate::textable::with_size(line, &report.font);
    }
    for cell in t.rows.iter_mut().flatten() {
        cell.text = crate::textable::with_size(&cell.text, &report.font);
        // a cell across columns does not take the columns' size, and some classes reset it inside `tabular`
        if cell.colspan > 1 || cell.align.is_some() {
            cell.align = Some(sized_align(cell.align.as_deref().unwrap_or("c"), &report.font));
        }
    }
    size_notes(&mut t.after, note_size(body_pt, policy));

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
            format!(">{{{size_cmd}{align}\\hyphenpenalty=10000\\arraybackslash}}p{{{w:.1}pt}}")
        })
        .collect();

    report
}

/// The note sizes a body set at `body_pt` allows, preferred first, empty where the journal's floor is
/// above the body. A journal silent about notes has them one step under the body actually set.
// Notes as large as the body read as running text, so the step follows the body down.
pub fn note_ladder(body_pt: f64, policy: &TableTypePolicy) -> Vec<f64> {
    // a measured size is a hair off the asked one
    let under = |body: f64| (((body - 1.0 + SIZE_TOLERANCE_PT) * 2.0).floor() / 2.0).max(crate::table_compliance::NOTE_FLOOR_PT);
    let note = policy.note;
    let wanted = if !policy.note_preferred_explicit {
        under(body_pt)
    } else if note.preferred_pt >= policy.body.preferred_pt - 1e-6 {
        // the journal asks for the body's own size
        note.preferred_pt
    } else {
        note.preferred_pt.min(body_pt - 0.5)
    };
    let top = wanted.min(note.max_pt).max(note.min_pt).min(body_pt);
    if top < note.min_pt - 1e-6 {
        return vec![];
    }
    size_ladder(TypeRange { preferred_pt: top, ..note })
}

/// The note size beside a body of `body_pt`, never larger than it.
fn note_size(body_pt: f64, policy: &TableTypePolicy) -> f64 {
    note_ladder(body_pt, policy).first().copied().unwrap_or(policy.note.min_pt)
}

/// A multicolumn spec that sets `font` for its cell.
fn sized_align(align: &str, font: &str) -> String {
    if align.contains("\\fontsize") || align.contains("size}") || align.contains("\\small") {
        return crate::textable::with_size(align, font);
    }
    // before the column letter: the first one outside every brace
    let mut depth = 0;
    let at = align.char_indices().find(|&(_, c)| {
        depth += i32::from(c == '{') - i32::from(c == '}');
        depth == 0 && matches!(c, 'l' | 'c' | 'r' | 'p' | 'm' | 'b')
    });
    match at {
        Some((i, _)) => format!("{}>{{\\{font}}}{}", &align[..i], &align[i..]),
        None => align.to_string(),
    }
}

/// Every size the lines under the tabular set becomes `pt`; a `tablenotes` block that set none gets it,
/// for a class may set its notes unreadably small by itself.
fn size_notes(after: &mut Vec<String>, pt: f64) {
    let font = size_command(pt);
    for line in after.iter_mut() {
        *line = crate::textable::with_size(line, &font);
    }
    if let Some(begin) = after.iter().position(|l| l.contains("\\begin{tablenotes}")) {
        let end = after[begin..].iter().position(|l| l.contains("\\end{tablenotes}")).map_or(after.len(), |i| begin + i);
        if !after[begin..end].iter().any(|l| l.contains(&font)) {
            after.insert(begin + 1, format!("\\{font}"));
        }
    }
}

/// Format left-aligned `tablenotes` lines for `TexTable::after` (works in `sn-jnl` and `threeparttable`).
pub fn format_tablenotes(
    footnotes: &[(String, String)],
    abbreviations_line: Option<&str>,
    general_notes: &[String],
) -> Vec<String> {
    format_tablenotes_sized("\\footnotesize", footnotes, abbreviations_line, general_notes)
}

/// [`format_tablenotes`] in a size the caller names: a generated table's notes must not take a named size,
/// which a class may set larger than the table.
fn format_tablenotes_sized(
    size: &str,
    footnotes: &[(String, String)],
    abbreviations_line: Option<&str>,
    general_notes: &[String],
) -> Vec<String> {
    if footnotes.is_empty() && abbreviations_line.is_none() && general_notes.is_empty() {
        return vec![];
    }
    // the list's own label gap would indent a note that has no label
    let mut lines = vec![
        "\\begin{tablenotes}[flushleft]".to_string(),
        size.to_string(),
        "\\setlength{\\labelsep}{0pt}".to_string(),
    ];
    let mut lettered = vec![];
    let mut general: Vec<String> = general_notes.iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    for (mark, body) in footnotes {
        let (m, b) = (mark.trim(), body.trim());
        if b.is_empty() {
            continue;
        }
        // the list raises its label itself: a mark that comes raised is raised once, not twice
        let bare = m.trim_matches('$').trim_start_matches('^').trim_start_matches('{').trim_end_matches('}');
        match bare {
            "" => general.push(b.to_string()),
            _ if bare.starts_with('\\') => lettered.push((format!("${bare}$"), 1, b)),
            _ => lettered.push((bare.to_string(), bare.chars().count(), b)),
        }
    }
    if let Some(a) = abbreviations_line.map(str::trim).filter(|a| !a.is_empty()) {
        let cleaned = a.strip_prefix("Abbreviations:").or_else(|| a.strip_prefix("Abbreviation:")).map(str::trim).unwrap_or(a);
        let label = if cleaned.contains(';') { "Abbreviations:" } else { "Abbreviation:" };
        general.push(format!("\\textit{{{label}}} {cleaned}"));
    }
    let unlettered = !general.is_empty();
    lines.extend(general.into_iter().map(|n| format!("\\item {n}")));
    if let Some(longest) = lettered.iter().map(|(_, n, _)| *n).max() {
        // a continued line starts where the note's text does, not under its letter
        let pt = crate::textable::explicit_pt(size.trim_start_matches('\\')).unwrap_or(8.0);
        let width = (pt * (0.4 * longest as f64 + 0.4) * 10.0).round() / 10.0;
        if unlettered {
            lines.push("\\par".to_string());
        }
        lines.push(format!("\\setlength{{\\labelwidth}}{{{width}pt}}"));
        lines.push(format!("\\setlength{{\\leftskip}}{{{width}pt}}"));
        lines.extend(lettered.into_iter().map(|(m, _, b)| format!("\\item[{m}] {b}")));
    }
    lines.push("\\end{tablenotes}".to_string());
    lines
}

/// The sizes to try in a range: the preferred one, half a point smaller each time, and the smallest
/// allowed; never one above the preferred.
pub fn size_ladder(range: TypeRange) -> Vec<f64> {
    let round = |v: f64| (v * 1000.0).round() / 1000.0;
    let mut out = vec![];
    let mut pt = range.preferred_pt;
    while pt > range.min_pt + 1e-6 {
        out.push(round(pt));
        pt -= 0.5;
    }
    out.push(round(range.min_pt));
    out
}

/// Whether a measured layout may be printed: upright, one line a row, inside the line and the page,
/// and in sizes the paper's policy allows.
pub fn fits(measured: &MeasuredLayout, policy: &TableTypePolicy) -> bool {
    let within = |pt: f64, r: TypeRange| pt >= r.min_pt - SIZE_TOLERANCE_PT && pt <= r.max_pt + SIZE_TOLERANCE_PT;
    // a stated range is the journal's to use; otherwise the body measured sets the ceiling
    let note_ceiling = || match policy.note.max_pt > policy.note.preferred_pt + 1e-6 {
        true => Some(policy.note.max_pt.min(measured.body_pt)),
        false => note_ladder(measured.body_pt, policy).first().copied(),
    };
    measured.upright
        && measured.one_line
        && measured.width_pt <= measured.available_pt - WIDTH_RESERVE_PT
        && measured.height_pt <= measured.available_height_pt
        && within(measured.body_pt, policy.body)
        && measured.note_pt.is_none_or(|n| within(n, policy.note) && note_ceiling().is_some_and(|top| n <= top + SIZE_TOLERANCE_PT))
}

/// Plain record text as LaTeX, to be applied exactly once: the record's own `$…$` math is kept, a sign
/// that already stands escaped stays so, and everything else LaTeX would read as a command is escaped.
// Escaped twice, a percent sign prints with its backslash; not at all, it swallows the rest of the row.
pub fn tex_safe(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let dollar = |i: usize| chars[i] == '$' && (i == 0 || chars[i - 1] != '\\');
    let dollars = (0..chars.len()).filter(|&i| dollar(i)).count();
    let paired = dollars > 0 && dollars % 2 == 0;
    let mut out = String::with_capacity(text.len());
    let (mut math, mut i) = (false, 0);
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if matches!(c, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if paired && dollar(i - 1) {
            math = !math;
            out.push('$');
        } else if math {
            out.push(c);
        } else {
            match c {
                '\\' => match chars.get(i) {
                    Some(&n) if "%&#_${}".contains(n) => {
                        out.push('\\');
                        out.push(n);
                        i += 1;
                    }
                    _ => out.push_str("\\textbackslash{}"),
                },
                '{' | '}' | '#' | '&' | '%' | '_' | '$' => {
                    out.push('\\');
                    out.push(c);
                }
                '^' => out.push_str("\\^{}"),
                '~' => out.push_str("\\textasciitilde{}"),
                // in the old text encoding these three print as other characters
                '<' => out.push_str("\\ensuremath{<}"),
                '>' => out.push_str("\\ensuremath{>}"),
                '|' => out.push_str("\\textbar{}"),
                // the record's own minus, range dash, and em-dash
                '−' => out.push_str("$-$"),
                '–' => out.push_str("--"),
                // Bare Unicode em-dash can drop or fail under pdflatex.
                '—' => out.push_str("---"),
                // a typed hyphen is a sign only before a number, not inside a word or a range
                '-'
                    if (i == 1 || matches!(chars[i - 2], ' ' | '(' | '[' | '–'))
                        && chars.get(i).is_some_and(|n| n.is_ascii_digit() || (*n == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))) =>
                {
                    out.push_str("$-$")
                }
                _ => out.push(c),
            }
        }
    }
    lore_notation::unicode::to_latex(&out)
}

/// The letter each note prints with: the anchored notes that have something to say, in the order their
/// first marks are read, `a` to `z`, then `aa`, `ab`, … A note with no anchor is a general one, unlettered.
pub fn note_letters(notes: &[TableNote]) -> Result<BTreeMap<NoteId, String>, String> {
    let mut seen = std::collections::BTreeSet::new();
    if let Some(n) = notes.iter().find(|n| n.id == 0 || !seen.insert(n.id)) {
        return Err(format!("表註編號重複或為零：{}", n.id));
    }
    let mut printed: Vec<_> = notes.iter().filter(|n| !n.text.trim().is_empty() || !n.entries.is_empty()).filter_map(|n| Some((*n.anchors.iter().min()?, n.id))).collect();
    printed.sort_unstable();
    // letters never wrap round: two notes under one letter cannot be told apart
    let letter = |mut n: usize| {
        let mut out = String::new();
        while n > 0 {
            n -= 1;
            out.insert(0, (b'a' + (n % 26) as u8) as char);
            n /= 26;
        }
        out
    };
    Ok(printed.into_iter().enumerate().map(|(k, (_, id))| (id, letter(k + 1))).collect())
}

/// Comparisons, number ranges and square or cubic units as a journal prints them; math the text already
/// sets, names and negative ends stay as typed.
// Left as `>=`, `3.9-14.2` and `m2`, a table reads like a spreadsheet export.
pub fn print_signs(text: &str) -> String {
    static COMPARE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(>=|<=)(\s*[-−]?\.?[0-9])").unwrap());
    static RANGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"([0-9]+(?:\.[0-9]+)?)(?:\\?%)?-([0-9]+(?:\.[0-9]+)?)").unwrap());
    static UNIT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(/|\(|, |[0-9] ?)(mm|cm|µm|μm|m)\^?([23])").unwrap());
    let plain = |part: &str| {
        let part = COMPARE.replace_all(part, |m: &regex::Captures| format!("{}{}", if &m[1] == ">=" { '≥' } else { '≤' }, &m[2])).into_owned();
        let mut ranged = String::with_capacity(part.len());
        let mut done = 0;
        for m in RANGE.captures_iter(&part) {
            let (whole, low, high) = (m.get(0).unwrap(), m.get(1).unwrap(), m.get(2).unwrap());
            // a hyphen joins names and dates too: only two numbers standing by themselves, in rising order
            let before = part[..whole.start()].chars().next_back().is_none_or(|c| c.is_whitespace() || "([≥≤<>=:".contains(c));
            let rest = &part[whole.end()..];
            let after = rest.chars().next().is_none_or(|c| c.is_whitespace() || ")],;:%".contains(c))
                || rest.starts_with("\\%")
                || rest.strip_prefix('.').is_some_and(|r| r.is_empty() || r.starts_with(char::is_whitespace));
            let rising = low.as_str().parse::<f64>().ok().zip(high.as_str().parse::<f64>().ok()).is_some_and(|(a, b)| a <= b);
            if before && after && rising {
                let hyphen = high.start() - 1;
                ranged.push_str(&part[done..hyphen]);
                ranged.push('–');
                done = high.start();
            }
        }
        ranged.push_str(&part[done..]);
        let mut out = String::with_capacity(ranged.len());
        let mut done = 0;
        for m in UNIT.captures_iter(&ranged) {
            let (whole, power) = (m.get(0).unwrap(), m.get(3).unwrap());
            if ranged[whole.end()..].starts_with(|c: char| c.is_alphanumeric()) {
                continue;
            }
            out.push_str(&ranged[done..m.get(2).unwrap().end()]);
            out.push(if power.as_str() == "2" { '²' } else { '³' });
            done = whole.end();
        }
        out.push_str(&ranged[done..]);
        out
    };
    // the text's own `$…$` is math already
    let parts: Vec<&str> = text.split('$').collect();
    if parts.len() % 2 == 0 {
        return plain(text);
    }
    parts.iter().enumerate().map(|(i, part)| if i % 2 == 0 { plain(part) } else { part.to_string() }).collect::<Vec<_>>().join("$")
}

/// `(rows): group v, v; group v, v.` where every group has the same rows in the same order and no value
/// is missing, so that a value's place says whose it is; None otherwise, and each value is named.
// Named one by one, two models over four endpoints print the endpoints twice and run past three lines.
fn series(runs: &[(Option<String>, Vec<(&str, Vec<String>)>)], entries: usize) -> Option<String> {
    let names = |rows: &[(&str, Vec<String>)]| rows.iter().map(|(r, _)| r.to_string()).collect::<Vec<_>>();
    let first = names(&runs.first()?.1);
    let groups: std::collections::BTreeSet<&str> = runs.iter().filter_map(|(g, _)| g.as_deref()).collect();
    let values = || runs.iter().flat_map(|(_, rows)| rows).flat_map(|(_, v)| v);
    let whole = runs.len() > 1
        && first.len() > 1
        && groups.len() == runs.len()
        && first.iter().collect::<std::collections::BTreeSet<_>>().len() == first.len()
        && runs.iter().all(|(_, rows)| names(rows) == first)
        && values().count() == entries
        // a comma or a semicolon inside a value would read as the next one
        && !values().any(|v| v.contains([',', ';']));
    if !whole {
        return None;
    }
    let rows: Vec<String> = first.iter().map(|r| mid_sentence(r)).collect();
    let each: Vec<String> = runs
        .iter()
        .map(|(group, rows)| {
            let values: Vec<&str> = rows.iter().flat_map(|(_, v)| v).map(String::as_str).collect();
            format!("{} {}", group.as_deref().unwrap_or_default(), values.join(", "))
        })
        .collect();
    Some(format!("({}): {}.", rows.join(", "), each.join("; ")))
}

/// One note as a sentence: its own words, then the values it took out of the body, each group named
/// once; a value that is not there is not written about (it stays in the note's entries).
fn note_sentence(note: &TableNote) -> String {
    let text = note.text.trim();
    if note.entries.is_empty() {
        return text.to_string();
    }
    let head = text.trim_end_matches(['.', ':', ';']);
    let mut columns: Vec<&str> = vec![];
    for e in &note.entries {
        if !columns.contains(&e.column.trim()) {
            columns.push(e.column.trim());
        }
    }
    // two measures of one note belong together (a p value and its threshold): each row names both
    let paired = columns.len() > 1;
    let lead = match () {
        _ if head.is_empty() => columns.join(", "),
        _ if !paired && !head.to_lowercase().contains(&columns[0].to_lowercase()) => format!("{head} ({})", columns[0]),
        _ => head.to_string(),
    };
    let group_of = |e: &crate::table_compliance::NoteEntry| e.group.as_deref().map(str::trim).filter(|g| !g.is_empty()).map(String::from);
    // consecutive entries of one group, within it of one row
    let mut runs: Vec<(Option<String>, Vec<(&str, Vec<String>)>)> = vec![];
    for e in note.entries.iter().filter(|e| !matches!(e.value.trim(), "" | "—" | "–" | "-" | "--" | "---")) {
        let (group, row) = (group_of(e), e.row.trim());
        let value = if paired { format!("{} {}", e.column.trim(), e.value.trim()) } else { e.value.trim().to_string() };
        if runs.last().is_none_or(|(g, _)| *g != group) {
            runs.push((group, vec![]));
        }
        let rows = &mut runs.last_mut().expect("just pushed").1;
        match rows.last_mut() {
            Some((r, values)) if paired && *r == row => values.push(value),
            _ => rows.push((row, vec![value])),
        }
    }
    if let Some(series) = (!paired).then(|| series(&runs, note.entries.len())).flatten() {
        return format!("{lead} {series}");
    }
    let mut out = format!("{lead}.");
    for (group, rows) in runs {
        let each: Vec<String> = rows
            .iter()
            .enumerate()
            .map(|(k, (row, values))| {
                // a row name opens a sentence only where no group name does
                let row = if k == 0 && group.is_none() { row.to_string() } else { mid_sentence(row) };
                format!("{row} {}", values.join(", "))
            })
            .collect();
        let whose = group.map(|g| format!("{g}, ")).unwrap_or_default();
        out.push_str(&format!(" {whose}{}.", each.join(", ")));
    }
    out
}

/// The size a render's notes are set in, read from its own note lines; None without notes. With
/// `font_pt`, `colsep_pt` and `table.env` it says what a render is, so that none is told by its id.
pub fn note_pt(render: &RenderCandidate) -> Option<f64> {
    render.table.after.iter().find_map(|l| crate::textable::explicit_pt(l.trim().strip_prefix('\\')?))
}

/// Every way to set one candidate, in order of preference: in the column, wider spacing and the larger
/// size first; then across the page; a smaller note only helps a table that is too tall; turned pages
/// last, where the policy allows them (they never [`fits`], they are the fallback).
///
/// `base` gives the journal's style: environment, placement, caption (already LaTeX), label and which
/// bottom rule. The cells, the rules between them and the notes come from the candidate.
pub fn render_candidates(candidate: &Candidate, base: &TexTable, geom: &DocGeometry, policy: &TableTypePolicy) -> Result<Vec<RenderCandidate>, String> {
    let blocks = &candidate.blocks;
    if blocks.is_empty() || blocks.iter().any(|b| b.is_empty() || b[0].is_empty() || b.iter().any(|r| r.len() != b[0].len())) {
        return Err("候選表格是空的，或同一段的列欄數不一致".into());
    }
    let ncols = blocks.iter().map(|b| b[0].len()).max().unwrap_or(0);

    let letters = note_letters(&candidate.notes)?;
    let mut marks: BTreeMap<(usize, usize, usize), Vec<&str>> = BTreeMap::new();
    // in letter order (`z` before `aa`); the general notes, which have none, by id
    let mut ordered: Vec<&TableNote> = candidate.notes.iter().collect();
    ordered.sort_by_key(|n| (letters.get(&n.id).map(|l| (l.len(), l.clone())), n.id));
    for note in &ordered {
        let Some(letter) = letters.get(&note.id) else { continue };
        for &(b, r, c) in &note.anchors {
            let row = blocks.get(b).and_then(|x| x.get(r)).filter(|row| c < row.len()).ok_or_else(|| format!("表註 {} 指到不存在的格子", note.id))?;
            // a group row is one cell across the table
            let c = if r > 0 && is_group_row(row) { 0 } else { c };
            let here = marks.entry((b, r, c)).or_default();
            if !here.contains(&letter.as_str()) {
                here.push(letter);
            }
        }
    }

    let set = |text: &str| tex_safe(&print_signs(text));
    // numbers stand right; judged before the marks, so that a footnote does not turn a column left
    static COUNT_RATIO: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"^[0-9][0-9,]*/[0-9][0-9,]*$").expect("pattern"));
    // block by block: stacked blocks share the columns, not what stands in them
    let right = |block: &Vec<Vec<String>>, c: usize| {
        let cells: Vec<String> = block.iter().skip(1).filter(|r| !is_group_row(r)).filter_map(|r| r.get(c)).filter(|x| !x.trim().is_empty()).map(|x| set(x.trim())).collect();
        (c > 0 && !cells.is_empty()).then(|| cells.iter().all(|x| is_short_pure_numeric(x) || COUNT_RATIO.is_match(x)))
    };
    let numeric: Vec<bool> = (0..ncols).map(|c| blocks.iter().find_map(|b| right(b, c)).unwrap_or(false)).collect();
    // the cells whose block differs from the column: (row of the table, column, stands right)
    let mut apart: Vec<(usize, usize, bool)> = Vec::new();

    let cell = |text: String| crate::textable::Cell { text, colspan: 1, rowspan: 1, covered: false, align: None };
    let rule = |kind: &str| crate::textable::Rule { kind: kind.into(), from: None, to: None, trim: None };
    let mut rows = Vec::new();
    let mut rules: Vec<Vec<crate::textable::Rule>> = vec![vec![rule("toprule")]];
    let mut gaps = Vec::new();
    let mut groups = Vec::new();
    let mut spanned = Vec::new();
    for (b, block) in blocks.iter().enumerate() {
        if b > 0 {
            *rules.last_mut().expect("a boundary after every row") = vec![rule("midrule")];
        }
        let mut grouped_here = false;
        // an empty column beside a short block reads as lost data: its row name takes the room instead
        let width = block[0].len();
        let spare = ncols - width;
        let column = |c: usize| if c == 0 { 0 } else { c + spare };
        for (c, stands) in (0..ncols).filter_map(|c| right(block, c).filter(|&x| x != numeric[c]).map(|x| (c, x))) {
            apart.extend(block.iter().enumerate().filter(|(r, row)| *r == 0 || !is_group_row(row)).map(|(r, _)| (rows.len() + r, column(c), stands)));
        }
        for (r, row) in block.iter().enumerate() {
            let group = r > 0 && is_group_row(row);
            if group {
                grouped_here = true;
                groups.push(rows.len());
                if r > 1 {
                    *rules.last_mut().expect("a boundary after every row") = vec![rule("midrule")];
                }
            }
            let mut out: Vec<_> = (0..width)
                .map(|c| {
                    let mut text = set(row[c].trim());
                    if group && c == 0 {
                        text = format!("\\textit{{{text}}}");
                    }
                    if let Some(m) = marks.get(&(b, r, c)) {
                        text = format!("{text}\\textsuperscript{{{}}}", m.join(","));
                    }
                    // `\\` would read an opening bracket or star as its own argument
                    if c == 0 && (text.starts_with('[') || text.starts_with('*')) {
                        text = format!("{{}}{text}");
                    }
                    if c == 0 && r > 0 && !group && grouped_here {
                        text = format!("\\quad {text}");
                    }
                    cell(text)
                })
                .collect();
            out.splice(1..1, (0..spare).map(|_| cell(String::new())));
            if spare > 0 && !group {
                out[0].colspan = 1 + spare;
                out.iter_mut().skip(1).take(spare).for_each(|x| x.covered = true);
                spanned.push(rows.len());
            }
            if group {
                out[0].colspan = ncols;
                out.iter_mut().skip(1).for_each(|x| x.covered = true);
            }
            rows.push(out);
            gaps.push(group.then(|| "2pt".to_string()));
            rules.push(if r == 0 { vec![rule("midrule")] } else { vec![] });
        }
    }
    let bottom = if geom.doc_class == "sn-jnl" || base.rules.iter().flatten().any(|r| r.kind == "botrule") { "botrule" } else { "bottomrule" };
    *rules.last_mut().expect("a boundary after every row") = vec![rule(bottom)];

    let mut footnotes = Vec::new();
    let mut general = Vec::new();
    for note in &ordered {
        let said = set(&note_sentence(note));
        match letters.get(&note.id) {
            Some(letter) => footnotes.push((letter.clone(), said)),
            None => general.push(said),
        }
    }
    let noted = footnotes.iter().any(|(_, t)| !t.is_empty()) || general.iter().any(|t| !t.is_empty());

    // a wide environment only where the class has one; a wide style is not moved back into a column
    let wide = geom.two_col && geom.wide_pt > geom.single_pt + 20.0;
    let upright: &[&str] = match (wide, base.env.starts_with("table*")) {
        (true, true) => &["table*"],
        (true, false) => &["table", "table*"],
        _ => &["table"],
    };
    let turned: &[&str] = match (policy.allow_rotation, wide) {
        (false, _) => &[],
        (true, true) => &["sidewaystable*"],
        (true, false) => &["sidewaystable"],
    };
    let mut settings = Vec::new();
    for &env in upright.iter().chain(turned) {
        for font_pt in size_ladder(policy.body) {
            let notes: Vec<Option<f64>> = if noted { note_ladder(font_pt, policy).into_iter().map(Some).collect() } else { vec![None] };
            for &colsep_pt in &COLUMN_SEPS_PT {
                settings.extend(notes.iter().map(|&note_pt| (env, font_pt, colsep_pt, note_pt)));
            }
        }
    }
    if settings.is_empty() {
        return Err("表註的最小字級大於表身字級，請檢查期刊設定".into());
    }

    let label = base.label.clone().unwrap_or_default();
    Ok(settings
        .into_iter()
        .map(|(env, font_pt, colsep_pt, note_pt)| {
            let font = size_command(font_pt);
            let decorated = |align: &str| format!(">{{\\{font}}}{align}");
            let mut table_rows = rows.clone();
            for &r in &groups {
                table_rows[r][0].align = Some(format!("@{{}}{}", decorated("l")));
            }
            for &r in &spanned {
                table_rows[r][0].align = Some(format!("@{{}}{}", decorated("l")));
            }
            for &(r, c, stands) in &apart {
                let edge = if c + 1 == ncols { "@{}" } else { "" };
                table_rows[r][c].align = Some(format!("{}{edge}", decorated(if stands { "r" } else { "l" })));
            }
            let mut before = Vec::new();
            let mut after = note_pt.map(|n| format_tablenotes_sized(&format!("\\{}", size_command(n)), &footnotes, None, &general)).unwrap_or_default();
            // sn-jnl wraps every table itself; elsewhere the notes need this to keep to the table's width
            if !after.is_empty() && !geom.resets_tabular_font {
                before.push("\\begin{threeparttable}".to_string());
                after.push("\\end{threeparttable}".to_string());
            }
            let table = TexTable {
                env: env.to_string(),
                placement: (!env.starts_with("sideways")).then(|| base.placement.clone().unwrap_or_else(|| "t".into())),
                // set as the card's own is: signs, specials, then the house spelling of symbols
                caption: candidate.caption.as_deref().map(|c| lore_notation::unicode::prose_to_latex(&tex_safe(&print_signs(c.trim())))).or_else(|| base.caption.clone()),
                label: base.label.clone(),
                caption_below: base.caption_below,
                centering: base.centering,
                font: Some(font.clone()),
                // every column sets the size again: some classes reset it inside `tabular`
                cols: numeric.iter().map(|&n| decorated(if n { "r" } else { "l" })).collect(),
                vlines: vec![false; ncols + 1],
                colsep: Some(format!("{colsep_pt}pt")),
                trim_left: true,
                trim_right: true,
                rows: table_rows,
                rules: rules.clone(),
                gaps: gaps.clone(),
                before,
                after,
                style: base.style.clone(),
                ..Default::default()
            };
            let mut packages = crate::textable::needed_packages(&table);
            if table.after.iter().any(|l| l.contains("\\checkmark")) && !packages.iter().any(|p| p == "amssymb") {
                packages.push("amssymb".into());
            }
            let note = note_pt.map_or("-".to_string(), |n| format!("{n}pt"));
            RenderCandidate {
                id: format!("{label}|{}|{env}|{font_pt}pt|{colsep_pt}pt|{note}", candidate.id),
                candidate_id: candidate.id.clone(),
                label: label.clone(),
                table,
                packages,
                font_pt,
                colsep_pt,
            }
        })
        .collect())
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
    fn compound_results_stay_left_aligned_and_wrapped_rows_get_gaps() {
        let geom = DocGeometry::for_class("sn-jnl");
        let headers = ["Analysis", "Dataset", "Metric", "Recorded Result"];
        let rows: &[&[&str]] = &[
            &["Alert burden (Stage C)", "Site A val", "Any-of-4 alert rate; alerts per 100 scans", "80.0\\%; 200 per 100 scans"],
            &["Label agreement", "run\\_adj (n = 100)", "No visible evidence", "40.0\\% / 30.0\\% / 50.0\\%"],
            &["Cohort age shift", "Locked test vs cal", "Proportion aged 65 years", "25.0\\% vs 20.0\\%"],
        ];
        let mut t = make_table(&headers, rows);
        let rep = apply_layout(&mut t, &geom, None);
        assert_eq!(rep.env, "table");
        assert_eq!(rep.font, size_command(9.0));
        assert!(!rep.col_numeric[3], "compound result column must be left-aligned");
        assert!(t.cols[3].contains("\\raggedright"));
        assert!(rep.row_gap_pt >= 3.0, "wrapped rows must get vertical breathing gap");
        assert_eq!(t.gaps[1].as_deref(), Some("4pt"));
        assert!(rep.unexplained_slugs.contains(&"run_adj".to_string()));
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
            &["Frozen arm (i)", "0.620", "Significant drop after fine-tuning on the second endpoint"],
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
        assert!(joined.contains("\\item[a] Excluded from external validation."));
        assert!(joined.contains("\\item \\textit{Abbreviations:} AUROC"));
    }

    const PROSE: &str = "the clamp stayed closed through every trial of the bench and the weld held";

    // A hand-wrapped column must keep wrapping and never split a name with a hyphen.
    #[test]
    fn preserves_manual_wrapping_and_hyphen_control() {
        let geom = DocGeometry::for_class("sn-jnl");
        let long = format!("{PROSE} after the second winter outdoors");
        let long = long.as_str();
        let mut t = make_table(&["Widget", "Accuracy", "Behaviour"], &[&["Alpha", "0.912", long], &["Beta", "0.884", long]]);
        let rep = apply_layout(&mut t, &geom, None);
        assert!(rep.env == "table" && !rep.one_line && rep.max_cell_lines >= 2, "{rep:?}");
        for (c, align) in [(0, "\\raggedright"), (1, "\\raggedleft"), (2, "\\raggedright")] {
            assert!(rep.font_pt >= 8, "{rep:?}");
            let want = format!(">{{\\{}{align}\\hyphenpenalty=10000\\arraybackslash}}p{{", rep.font);
            assert!(t.cols[c].starts_with(&want) && t.cols[c].ends_with("pt}"), "{}", t.cols[c]);
        }
        let tex = textable::render(&t);
        assert!(!tex.contains("\\resizebox") && !tex.contains("\\scalebox"), "{tex}");
        assert_eq!(textable::parse(&tex).unwrap().cols, t.cols);

        // an old document's columns, in the named size it was laid out in, are read and written as they stand
        let old = "\\begin{table}\n\\footnotesize\n\\begin{tabular}{>{\\footnotesize\\raggedright\\hyphenpenalty=10000\\arraybackslash}p{71.5pt}>{\\footnotesize\\raggedleft\\hyphenpenalty=10000\\arraybackslash}p{40.0pt}}\n\\textbf{Widget} & \\textbf{Accuracy} \\\\\nAlpha & 0.912 \\\\\n\\end{tabular}\n\\end{table}";
        let read = textable::parse(old).unwrap();
        assert_eq!(read.font.as_deref(), Some("footnotesize"));
        assert_eq!(read.cols, [">{\\footnotesize\\raggedright\\hyphenpenalty=10000\\arraybackslash}p{71.5pt}", ">{\\footnotesize\\raggedleft\\hyphenpenalty=10000\\arraybackslash}p{40.0pt}"]);
        assert!(textable::render(&read).contains(&read.cols.concat()));
        assert_eq!(textable::parse(&textable::render(&read)).unwrap(), read);

        // paragraph columns written by hand stay editable as they are
        let manual = textable::parse("\\begin{tabular}{p{3cm}m{2cm}b{40pt}}\na & b & c \\\\\n\\end{tabular}").unwrap();
        assert_eq!(manual.cols, ["p{3cm}", "m{2cm}", "b{40pt}"]);
        assert_eq!(textable::parse(&textable::render(&manual)).unwrap(), manual);
    }

    // A wrapped column narrower than a heading word prints that word into its neighbour.
    #[test]
    fn preserves_manual_wrapping_and_header_floor() {
        let geom = DocGeometry::for_class("sn-jnl");
        let headers = ["Widget", "Counterbalancing", "Interpretation of the outcome", "Countersignature"];
        let t = make_table(&headers, &[&["Alpha", "0.912", PROSE, PROSE]]);
        let rep = analyze(&t, &geom, None);
        assert!(rep.env == "table" && !rep.one_line, "{rep:?}");
        for (c, head) in headers.iter().enumerate() {
            for word in head.split_whitespace() {
                // headings print bold, about 12% wider than body text
                let need = text_pt(word, &rep.font) * 1.12;
                assert!(rep.col_widths_pt[c] >= need, "column {c} holds `{word}`: {need} in {:?}", rep.col_widths_pt);
            }
        }
    }

    // A long name, indent included, is never cut by a squeezed column.
    #[test]
    fn preserves_word_width_and_indentation() {
        let geom = DocGeometry::for_class("sn-jnl");
        // longer than SOFT_CELL_CHARS, so only the minimum width holds it
        let word = "Electroencephalographicallywidgetised";
        let name = format!("\\quad {word}");
        let prose = "a synthetic sentence that is long enough to wrap";
        let mut t = make_table(&["Finding", "Description", "Remark"], &[&[name.as_str(), prose, prose]]);
        let rep = apply_layout(&mut t, &geom, None);
        assert!(rep.env == "table" && !rep.one_line, "{rep:?}");
        let need = text_pt("\\quad", &rep.font) + text_pt(word, &rep.font);
        assert!(rep.col_widths_pt[0] >= need, "{need} in {:?}", rep.col_widths_pt);
        assert!(t.cols.iter().all(|c| c.contains("\\hyphenpenalty=10000")), "{:?}", t.cols);
        assert_eq!(t.rows[1][0].text, name);

        // the longer prose stood upright only at 7 pt: turned now, or to be split where the journal forbids turning
        let long = make_table(&["Finding", "Description", "Remark"], &[&[name.as_str(), PROSE, PROSE]]);
        let mut t = long.clone();
        let rep = apply_layout(&mut t, &geom, None);
        assert!(rep.env == "sidewaystable" && rep.font == size_command(9.0) && !rep.one_line && !rep.should_split, "{rep:?}");
        assert!(rep.col_widths_pt[0] >= text_pt("\\quad", &rep.font) + text_pt(word, &rep.font), "{:?}", rep.col_widths_pt);
        assert!(t.cols.iter().all(|c| c.contains("\\hyphenpenalty=10000")), "{:?}", t.cols);
        assert_eq!(t.rows[1][0].text, name);
        let upright = TableTypePolicy { allow_rotation: false, ..default_policy() };
        let rep = analyze_with(&long, &geom, None, &upright);
        assert!(rep.env == "table" && rep.font == size_command(8.0) && rep.should_split, "{rep:?}");
        assert!(rep.col_widths_pt[0] >= text_pt("\\quad", &rep.font) + text_pt(word, &rep.font), "{:?}", rep.col_widths_pt);
    }

    fn grid(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    fn range(min: f64, preferred: f64, max: f64) -> TypeRange {
        TypeRange { min_pt: min, preferred_pt: preferred, max_pt: max }
    }

    fn policy() -> TableTypePolicy {
        TableTypePolicy { body: range(8.0, 9.0, 10.0), note: range(7.0, 8.0, 8.0), allow_rotation: true, note_preferred_explicit: false }
    }

    fn cand(blocks: Vec<Vec<Vec<String>>>, notes: Vec<TableNote>) -> Candidate {
        Candidate { id: "c1".into(), variant: crate::table_compliance::Variant::Original, blocks, notes, placements: vec![], caption: None }
    }

    fn base() -> TexTable {
        TexTable { env: "table".into(), placement: Some("t".into()), caption: Some("Synthetic caption".into()), label: Some("tab:s".into()), centering: true, ..Default::default() }
    }

    fn one_block() -> Candidate {
        cand(
            vec![grid(&[&["Measure", "n", "Estimate"], &["Set one", "", ""], &["Alpha", "12", "0.91 (0.88--0.93)"], &["Beta", "7", "-0.20 (-0.31--0.02)"], &["Set two", "", ""], &["Gamma", "9", "0.75 (0.70--0.80)"]])],
            vec![],
        )
    }

    fn renders(c: &Candidate) -> Vec<RenderCandidate> {
        render_candidates(c, &base(), &DocGeometry::for_class("article"), &policy()).unwrap()
    }

    fn first_tex(c: &Candidate) -> String {
        crate::textable::render(&renders(c)[0].table)
    }

    fn note(id: NoteId, text: &str, anchors: &[(usize, usize, usize)]) -> TableNote {
        TableNote { id, text: text.into(), anchors: anchors.to_vec(), entries: vec![] }
    }

    fn entry(group: Option<&str>, row: &str, column: &str, value: &str) -> crate::table_compliance::NoteEntry {
        crate::table_compliance::NoteEntry { source: Default::default(), group: group.map(String::from), row: row.into(), column: column.into(), value: value.into() }
    }

    fn measured(body_pt: f64) -> MeasuredLayout {
        MeasuredLayout { id: "r".into(), width_pt: 300.0, available_pt: 345.0, height_pt: 100.0, available_height_pt: 550.0, body_pt, note_pt: None, note_lines: None, one_line: true, upright: true, warnings: vec![] }
    }

    #[test]
    fn strict_card_layout_has_no_wrapping_columns() {
        for r in renders(&one_block()) {
            let tex = crate::textable::render(&r.table);
            assert!(r.table.cols.iter().all(|c| c.ends_with('l') || c.ends_with('r')), "{:?}", r.table.cols);
            for banned in ["p{", "m{", "b{", "tabularx", "resizebox", "scalebox", "\\textbf", "\\\\[4pt]", "|"] {
                assert!(!tex.contains(banned), "{banned} in {tex}");
            }
            assert!(r.table.trim_left && r.table.trim_right);
        }
    }

    #[test]
    fn numeric_intervals_stay_right_aligned() {
        let r = &renders(&one_block())[0];
        assert!(r.table.cols[0].ends_with('l'));
        assert!(r.table.cols[1].ends_with('r') && r.table.cols[2].ends_with('r'), "{:?}", r.table.cols);
        // a footnote mark does not turn the column left
        let mut c = one_block();
        c.notes = vec![note(1, "A note.", &[(0, 2, 2)])];
        assert!(renders(&c)[0].table.cols[2].ends_with('r'));
    }

    #[test]
    fn strict_generation_preserves_manual_table_modes() {
        // a table written by hand with wrapping columns still reads and prints as it did
        let tex = "\\begin{table}\n\\footnotesize\n\\begin{tabular}{>{\\footnotesize\\raggedright\\arraybackslash}p{80.0pt}r}\n\\textbf{a} & 1 \\\\\n\\end{tabular}\n\\end{table}";
        let t = crate::textable::parse(tex).unwrap();
        assert_eq!(crate::textable::render(&crate::textable::parse(&crate::textable::render(&t)).unwrap()), crate::textable::render(&t));
        assert!(t.cols[0].contains("p{80.0pt}"));
        assert!(format_tablenotes(&[("a".into(), "x".into())], None, &[]).contains(&"\\footnotesize".to_string()));
    }

    #[test]
    fn group_rows_use_the_selected_font() {
        for r in renders(&one_block()) {
            let font = size_command(r.font_pt);
            assert_eq!(r.table.font.as_deref(), Some(font.as_str()));
            assert!(r.table.cols.iter().all(|c| c.contains(&format!("\\{font}"))));
            let group = &r.table.rows[1][0];
            assert_eq!(group.colspan, 3);
            assert_eq!(group.align.as_deref(), Some(format!("@{{}}>{{\\{font}}}l").as_str()));
            assert_eq!(group.text, "\\textit{Set one}");
            assert_eq!(r.table.rows[2][0].text, "\\quad Alpha");
        }
    }

    #[test]
    fn generated_tables_have_only_allowed_rules() {
        let t = &renders(&one_block())[0].table;
        let kinds: Vec<(usize, &str)> = t.rules.iter().enumerate().flat_map(|(i, r)| r.iter().map(move |x| (i, x.kind.as_str()))).collect();
        // top, under the header, before the second group, bottom
        assert_eq!(kinds, [(0, "toprule"), (1, "midrule"), (4, "midrule"), (6, "bottomrule")]);
        assert!(t.vlines.iter().all(|v| !v));
        let sn = render_candidates(&one_block(), &base(), &DocGeometry::for_class("sn-jnl"), &policy()).unwrap();
        assert_eq!(sn[0].table.rules.last().unwrap()[0].kind, "botrule");
    }

    fn stacked() -> Candidate {
        cand(
            vec![
                grid(&[&["Measure", "First", "Second"], &["Group", "", ""], &["Alpha", "1", "2"]]),
                grid(&[&["Measure", "Third"], &["Group", ""], &["Alpha", "3"]]),
            ],
            vec![note(2, "Third measure.", &[(1, 0, 1)]), note(1, "First measure.", &[(0, 0, 1)])],
        )
    }

    #[test]
    fn stacked_measures_round_trip_with_one_label() {
        for r in renders(&stacked()) {
            let tex = crate::textable::render(&r.table);
            let back = crate::textable::parse(&tex).unwrap_or_else(|e| panic!("{e}: {tex}"));
            assert_eq!(crate::textable::render(&back), tex);
            assert_eq!(back.cols, r.table.cols);
            assert_eq!(back.after, r.table.after);
            assert_eq!(back.font, r.table.font);
            assert_eq!(tex.matches("\\label{tab:s}").count(), 1);
        }
    }

    #[test]
    fn unequal_blocks_are_padded_without_missing_values() {
        let t = &renders(&stacked())[0].table;
        assert_eq!(t.cols.len(), 3);
        for r in [3, 5] {
            assert_eq!(t.rows[r].len(), 3);
            assert!(t.rows[r][1].covered && t.rows[r][1].text.is_empty(), "row {r}");
        }
        let tex = crate::textable::render(t);
        assert!(!tex.contains("---") && !tex.contains("NA"), "{tex}");
    }

    #[test]
    fn padded_cells_have_no_source_identity() {
        let mut c = stacked();
        c.placements = vec![crate::table_compliance::Placement { source: Default::default(), destination: crate::table_compliance::Destination::Body { block: 1, row: 2, column: 1 } }];
        let before = c.clone();
        renders(&c);
        assert_eq!(c, before, "rendering adds no placement for a padded cell");
        // a note cannot point at a padded cell either
        c.notes = vec![note(1, "x", &[(1, 2, 2)])];
        assert!(render_candidates(&c, &base(), &DocGeometry::for_class("article"), &policy()).is_err());
    }

    #[test]
    fn stacked_table_preserves_groups_and_headers() {
        let t = &renders(&stacked())[0].table;
        let firsts: Vec<&str> = t.rows.iter().map(|r| r[0].text.as_str()).collect();
        assert_eq!(firsts, ["Measure", "\\textit{Group}", "\\quad Alpha", "Measure", "\\textit{Group}", "\\quad Alpha"]);
        assert!(t.rows[3][2].text.starts_with("Third"));
        let midrules: Vec<usize> = t.rules.iter().enumerate().filter(|(_, r)| r.iter().any(|x| x.kind == "midrule")).map(|(i, _)| i).collect();
        // under each header, and between the two parts
        assert_eq!(midrules, [1, 3, 4]);
    }

    #[test]
    fn stacked_table_contains_one_caption_and_one_label() {
        let tex = first_tex(&stacked());
        assert_eq!(tex.matches("\\caption{").count(), 1);
        assert_eq!(tex.matches("\\label{").count(), 1);
        assert_eq!(tex.matches("\\begin{tabular}").count(), 1);
    }

    // a unit moved into the caption was lost where the card's own was still printed
    #[test]
    fn a_candidates_own_caption_is_printed_instead_of_the_cards() {
        let printed = |c: &Candidate| renders(c)[0].table.caption.clone();
        assert_eq!(printed(&one_block()).as_deref(), Some("Synthetic caption"));
        let moved = Candidate { caption: Some("Alerts per 1,000 wug images at >= 90% ".into()), ..one_block() };
        assert_eq!(printed(&moved).as_deref(), Some("Alerts per 1,000 wug images at \\ensuremath{\\geq} 90\\%"));
    }

    #[test]
    fn stacked_headers_receive_their_own_marks() {
        let t = &renders(&stacked())[0].table;
        assert_eq!(t.rows[0][1].text, "First\\textsuperscript{a}");
        assert_eq!(t.rows[3][2].text, "Third\\textsuperscript{b}");
        assert!(t.after.iter().any(|l| l == "\\item[a] First measure."), "{:?}", t.after);
        assert!(t.after.iter().any(|l| l == "\\item[b] Third measure."), "{:?}", t.after);
    }

    #[test]
    fn render_ids_distinguish_size_spacing_and_environment() {
        let all = renders(&one_block());
        let ids: std::collections::BTreeSet<&str> = all.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids.len(), all.len());
        // three sizes (9, 8.5, 8), five spacings, upright and turned
        assert_eq!(all.len(), 30);
        assert_eq!(all.iter().map(|r| r.id.clone()).collect::<Vec<_>>(), renders(&one_block()).iter().map(|r| r.id.clone()).collect::<Vec<_>>(), "reproducible");
    }

    #[test]
    fn one_candidate_has_multiple_joinable_renders() {
        let all = renders(&one_block());
        assert!(all.len() > 1 && all.iter().all(|r| r.candidate_id == "c1" && r.label == "tab:s"));
        // preference: upright first, larger first, wider first
        assert_eq!((all[0].table.env.as_str(), all[0].font_pt, all[0].colsep_pt), ("table", 9.0, 5.0));
        assert_eq!((all[1].font_pt, all[1].colsep_pt), (9.0, 4.0));
        assert_eq!((all[5].font_pt, all[5].colsep_pt), (8.5, 5.0));
        assert_eq!(all[15].table.env, "sidewaystable");
    }

    #[test]
    fn sparse_note_ids_are_lettered_continuously() {
        // lettered by where the first mark is read, whatever the ids; a note with no place has no letter
        let notes = vec![note(7, "x", &[(0, 0, 0)]), note(2, "y", &[(1, 0, 0), (0, 0, 1)]), note(5, "z", &[(0, 2, 0)]), note(3, "general", &[]), note(9, "w", &[(1, 0, 0)])];
        let letters = note_letters(&notes).unwrap();
        assert_eq!(letters.into_iter().collect::<Vec<_>>(), [(2, "b".to_string()), (5, "c".to_string()), (7, "a".to_string()), (9, "d".to_string())]);
        assert!(note_letters(&[note(1, "x", &[]), note(1, "y", &[])]).is_err());
    }

    #[test]
    fn note_letters_do_not_repeat_after_twenty_six() {
        let notes: Vec<TableNote> = (1..=60).map(|i| note(i, "x", &[(0, 0, 0)])).collect();
        let letters = note_letters(&notes).unwrap();
        assert_eq!((letters[&1].as_str(), letters[&26].as_str(), letters[&27].as_str(), letters[&28].as_str(), letters[&53].as_str()), ("a", "z", "aa", "ab", "ba"));
        assert_eq!(letters.values().collect::<std::collections::BTreeSet<_>>().len(), 60);
    }

    #[test]
    fn a_general_note_prints_once_without_a_letter() {
        let mut c = stacked();
        c.notes.push(note(3, "Holds for the whole table.", &[]));
        let r = &renders(&c)[0];
        assert_eq!(r.table.after.iter().filter(|l| l.contains("Holds for the whole table.")).count(), 1);
        assert!(r.table.after.iter().any(|l| l == "\\item Holds for the whole table."), "{:?}", r.table.after);
        assert!(!r.table.rows.iter().flatten().any(|x| x.text.contains("{c}")));
    }

    #[test]
    fn moved_values_name_their_row_and_group() {
        let mut c = one_block();
        c.notes = vec![TableNote { id: 4, text: "Calibration slope".into(), anchors: vec![(0, 0, 0)], entries: vec![entry(Some("Set one"), "Alpha", "Calibration slope", "1.02"), entry(None, "Gamma", "Calibration slope", "0.98")] }];
        let tex = first_tex(&c);
        assert!(tex.contains("Calibration slope. Set one, alpha 1.02. Gamma 0.98."), "{tex}");
    }

    #[test]
    fn generated_notes_are_never_larger_than_body() {
        let tight = TableTypePolicy { body: range(8.0, 8.0, 10.0), note: range(7.0, 9.0, 9.0), allow_rotation: true, note_preferred_explicit: false };
        let all = render_candidates(&stacked(), &base(), &DocGeometry::for_class("article"), &tight).unwrap();
        assert!(!all.is_empty());
        for r in &all {
            let size = r.table.after.iter().find_map(|l| crate::textable::explicit_pt(l.trim_start_matches('\\'))).expect("notes carry an explicit size");
            assert!(size <= r.font_pt && size >= 7.0, "{}", r.id);
        }
        // a smaller note comes only after the preferred one has been tried at the same setting
        let normal = renders(&stacked());
        assert!(normal[0].id.ends_with("9pt|5pt|8pt") && normal[1].id.ends_with("9pt|5pt|7.5pt") && normal[2].id.ends_with("9pt|5pt|7pt") && normal[3].id.ends_with("9pt|4pt|8pt"), "{:?}", &normal[..4].iter().map(|r| &r.id).collect::<Vec<_>>());
    }

    #[test]
    fn eight_point_zero_three_steps_to_eight() {
        assert_eq!(size_ladder(range(8.0, 8.03, 8.03)), [8.03, 8.0]);
        assert_eq!(size_ladder(range(8.0, 10.0, 10.0)), [10.0, 9.5, 9.0, 8.5, 8.0]);
        assert_eq!(size_ladder(range(8.0, 8.0, 9.0)), [8.0]);
        let p = TableTypePolicy { body: range(8.0, 8.03, 8.03), ..policy() };
        let all = render_candidates(&one_block(), &base(), &DocGeometry::for_class("article"), &p).unwrap();
        let sizes: Vec<f64> = all.iter().map(|r| r.font_pt).collect();
        assert_eq!((sizes[0], sizes[5]), (8.03, 8.0));
        assert!(all[0].table.cols[0].contains("\\fontsize{8.03pt}{9.636pt}\\selectfont"));
    }

    #[test]
    fn legacy_seven_point_body_parses_but_fails_compliance() {
        let tex = "\\begin{table}\n\\fontsize{7pt}{8.4pt}\\selectfont\n\\begin{tabular}{ll}\na & b \\\\\n\\end{tabular}\n\\end{table}";
        assert_eq!(crate::textable::parse(tex).unwrap().font.as_deref(), Some(size_command(7.0).as_str()));
        assert!(!fits(&measured(7.0), &policy()));
        assert!(fits(&measured(8.0), &policy()) && fits(&measured(7.97), &policy()) && !fits(&measured(7.9), &policy()));
    }

    #[test]
    fn a_verdict_needs_width_height_line_and_upright() {
        let ok = measured(9.0);
        assert!(fits(&ok, &policy()));
        for bad in [
            MeasuredLayout { width_pt: 344.5, ..ok.clone() },
            MeasuredLayout { height_pt: 551.0, ..ok.clone() },
            MeasuredLayout { one_line: false, ..ok.clone() },
            MeasuredLayout { upright: false, ..ok.clone() },
            MeasuredLayout { note_pt: Some(6.5), ..ok.clone() },
            MeasuredLayout { note_pt: Some(9.0), ..ok.clone() },
            MeasuredLayout { body_pt: f64::NAN, ..ok.clone() },
            MeasuredLayout { width_pt: f64::NAN, ..ok.clone() },
        ] {
            assert!(!fits(&bad, &policy()), "{bad:?}");
        }
    }

    #[test]
    fn rotation_forbidden_by_policy() {
        let p = TableTypePolicy { allow_rotation: false, ..policy() };
        for geom in [DocGeometry::for_class("article"), DocGeometry::for_class("IEEEtran")] {
            let all = render_candidates(&one_block(), &base(), &geom, &p).unwrap();
            assert!(!all.is_empty() && all.iter().all(|r| !r.table.env.starts_with("sideways")));
        }
        assert!(renders(&one_block()).iter().any(|r| r.table.env == "sidewaystable"));
    }

    /// A stacked table whose group and row names carry definitions, marked again in the second part.
    fn defined_rows() -> Candidate {
        let block = |head: &str| grid(&[&["Model", head, "n"], &["Set one", "", ""], &["Alpha", "0.91", "12"], &["Beta", "0.88", "7"]]);
        cand(
            vec![block("First"), block("Second")],
            vec![
                note(1, "Alpha, the alpha definition.", &[(0, 2, 0), (1, 2, 0)]),
                note(2, "Set one, the first set.", &[(0, 1, 0), (1, 1, 0)]),
                note(3, "The first measure.", &[(0, 0, 1)]),
                note(4, "The second measure.", &[(1, 0, 1)]),
            ],
        )
    }

    #[test]
    fn row_definitions_follow_their_rows() {
        // letters as they are first read: the heading, then the group name, the row name, the next part's heading
        let letters = note_letters(&defined_rows().notes).unwrap();
        assert_eq!(letters.into_iter().collect::<Vec<_>>(), [(1, "c".to_string()), (2, "b".to_string()), (3, "a".to_string()), (4, "d".to_string())]);
        for r in renders(&defined_rows()) {
            let t = &r.table;
            for group in [1, 5] {
                assert_eq!((t.rows[group][0].text.as_str(), t.rows[group][0].colspan), ("\\textit{Set one}\\textsuperscript{b}", 3), "{}", r.id);
            }
            for row in [2, 6] {
                assert_eq!(t.rows[row][0].text, "\\quad Alpha\\textsuperscript{c}", "{}", r.id);
            }
            let tex = crate::textable::render(t);
            assert!(tex.contains("l}{\\textit{Set one}\\textsuperscript{b}}"), "inside the cell across the table: {tex}");
            for said in ["the alpha definition", "the first set"] {
                assert_eq!(tex.matches(said).count(), 1, "{said}: {tex}");
            }
            let back = crate::textable::parse(&tex).unwrap_or_else(|e| panic!("{e}: {tex}"));
            assert_eq!(crate::textable::render(&back), tex);
            assert_eq!((back.rows[1][0].colspan, &back.rows[1][0].text, &back.rows[2][0].text), (3, &t.rows[1][0].text, &t.rows[2][0].text));
        }
    }

    // A caller measuring in stages picks renders by what they are, never by reading their ids.
    #[test]
    fn renders_can_be_filtered_by_their_fields() {
        let all = renders(&defined_rows());
        let kinds: std::collections::BTreeSet<String> = all.iter().map(|r| format!("{} {} {:?} {}", r.table.env, r.font_pt, note_pt(r), r.colsep_pt)).collect();
        assert_eq!(kinds.len(), all.len(), "body size, note size, spacing and environment tell every render apart");
        let first: Vec<_> = all.iter().filter(|r| !r.table.env.starts_with("sideways") && r.font_pt == 9.0 && note_pt(r) == Some(8.0) && [5.0, 2.5].contains(&r.colsep_pt)).collect();
        assert_eq!(first.len(), 2);
        assert!(renders(&one_block()).iter().all(|r| note_pt(r).is_none()));
    }

    fn one_cell(text: &str) -> (String, bool) {
        let c = cand(vec![grid(&[&["Measure", "Value"], &["Alpha", text]])], vec![]);
        let t = &renders(&c)[0].table;
        (t.rows[1][1].text.clone(), t.cols[1].ends_with('r'))
    }

    #[test]
    fn comparison_operators_print_as_math() {
        assert_eq!(one_cell(">= 10%"), ("\\ensuremath{\\geq} 10\\%".into(), true));
        assert_eq!(one_cell("<= 0.05"), ("\\ensuremath{\\leq} 0.05".into(), true));
        assert_eq!(print_signs("p<=0.05 and x >= y"), "p≤0.05 and x >= y");
        assert_eq!(print_signs("$a>=1$ then >= 2"), "$a>=1$ then ≥ 2");
    }

    #[test]
    fn numeric_ranges_use_en_dash() {
        assert_eq!(one_cell("3.9-14.2"), ("3.9--14.2".into(), true));
        assert_eq!(one_cell("12.1 (10.0-14.0)").0, "12.1 (10.0--14.0)");
        assert_eq!(print_signs("5-10%, then 2-3."), "5–10%, then 2–3.");
    }

    #[test]
    fn square_units_print_superscripts() {
        assert_eq!(print_signs("BMI (kg/m2), area (mm^2), 10 cm3, 1.73 m2"), "BMI (kg/m²), area (mm²), 10 cm³, 1.73 m²");
        assert!(!one_cell("24 kg/m2").0.contains("m2"));
    }

    fn with_notes(notes: Vec<TableNote>) -> Vec<String> {
        let mut c = one_block();
        c.notes = notes;
        renders(&c)[0].table.after.clone()
    }

    #[test]
    fn general_note_has_no_leading_indent() {
        let after = with_notes(vec![note(1, "Holds for the whole table.", &[]), note(2, "A lettered one.", &[(0, 0, 1)])]);
        let at = |what: &str| after.iter().position(|l| l.contains(what)).unwrap_or_else(|| panic!("no {what} in {after:?}"));
        // no label gap before a note that has no label, and nothing indented yet
        assert!(at("\\setlength{\\labelsep}{0pt}") < at("\\item Holds"), "{after:?}");
        assert!(at("\\item Holds") < at("\\leftskip"), "{after:?}");
    }

    #[test]
    fn note_markers_share_one_size_policy() {
        let after = with_notes(vec![note(1, "A lettered one.", &[(0, 0, 1)])]);
        assert!(after.iter().any(|l| l == "\\item[a] A lettered one."), "{after:?}");
        // the list raises the letter once, as the body does: raised again it prints smaller
        for mark in ["a", "$^a$", "$^{a}$"] {
            let lines = format_tablenotes(&[(mark.into(), "x".into())], None, &[]);
            assert!(lines.contains(&"\\item[a] x".to_string()), "{mark}: {lines:?}");
        }
        assert!(format_tablenotes(&[("$^\\dagger$".into(), "x".into())], None, &[]).contains(&"\\item[$\\dagger$] x".to_string()));
    }

    #[test]
    fn continued_notes_align_with_text() {
        let after = with_notes(vec![note(1, "A lettered one.", &[(0, 0, 1)])]);
        let width = |name: &str| after.iter().find_map(|l| l.strip_prefix(&format!("\\setlength{{\\{name}}}{{"))).unwrap_or_else(|| panic!("{name} in {after:?}")).trim_end_matches('}').to_string();
        assert_eq!(width("labelwidth"), width("leftskip"));
    }

    fn moved(text: &str, entries: Vec<crate::table_compliance::NoteEntry>) -> String {
        let n = TableNote { id: 1, text: text.into(), anchors: vec![(0, 0, 1)], entries };
        note_sentence(&n)
    }

    #[test]
    fn moved_values_share_their_group_name() {
        let e = |g, r, v| entry(Some(g), r, "Threshold", v);
        let said = moved("Frozen thresholds", vec![e("First model", "Alpha", "0.06"), e("First model", "Beta", "0.05"), e("Second model", "Alpha", "0.07")]);
        assert_eq!(said, "Frozen thresholds. First model, alpha 0.06, beta 0.05. Second model, alpha 0.07.");
        assert_eq!(moved("Threshold", vec![entry(None, "Alpha", "Threshold", "0.06"), entry(None, "Beta", "Threshold", "0.05")]), "Threshold. Alpha 0.06, beta 0.05.");
    }

    #[test]
    fn moved_entries_use_unambiguous_printed_labels() {
        // the same row name under two groups keeps its group, also when the groups take turns
        let e = |g, v| entry(Some(g), "Alpha", "Threshold", v);
        assert_eq!(moved("Threshold", vec![e("One", "1"), e("Two", "2"), e("One", "3")]), "Threshold. One, alpha 1. Two, alpha 2. One, alpha 3.");
        // a lead that does not name the measure still does
        assert_eq!(moved("Chosen on validation", vec![entry(None, "Alpha", "Cutoff", "0.5")]), "Chosen on validation (Cutoff). Alpha 0.5.");
    }

    #[test]
    fn missing_entries_do_not_become_note_prose() {
        let e = |g, r, v| entry(Some(g), r, "Threshold", v);
        let said = moved("Threshold", vec![e("One", "Alpha", "—"), e("One", "Beta", "0.5"), e("Two", "Alpha", ""), e("Two", "Beta", "")]);
        assert_eq!(said, "Threshold. One, beta 0.5.");
        assert_eq!(moved("Threshold", vec![e("One", "Alpha", "—")]), "Threshold.");
        // every way the card writes a value that is not there
        assert_eq!(moved("Threshold", vec![e("One", "Alpha", "–"), e("One", "Beta", "-"), e("One", "Gamma", "--")]), "Threshold.");
    }

    #[test]
    fn paired_values_print_two_to_a_row() {
        let e = |r, c, v| entry(None, r, c, v);
        let said = moved("DeLong p, Holm threshold", vec![e("Alpha", "DeLong p", "0.01"), e("Alpha", "Holm threshold", "0.017"), e("Beta", "DeLong p", "0.2"), e("Beta", "Holm threshold", "—")]);
        assert_eq!(said, "DeLong p, Holm threshold. Alpha DeLong p 0.01, Holm threshold 0.017, beta DeLong p 0.2.");
    }

    fn one_noted() -> Candidate {
        let mut c = one_block();
        c.notes = vec![note(1, "A note.", &[(0, 0, 1)])];
        c
    }

    #[test]
    fn notes_are_smaller_than_body() {
        let range = |min_pt, preferred_pt, max_pt| TypeRange { min_pt, preferred_pt, max_pt };
        // a journal silent about notes: one step under the body actually set, never under 7
        let derived = |body: f64, note: f64| TableTypePolicy { body: range(8.0, body, body), note: range(7.0, note, note), allow_rotation: true, note_preferred_explicit: false };
        for (body, note) in [(8.03, 7.0), (9.0, 8.0), (10.0, 9.0)] {
            assert_eq!(note_ladder(body, &derived(body, note))[0], note);
        }
        let ieee = derived(9.0, 8.0);
        assert_eq!(note_ladder(8.5, &ieee), vec![7.5, 7.0]);
        assert_eq!(note_ladder(8.0, &ieee), vec![7.0]);
        for r in render_candidates(&one_noted(), &TexTable { env: "table".into(), ..Default::default() }, &DocGeometry::for_class("article"), &ieee).unwrap() {
            assert!(note_pt(&r).unwrap() <= r.font_pt - 1.0 + 1e-6, "{}", r.id);
        }
        // and a layout whose notes crowd its body does not fit
        let ok = MeasuredLayout { note_pt: Some(7.5), ..measured(8.5) };
        assert!(fits(&ok, &ieee));
        assert!(!fits(&MeasuredLayout { note_pt: Some(8.0), ..ok.clone() }, &ieee));
    }

    #[test]
    fn explicit_journal_equality_is_respected() {
        let range = |min_pt, preferred_pt, max_pt| TypeRange { min_pt, preferred_pt, max_pt };
        let equal = TableTypePolicy { body: range(8.0, 8.0, 8.0), note: range(8.0, 8.0, 8.0), allow_rotation: true, note_preferred_explicit: true };
        assert_eq!(note_ladder(8.0, &equal), vec![8.0]);
        // a stated note size under the body is kept while it is smaller than the body set
        let stated = TableTypePolicy { body: range(8.0, 10.0, 10.0), note: range(7.0, 8.0, 8.0), allow_rotation: true, note_preferred_explicit: true };
        assert_eq!(note_ladder(10.0, &stated)[0], 8.0);
        assert_eq!(note_ladder(8.0, &stated)[0], 7.5);
    }

    #[test]
    fn explicit_note_size_equal_to_derived_does_not_track_body() {
        let rules = crate::table_compliance::TableTypeRules { body_preferred_pt: Some(9.0), note_preferred_pt: Some(8.0), ..Default::default() };
        let stated = crate::table_compliance::resolve_table_type(&rules, Default::default()).unwrap();
        assert!(stated.note_preferred_explicit);
        assert_eq!(note_ladder(8.5, &stated)[0], 8.0);
        let derived = crate::table_compliance::resolve_table_type(&crate::table_compliance::TableTypeRules { note_preferred_pt: None, ..rules }, Default::default()).unwrap();
        assert!(!derived.note_preferred_explicit);
        assert_eq!(note_ladder(8.5, &derived)[0], 7.5);
    }

    #[test]
    fn fixed_journal_note_size_survives_body_reduction() {
        let rules = crate::table_compliance::TableTypeRules { body_preferred_pt: Some(9.0), note_min_pt: Some(8.0), note_max_pt: Some(8.0), ..Default::default() };
        let fixed = crate::table_compliance::resolve_table_type(&rules, Default::default()).unwrap();
        for body in [9.0, 8.5, 8.0] {
            assert_eq!(note_ladder(body, &fixed), vec![8.0], "body {body}");
        }
    }

    #[test]
    fn unequal_blocks_keep_numeric_alignment() {
        let c = cand(
            vec![
                grid(&[&["Model", "AUROC", "Share"], &["Alpha", "0.91", "40%"], &["Beta", "0.87", "38%"]]),
                grid(&[&["Model", "Difference"], &["Group", ""], &["Alpha", "−0.04"]]),
            ],
            vec![note(1, "Alpha minus beta.", &[(1, 0, 1)])],
        );
        for r in renders(&c) {
            let t = &r.table;
            // no column stands empty at the end of the short block: its row name takes the room
            for row in [3, 5] {
                assert_eq!((t.rows[row][0].colspan, t.rows[row][1].covered, t.rows[row][1].text.as_str()), (2, true, ""), "row {row}: {:?}", t.rows[row]);
                assert!(!t.rows[row][2].text.is_empty(), "row {row}: {:?}", t.rows[row]);
            }
            assert!(t.rows[3][2].text.starts_with("Difference\\textsuperscript{a}"), "{:?}", t.rows[3]);
            assert!(t.cols[2].ends_with('r'), "{:?}", t.cols);
            let tex = crate::textable::render(t);
            assert_eq!(crate::textable::render(&crate::textable::parse(&tex).unwrap()), tex);
            let back = crate::textable::parse(&tex).unwrap();
            assert_eq!(back.rows.iter().map(|r| r.iter().map(|c| (c.colspan, c.covered)).collect::<Vec<_>>()).collect::<Vec<_>>(), t.rows.iter().map(|r| r.iter().map(|c| (c.colspan, c.covered)).collect::<Vec<_>>()).collect::<Vec<_>>(), "{tex}");
        }
    }

    #[test]
    fn threshold_series_preserves_every_coordinate() {
        let rows = ["First finding", "Second finding", "Third finding", "Fourth finding"];
        let model = |g, values: [&str; 4]| rows.iter().zip(values).map(|(r, v)| entry(Some(g), r, "Threshold", v)).collect::<Vec<_>>();
        let mut all = model("Alpha model", ["0.11", "0.12", "0.13", "0.14"]);
        all.extend(model("Beta model", ["0.21", "0.22", "0.23", "0.24"]));
        let text = "Frozen thresholds at high sensitivity";
        assert_eq!(
            moved(text, all.clone()),
            "Frozen thresholds at high sensitivity (first finding, second finding, third finding, fourth finding): Alpha model 0.11, 0.12, 0.13, 0.14; Beta model 0.21, 0.22, 0.23, 0.24."
        );
        // a gap, another order or other rows would leave a value without its place: each is named then
        let mut gap = all.clone();
        gap[5].value = "—".into();
        assert!(moved(text, gap).contains("Beta model, first finding 0.21, third finding 0.23"));
        let mut turned = all.clone();
        turned.swap(4, 5);
        assert!(moved(text, turned).contains("Beta model, second finding 0.22, first finding 0.21"));
        assert!(moved(text, all[..7].to_vec()).contains("Alpha model, first finding 0.11"));
        // the same group twice (two operating points in one note) cannot be told by its name alone
        let twice: Vec<_> = all.iter().cloned().chain(all.iter().cloned()).collect();
        assert!(moved(text, twice).contains("Alpha model, first finding 0.11"));
        // a value with its own comma would read as two
        let mut comma = all;
        comma[0].value = "1,024".into();
        assert!(moved(text, comma).contains("Alpha model, first finding 1,024"));
    }

    #[test]
    fn tex_safe_converts_bare_em_dash_to_latex_triple_hyphen() {
        assert_eq!(tex_safe("—"), "---");
        assert_eq!(tex_safe("A — B"), "A --- B");
        assert_eq!(tex_safe("1–2"), "1--2");
    }
}
