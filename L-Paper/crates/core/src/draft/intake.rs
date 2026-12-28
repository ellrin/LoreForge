//! Incremental multi-file experiment record parsing and deterministic Delta Merge.
//!
//! Preserves stable `E1..En` and `R1..Rm` IDs across incremental uploads, extracts structured
//! CSV/TSV/JSON and Markdown tables without LLM hallucination, re-aligns columns by header name,
//! matches composite row keys, and flags all concrete numeric conflicts without silently
//! overwriting prior observations.

use super::session::{Experiment, ResultTable, Session};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Author's explicit resolution for a specific numeric conflict `(entity, metric)`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ConflictResolution {
    /// `"use_new"` | `"keep_old"` | `"keep_both"`
    pub mode: String,
    /// Exact chosen value when `mode == "use_new"` (prevents a second file from overwriting the author's choice!).
    #[serde(default)]
    pub chosen_value: String,
    /// Optional source filename associated with `chosen_value`.
    #[serde(default)]
    pub chosen_file: String,
}

/// Stable key identifying a specific numeric conflict `(entity, metric)`.
pub fn conflict_key(entity: &str, metric: &str) -> String {
    format!("{}::{}", norm_key(entity), norm_key(metric))
}

/// Deterministic content hash of a `ResultTable` (caption + normalized headers + rows)
/// so figure specs resolve exact table IDs across analysis & apply regardless of merge order.
pub fn table_content_hash(t: &ResultTable) -> String {
    let mut buf = String::new();
    buf.push_str(&norm_key(&t.caption));
    buf.push('\0');
    for c in &t.columns {
        buf.push_str(&norm_key(c));
        buf.push('|');
    }
    buf.push('\0');
    for r in &t.rows {
        for cell in r {
            buf.push_str(cell.trim());
            buf.push('|');
        }
        buf.push('\n');
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for b in buf.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// A concrete numeric discrepancy between an existing session observation and an incoming record.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct RecordConflict {
    /// Target ID or entity name (e.g. `E1`, `R1`, or row label).
    pub entity: String,
    /// Metric or column name where values disagree.
    pub metric: String,
    pub old_value: String,
    pub new_value: String,
    #[serde(default)]
    pub source_file: String,
}

/// Summary of what a delta merge added, updated, filled, or flagged as conflicting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DeltaMergeReport {
    #[serde(default)]
    pub added_experiments: Vec<String>,
    #[serde(default)]
    pub updated_experiments: Vec<String>,
    #[serde(default)]
    pub added_tables: Vec<String>,
    #[serde(default)]
    pub updated_tables: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<RecordConflict>,
    #[serde(default)]
    pub filled_pending: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

fn norm_key(s: &str) -> String {
    s.trim_start_matches('\u{feff}')
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-' | ':' | '：' | '(' | ')' | '[' | ']'))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn is_placeholder_cell(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return true;
    }
    matches!(
        t.to_ascii_lowercase().as_str(),
        "?" | "??" | "tbd" | "todo" | "pending" | "na" | "n/a" | "-" | "--" | "—" | "999" | "999.0" | "999.00"
    )
}

/// Extract ALL standalone numbers in a cell (handling thousands separators `1,234`, leading dots
/// `.85`, negative values, and scientific notation `1.2e-5`, while skipping numbers embedded in
/// identifiers such as `F1`, `L2`, or `3D`).
pub fn extract_numbers(s: &str) -> Vec<f64> {
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let prev_is_ident = i > 0 && (bytes[i - 1].is_ascii_alphabetic() || bytes[i - 1] == b'_');
        let starts_num = (bytes[i].is_ascii_digit())
            || (bytes[i] == b'.' && i + 1 < n && bytes[i + 1].is_ascii_digit())
            || ((bytes[i] == b'-' || bytes[i] == b'+')
                && i + 1 < n
                && (bytes[i + 1].is_ascii_digit()
                    || (bytes[i + 1] == b'.' && i + 2 < n && bytes[i + 2].is_ascii_digit()))
                && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()));
        if !starts_num || prev_is_ident {
            i += 1;
            continue;
        }
        let start = i;
        let mut buf = String::new();
        if bytes[i] == b'-' || bytes[i] == b'+' {
            buf.push(bytes[i] as char);
            i += 1;
        }
        let mut saw_dot = false;
        while i < n {
            let b = bytes[i];
            if b.is_ascii_digit() {
                buf.push(b as char);
                i += 1;
            } else if b == b','
                && !saw_dot
                && i + 3 < n
                && bytes[i + 1].is_ascii_digit()
                && bytes[i + 2].is_ascii_digit()
                && bytes[i + 3].is_ascii_digit()
                && (i + 4 == n || !bytes[i + 4].is_ascii_digit())
            {
                // Thousands separator (e.g. 1,234)
                i += 1;
            } else if b == b'.' && !saw_dot && i + 1 < n && bytes[i + 1].is_ascii_digit() {
                saw_dot = true;
                buf.push('.');
                i += 1;
            } else {
                break;
            }
        }
        // Optional scientific notation exponent (e.g. 1.5e-5)
        if i < n && (bytes[i] == b'e' || bytes[i] == b'E') {
            let exp_start = i;
            let mut j = i + 1;
            if j < n && (bytes[j] == b'+' || bytes[j] == b'-') {
                j += 1;
            }
            let digits_start = j;
            while j < n && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > digits_start {
                buf.push_str(&s[exp_start..j]);
                i = j;
            }
        }
        let next_is_ident = i < n && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_');
        if !next_is_ident && i > start {
            if let Ok(v) = buf.parse::<f64>() {
                out.push(v);
            }
        }
    }
    out
}

fn numbers_disagree(old: &str, new: &str) -> bool {
    if is_placeholder_cell(old) || is_placeholder_cell(new) {
        return false;
    }
    let ot = old.trim();
    let nt = new.trim();
    if ot == nt {
        return false;
    }
    let a = extract_numbers(ot);
    let b = extract_numbers(nt);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.len() != b.len() {
        return true;
    }
    for (x, y) in a.iter().zip(b.iter()) {
        let diff = (x - y).abs();
        let scale = x.abs().max(y.abs());
        // Catch both normal metric differences and tiny p-value differences (e.g. 1e-4 vs 1e-5)
        if diff > 1e-12 && diff > scale * 1e-6 {
            return true;
        }
    }
    false
}

/// Split an experiment result string into segments on `,`, `;`, `|`, `\n`, `，`, `；`,
/// NEVER splitting on thousands-separator commas inside numbers like `1,234`.
fn split_metric_segments(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let is_thousands_comma = c == ','
            && i > 0
            && chars[i - 1].is_ascii_digit()
            && i + 3 < chars.len()
            && chars[i + 1].is_ascii_digit()
            && chars[i + 2].is_ascii_digit()
            && chars[i + 3].is_ascii_digit()
            && (i + 4 == chars.len() || !chars[i + 4].is_ascii_digit());
        if matches!(c, ',' | ';' | '|' | '\n' | '，' | '；') && !is_thousands_comma {
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
            }
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// Extract `metric: value` / `metric = value` pairs from a short experiment result string
/// (splitting on `,`, `;`, `|`, newlines, and CJK comma/semicolon, preserving `1,234`).
fn extract_metric_pairs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for seg in split_metric_segments(text) {
        let Some((lhs, rhs)) = seg.split_once([':', '=', '：']) else { continue };
        let k = lhs.trim();
        let v = rhs.trim();
        if !k.is_empty() && !v.is_empty() {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

/// Parse CSV/TSV records respecting quoted newlines and leading empty cells (e.g. `\tDice\tIoU`).
fn parse_delimited_records(content: &str, sep: char) -> Vec<Vec<String>> {
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut records = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = clean.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' && cell.trim().is_empty() {
            cell.clear();
            in_quotes = true;
        } else if c == sep {
            row.push(cell.trim().to_string());
            cell.clear();
        } else if c == '\r' || c == '\n' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(cell.trim().to_string());
            cell.clear();
            let is_blank = row.iter().all(|x| x.is_empty());
            let is_comment = row.first().is_some_and(|x| x.starts_with('#'));
            if !is_blank && !is_comment {
                records.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell.trim().to_string());
        let is_blank = row.iter().all(|x| x.is_empty());
        let is_comment = row.first().is_some_and(|x| x.starts_with('#'));
        if !is_blank && !is_comment {
            records.push(row);
        }
    }
    records
}

/// Parse a `.csv` or `.tsv` file deterministically into a `ResultTable`.
pub fn parse_delimited_table(filename: &str, content: &str) -> Option<ResultTable> {
    let lower = filename.to_ascii_lowercase();
    let sep = if lower.ends_with(".tsv") {
        '\t'
    } else if lower.ends_with(".csv") {
        ','
    } else {
        return None;
    };
    let mut records = parse_delimited_records(content, sep);
    if records.len() < 2 {
        return None;
    }
    let mut columns = records.remove(0);
    if columns.len() < 2 {
        return None;
    }
    // If first header cell is blank (common in TSV exports like `\tDice\tIoU`), give it a stable label.
    if columns[0].is_empty() {
        columns[0] = "Item".into();
    }
    let mut mismatched = 0usize;
    let mut rows = Vec::new();
    for cells in records {
        if cells.len() != columns.len() {
            mismatched += 1;
            if cells.len() > columns.len() {
                // Expand header instead of silently truncating data cells
                let extra = cells.len() - columns.len();
                for k in 0..extra {
                    columns.push(format!("Col{}", columns.len() + k + 1));
                }
            }
        }
        rows.push(cells);
    }
    // Normalize all rows to final column width
    let width = columns.len();
    for r in &mut rows {
        r.resize(width, String::new());
    }
    if rows.is_empty() {
        return None;
    }
    let stem = std::path::Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Table")
        .replace(['_', '-'], " ");
    let mut note = format!("匯入自 {filename}");
    if mismatched > 0 {
        note.push_str(&format!("（注意：{mismatched} 列欄數與表頭不一致）"));
    }
    Some(ResultTable {
        id: String::new(),
        caption: stem,
        columns,
        rows,
        note,
        from: vec![],
        inserted: false,
    })
}

/// Parse a JSON file containing either `{ "tables": [...] }` or a flat array of uniform objects
/// `[{ "Method": "A", "Dice": 0.85 }, ...]` deterministically into `ResultTable`s.
pub fn parse_json_tables(filename: &str, content: &str) -> Vec<ResultTable> {
    if !filename.to_ascii_lowercase().ends_with(".json") {
        return vec![];
    }
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(clean) else {
        return vec![];
    };
    let mut out = Vec::new();
    if let Some(arr) = val.get("tables").and_then(|v| v.as_array()) {
        for item in arr {
            if let Ok(mut t) = serde_json::from_value::<ResultTable>(item.clone()) {
                t.id.clear();
                t.inserted = false;
                if !t.columns.is_empty() && !t.rows.is_empty() {
                    out.push(t);
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    if let Some(rows_arr) = val.as_array() {
        let objs: Vec<&serde_json::Map<String, serde_json::Value>> =
            rows_arr.iter().filter_map(|v| v.as_object()).collect();
        if !objs.is_empty() {
            let mut columns = Vec::new();
            for obj in &objs {
                for k in obj.keys() {
                    if !columns.contains(k) {
                        columns.push(k.clone());
                    }
                }
            }
            if columns.len() >= 2 {
                // Place non-numeric label/key columns before numeric metric columns regardless of Map key order
                columns.sort_by_key(|col| {
                    let is_num = objs
                        .iter()
                        .filter_map(|o| o.get(col))
                        .all(|v| v.is_number());
                    (is_num, col.clone())
                });
                let rows: Vec<Vec<String>> = objs
                    .iter()
                    .map(|obj| {
                        columns
                            .iter()
                            .map(|c| match obj.get(c) {
                                None | Some(serde_json::Value::Null) => String::new(),
                                Some(serde_json::Value::String(s)) => s.clone(),
                                Some(other) => other.to_string(),
                            })
                            .collect()
                    })
                    .collect();
                let stem = std::path::Path::new(filename)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Imported JSON")
                    .replace(['_', '-'], " ");
                out.push(ResultTable {
                    id: String::new(),
                    caption: stem,
                    columns,
                    rows,
                    note: format!("匯入自 {filename}"),
                    from: vec![],
                    inserted: false,
                });
            }
        }
    }
    out
}

fn parse_md_row(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    if !t.contains('|') {
        return None;
    }
    let inner = t.strip_prefix('|').unwrap_or(t);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let cells: Vec<String> = inner.split('|').map(|c| c.trim().to_string()).collect();
    (cells.len() >= 2).then_some(cells)
}

fn is_md_separator_row(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|c| {
            let t = c.trim();
            !t.is_empty() && t.chars().all(|ch| matches!(ch, '-' | ':' | ' ')) && t.contains('-')
        })
}

/// Extract all Markdown pipe tables from a `.md` / `.txt` experiment record, using the nearest
/// preceding Markdown heading as the table caption.
pub fn parse_markdown_tables(filename: &str, content: &str) -> Vec<ResultTable> {
    let clean = content.strip_prefix('\u{feff}').unwrap_or(content);
    let lines: Vec<&str> = clean.lines().collect();
    let mut out = Vec::new();
    let mut last_heading = String::new();
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.starts_with('#') {
            last_heading = t.trim_start_matches('#').trim().to_string();
            i += 1;
            continue;
        }
        if i + 2 < lines.len() {
            if let (Some(header), Some(sep)) = (parse_md_row(lines[i]), parse_md_row(lines[i + 1])) {
                if header.len() == sep.len() && is_md_separator_row(&sep) {
                    let mut rows = Vec::new();
                    let mut j = i + 2;
                    while j < lines.len() {
                        let Some(mut row) = parse_md_row(lines[j]) else { break };
                        if is_md_separator_row(&row) {
                            break;
                        }
                        row.resize(header.len(), String::new());
                        rows.push(row);
                        j += 1;
                    }
                    if !rows.is_empty() {
                        let cap = if !last_heading.is_empty() {
                            last_heading.clone()
                        } else {
                            format!("{filename} table {}", out.len() + 1)
                        };
                        out.push(ResultTable {
                            id: String::new(),
                            caption: cap,
                            columns: header,
                            rows,
                            note: format!("解析自 {filename}"),
                            from: vec![],
                            inserted: false,
                        });
                    }
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// Extract deterministic tables from any uploaded experiment file (`.csv`, `.tsv`, `.json`, `.md`, `.txt`).
pub fn extract_structured_tables(filename: &str, content: &str) -> Vec<ResultTable> {
    if let Some(t) = parse_delimited_table(filename, content) {
        return vec![t];
    }
    let jt = parse_json_tables(filename, content);
    if !jt.is_empty() {
        return jt;
    }
    parse_markdown_tables(filename, content)
}

fn next_prefixed_num<'a>(ids: impl Iterator<Item = &'a str>, prefix: char) -> usize {
    ids.filter_map(|id| id.strip_prefix(prefix)?.parse::<usize>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

/// Identify key column indices (all non-numeric categorical/identifier columns, always at least col 0).
fn key_column_indices(table: &ResultTable) -> Vec<usize> {
    let mut keys = Vec::new();
    for ci in 0..table.columns.len() {
        let non_empty: Vec<&str> = table
            .rows
            .iter()
            .filter_map(|r| r.get(ci).map(|s| s.trim()))
            .filter(|s| !s.is_empty() && !is_placeholder_cell(s))
            .collect();
        let numeric_count = non_empty
            .iter()
            .filter(|s| !extract_numbers(s).is_empty())
            .count();
        if ci == 0 || (!non_empty.is_empty() && numeric_count * 2 < non_empty.len()) {
            keys.push(ci);
        }
    }
    if keys.is_empty() && !table.columns.is_empty() {
        keys.push(0);
    }
    keys
}

fn composite_row_key(cols: &[String], row: &[String], key_col_names: &[String]) -> Vec<String> {
    key_col_names
        .iter()
        .map(|kname| {
            cols.iter()
                .position(|c| norm_key(c) == *kname)
                .and_then(|ci| row.get(ci))
                .map(|s| norm_key(s))
                .unwrap_or_default()
        })
        .collect()
}

/// Incrementally merge new experiments and tables into `sess` without renumbering existing IDs
/// and without silently overwriting conflicting concrete numeric observations.
pub fn merge_record_delta(
    sess: &mut Session,
    new_experiments: Vec<Experiment>,
    new_tables: Vec<ResultTable>,
    source_file: &str,
) -> DeltaMergeReport {
    merge_record_delta_resolved(sess, new_experiments, new_tables, source_file, &BTreeMap::new())
}

/// Incrementally merge new experiments and tables into `sess`, applying explicit author
/// conflict resolutions (`conflict_key(entity, metric) -> ConflictResolution`).
pub fn merge_record_delta_resolved(
    sess: &mut Session,
    new_experiments: Vec<Experiment>,
    new_tables: Vec<ResultTable>,
    source_file: &str,
    resolutions: &BTreeMap<String, ConflictResolution>,
) -> DeltaMergeReport {
    let mut report = DeltaMergeReport::default();
    let mut filled_cells: BTreeSet<(String, usize, usize)> = BTreeSet::new();

    // 1. Merge experiments per-metric while preserving E1..En stability
    let mut next_e = next_prefixed_num(sess.experiments.iter().map(|e| e.id.as_str()), 'E');
    for mut inc in new_experiments {
        if inc.title.trim().is_empty() {
            continue;
        }
        let inc_key = norm_key(&inc.title);
        let existing_idx = sess.experiments.iter().position(|e| {
            (!inc.id.is_empty() && e.id == inc.id && norm_key(&e.title) == inc_key)
                || norm_key(&e.title) == inc_key
        });
        if let Some(idx) = existing_idx {
            let ex = &mut sess.experiments[idx];
            if is_placeholder_cell(&ex.result) && !is_placeholder_cell(&inc.result) {
                ex.result = inc.result.clone();
                if ex.metrics.trim().is_empty() && !inc.metrics.trim().is_empty() {
                    ex.metrics = inc.metrics.clone();
                }
                report.updated_experiments.push(ex.id.clone());
            } else if !inc.result.trim().is_empty() && ex.result.trim() != inc.result.trim() {
                let mut old_pairs = extract_metric_pairs(&ex.result);
                let new_pairs = extract_metric_pairs(&inc.result);
                if !old_pairs.is_empty() && !new_pairs.is_empty() {
                    let mut changed = false;
                    for (nk, nv) in new_pairs {
                        if let Some((_, ov)) = old_pairs.iter_mut().find(|(ok, _)| norm_key(ok) == norm_key(&nk)) {
                            if is_placeholder_cell(ov) && !is_placeholder_cell(&nv) {
                                *ov = nv;
                                changed = true;
                            } else if numbers_disagree(ov, &nv) {
                                let ck = conflict_key(&ex.id, &nk);
                                match resolutions.get(&ck) {
                                    Some(res) if res.mode == "use_new" => {
                                        let pick = if !res.chosen_value.is_empty() {
                                            res.chosen_value.clone()
                                        } else {
                                            nv
                                        };
                                        if *ov != pick {
                                            *ov = pick;
                                            changed = true;
                                        }
                                    }
                                    Some(res) if res.mode == "keep_old" => {}
                                    Some(res) if res.mode == "keep_both" => {
                                        let note_val = format!("(新版 {source_file}: {nv})");
                                        if !ov.contains(&note_val) {
                                            *ov = format!("{ov} {note_val}");
                                            changed = true;
                                        }
                                    }
                                    _ => {
                                        report.conflicts.push(RecordConflict {
                                            entity: ex.id.clone(),
                                            metric: nk,
                                            old_value: ov.clone(),
                                            new_value: nv,
                                            source_file: source_file.to_string(),
                                        });
                                    }
                                }
                            }
                        } else if !is_placeholder_cell(&nv) {
                            // Brand-new metric on the same experiment: always merge cleanly!
                            old_pairs.push((nk, nv));
                            changed = true;
                        }
                    }
                    if changed {
                        ex.result = old_pairs
                            .into_iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        report.updated_experiments.push(ex.id.clone());
                    }
                } else {
                    // Unstructured text results: only flag conflict if both have numbers and no metric labels
                    if numbers_disagree(&ex.result, &inc.result) {
                        let ck = conflict_key(&ex.id, &ex.title);
                        match resolutions.get(&ck) {
                            Some(res) if res.mode == "use_new" => {
                                ex.result = if !res.chosen_value.is_empty() {
                                    res.chosen_value.clone()
                                } else {
                                    inc.result.clone()
                                };
                                report.updated_experiments.push(ex.id.clone());
                            }
                            Some(res) if res.mode == "keep_old" => {}
                            Some(res) if res.mode == "keep_both" => {
                                let frag = format!("新版 {}: {}", source_file, inc.result.trim());
                                if !ex.result.contains(&frag) {
                                    ex.result = format!("{}（{frag}）", ex.result.trim());
                                    report.updated_experiments.push(ex.id.clone());
                                }
                            }
                            _ => {
                                report.conflicts.push(RecordConflict {
                                    entity: ex.id.clone(),
                                    metric: ex.title.clone(),
                                    old_value: ex.result.clone(),
                                    new_value: inc.result.clone(),
                                    source_file: source_file.to_string(),
                                });
                            }
                        }
                    } else if !ex.result.contains(inc.result.trim()) {
                        ex.result = format!("{}; {}", ex.result.trim(), inc.result.trim());
                        report.updated_experiments.push(ex.id.clone());
                    }
                }
            }
        } else {
            inc.id = format!("E{next_e}");
            next_e += 1;
            report.added_experiments.push(inc.id.clone());
            sess.experiments.push(inc);
        }
    }

    // 2. Merge result tables ONLY when caption matches (never merge distinct tables solely by columns!)
    let mut next_r = next_prefixed_num(sess.tables.iter().map(|t| t.id.as_str()), 'R');
    for mut inc in new_tables {
        if inc.columns.is_empty() || inc.rows.is_empty() {
            continue;
        }
        let inc_cap = norm_key(&inc.caption);
        let existing_idx = if !inc_cap.is_empty() {
            sess.tables.iter().position(|t| norm_key(&t.caption) == inc_cap)
        } else {
            None
        };
        if let Some(idx) = existing_idx {
            let ex = &mut sess.tables[idx];
            let mut changed = false;

            // Append any brand-new columns from incoming table so no new metrics are silently dropped
            for col in &inc.columns {
                if !ex.columns.iter().any(|c| norm_key(c) == norm_key(col)) {
                    ex.columns.push(col.clone());
                    for r in &mut ex.rows {
                        r.push(String::new());
                    }
                    changed = true;
                }
            }

            // Build composite key column list (all non-numeric key columns shared by both tables)
            let ex_key_idxs = key_column_indices(ex);
            let shared_key_names: Vec<String> = ex_key_idxs
                .iter()
                .filter_map(|&ci| ex.columns.get(ci).map(|c| norm_key(c)))
                .filter(|kn| inc.columns.iter().any(|c| norm_key(c) == *kn))
                .collect();
            let key_names = if shared_key_names.is_empty() {
                vec![norm_key(&ex.columns[0])]
            } else {
                shared_key_names
            };

            let mut both_notes: Vec<String> = Vec::new();
            for inc_row in &inc.rows {
                let inc_rkey = composite_row_key(&inc.columns, inc_row, &key_names);
                let row_display = inc_row
                    .iter()
                    .take(key_names.len().max(1))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" / ");
                let existing_row_idx = ex
                    .rows
                    .iter()
                    .position(|r| composite_row_key(&ex.columns, r, &key_names) == inc_rkey);

                if let Some(ri) = existing_row_idx {
                    let ex_row = &mut ex.rows[ri];
                    if ex_row.len() < ex.columns.len() {
                        ex_row.resize(ex.columns.len(), String::new());
                    }
                    for (inc_ci, inc_val) in inc_row.iter().enumerate() {
                        let Some(col_name) = inc.columns.get(inc_ci) else { continue };
                        let cn = norm_key(col_name);
                        if key_names.contains(&cn) {
                            continue;
                        }
                        let Some(ex_ci) = ex.columns.iter().position(|c| norm_key(c) == cn) else {
                            continue;
                        };
                        let old_val = ex_row[ex_ci].clone();
                        if is_placeholder_cell(&old_val) && !is_placeholder_cell(inc_val) {
                            ex_row[ex_ci] = inc_val.clone();
                            filled_cells.insert((ex.id.clone(), ri, ex_ci));
                            changed = true;
                        } else if numbers_disagree(&old_val, inc_val) {
                            let entity = format!("{} ({})", ex.id, row_display.trim());
                            let ck = conflict_key(&entity, col_name);
                            match resolutions.get(&ck) {
                                Some(res) if res.mode == "use_new" => {
                                    let pick = if !res.chosen_value.is_empty() {
                                        res.chosen_value.clone()
                                    } else {
                                        inc_val.clone()
                                    };
                                    if ex_row[ex_ci] != pick {
                                        ex_row[ex_ci] = pick;
                                        changed = true;
                                    }
                                }
                                Some(res) if res.mode == "keep_old" => {}
                                Some(res) if res.mode == "keep_both" => {
                                    both_notes.push(format!(
                                        "並存紀錄：{entity} {col_name} 原值 {old_val}／新版 {inc_val}（{source_file}）"
                                    ));
                                    changed = true;
                                }
                                _ => {
                                    report.conflicts.push(RecordConflict {
                                        entity,
                                        metric: col_name.clone(),
                                        old_value: old_val,
                                        new_value: inc_val.clone(),
                                        source_file: source_file.to_string(),
                                    });
                                }
                            }
                        }
                    }
                } else {
                    // Brand-new row: ALWAYS re-align cells strictly by column header name!
                    let mut aligned = vec![String::new(); ex.columns.len()];
                    for (inc_ci, inc_val) in inc_row.iter().enumerate() {
                        let Some(col_name) = inc.columns.get(inc_ci) else { continue };
                        if let Some(ex_ci) = ex.columns.iter().position(|c| norm_key(c) == norm_key(col_name)) {
                            aligned[ex_ci] = inc_val.clone();
                        }
                    }
                    ex.rows.push(aligned);
                    changed = true;
                }
            }
            for bn in both_notes {
                if !ex.note.contains(&bn) {
                    if !ex.note.is_empty() {
                        ex.note.push_str("；");
                    }
                    ex.note.push_str(&bn);
                }
            }
            if changed {
                report.updated_tables.push(ex.id.clone());
            }
        } else {
            inc.id = format!("R{next_r}");
            next_r += 1;
            inc.inserted = false;
            report.added_tables.push(inc.id.clone());
            sess.tables.push(inc);
        }
    }

    // 3. Check pending items at cell/experiment granularity (not blanket table-wide!)
    let updated_exps: BTreeSet<&str> = report.updated_experiments.iter().map(String::as_str).collect();
    for p in &sess.pending {
        if !p.result.trim().is_empty() {
            continue;
        }
        let exp_hit = p.experiment.as_deref().is_some_and(|e| updated_exps.contains(e));
        let tab_hit = p.table.as_deref().is_some_and(|tid| {
            if p.cells.is_empty() {
                filled_cells.iter().any(|(t, _, _)| t == tid)
            } else {
                p.cells.iter().all(|h| {
                    filled_cells.iter().any(|(t, r, c)| {
                        t == tid
                            && h.row.is_none_or(|hr| hr == *r)
                            && h.col.is_none_or(|hc| hc == *c)
                    })
                })
            }
        });
        if exp_hit || tab_hit {
            report.filled_pending.push(p.id.clone());
        }
    }

    report
}

/// Split concatenated record text (`=== filename ===\n...`) into `(filename, body)` blocks.
fn split_record_blocks(records: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_body = String::new();
    for line in records.lines() {
        if let Some(rest) = line.strip_prefix("=== ").and_then(|s| s.strip_suffix(" ===")) {
            if let Some(name) = cur_name.take() {
                out.push((name, cur_body.trim_end().to_string()));
                cur_body.clear();
            }
            cur_name = Some(rest.trim().to_string());
        } else {
            if !cur_body.is_empty() {
                cur_body.push('\n');
            }
            cur_body.push_str(line);
        }
    }
    if let Some(name) = cur_name {
        out.push((name, cur_body.trim_end().to_string()));
    } else if !cur_body.trim().is_empty() {
        out.push(("(record)".to_string(), cur_body.trim_end().to_string()));
    }
    out
}

/// Extract exact lines where the author states which record file takes precedence.
/// Never guesses authority from filenames or dates.
pub fn extract_precedence_notes(records: &str) -> Vec<(String, String)> {
    // Without forwarding explicit precedence notes, the model and conflict reporter may mix superseded files with authoritative ones.
    let mut out = Vec::new();
    for (fname, body) in split_record_blocks(records) {
        for line in body.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('|') {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            let zh_hit = (trimmed.contains('以') && (trimmed.contains("為準") || trimmed.contains("為主")))
                || trimmed.contains("優先採用")
                || (trimmed.contains("衝突") && (trimmed.contains("為準") || trimmed.contains("優先") || trimmed.contains("覆蓋")));
            let en_hit = lower.contains("takes precedence")
                || lower.contains("take precedence")
                || lower.contains("authoritative")
                || lower.contains("canonical")
                || lower.contains("supersedes")
                || (lower.contains("prefer ") && lower.contains(" over "));
            if zh_hit || en_hit {
                out.push((fname.clone(), trimmed.to_string()));
            }
        }
    }
    out
}

fn is_generic_kv_key(norm: &str) -> bool {
    norm.chars().count() < 2
        || norm.chars().all(|c| c.is_ascii_digit())
        || matches!(
            norm,
            "id" | "no" | "num" | "step" | "date" | "time" | "version" | "ver" | "note" | "notes"
                | "file" | "source" | "author" | "title" | "name" | "run" | "seed" | "epoch"
                | "epochs" | "batch" | "page" | "line" | "row" | "col" | "table" | "figure"
        )
}

/// Detect concrete numeric or statistical-method conflicts across multiple record files.
/// Conservative by design (prefers under-reporting to false positives).
pub fn detect_cross_file_conflicts(records: &str) -> Vec<String> {
    // Without programmatic cross-file comparison, conflicting numbers or statistical methods from old and new files silently enter the draft.
    let blocks = split_record_blocks(records);
    if blocks.len() < 2 {
        return Vec::new();
    }

    let precedence = extract_precedence_notes(records);
    let prec_suffix = if precedence.is_empty() {
        String::new()
    } else {
        let joined: Vec<String> = precedence.iter().map(|(_, l)| l.clone()).collect();
        format!("（作者指定：{}）", joined.join("；"))
    };

    let mut conflicts: Vec<String> = Vec::new();
    let mut push_unique = |msg: String| {
        if !conflicts.contains(&msg) {
            conflicts.push(msg);
        }
    };

    // 1. Compare structured table cells across different files when both row key and metric column match.
    // Map: (norm_row_key, norm_col_name) -> Vec<(filename, display_row, display_col, cell_value)>
    let mut table_obs: BTreeMap<(String, String), Vec<(String, String, String, String)>> = BTreeMap::new();
    for (fname, body) in &blocks {
        for table in extract_structured_tables(fname, body) {
            let key_cols = key_column_indices(&table);
            let key_set: BTreeSet<usize> = key_cols.iter().copied().collect();
            for row in &table.rows {
                let row_label = row.first().map(|s| s.trim()).unwrap_or("");
                let rk = norm_key(row_label);
                if rk.chars().count() < 2 || is_placeholder_cell(row_label) {
                    continue;
                }
                for (ci, col) in table.columns.iter().enumerate() {
                    if key_set.contains(&ci) {
                        continue;
                    }
                    let ck = norm_key(col);
                    if ck.is_empty() {
                        continue;
                    }
                    let Some(val) = row.get(ci).map(|s| s.trim()) else { continue };
                    if is_placeholder_cell(val) || extract_numbers(val).is_empty() {
                        continue;
                    }
                    table_obs
                        .entry((rk.clone(), ck))
                        .or_default()
                        .push((fname.clone(), row_label.to_string(), col.trim().to_string(), val.to_string()));
                }
            }
        }
    }
    for obs in table_obs.values() {
        for i in 0..obs.len() {
            for j in (i + 1)..obs.len() {
                let (f1, r1, c1, v1) = &obs[i];
                let (f2, _, _, v2) = &obs[j];
                if f1 != f2 && numbers_disagree(v1, v2) {
                    push_unique(format!(
                        "跨檔數值衝突（{r1} / {c1}）：{f1} 為「{v1}」，{f2} 為「{v2}」，請確認以何者為準。{prec_suffix}"
                    ));
                }
            }
        }
    }

    // 2. Compare explicit `metric: value` / `metric = value` key-value lines across different files.
    let mut kv_obs: BTreeMap<String, Vec<(String, String, String)>> = BTreeMap::new();
    for (fname, body) in &blocks {
        for line in body.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('|') || trimmed.starts_with('#') || trimmed.chars().count() > 140 {
                continue;
            }
            for (k, v) in extract_metric_pairs(trimmed) {
                let nk = norm_key(&k);
                if is_generic_kv_key(&nk) || is_placeholder_cell(&v) || extract_numbers(&v).is_empty() {
                    continue;
                }
                kv_obs.entry(nk).or_default().push((fname.clone(), k, v));
            }
        }
    }
    for obs in kv_obs.values() {
        for i in 0..obs.len() {
            for j in (i + 1)..obs.len() {
                let (f1, k1, v1) = &obs[i];
                let (f2, _, v2) = &obs[j];
                if f1 != f2 && numbers_disagree(v1, v2) {
                    push_unique(format!(
                        "跨檔數值衝突（{k1}）：{f1} 為「{v1}」，{f2} 為「{v2}」，請確認以何者為準。{prec_suffix}"
                    ));
                }
            }
        }
    }

    // 3. Compare mutually exclusive statistical method families across different files.
    // Each family: (zh_label, requires_context_keywords, &[(&canonical_label, &[&patterns])])
    type MethodFamily<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a [&'a str])]);
    const FAMILIES: &[MethodFamily<'_>] = &[
        (
            "信賴區間方法",
            &["ci", "interval", "區間", "bootstrap"],
            &[
                ("Wilson interval", &["wilson"]),
                ("BCa bootstrap CI", &["bca"]),
                ("Clopper-Pearson interval", &["clopper-pearson", "clopper pearson"]),
                ("Agresti-Coull interval", &["agresti-coull", "agresti coull"]),
                ("Wald interval", &["wald interval", "wald ci"]),
                ("Percentile bootstrap CI", &["percentile bootstrap"]),
            ],
        ),
        (
            "多重比較校正",
            &[],
            &[
                ("Bonferroni", &["bonferroni"]),
                ("Holm", &["holm-bonferroni", "holm correction", "holm method"]),
                ("Benjamini-Hochberg / FDR", &["benjamini-hochberg", "benjamini hochberg"]),
                ("Tukey HSD", &["tukey"]),
            ],
        ),
        (
            "相關係數方法",
            &["correl", "相關", "coef", "rho", "tau"],
            &[
                ("Pearson", &["pearson"]),
                ("Spearman", &["spearman"]),
                ("Kendall", &["kendall"]),
            ],
        ),
    ];

    for (family_zh, ctx_words, methods) in FAMILIES {
        // Per file: which methods from this family appear
        let mut per_file: Vec<(String, BTreeSet<&str>)> = Vec::new();
        for (fname, body) in &blocks {
            let mut found: BTreeSet<&str> = BTreeSet::new();
            for line in body.lines() {
                let lower = line.to_ascii_lowercase();
                if !ctx_words.is_empty() && !ctx_words.iter().any(|w| lower.contains(w)) {
                    continue;
                }
                for (label, pats) in *methods {
                    if pats.iter().any(|p| lower.contains(p)) {
                        found.insert(*label);
                    }
                }
            }
            if !found.is_empty() {
                per_file.push((fname.clone(), found));
            }
        }
        for i in 0..per_file.len() {
            for j in (i + 1)..per_file.len() {
                let (f1, m1) = &per_file[i];
                let (f2, m2) = &per_file[j];
                if f1 == f2 || !m1.is_disjoint(m2) {
                    continue;
                }
                let s1: Vec<&str> = m1.iter().copied().collect();
                let s2: Vec<&str> = m2.iter().copied().collect();
                push_unique(format!(
                    "跨檔方法衝突（{family_zh}）：{f1} 寫「{}」，{f2} 寫「{}」，請確認以何者為準。{prec_suffix}",
                    s1.join(" / "),
                    s2.join(" / ")
                ));
            }
        }
    }

    conflicts
}

/// Truncate concatenated record text at `max` characters and return a user-facing warning
/// naming every truncated file and how many characters were dropped.
pub fn truncate_records_with_notice(records: &str, max: usize) -> (String, Option<String>) {
    // Without a truncation warning, records exceeding the limit are silently cut and later numbers or files disappear without notice.
    let total = records.chars().count();
    if total <= max {
        return (records.to_string(), None);
    }
    let cut_text = format!("{}\n[… record truncated …]\n", records.chars().take(max).collect::<String>());

    // Locate each `=== filename ===` block's character span to report exact per-file dropped counts.
    let mut spans: Vec<(String, usize, usize)> = Vec::new();
    let mut pos = 0usize;
    let mut cur_name: Option<String> = None;
    let mut cur_start = 0usize;
    for line in records.split_inclusive('\n') {
        let line_chars = line.chars().count();
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if let Some(rest) = trimmed.strip_prefix("=== ").and_then(|s| s.strip_suffix(" ===")) {
            if let Some(name) = cur_name.take() {
                spans.push((name, cur_start, pos));
            }
            cur_name = Some(rest.trim().to_string());
            cur_start = pos;
        }
        pos += line_chars;
    }
    if let Some(name) = cur_name {
        spans.push((name, cur_start, pos));
    } else {
        spans.push(("(紀錄)".to_string(), 0, total));
    }

    let mut dropped_parts = Vec::new();
    for (name, start, end) in spans {
        if end > max {
            let dropped = end - max.max(start);
            dropped_parts.push(format!("{name} 截掉 {dropped} 字"));
        }
    }
    let notice = format!(
        "紀錄超過長度上限（{max} 字），已截斷：{}；請拆檔或縮減內容後重跑。",
        dropped_parts.join("、")
    );
    (cut_text, Some(notice))
}

/// Apply a `RecordReply` to `sess`, using incremental delta merge on re-runs so user edits,
/// inserted tables, and existing timeline/thoughts are never silently wiped.
pub fn apply_record_rerun(sess: &mut Session, r: super::prompts::RecordReply, source_label: &str) {
    // Without incremental merge on re-run, re-organizing records overwrites user-edited experiments, timeline, thoughts, and tables.
    if !r.methods.is_empty() {
        sess.methods = r.methods;
    }
    let has_existing = !sess.experiments.is_empty()
        || !sess.tables.is_empty()
        || !sess.timeline.is_empty()
        || !sess.thoughts.is_empty();

    if !has_existing {
        sess.record_summary = r.summary;
        sess.experiments = r.experiments;
        sess.timeline = r.timeline;
        sess.thoughts = r.thoughts;
        let mut tables = Vec::new();
        for mut t in r.tables {
            if tables.iter().any(|k: &ResultTable| k.caption == t.caption) {
                continue;
            }
            t.id = format!("R{}", tables.len() + 1);
            tables.push(t);
        }
        sess.tables = tables;
        sess.conflicts = r.conflicts;
        return;
    }

    if sess.record_summary.trim().is_empty() && !r.summary.trim().is_empty() {
        sess.record_summary = r.summary;
    }

    let report = merge_record_delta(sess, r.experiments, r.tables, source_label);

    // Preserve existing timeline; append genuinely new steps and warn if old steps were kept.
    if sess.timeline.is_empty() {
        sess.timeline = r.timeline;
    } else if !r.timeline.is_empty() {
        let mut kept_old = false;
        for step in r.timeline {
            let key = norm_key(&step.what);
            if !key.is_empty() && !sess.timeline.iter().any(|t| norm_key(&t.what) == key) {
                let next_step = sess.timeline.len() + 1;
                sess.timeline.push(super::session::TimelineStep { step: next_step, ..step });
            } else {
                kept_old = true;
            }
        }
        if kept_old {
            let warn = "重跑整理已保留既有時間線，請核對新整理結果是否有遺漏。".to_string();
            if !sess.conflicts.contains(&warn) {
                sess.conflicts.push(warn);
            }
        }
    }

    // Preserve existing thoughts; append genuinely new thoughts.
    if sess.thoughts.is_empty() {
        sess.thoughts = r.thoughts;
    } else if !r.thoughts.is_empty() {
        let mut kept_old = false;
        for th in r.thoughts {
            let key = norm_key(&th.text);
            if !key.is_empty() && !sess.thoughts.iter().any(|x| norm_key(&x.text) == key) {
                let next_id = format!("H{}", sess.thoughts.len() + 1);
                sess.thoughts.push(super::session::Thought { id: next_id, ..th });
            } else {
                kept_old = true;
            }
        }
        if kept_old {
            let warn = "重跑整理已保留既有作者想法，請核對新整理結果是否有遺漏。".to_string();
            if !sess.conflicts.contains(&warn) {
                sess.conflicts.push(warn);
            }
        }
    }

    for c in report.conflicts {
        let msg = format!(
            "重跑衝突（{} / {}）：既有為「{}」，新整理（{}）為「{}」，已保留舊值請核對。",
            c.entity, c.metric, c.old_value, c.source_file, c.new_value
        );
        if !sess.conflicts.contains(&msg) {
            sess.conflicts.push(msg);
        }
    }
    for w in report.warnings {
        if !sess.conflicts.contains(&w) {
            sess.conflicts.push(w);
        }
    }
    for c in r.conflicts {
        if !sess.conflicts.contains(&c) {
            sess.conflicts.push(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::pending::{Hole, PendingItem};
    use crate::draft::session::save_record_if_new_in;

    #[test]
    fn parses_csv_with_bom_quoted_newlines_tsv_with_empty_first_cell_and_json() {
        let csv = "\u{feff}Method,Note,Dice\nBaseline,\"two\nlines\",0.78\nOurs,clean,0.85\n";
        let t = extract_structured_tables("ablation.csv", csv);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].columns, vec!["Method", "Note", "Dice"]);
        assert_eq!(t[0].rows[0][1], "two\nlines");

        // TSV whose first header cell is blank (`\tDice\tIoU`) must NOT shift columns
        let tsv = "\tDice\tIoU\nBaseline\t0.78\t0.65\nOurs\t0.85\t0.74\n";
        let tt = extract_structured_tables("metrics.tsv", tsv);
        assert_eq!(tt.len(), 1);
        assert_eq!(tt[0].columns, vec!["Item", "Dice", "IoU"]);
        assert_eq!(tt[0].rows[0], vec!["Baseline", "0.78", "0.65"]);

        // JSON array of objects
        let js = r#"[{"Method":"A","AUC":0.84},{"Method":"B","AUC":0.91}]"#;
        let jt = extract_structured_tables("summary.json", js);
        assert_eq!(jt.len(), 1);
        assert_eq!(jt[0].rows[1][1], "0.91");
    }

    #[test]
    fn identical_columns_with_different_captions_stay_separate_tables() {
        let mut sess = Session::default();
        sess.tables.push(ResultTable {
            id: "R1".into(),
            caption: "Internal Validation".into(),
            columns: vec!["Method".into(), "Dice".into(), "IoU".into()],
            rows: vec![vec!["Ours".into(), "0.88".into(), "0.79".into()]],
            ..Default::default()
        });
        let external = ResultTable {
            id: String::new(),
            caption: "External Validation".into(),
            columns: vec!["Method".into(), "Dice".into(), "IoU".into()],
            rows: vec![vec!["Ours".into(), "0.82".into(), "0.71".into()]],
            ..Default::default()
        };
        let rep = merge_record_delta(&mut sess, vec![], vec![external], "ext.md");
        assert_eq!(sess.tables.len(), 2);
        assert_eq!(sess.tables[1].id, "R2");
        assert!(rep.conflicts.is_empty());
        assert_eq!(sess.tables[0].rows[0][1], "0.88");
    }

    #[test]
    fn reorders_columns_by_name_and_matches_composite_keys() {
        let mut sess = Session::default();
        sess.tables.push(ResultTable {
            id: "R1".into(),
            caption: "Benchmark".into(),
            columns: vec!["Dataset".into(), "Method".into(), "AUC".into(), "F1".into()],
            rows: vec![
                vec!["SetA".into(), "Baseline".into(), "0.80".into(), "999".into()],
                vec!["SetB".into(), "Baseline".into(), "0.75".into(), "0.70".into()],
            ],
            ..Default::default()
        });
        // Incoming has swapped AUC/F1 order + new Sensitivity column + new row
        let inc = ResultTable {
            id: String::new(),
            caption: "Benchmark".into(),
            columns: vec!["Dataset".into(), "Method".into(), "F1".into(), "AUC".into(), "Sens".into()],
            rows: vec![
                vec!["SetA".into(), "Baseline".into(), "0.72".into(), "0.80".into(), "0.77".into()],
                vec!["SetB".into(), "Ours".into(), "0.85".into(), "0.91".into(), "0.88".into()],
            ],
            ..Default::default()
        };
        let rep = merge_record_delta(&mut sess, vec![], vec![inc], "exp2.csv");
        assert!(rep.conflicts.is_empty());
        assert_eq!(sess.tables[0].columns, vec!["Dataset", "Method", "AUC", "F1", "Sens"]);
        // SetA/Baseline filled F1=0.72 and Sens=0.77 without touching SetB/Baseline
        assert_eq!(sess.tables[0].rows[0], vec!["SetA", "Baseline", "0.80", "0.72", "0.77"]);
        assert_eq!(sess.tables[0].rows[1][3], "0.70");
        // New row SetB/Ours re-aligned to [Dataset, Method, AUC, F1, Sens]
        assert_eq!(sess.tables[0].rows[2], vec!["SetB", "Ours", "0.91", "0.85", "0.88"]);
    }

    #[test]
    fn per_metric_experiment_merge_and_exact_conflict_detection() {
        let mut sess = Session::default();
        sess.experiments.push(Experiment {
            id: "E1".into(),
            title: "Main benchmark".into(),
            result: "AUC: 0.84 ± 0.01, F1: ?, N: 1,234, p: 0.0001".into(),
            ..Default::default()
        });
        // Adds Dice (new), fills F1 (placeholder), conflicts on AUC SD, N, and p-value
        let inc = vec![Experiment {
            id: "E1".into(),
            title: "Main benchmark".into(),
            result: "AUC: 0.84 ± 0.05, F1: .80, Dice: 0.79, N: 1,567, p: 0.00001".into(),
            ..Default::default()
        }];
        let rep = merge_record_delta(&mut sess, inc, vec![], "exp2.md");
        // Non-conflicting F1 and Dice were merged cleanly!
        assert!(sess.experiments[0].result.contains("F1: .80"));
        assert!(sess.experiments[0].result.contains("Dice: 0.79"));
        // All 3 real conflicts (SD 0.01 vs 0.05, N 1,234 vs 1,567, p 0.0001 vs 0.00001) caught!
        assert_eq!(rep.conflicts.len(), 3, "conflicts: {:?}", rep.conflicts);
    }

    #[test]
    fn pending_is_only_marked_filled_when_its_target_hole_is_filled() {
        let mut sess = Session::default();
        sess.tables.push(ResultTable {
            id: "R1".into(),
            caption: "Main".into(),
            columns: vec!["Method".into(), "AUC".into(), "F1".into()],
            rows: vec![
                vec!["A".into(), "999".into(), "999".into()],
            ],
            ..Default::default()
        });
        sess.pending.push(PendingItem {
            id: "P1".into(),
            what: "A AUC".into(),
            table: Some("R1".into()),
            cells: vec![Hole { row: Some(0), col: Some(1) }],
            ..Default::default()
        });
        sess.pending.push(PendingItem {
            id: "P2".into(),
            what: "A F1".into(),
            table: Some("R1".into()),
            cells: vec![Hole { row: Some(0), col: Some(2) }],
            ..Default::default()
        });
        let inc = ResultTable {
            id: String::new(),
            caption: "Main".into(),
            columns: vec!["Method".into(), "AUC".into(), "F1".into()],
            rows: vec![vec!["A".into(), "0.85".into(), "999".into()]],
            ..Default::default()
        };
        let rep = merge_record_delta(&mut sess, vec![], vec![inc], "exp.md");
        assert_eq!(rep.filled_pending, vec!["P1"]);
    }

    #[test]
    fn incremental_file_upload_skips_identical_content_hash() {
        let dir = tempfile::tempdir().unwrap();
        let mut records = Vec::new();
        let a = save_record_if_new_in(dir.path(), &records, "exp1.md", b"AUC: 0.85").unwrap().unwrap();
        records.push(a);
        let dup = save_record_if_new_in(dir.path(), &records, "exp1-copy.md", b"AUC: 0.85").unwrap();
        assert!(dup.is_none());
        let b = save_record_if_new_in(dir.path(), &records, "exp2.md", b"AUC: 0.89").unwrap();
        assert!(b.is_some());
    }

    #[test]
    fn conflict_resolutions_produce_three_distinct_data_outcomes() {
        let make_base = || {
            let mut s = Session::default();
            s.tables.push(ResultTable {
                id: "R1".into(),
                caption: "Main".into(),
                columns: vec!["Method".into(), "F1".into()],
                rows: vec![vec!["Baseline".into(), "0.78".into()]],
                ..Default::default()
            });
            s
        };
        let inc = ResultTable {
            id: String::new(),
            caption: "Main".into(),
            columns: vec!["Method".into(), "F1".into()],
            rows: vec![vec!["Baseline".into(), "0.80".into()]],
            ..Default::default()
        };
        let ck = conflict_key("R1 (Baseline)", "F1");

        // 1. use_new with explicit chosen_value -> overwrites with 0.80 AND a second file 0.82 cannot overwrite 0.80!
        let mut s_new = make_base();
        let mut r_new = BTreeMap::new();
        r_new.insert(
            ck.clone(),
            ConflictResolution {
                mode: "use_new".into(),
                chosen_value: "0.80".into(),
                chosen_file: "v2.md".into(),
            },
        );
        let inc_b = ResultTable {
            id: String::new(),
            caption: "Main".into(),
            columns: vec!["Method".into(), "F1".into()],
            rows: vec![vec!["Baseline".into(), "0.82".into()]],
            ..Default::default()
        };
        let rep1 = merge_record_delta_resolved(&mut s_new, vec![], vec![inc.clone()], "v2.md", &r_new);
        let rep1b = merge_record_delta_resolved(&mut s_new, vec![], vec![inc_b], "v3.md", &r_new);
        assert!(rep1.conflicts.is_empty() && rep1b.conflicts.is_empty());
        assert_eq!(s_new.tables[0].rows[0][1], "0.80");

        // 2. keep_old -> keeps 0.78, no note added
        let mut s_old = make_base();
        let mut r_old = BTreeMap::new();
        r_old.insert(
            ck.clone(),
            ConflictResolution {
                mode: "keep_old".into(),
                ..Default::default()
            },
        );
        let rep2 = merge_record_delta_resolved(&mut s_old, vec![], vec![inc.clone()], "v2.md", &r_old);
        assert!(rep2.conflicts.is_empty());
        assert_eq!(s_old.tables[0].rows[0][1], "0.78");
        assert!(s_old.tables[0].note.is_empty());

        // 3. keep_both -> keeps 0.78 AND records both values in table note
        let mut s_both = make_base();
        let mut r_both = BTreeMap::new();
        r_both.insert(
            ck,
            ConflictResolution {
                mode: "keep_both".into(),
                ..Default::default()
            },
        );
        let rep3 = merge_record_delta_resolved(&mut s_both, vec![], vec![inc], "v2.md", &r_both);
        assert!(rep3.conflicts.is_empty());
        assert_eq!(s_both.tables[0].rows[0][1], "0.78");
        assert!(s_both.tables[0].note.contains("0.78") && s_both.tables[0].note.contains("0.80"));
    }

    #[test]
    fn cross_file_numeric_and_method_conflicts_with_precedence() {
        let records = "\
=== draft_a.md ===
| Model | F1 |
| --- | --- |
| Alpha | 0.81 |
Confidence intervals use Wilson interval.

=== draft_b.md ===
| Model | F1 |
| --- | --- |
| Alpha | 0.86 |
Confidence intervals use BCa bootstrap CI.

=== notes.md ===
衝突時一律以 draft_b.md 為準。
";
        let conflicts = detect_cross_file_conflicts(records);
        assert!(
            conflicts.iter().any(|c| c.contains("draft_a.md") && c.contains("draft_b.md") && c.contains("0.81") && c.contains("0.86") && c.contains("衝突時一律以 draft_b.md 為準。")),
            "expected numeric conflict with precedence note, got: {conflicts:?}"
        );
        assert!(
            conflicts.iter().any(|c| c.contains("draft_a.md") && c.contains("draft_b.md") && c.contains("Wilson") && c.contains("BCa") && c.contains("衝突時一律以 draft_b.md 為準。")),
            "expected method conflict with precedence note, got: {conflicts:?}"
        );

        // Prompt must forward both the author's exact precedence sentence AND the detected cross-file conflicts up front.
        let p = super::super::prompts::record_prompt("KV", &super::super::lens::Lens::builtin(), records, "");
        assert!(p.user.contains("衝突時一律以 draft_b.md 為準。"));
        assert!(p.user.contains("跨檔數值衝突") && p.user.contains("跨檔方法衝突"));

        // Agreeing files produce no false-positive conflicts.
        let agreeing = "\
=== a.md ===
| Model | F1 |
| --- | --- |
| Alpha | 0.86 |
=== b.md ===
| Model | F1 |
| --- | --- |
| Alpha | 0.86 |
";
        assert!(detect_cross_file_conflicts(agreeing).is_empty());
    }

    #[test]
    fn truncate_records_warns_with_file_and_dropped_count() {
        let records = format!("=== first.md ===\n{}\n=== second.md ===\n{}\n", "a".repeat(80), "b".repeat(80));
        let (cut, notice) = truncate_records_with_notice(&records, 100);
        assert!(cut.contains("[… record truncated …]"));
        let msg = notice.expect("expected truncation warning");
        assert!(msg.contains("second.md"), "missing filename in warning: {msg}");
        assert!(msg.contains("截掉"), "missing dropped count in warning: {msg}");

        let (_, none) = truncate_records_with_notice(&records, 500);
        assert!(none.is_none());
    }

    #[test]
    fn apply_record_rerun_preserves_user_edits_and_inserted_tables() {
        let mut sess = Session::default();
        sess.experiments.push(Experiment {
            id: "E1".into(),
            title: "Ablation A".into(),
            result: "F1: 0.82".into(),
            purpose: "Author edited purpose".into(),
            purpose_sure: true,
            ..Default::default()
        });
        sess.tables.push(ResultTable {
            id: "R1".into(),
            caption: "Main Results".into(),
            columns: vec!["Method".into(), "F1".into()],
            rows: vec![vec!["Alpha".into(), "0.82".into()]],
            inserted: true,
            ..Default::default()
        });
        sess.timeline.push(super::super::session::TimelineStep {
            step: 1,
            what: "Initial run".into(),
            observed: "0.82".into(),
            changed: "none".into(),
        });

        let rerun = super::super::prompts::RecordReply {
            methods: vec![],
            summary: "New summary".into(),
            experiments: vec![Experiment {
                id: "E1".into(),
                title: "Ablation A".into(),
                result: "F1: 0.88".into(),
                purpose: "Model guessed".into(),
                purpose_sure: false,
                ..Default::default()
            }],
            timeline: vec![
                super::super::session::TimelineStep { step: 1, what: "Initial run".into(), observed: "0.88".into(), changed: "".into() },
                super::super::session::TimelineStep { step: 2, what: "Follow-up run".into(), observed: "0.89".into(), changed: "".into() },
            ],
            thoughts: vec![],
            tables: vec![ResultTable {
                id: "R1".into(),
                caption: "Main Results".into(),
                columns: vec!["Method".into(), "F1".into()],
                rows: vec![vec!["Alpha".into(), "0.88".into()]],
                inserted: false,
                ..Default::default()
            }],
            conflicts: vec![],
        };

        apply_record_rerun(&mut sess, rerun, "重新整理");
        // User-edited purpose & old conflicting value are preserved, not wiped.
        assert_eq!(sess.experiments[0].purpose, "Author edited purpose");
        assert!(sess.experiments[0].purpose_sure);
        assert_eq!(sess.experiments[0].result, "F1: 0.82");
        // Inserted table stays inserted with old value preserved.
        assert!(sess.tables[0].inserted);
        assert_eq!(sess.tables[0].rows[0][1], "0.82");
        // Existing timeline step preserved and new step appended.
        assert_eq!(sess.timeline.len(), 2);
        assert_eq!(sess.timeline[0].observed, "0.82");
        assert_eq!(sess.timeline[1].what, "Follow-up run");
        // Conflicts and preservation warning surfaced to user.
        assert!(sess.conflicts.iter().any(|c| c.contains("0.82") && c.contains("0.88")));
        assert!(sess.conflicts.iter().any(|c| c.contains("保留既有時間線")));
    }
}
