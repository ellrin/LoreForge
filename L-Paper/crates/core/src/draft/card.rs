//! 公版紀錄: the raw experiment record rewritten into paper form before anything is planned
//! in words or written. Two parts: entries shared by the whole paper, and one [`Card`] per table
//! or figure. A card's table is a grid of *references* into the record's own tables: the program
//! copies every number, a model never types one.
//!
//! Once a session has a card record, the writer reads [`writer_block`] and never the raw record.

use super::figures::{PlannedFloat, Status};
use super::intake;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// Largest table a card may make: data rows, columns (row labels included), English words a cell.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TableLimits {
    pub rows: usize,
    pub cols: usize,
    pub cell_words: usize,
}

impl Default for TableLimits {
    fn default() -> Self {
        TableLimits { rows: 10, cols: 7, cell_words: 6 }
    }
}

impl TableLimits {
    /// `[table_limits]` of `style/checks.toml`; anything missing keeps the default.
    pub fn parse(checks_toml: &str) -> TableLimits {
        #[derive(Deserialize, Default)]
        struct File {
            #[serde(default)]
            table_limits: TableLimits,
        }
        toml::from_str::<File>(checks_toml).map(|f| f.table_limits).unwrap_or_default()
    }
}

/// 2 測度.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Measure {
    /// Paper name, e.g. `AUROC`.
    pub name: String,
    /// What it measures, in one sentence.
    pub meaning: String,
    /// `higher`, `lower` or empty.
    pub better: String,
    /// How the interval was made, e.g. `95% BCa CI, patient-level bootstrap`.
    pub interval: String,
    /// What a difference column subtracts from what (empty: the card has none).
    pub delta: String,
}

/// One table or figure: the eight fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Card {
    /// The planned float's label (`tab:…` / `fig:…`): the join key.
    pub label: String,
    /// `table` or `figure`.
    pub kind: String,
    /// Planned labels this card takes over (a table split into several, say).
    pub replaces: Vec<String>,
    /// Paper English; describes what is shown, never a result.
    pub caption: String,
    /// 1 問題 (Traditional Chinese).
    pub question: String,
    /// 2 測度.
    pub measure: Measure,
    /// 3 論述: one sentence of paper English naming the measure.
    pub claim: String,
    /// 4 例外 (「無」 when none).
    pub exceptions: String,
    /// 5 讀法: what rows, columns or axes are, and which way to compare.
    pub reading: String,
    /// 6 表本體. Row 0 = column headings, column 0 = row labels (plain paper wording). Every other
    /// cell is `S3.r2.c3` (table S3, data row 2, column 3, 1-based), `S3.r2.c3%1` (a 0–1 value
    /// printed as a percent with that many decimals), `"exact record text"` in double quotes,
    /// or `—`.
    pub grid: Vec<Vec<String>>,
    /// 7 列理由: one per data row.
    // A stated reason per row and column, or tables keep ones that support no claim.
    pub row_why: Vec<String>,
    /// 8 欄理由: one per column after the row labels.
    pub col_why: Vec<String>,
    /// Printed under the table, one per footnote; a grid heading points to the n-th as `PPV^n` (1-based).
    pub notes: Vec<String>,
}

/// A word a reader of the journal would find odd in a paper, and what to write instead.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OddWord {
    pub word: String,
    pub instead: String,
    /// Traditional Chinese, one short clause.
    pub why: String,
}

/// One paper-wording entry shared by the whole paper.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Entry {
    /// `population`, `method`, `metric`, `limit`, `disclosure` or `finding`.
    pub kind: String,
    /// Paper English.
    pub text: String,
    /// Headings it comes from, `file#heading` (see [`source_headings`]).
    pub sources: Vec<String>,
    /// The paragraphs the author accepted it for (放入新結果); empty: shared out by its words.
    // Shared out by words, an accepted result reached no paragraph and was silently never written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paras: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Term {
    /// The lab's word.
    pub lab: String,
    /// What the paper says instead.
    pub paper: String,
    /// The plural of `paper`, for a name-sheet entry.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub many: String,
    /// The ordinary short form of a name-sheet entry, used after the first use.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub short: String,
    /// A name-sheet entry ([`super::names`]): `lab` is a long name of the card, `paper` the plain one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub plain: bool,
}

/// A record heading deliberately left out of the paper.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SetAside {
    pub source: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Finding {
    /// A check's short name: `oversize`, `missing_field`, `typed_number`, `bad_ref`, `bad_note`, `lab_term`,
    /// `unknown_number`, `ci_crosses`, `uncovered_heading`, or `review_*` from the second model.
    pub check: String,
    /// The card's label; empty for the shared part.
    pub card: String,
    /// What the author reads (Traditional Chinese).
    pub detail: String,
    /// A note only: it does not send the card back (`ci_crosses`).
    pub note: bool,
}

/// The whole 公版紀錄 of a paper.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RecordCard {
    pub entries: Vec<Entry>,
    pub terms: Vec<Term>,
    pub cards: Vec<Card>,
    pub set_aside: Vec<SetAside>,
    /// Each card's table with its numbers copied in, by label: the program's own, written after
    /// every build or edit (never taken from a model).
    pub grids: BTreeMap<String, Vec<Vec<String>>>,
    pub findings: Vec<Finding>,
    /// What the word check found while the record was built: prose and figures avoid these.
    pub odd: Vec<OddWord>,
    /// What the name sheet among `terms` was made from ([`super::names::made_from`]).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub names_for: String,
    /// The author pressed 確認. Writing waits for this.
    pub confirmed: bool,
    /// Content hashes of the record files it was built from.
    pub built_from: Vec<String>,
    pub running: bool,
    pub failed: String,
    pub engine: String,
}

impl RecordCard {
    pub fn card(&self, label: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.label == label)
    }
    /// Something was built (a failed or running build alone is not).
    pub fn built(&self) -> bool {
        !self.entries.is_empty() || !self.cards.is_empty()
    }
}

/// A table read from a record file by the program.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SourceTable {
    /// `S1`, `S2`, … in file then document order.
    pub id: String,
    pub file: String,
    /// The nearest heading above it (two tables may share one).
    pub heading: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Every table of the record files `(name, content)`, each with its own id.
pub fn source_tables(files: &[(String, String)]) -> Vec<SourceTable> {
    let mut out = vec![];
    for (name, content) in files {
        for t in intake::extract_structured_tables(name, content) {
            out.push(SourceTable { id: format!("S{}", out.len() + 1), file: name.clone(), heading: t.caption, columns: t.columns, rows: t.rows });
        }
    }
    out
}

/// Every Markdown heading of the record files as `file#heading`; a file without headings is
/// itself one (`file#`).
pub fn source_headings(files: &[(String, String)]) -> Vec<String> {
    let mut out = vec![];
    for (name, content) in files {
        let before = out.len();
        let mut fenced = false;
        for line in content.lines() {
            let t = line.trim();
            if t.starts_with("```") {
                fenced = !fenced;
            }
            if !fenced && t.starts_with('#') {
                let h = t.trim_start_matches('#').trim();
                let id = format!("{name}#{h}");
                if !h.is_empty() && !out.contains(&id) {
                    out.push(id);
                }
            }
        }
        if out.len() == before {
            out.push(format!("{name}#"));
        }
    }
    out
}

/// A record cell without Markdown emphasis, in half-width characters: a Chinese record writes
/// `1／1,000`, the paper's table prints `1/1,000`.
fn plain(s: &str) -> String {
    let narrow = |c: char| match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{3000}' => ' ',
        _ => c,
    };
    s.replace("**", "").replace('`', "").chars().map(narrow).collect::<String>().trim().to_string()
}

/// `0.8532` → `85.3%`. None when it is not a plain 0–1 number.
fn percent(v: &str, places: usize) -> Option<String> {
    let x: f64 = v.trim().parse().ok()?;
    (0.0..=1.0).contains(&x).then(|| format!("{:.*}%", places, x * 100.0))
}

/// One data cell of a grid, or why it cannot be read.
pub fn resolve_cell(cell: &str, tables: &[SourceTable], records_text: &str) -> Result<String, String> {
    let cell = cell.trim();
    if cell.is_empty() || cell == "—" {
        return Ok("—".into());
    }
    if let Some(q) = cell.strip_prefix('"').and_then(|c| c.strip_suffix('"')) {
        return if !q.trim().is_empty() && records_text.contains(q) { Ok(plain(q)) } else { Err(format!("原紀錄裡沒有這段字：{q}")) };
    }
    let (address, places) = match cell.split_once('%') {
        Some((a, p)) => (a, Some(p.trim().parse::<usize>().map_err(|_| format!("百分比位數看不懂：{cell}"))?)),
        None => (cell, None),
    };
    let mut parts = address.split('.');
    let (id, row, col) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let index = |s: &str, k: char| s.strip_prefix(k).and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1));
    let (Some(row), Some(col), None) = (index(row, 'r'), index(col, 'c'), parts.next()) else {
        return Err(format!("不是格子代號：{cell}"));
    };
    let v = tables.iter().find(|t| t.id == id).and_then(|t| t.rows.get(row)).and_then(|r| r.get(col)).ok_or_else(|| format!("找不到這一格：{cell}"))?;
    let v = plain(v);
    match places {
        Some(n) => percent(&v, n).ok_or_else(|| format!("這格不是 0 到 1 的數字，不能換成百分比：{cell}")),
        None => Ok(v),
    }
}

/// A grid row with only its label filled: a group heading over the rows below it.
pub fn is_group_row(row: &[String]) -> bool {
    row.len() > 1 && !row[0].trim().is_empty() && row[1..].iter().all(|c| c.trim().is_empty())
}

/// Rows labelled `A, x`, `A, y`, `B, x` … as groups: `A` once over its rows, `x` and `y` under it.
/// Unchanged unless every row belongs to such a run and there are two of them or more.
// The words every label repeated took the width of a column.
pub fn grouped(grid: Vec<Vec<String>>) -> Vec<Vec<String>> {
    let split = |r: &Vec<String>| r.first().and_then(|l| l.split_once(", ")).map(|(a, b)| (a.trim().to_string(), b.trim().to_string()));
    let Some(parts) = grid.iter().skip(1).map(split).collect::<Option<Vec<_>>>() else { return grid };
    let runs: Vec<&[(String, String)]> = parts.chunk_by(|a, b| a.0 == b.0).collect();
    let heads: BTreeSet<&String> = runs.iter().map(|r| &r[0].0).collect();
    if runs.len() < 2 || runs.iter().any(|r| r.len() < 2) || heads.len() != runs.len() {
        return grid;
    }
    let upper = |s: &str| {
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    };
    let mut out = vec![grid[0].clone()];
    let mut last = "";
    for (row, (head, own)) in grid[1..].iter().zip(&parts) {
        if head != last {
            out.push(std::iter::once(head.clone()).chain(row.iter().skip(1).map(|_| String::new())).collect());
            last = head;
        }
        out.push(std::iter::once(upper(own)).chain(row.iter().skip(1).cloned()).collect());
    }
    out
}

/// A label or a note as it stands inside a sentence: its first letter small, a name's kept (`ImageNet`, `CT`).
pub fn mid_sentence(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) if !s.split(' ').next().unwrap_or("").chars().skip(1).any(|x| x.is_uppercase() || x.is_ascii_digit()) => f.to_lowercase().collect::<String>() + c.as_str(),
        _ => s.to_string(),
    }
}

/// Headings with a measure everyone abbreviates in its short form, and what each stands for.
pub fn abbreviated(mut grid: Vec<Vec<String>>) -> (Vec<Vec<String>>, Vec<String>) {
    const KNOWN: [(&str, &str); 7] = [
        ("positive predictive value", "PPV"),
        ("negative predictive value", "NPV"),
        ("expected calibration error", "ECE"),
        ("area under the receiver operating characteristic curve", "AUROC"),
        ("area under the precision recall curve", "AUPRC"),
        ("intraclass correlation coefficient", "ICC"),
        ("mean absolute error", "MAE"),
    ];
    let mut said = vec![];
    for h in grid.first_mut().into_iter().flatten() {
        for (long, short) in KNOWN {
            if let Some(at) = h.to_ascii_lowercase().find(long) {
                h.replace_range(at..at + long.len(), short);
                said.push(format!("{short}, {long}."));
            }
        }
        // "Alerts per 1,000 cases": the base of a rate is a footnote's matter
        if let Some(at) = h.find(" per ").filter(|&at| at > 0 && h[at + 5..].starts_with(|c: char| c.is_ascii_digit())) {
            said.push(format!("{}.", heading_note(h).0));
            let mark = h.rfind('^').map(|m| h[m..].to_string()).unwrap_or_default();
            h.truncate(at);
            h.push_str(&mark);
        }
    }
    (grid, said)
}

pub(crate) fn is_blank(cell: &str) -> bool {
    matches!(cell.trim(), "" | "—" | "–" | "-" | "--")
}

/// A threshold set beforehand, by its heading; a unit after it changes nothing.
pub(crate) fn is_threshold(heading: &str) -> bool {
    let h = heading.trim();
    let h = h.strip_suffix(')').and_then(|x| x.rsplit_once('(')).map_or(h, |(before, _)| before.trim_end());
    h.to_lowercase().ends_with("threshold")
}

/// A column that compares: a difference, a change or a ratio. Its reference rows are blank by nature.
// Judged half empty, the very comparison a table is read for went to the footnotes.
pub(crate) fn is_contrast(heading: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[Δ∆]|\b(?:delta|differences?|diff|change|gain|improvement|ratio|versus|vs|minus)\b").expect("pattern"));
    RE.is_match(heading) && !is_threshold(heading)
}

/// A p value or the threshold it is held against after correction: no operating setting.
// A significance threshold moved away from its p value leaves a result that cannot be judged.
pub(crate) fn is_inferential(heading: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:^|[\s(])p(?:[- ]?values?)?(?:$|[\s),*<=^])|\b(?:holm|bonferroni|hochberg|benjamini|fdr|significance)\b|\bcorrected (?:alpha|threshold)\b|\badjusted (?:alpha|threshold)\b").expect("pattern"));
    RE.is_match(heading)
}

/// Columns with no value in half of the data rows or more, and a threshold set beforehand (a setting,
/// not a measure); none when no column of values would be left. A comparison never counts, and p values
/// go only together with their thresholds, when all of them are half empty and test no comparison column.
pub(crate) fn sparse_columns(grid: &[Vec<String>]) -> Vec<usize> {
    let Some(head) = grid.first() else { return vec![] };
    let rows: Vec<&Vec<String>> = grid.iter().skip(1).filter(|r| !is_group_row(r)).collect();
    let empty = |c: usize| rows.iter().filter(|r| r.get(c).is_none_or(|x| is_blank(x))).count() * 2 >= rows.len();
    // where the table has a comparison column, the test of it is the main inference and stays
    let auxiliary = !head.iter().any(|h| is_contrast(h)) && (1..head.len()).filter(|&c| is_inferential(&head[c])).all(empty);
    let goes = |c: usize| match () {
        _ if is_inferential(&head[c]) => auxiliary && empty(c),
        _ if is_contrast(&head[c]) => false,
        _ => is_threshold(&head[c]) || empty(c),
    };
    let sparse: Vec<usize> = (1..head.len()).filter(|&c| rows.len() > 1 && goes(c)).collect();
    // a table needs a column of values
    if head.len() - sparse.len() < 2 { vec![] } else { sparse }
}

/// Columns with no value in half of the rows or more, and a threshold set beforehand (a setting, not a
/// measure), told in a sentence each instead.
pub fn sparse_to_notes(grid: Vec<Vec<String>>) -> (Vec<Vec<String>>, Vec<String>) {
    let (Some(head), rows) = (grid.first().cloned(), grid.iter().skip(1).filter(|r| !is_group_row(r)).collect::<Vec<_>>()) else { return (grid, vec![]) };
    let sparse = sparse_columns(&grid);
    // these sentences name a row by its label alone: a grouped table needs the group as well
    if sparse.is_empty() || grid.len() - 1 != rows.len() {
        return (grid, vec![]);
    }
    let said = sparse
        .iter()
        .map(|&c| {
            let each: Vec<String> = rows.iter().filter_map(|r| r.get(c).filter(|x| !is_blank(x)).map(|x| format!("{} for {}", crate::draft::rules::intervals_as_to(x.trim()), mid_sentence(r[0].trim())))).collect();
            format!("{}: {}.", heading_note(&head[c]).0, each.join("; "))
        })
        .collect();
    let left = grid.iter().map(|r| r.iter().enumerate().filter(|(c, _)| !sparse.contains(c)).map(|(_, x)| x.clone()).collect()).collect();
    (left, said)
}

/// `PPV^1` → (`PPV`, Some(1)): a column heading and the footnote it points to.
pub fn heading_note(heading: &str) -> (&str, Option<usize>) {
    let heading = heading.trim();
    match heading.rsplit_once('^') {
        Some((name, n)) if !name.trim().is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (name.trim_end(), n.parse().ok()),
        _ => (heading, None),
    }
}

/// A resolved grid and its notes as the models read them: headings without their `^n`.
pub(super) fn grid_text(card: &Card, grid: &[Vec<String>]) -> String {
    let mut out = String::new();
    for (r, row) in grid.iter().enumerate() {
        let row: Vec<&str> = row.iter().map(|c| if r == 0 { heading_note(c).0 } else { c.as_str() }).collect();
        out += &format!("| {} |\n", row.join(" | "));
    }
    for note in card.notes.iter().filter(|n| !n.is_empty()) {
        out += &format!("Table note: {note}\n");
    }
    out
}

static INTERVAL_CELL: LazyLock<Regex> = LazyLock::new(|| {
    let n = r"([+\-−]?(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+))(\\?%)?";
    Regex::new(&format!(r"^\s*{n}\s*\[\s*{n}\s*,\s*{n}\s*\]\s*$")).unwrap()
});

/// Every value of the column is an estimate with its interval in percent: the signs go to a footnote.
pub(crate) fn percent_column(cells: &[&str]) -> bool {
    let cells: Vec<&str> = cells.iter().map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "—").collect();
    !cells.is_empty() && cells.iter().all(|s| INTERVAL_CELL.captures(s).is_some_and(|m| m.get(2).is_some()))
}

/// One value as the program prints it: `90.0% [80.0, 95.0]` → `90.0% (80.0--95.0)`, with `to` when an
/// end is negative, and no leading plus. `tex`: the cell is safe for LaTeX and stays so; else plain text.
pub(crate) fn printed_value(cell: &str, strip: bool, tex: bool) -> String {
    let (sign_of_minus, range) = if tex { ("$-$", "--") } else { ("−", "–") };
    let minus = |v: &str| v.strip_prefix(['-', '−']).map(|d| format!("{sign_of_minus}{d}")).unwrap_or_else(|| v.strip_prefix('+').unwrap_or(v).to_string());
    let Some(m) = INTERVAL_CELL.captures(cell) else {
        // a bare signed number loses its plus too
        return match cell.trim().strip_prefix('+').filter(|v| v.trim_end_matches("\\%").trim_end_matches('%').parse::<f64>().is_ok()) {
            Some(v) => v.to_string(),
            None => cell.to_string(),
        };
    };
    let sign = |i: usize| if strip { "" } else { m.get(i).map_or("", |x| x.as_str()) };
    let join = if m[3].starts_with(['-', '−']) || m[5].starts_with(['-', '−']) { " to " } else { range };
    format!("{}{} ({}{}{join}{}{})", minus(&m[1]), sign(2), minus(&m[3]), sign(4), minus(&m[5]), sign(6))
}

/// The program's one way to print an estimate with its interval, on cells already safe for LaTeX:
/// `90.0% [80.0, 95.0]` → `90.0% (80.0--95.0)`, with `to` when an end is negative. A column whose
/// cells all carry `%` loses the sign; those columns are returned.
pub fn print_intervals(grid: &mut [Vec<String>]) -> Vec<usize> {
    let data: Vec<usize> = (1..grid.len()).filter(|&r| !is_group_row(&grid[r])).collect();
    let mut bare = vec![];
    for c in 1..grid.first().map_or(0, Vec::len) {
        let strip = percent_column(&data.iter().filter_map(|&r| grid[r].get(c)).map(String::as_str).collect::<Vec<_>>());
        if strip {
            bare.push(c);
        }
        for &r in &data {
            let Some(cell) = grid[r].get_mut(c) else { continue };
            *cell = printed_value(cell, strip, true);
        }
    }
    bare
}

/// The card's table with every reference replaced by the record's own characters.
/// Headings and row labels are kept as written. `Err`: one `bad_ref` finding per unreadable cell.
pub fn resolve(card: &Card, tables: &[SourceTable], records_text: &str) -> Result<Vec<Vec<String>>, Vec<Finding>> {
    let mut bad = vec![];
    let grid = card
        .grid
        .iter()
        .enumerate()
        .map(|(r, row)| {
            let group = r > 0 && is_group_row(row);
            row.iter()
                .enumerate()
                .map(|(c, cell)| {
                    if r == 0 || c == 0 || group {
                        return cell.trim().to_string();
                    }
                    resolve_cell(cell, tables, records_text).unwrap_or_else(|why| {
                        bad.push(Finding { check: "bad_ref".into(), card: card.label.clone(), detail: why, note: false });
                        "—".into()
                    })
                })
                .collect()
        })
        .collect();
    if bad.is_empty() { Ok(grid) } else { Err(bad) }
}

impl Entry {
    /// Content identity survives reordering. A changed fact invalidates the previous binding.
    pub fn evidence_id(&self) -> String {
        let key = format!("{}\0{}", self.kind.trim(), self.text.trim());
        format!("C{}", &super::session::content_hash(key.as_bytes())[..16])
    }
}

/// The planner needs the original entry ID even when paper wording replaces lab names.
pub fn plan_block(rc: &RecordCard, tables: &[SourceTable], records_text: &str) -> String {
    let plain = super::names::renamed(rc);
    render_record(&plain, tables, records_text, rc.confirmed.then_some(&rc.entries))
}

/// What the writing models read instead of the raw record: the shared entries, the word list,
/// and each card's fields 1–6. The row and column reasons stay with the author.
pub fn writer_block(rc: &RecordCard, tables: &[SourceTable], records_text: &str) -> String {
    render_record(rc, tables, records_text, None)
}

fn render_record(rc: &RecordCard, tables: &[SourceTable], records_text: &str, originals: Option<&[Entry]>) -> String {
    let mut out = String::from("\n## Study record (paper wording; the only source of facts and numbers)\n");
    for (index, e) in rc.entries.iter().enumerate() {
        let id = originals.and_then(|entries| entries.get(index)).map(|x| format!("{} ", x.evidence_id())).unwrap_or_default();
        out += &format!("- [{id}{}] {}\n", e.kind, e.text.trim());
    }
    if !rc.terms.is_empty() {
        out += "\nUse the paper's word, never the lab's:\n";
        for t in &rc.terms {
            out += &format!("- {} → {}\n", t.lab, t.paper);
        }
    }
    for c in &rc.cards {
        out += &format!("\n### {} ({}) \\ref{{{}}}\nCaption: {}\nQuestion: {}\n", c.label, c.kind, c.label, c.caption, c.question);
        let m = &c.measure;
        if !m.name.is_empty() {
            out += &format!("Measure: {}; {}; better: {}; interval: {}; difference: {}\n", m.name, m.meaning, m.better, m.interval, m.delta);
        }
        out += &format!("Claim: {}\nExceptions: {}\nHow to read: {}\n", c.claim, c.exceptions, c.reading);
        if let Ok(grid) = resolve(c, tables, records_text) {
            out += &grid_text(c, &grid);
        }
    }
    out
}

/// Write every card's resolved table into `rc.grids`; a card with an unreadable cell has none,
/// and its `bad_ref` findings are returned.
pub fn fill_grids(rc: &mut RecordCard, tables: &[SourceTable], records_text: &str) -> Vec<Finding> {
    let mut bad = vec![];
    rc.grids.clear();
    for c in &rc.cards {
        match resolve(c, tables, records_text) {
            Ok(g) => {
                rc.grids.insert(c.label.clone(), g);
            }
            Err(e) => bad.extend(e),
        }
    }
    bad
}

/// What the program's checks read.
pub struct CheckInput<'a> {
    pub tables: &'a [SourceTable],
    pub headings: &'a [String],
    pub records_text: &'a str,
    /// Words the paper must not use besides each term's `lab` side.
    pub banned: &'a [String],
    pub limits: TableLimits,
    /// The journal's hard limit on the number of tables, when it states one.
    pub table_limit: Option<usize>,
}

/// The six program checks over a whole card record (package A).
pub fn check(rc: &RecordCard, input: &CheckInput) -> Vec<Finding> {
    let mut out = vec![];
    // Without checking table_limit here, the card build can exceed the journal's table cap without triggering a retry or warning.
    if let Some(max) = input.table_limit {
        let tables = rc.cards.iter().filter(|c| c.kind != "figure").count();
        if tables > max {
            out.push(finding("oversize", "", format!("公版紀錄有 {tables} 張表，期刊上限是 {max} 張；請合併或精簡表格")));
        }
    }
    // the card itself writes the sheet's long names: they are renamed, not sent back
    let lab = lab_list(&RecordCard { terms: rc.terms.iter().filter(|t| !t.plain).cloned().collect(), ..Default::default() }, input.banned);
    let known = record_numbers(input.records_text);
    let mut seen = BTreeSet::new();
    for card in &rc.cards {
        let label = card.label.as_str();
        if !seen.insert(label) {
            out.push(finding("missing_field", label, format!("兩張卡片用了同一個代號「{label}」")));
        }
        if card.grid.windows(2).any(|w| w[0].len() != w[1].len()) {
            out.push(finding("missing_field", label, "表格各列的欄數不一致".into()));
        }
        let shown = shown_grid(card, input, &mut out);
        check_size(label, card, &shown, input.limits, &mut out);
        let printed = resolve(card, input.tables, input.records_text).unwrap_or_else(|_| card.grid.clone());
        check_fields(card, &printed, &mut out);
        check_notes(card, &mut out);
        let chinese: Vec<String> = printed.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().filter(|(_, v)| v.chars().any(|ch| matches!(ch, '\u{3400}'..='\u{9FFF}'))).map(move |(c, v)| format!("第 {r} 列第 {} 欄「{v}」", c + 1))).collect();
        if card.kind != "figure" && !chinese.is_empty() {
            out.push(finding("cjk_cell", &card.label, format!("表格裡有中文，印不進論文：{}。改成只引原紀錄裡的數字", chinese.join("、"))));
        }

        let headings: Vec<&str> = shown.first().map(|r| r.iter().map(String::as_str).collect()).unwrap_or_default();
        let row_labels: Vec<&str> = shown.iter().skip(1).filter_map(|r| r.first()).map(String::as_str).collect();
        let cells: Vec<&str> = shown.iter().skip(1).flat_map(|r| r.iter().skip(1)).map(String::as_str).collect();
        let m = &card.measure;
        let places = [
            ("圖表說明", vec![card.caption.as_str()]),
            ("論述", vec![card.claim.as_str()]),
            ("測度名稱", vec![m.name.as_str()]),
            ("區間作法", vec![m.interval.as_str()]),
            ("差值定義", vec![m.delta.as_str()]),
            ("欄名", headings),
            ("列名", row_labels),
            ("儲存格", cells),
            ("註腳", card.notes.iter().map(String::as_str).collect()),
        ];
        check_words(label, "", &places, &lab, &mut out);
        check_numbers(label, "圖表說明", &card.caption, &known, &mut out);
        check_numbers(label, "論述", &card.claim, &known, &mut out);
        for note in &card.notes {
            check_numbers(label, "註腳", note, &known, &mut out);
        }
        check_intervals(card, &shown, &mut out);
    }
    for (i, e) in rc.entries.iter().enumerate() {
        let place = format!("共用條目第 {} 則（{}）", i + 1, e.kind);
        check_words("", "", &[(place.as_str(), vec![e.text.as_str()])], &lab, &mut out);
        check_numbers("", &place, &e.text, &known, &mut out);
    }
    for s in rc.set_aside.iter().filter(|s| s.why.trim().is_empty()) {
        out.push(finding("missing_field", "", format!("略過「{}」沒寫原因", s.source)));
    }
    // Author handwritten notes carry priority/override rules; setting them aside lets stale numbers leak into entries.
    for s in rc.set_aside.iter().filter(|s| is_author_note(&s.source)) {
        out.push(finding("author_note_set_aside", "", format!("作者手寫紀錄「{}」不可列為略過，必須依其指示處理並納入共用條目", s.source)));
    }
    for h in input.headings {
        let used = rc.entries.iter().flat_map(|e| &e.sources).chain(rc.set_aside.iter().map(|s| &s.source)).any(|s| s.trim() == h.trim());
        if !used {
            out.push(finding("uncovered_heading", "", format!("紀錄段落「{h}」沒有用到，也沒有列為略過")));
        }
    }
    out
}

/// Numbers of `prose` that the record does not contain (package A): the finished draft's check.
pub fn unknown_numbers(prose: &str, records_text: &str) -> Vec<String> {
    not_in_record(&without_comments(prose), &record_numbers(records_text))
}

/// Lab words found in `prose` (package A): each term's `lab` side and `banned`.
pub fn lab_words(prose: &str, rc: &RecordCard, banned: &[String]) -> Vec<String> {
    let text = without_markup(&without_comments(prose));
    lab_list(rc, banned).into_iter().filter(|w| w.found_in(&text)).map(|w| w.word).collect()
}

/// Starts every warning [`sync_plan`] writes, so that the next run can take its own back.
const SYNC_NOTE: &str = "公版紀錄：";
/// Starts the warning of a float that [`sync_plan`] itself removed.
const SYNC_REPLACED: &str = "公版紀錄：改由 ";

/// Bring the figure plan in line with the cards (package A): one planned float per card, and the
/// planned floats a card replaces set aside with a warning that says which card took them over.
pub fn sync_plan(items: &mut Vec<PlannedFloat>, rc: &RecordCard) {
    // What an earlier run did is worked out again: the cards may have changed since.
    for it in items.iter_mut() {
        if it.status == Status::Removed && it.warnings.iter().any(|w| w.starts_with(SYNC_REPLACED)) {
            it.status = Status::Proposed;
        }
        it.warnings.retain(|w| !w.starts_with(SYNC_NOTE));
    }
    let mut done = BTreeSet::new();
    for card in rc.cards.iter().filter(|c| !c.label.is_empty()) {
        if !done.insert(card.label.as_str()) {
            continue;
        }
        let kind = if card.kind == "figure" { "figure" } else { "table" };
        let tool = if kind == "table" {
            "table"
        } else if has_grid(card) {
            "plot"
        } else {
            "flow"
        };
        let at = match items.iter().position(|i| i.label == card.label) {
            Some(at) => at,
            None => {
                items.push(PlannedFloat { label: card.label.clone(), title: if card.caption.trim().is_empty() { card.label.clone() } else { card.caption.trim().to_string() }, ..Default::default() });
                items.len() - 1
            }
        };
        if items[at].kind != kind {
            let id = next_id(items, if kind == "table" { 'T' } else { 'F' });
            let it = &mut items[at];
            it.id = id;
            it.kind = kind.into();
            it.tool = tool.into();
        }
        let it = &mut items[at];
        for (to, from) in [(&mut it.supports, &card.claim), (&mut it.question, &card.question), (&mut it.caption, &card.caption)] {
            if !from.trim().is_empty() {
                *to = from.trim().to_string();
            }
        }
    }
    // once the cards hold tables, they are the paper's tables: an earlier plan's table does not stay beside them
    let carded_tables = rc.cards.iter().any(|c| c.kind != "figure" && !c.label.is_empty());
    for it in items.iter_mut().filter(|i| i.kept() && !done.contains(i.label.as_str())) {
        let takers: Vec<&str> = rc.cards.iter().filter(|c| c.replaces.contains(&it.label)).map(|c| c.label.as_str()).collect();
        if takers.is_empty() {
            if it.kind != "table" {
            } else if it.author_requested || it.status == Status::Kept || !carded_tables {
                it.warnings.push(format!("{SYNC_NOTE}這張表沒有對應的卡片"));
            } else {
                it.status = Status::Removed;
                it.warnings.push(format!("{SYNC_REPLACED}公版的表呈現（這張沒有對應的卡片）"));
            }
        } else if it.author_requested {
            it.warnings.push(format!("{SYNC_NOTE}{} 已接手這張的內容；這張是你指定要的，先保留", takers.join("、")));
        } else {
            it.status = Status::Removed;
            it.warnings.push(format!("{SYNC_REPLACED}{} 呈現", takers.join("、")));
        }
    }
}

/// The first id of that letter after every one in use (removed floats keep theirs).
fn next_id(items: &[PlannedFloat], letter: char) -> String {
    let last = items.iter().filter_map(|i| i.id.strip_prefix(letter)?.parse::<usize>().ok()).max().unwrap_or(0);
    format!("{letter}{}", last + 1)
}

fn finding(check: &str, card: &str, detail: String) -> Finding {
    Finding { check: check.into(), card: card.into(), detail, note: false }
}

/// A record heading from an author handwritten note (`手寫紀錄…`), which states priority or override rules.
fn is_author_note(source: &str) -> bool {
    let file = source.split('#').next().unwrap_or(source).trim();
    file.starts_with("手寫紀錄")
}

fn has_grid(card: &Card) -> bool {
    card.grid.iter().flatten().any(|c| !c.trim().is_empty())
}

/// Where a cell is, as the author counts: data rows from 1, columns from 1 with the row labels.
fn place_of(row: usize, col: usize) -> String {
    if row == 0 { format!("欄名第 {} 欄", col + 1) } else { format!("第 {row} 列第 {} 欄", col + 1) }
}

static REFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^S[0-9]+\.r[0-9]+\.c[0-9]+(%\s*[0-9]+)?$").unwrap());

/// The grid as it will be printed, one finding per data cell that cannot be read (left empty).
fn shown_grid(card: &Card, input: &CheckInput, out: &mut Vec<Finding>) -> Vec<Vec<String>> {
    let mut grid = vec![];
    for (r, row) in card.grid.iter().enumerate() {
        let mut shown = vec![];
        let group = r > 0 && is_group_row(row);
        for (c, cell) in row.iter().enumerate() {
            let cell = cell.trim();
            if r == 0 || c == 0 || group {
                shown.push(cell.to_string());
                continue;
            }
            shown.push(resolve_cell(cell, input.tables, input.records_text).unwrap_or_else(|why| {
                let typed = !REFERENCE.is_match(cell) && cell.chars().any(|ch| ch.is_numeric());
                out.push(if typed {
                    finding("typed_number", &card.label, format!("{}是手打的數字「{cell}」，要改用紀錄表格的格子代號", place_of(r, c)))
                } else {
                    finding("bad_ref", &card.label, format!("{}：{why}", place_of(r, c)))
                });
                String::new()
            }));
        }
        grid.push(shown);
    }
    grid
}

/// The most characters a row label or a heading may have to stand on an upright table.
// Longer labels push an upright table past the page width.
const LABEL_CHARS: usize = 24;

/// `oversize`: the limits are those of a table; a figure's grid is the data it plots.
fn check_size(label: &str, card: &Card, shown: &[Vec<String>], limits: TableLimits, out: &mut Vec<Finding>) {
    if card.kind == "figure" {
        return;
    }
    // group rows are headings, not data: neither counted nor held to the cell's word limit
    let group = |r: usize| r > 0 && card.grid.get(r).is_some_and(|row| is_group_row(row));
    let rows = (1..shown.len()).filter(|&r| !group(r)).count();
    if rows > limits.rows {
        out.push(finding("oversize", label, format!("表格有 {rows} 列資料，上限 {} 列", limits.rows)));
    }
    let cols = shown.iter().map(Vec::len).max().unwrap_or(0);
    if cols > limits.cols {
        out.push(finding("oversize", label, format!("表格有 {cols} 欄（含列名欄），上限 {} 欄", limits.cols)));
    }
    let long: Vec<String> = shown
        .iter()
        .enumerate()
        .filter(|(r, _)| !group(*r))
        .flat_map(|(r, row)| row.iter().enumerate().filter(|(_, cell)| cell.split_whitespace().count() > limits.cell_words).map(move |(c, _)| place_of(r, c)))
        .collect();
    if !long.is_empty() {
        let more = if long.len() > 3 { format!("等 {} 格", long.len()) } else { String::new() };
        out.push(finding("oversize", label, format!("儲存格超過 {} 個字：{}{more}", limits.cell_words, long[..long.len().min(3)].join("、"))));
    }
    // headings and row labels size the columns; a group row runs across and sizes none
    let headings = shown.first().into_iter().flatten().map(|h| heading_note(h).0);
    let stubs = (1..shown.len()).filter(|&r| !group(r)).filter_map(|r| shown[r].first()).map(String::as_str);
    let wide: Vec<&str> = headings.chain(stubs).map(str::trim).filter(|s| s.chars().count() > LABEL_CHARS).collect();
    if !wide.is_empty() {
        let more = if wide.len() > 3 { format!("等 {} 個", wide.len()) } else { String::new() };
        out.push(finding("oversize", label, format!("列名或欄名超過 {LABEL_CHARS} 個字元：{}{more}。改短，說明放到註腳", wide[..wide.len().min(3)].join("、"))));
    }
}

/// A heading or row label that says its cells are differences.
fn is_difference(label: &str) -> bool {
    label.contains(['Δ', '∆']) || label.contains("\\Delta") || label.to_lowercase().contains("difference")
}

fn check_fields(card: &Card, printed: &[Vec<String>], out: &mut Vec<Finding>) {
    let mut missing = |what: String| out.push(finding("missing_field", &card.label, what));
    let empty = |s: &str| s.trim().is_empty();
    let bare_figure = card.kind == "figure" && !has_grid(card);
    let m = &card.measure;
    let mut fields = vec![("問題", &card.question), ("論述", &card.claim), ("讀法", &card.reading)];
    if !bare_figure {
        fields.extend([
            ("圖表說明", &card.caption),
            ("例外（沒有就寫「無」）", &card.exceptions),
            ("測度名稱", &m.name),
            ("測度意義", &m.meaning),
        ]);
        // a table of counts and rates alone has no interval method to name
        if printed.len() < 2 || printed.iter().flatten().any(|c| holds_interval(c)) {
            fields.push(("區間作法", &m.interval));
        }
    }
    for (name, value) in fields {
        if empty(value) {
            missing(format!("缺少{name}"));
        }
    }
    if bare_figure {
        return;
    }
    let data: Vec<usize> = (1..card.grid.len()).filter(|&r| !is_group_row(&card.grid[r])).collect();
    let width = card.grid.iter().map(Vec::len).max().unwrap_or(0);
    if data.is_empty() || card.grid[0].len() < 2 {
        missing("表本體不完整：至少要欄名一列、資料一列、兩欄".into());
    }
    // reasons stand by position: a group row keeps an empty place in `row_why`
    let lacking: Vec<String> = data.iter().filter(|&&r| card.row_why.get(r - 1).is_none_or(|w| empty(w))).map(|r| r.to_string()).collect();
    if !lacking.is_empty() {
        missing(format!("缺少列理由：第 {} 列", lacking.join("、")));
    }
    let lacking: Vec<String> = (1..width).filter(|&c| card.col_why.get(c - 1).is_none_or(|w| empty(w)) && !common_column(printed, c)).map(|c| (c + 1).to_string()).collect();
    if !lacking.is_empty() {
        missing(format!("缺少欄理由：第 {} 欄", lacking.join("、")));
    }
    let labels = card.grid.first().into_iter().flatten().chain(card.grid.iter().skip(1).filter_map(|r| r.first()));
    if empty(&m.delta) && labels.into_iter().any(|l| is_difference(l)) {
        missing("缺少差值定義（誰減誰）".into());
    }
    let name = m.name.trim();
    let claim = card.claim.to_lowercase();
    let named = name.to_lowercase().split(" and ").flat_map(|p| p.split('、')).all(|p| claim.contains(p.trim()));
    if !name.is_empty() && !empty(&card.claim) && !named {
        missing(format!("論述沒有寫出測度名稱「{name}」"));
    }
}

/// A measure every reader knows needs no column reason: the usual rates, AUROC, p and counts.
fn common_column(printed: &[Vec<String>], c: usize) -> bool {
    let name = printed.first().and_then(|r| r.get(c)).map(|h| heading_note(h).0.to_lowercase()).unwrap_or_default();
    let known = ["sensitivity", "specificity", "ppv", "npv", "positive predictive value", "negative predictive value", "auroc", "auc", "p", "p value", "p-value"];
    let cells: Vec<&str> = printed.iter().skip(1).filter(|r| !is_group_row(r)).filter_map(|r| r.get(c)).map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "—").collect();
    let count = !cells.is_empty() && cells.iter().all(|s| s.chars().all(|ch| ch.is_ascii_digit() || ch == ','));
    known.contains(&name.as_str()) || count
}

/// `bad_note`: a heading that points to a note that is not there, or a note nothing points to.
fn check_notes(card: &Card, out: &mut Vec<Finding>) {
    let pointed: BTreeSet<usize> = card.grid.first().into_iter().flatten().filter_map(|h| heading_note(h).1).collect();
    for &n in &pointed {
        if n.checked_sub(1).and_then(|i| card.notes.get(i)).is_none_or(|t| t.trim().is_empty()) {
            out.push(finding("bad_note", &card.label, format!("欄名指到第 {n} 條註腳，但沒有這一條")));
        }
    }
    for (i, note) in card.notes.iter().enumerate() {
        if !note.trim().is_empty() && !pointed.contains(&(i + 1)) {
            out.push(finding("bad_note", &card.label, format!("第 {} 條註腳沒有任何欄名指到", i + 1)));
        }
    }
}

/// `ci_crosses`, a note: an interval of a difference that includes 0, or of an AUROC that
/// includes 0.5.
fn check_intervals(card: &Card, shown: &[Vec<String>], out: &mut Vec<Finding>) {
    static INTERVAL: LazyLock<Regex> = LazyLock::new(|| {
        let n = r"([+\-−]?\s*(?:[0-9]+(?:\.[0-9]+)?|\.[0-9]+))";
        Regex::new(&format!(r"^\s*{n}\s*\[\s*{n}\s*,\s*{n}\s*\]\s*$")).unwrap()
    });
    let number = |s: &str| s.replace('−', "-").replace(char::is_whitespace, "").parse::<f64>().ok();
    let auc = matches!(card.measure.name.trim().to_ascii_uppercase().as_str(), "AUROC" | "AUC");
    let Some(headings) = shown.first() else { return };
    for (r, row) in shown.iter().enumerate().skip(1) {
        for (c, cell) in row.iter().enumerate().skip(1) {
            let Some(found) = INTERVAL.captures(cell) else { continue };
            let (Some(lo), Some(hi)) = (number(&found[2]), number(&found[3])) else { continue };
            let heading = headings.get(c).map(String::as_str).unwrap_or("");
            let null = if is_difference(heading) || is_difference(&row[0]) {
                0.0
            } else if auc {
                0.5
            } else {
                continue;
            };
            if lo <= null && null <= hi {
                let detail = format!("{}（{}／{heading}）的區間跨過 {null}：{cell}", place_of(r, c), row[0]);
                out.push(Finding { note: true, ..finding("ci_crosses", &card.label, detail) });
            }
        }
    }
}

/// One word the paper must not use, with the paper's word when there is one.
struct LabWord {
    word: String,
    paper: String,
    pattern: Regex,
}

impl LabWord {
    /// The paper's wording spells this word with a capital inside it (`ZorpNet`).
    fn published_name(&self) -> bool {
        let (word, paper) = (self.word.to_lowercase(), self.paper.to_lowercase());
        // both are ASCII names; other text cannot be sliced by the lower-cased offsets
        self.word.is_ascii()
            && self.paper.is_ascii()
            && paper.match_indices(&word).any(|(at, _)| {
                let spelled = &self.paper[at..at + word.len()];
                spelled != self.word && spelled.chars().skip(1).any(char::is_uppercase)
            })
    }

    /// Whole words only, any case. A side of the word that is punctuation or CJK needs no boundary.
    fn found_in(&self, text: &str) -> bool {
        let inside = |c: Option<char>| c.is_some_and(is_word_char);
        // the paper's own wording may contain the lab word (`proxy` in `proxy-pretrained model`)
        let (word, paper) = (self.word.to_lowercase(), self.paper.to_lowercase());
        // `zorpnet` against `ZorpNet-initialized model`: the capitalised form is the published name, only
        // the lab's own spelling is jargon
        if self.published_name() && !text.contains(&self.word) {
            return false;
        }
        let cleared;
        let text = if paper != word && paper.contains(&word) {
            cleared = text.to_lowercase().replace(&paper, " ");
            cleared.as_str()
        } else {
            text
        };
        let mut at = 0;
        while let Some(m) = self.pattern.find_at(text, at) {
            let joined_before = inside(m.as_str().chars().next()) && inside(text[..m.start()].chars().next_back());
            let joined_after = inside(m.as_str().chars().next_back()) && inside(text[m.end()..].chars().next());
            if !joined_before && !joined_after {
                return true;
            }
            at = m.start() + m.as_str().chars().next().map_or(1, char::len_utf8);
        }
        false
    }
}

/// `90.0% [80.0, 95.0]`, `+0.100 (−0.100 to +0.200)`.
pub(crate) fn holds_interval(cell: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\[(（][^\])）]*\d[^\])）]*(,|，|\bto\b|至|–)[^\])）]*\d[^\])）]*[\])）]").expect("interval pattern"));
    RE.is_match(cell)
}

fn is_word_char(c: char) -> bool {
    let cjk = matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}');
    (c.is_alphanumeric() || c == '_') && !cjk
}

/// Each term's `lab` side, then `banned`, every word once.
fn lab_list(rc: &RecordCard, banned: &[String]) -> Vec<LabWord> {
    let mut seen = BTreeSet::new();
    rc.terms
        .iter()
        .map(|t| (t.lab.as_str(), t.paper.as_str()))
        .chain(banned.iter().map(|b| (b.as_str(), "")))
        .filter_map(|(word, paper)| {
            let word = word.trim();
            if word.is_empty() || !seen.insert(word.to_lowercase()) {
                return None;
            }
            // a line break or a LaTeX tie may stand between the words
            let parts: Vec<String> = word.split_whitespace().map(regex::escape).collect();
            let pattern = RegexBuilder::new(&parts.join(r"(?:\s|~)+")).case_insensitive(true).build().ok()?;
            Some(LabWord { word: word.to_string(), paper: paper.trim().to_string(), pattern })
        })
        .collect()
}

/// `lab_term`: one finding per word, naming every place it is in.
fn check_words(card: &str, prefix: &str, places: &[(&str, Vec<&str>)], lab: &[LabWord], out: &mut Vec<Finding>) {
    let places: Vec<(&str, Vec<String>)> = places.iter().map(|(name, texts)| (*name, texts.iter().map(|t| without_markup(t)).collect())).collect();
    for w in lab {
        let found: Vec<&str> = places.iter().filter(|(_, texts)| texts.iter().any(|t| w.found_in(t))).map(|(name, _)| *name).collect();
        if found.is_empty() {
            continue;
        }
        let instead = if w.paper.is_empty() { String::new() } else { format!("；論文寫法是「{}」", w.paper) };
        out.push(finding("lab_term", card, format!("{prefix}{}用了實驗室用語「{}」{instead}", found.join("、"), w.word)));
    }
}

fn check_numbers(card: &str, place: &str, text: &str, known: &BTreeSet<String>, out: &mut Vec<Finding>) {
    let unknown = not_in_record(text, known);
    if !unknown.is_empty() {
        out.push(finding("unknown_number", card, format!("{place}裡的數字在原紀錄找不到：{}", unknown.join("、"))));
    }
}

/// LaTeX without its comments (`\%` is a percent sign, not one).
fn without_comments(s: &str) -> String {
    let cut = |line: &str| {
        let mut escaped = false;
        for (i, c) in line.char_indices() {
            if c == '%' && !escaped {
                return line[..i].to_string();
            }
            escaped = c == '\\' && !escaped;
        }
        line.to_string()
    };
    s.lines().map(cut).collect::<Vec<_>>().join("\n")
}

/// The byte after the group that opens at `at` (blanks skipped), if one does.
fn group_end(b: &[u8], mut at: usize, open: u8, close: u8) -> Option<usize> {
    while b.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    if b.get(at) != Some(&open) {
        return None;
    }
    let mut depth = 0;
    while at < b.len() {
        if b[at] == b'\\' {
            at += 2;
            continue;
        }
        if b[at] == open {
            depth += 1;
        } else if b[at] == close {
            depth -= 1;
            if depth == 0 {
                return Some(at + 1);
            }
        }
        at += 1;
    }
    None
}

/// How many `{…}` arguments of `\name` are not prose; None: the command is left as it is.
fn hidden_args(name: &str) -> Option<usize> {
    Some(match name {
        "hyperref" | "addlinespace" => 0,
        "label" | "includegraphics" | "input" | "include" | "bibliography" | "bibliographystyle" | "usepackage" | "documentclass" | "url" | "vspace" | "hspace" | "scalebox" | "parbox" | "cmidrule" | "cline" => 1,
        "setlength" | "addtolength" | "setcounter" | "newcommand" | "renewcommand" | "rule" | "resizebox" | "multicolumn" | "multirow" | "fontsize" | "crefrange" | "Crefrange" => 2,
        n if n.ends_with("ref") || n.ends_with("Ref") || n.contains("cite") || n.contains("Cite") => 1,
        _ => return None,
    })
}

/// LaTeX without what is never prose: references, labels, citations, file names, layout settings.
fn without_markup(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut copied, mut i) = (String::new(), 0, 0);
    let options = |mut at: usize| {
        while let Some(end) = group_end(b, at, b'[', b']') {
            at = end;
        }
        at
    };
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while b.get(j).is_some_and(u8::is_ascii_alphabetic) {
            j += 1;
        }
        // (where the cut starts, where it ends)
        let cut = if j == i + 1 {
            // `\\[2pt]`; any other escaped character stays
            (b.get(j) == Some(&b'\\') && b.get(j + 1) == Some(&b'[')).then(|| (i + 2, options(i + 2)))
        } else {
            let name = &s[i + 1..j];
            if b.get(j) == Some(&b'*') {
                j += 1;
            }
            let (mut at, args) = match name {
                "begin" | "end" => match group_end(b, j, b'{', b'}') {
                    Some(end) => {
                        let env = s[j..end].trim().trim_matches(['{', '}']);
                        let args = match env {
                            _ if name == "end" => 0,
                            "tabular" | "array" | "longtable" | "minipage" | "subfigure" | "subtable" | "multicols" => 1,
                            "tabular*" | "tabularx" | "tabulary" | "wrapfigure" | "wraptable" => 2,
                            _ => 0,
                        };
                        (end, Some(args))
                    }
                    None => (j, None),
                },
                "cmidrule" => (group_end(b, j, b'(', b')').unwrap_or(j), hidden_args(name)),
                _ => (j, hidden_args(name)),
            };
            args.map(|n| {
                // options stand before an argument; a bracket after the last one is prose
                if n == 0 && name != "end" {
                    at = options(at);
                }
                for _ in 0..n {
                    let Some(end) = group_end(b, options(at), b'{', b'}') else { break };
                    at = end;
                }
                // `\multirow{2}{*}[1ex]{text}`: this one has an option before the text
                if name == "multirow" {
                    at = options(at);
                }
                (i, at)
            })
        };
        match cut {
            Some((from, to)) => {
                out.push_str(&s[copied..from]);
                out.push(' ');
                copied = to;
                i = to;
            }
            None => i = if j == i + 1 { i + 2 } else { j },
        }
    }
    out.push_str(&s[copied..]);
    out
}

/// One spelling for minus signs, percent signs and thousands separators.
fn plain_numbers(s: &str) -> String {
    static THIN_SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([0-9])(?:\{,\}|\\,)([0-9]{3})").unwrap());
    let mut s = s.to_string();
    for (from, to) in [("−", "-"), ("\\textminus{}", "-"), ("\\textminus", "-"), ("$-$", "-"), ("{-}", "-"), ("\\%", "%")] {
        s = s.replace(from, to);
    }
    // twice: the groups of 1{,}234{,}567 share a digit's neighbourhood
    let s = THIN_SPACE.replace_all(&s, "$1,$2").into_owned();
    THIN_SPACE.replace_all(&s, "$1,$2").into_owned()
}

/// One number as found in a text.
struct Number<'a> {
    at: usize,
    negative: bool,
    /// The digits as written, without the sign.
    digits: &'a str,
}

impl Number<'_> {
    /// Without separators, leading zeros or trailing zeros of the decimals.
    fn value(digits: &str) -> String {
        let digits = digits.replace(',', "");
        let (whole, part) = digits.split_once('.').unwrap_or((&digits, ""));
        let (whole, part) = (whole.trim_start_matches('0'), part.trim_end_matches('0'));
        let whole = if whole.is_empty() { "0" } else { whole };
        if part.is_empty() { whole.to_string() } else { format!("{whole}.{part}") }
    }
}

fn numbers(s: &str) -> Vec<Number<'_>> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]{1,3}(?:,[0-9]{3})+(?:\.[0-9]+)?|[0-9]+(?:\.[0-9]+)?|\.[0-9]+").unwrap());
    NUMBER
        .find_iter(s)
        .map(|m| {
            let (mut at, mut digits) = (m.start(), m.as_str());
            // the dot of `3.11.2` or of a sentence is not a decimal point
            if digits.starts_with('.') && s[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '.') {
                (at, digits) = (at + 1, &digits[1..]);
            }
            // a hyphen is a minus sign only when nothing it could join stands before it
            let negative = s[..at].strip_suffix('-').is_some_and(|head| !head.chars().next_back().is_some_and(|c| c.is_alphanumeric() || ")]}%.-".contains(c)));
            Number { at, negative, digits }
        })
        .collect()
}

/// Every number the record holds, signed and unsigned (prose may give a fall as its size).
fn record_numbers(records_text: &str) -> BTreeSet<String> {
    let text = plain_numbers(records_text);
    let mut out = BTreeSet::new();
    for n in numbers(&text) {
        let v = Number::value(n.digits);
        if n.negative {
            out.insert(format!("-{v}"));
        }
        out.insert(v);
        // `100,200` of a CSV line is two numbers as well as one
        if n.digits.contains(',') {
            out.extend(n.digits.split(',').map(Number::value));
        }
    }
    out
}

/// `85.3%` of a record's `0.8532`: what a `%1` cell prints. Whole percents are too loose to accept.
fn is_record_share(digits: &str, known: &BTreeSet<String>) -> bool {
    let Some((_, decimals)) = digits.split_once('.') else { return false };
    known.iter().filter_map(|k| k.parse::<f64>().ok()).any(|x| (0.0..=1.0).contains(&x) && format!("{:.*}", decimals.len(), x * 100.0) == digits)
}

/// `F1`, `ResNet50`: part of a name, not a quantity. `\pm0.02` is not one.
fn in_a_name(before: &str) -> bool {
    let head = before.trim_end_matches(|c: char| c.is_alphabetic() && is_word_char(c));
    head.len() < before.len() && !head.ends_with('\\')
}

/// The numbers of a piece of prose that are results or counts and are not in `known`, as written,
/// each once.
fn not_in_record(prose: &str, known: &BTreeSet<String>) -> Vec<String> {
    static NOT_RESULTS: LazyLock<[Regex; 5]> = LazyLock::new(|| {
        [
            // layout lengths
            r"(?:[0-9]*\.)?[0-9]+\s*\\(?:linewidth|textwidth|columnwidth|textheight|paperwidth|paperheight|baselineskip|hsize|tabcolsep)",
            // the base of a rate (`alerts per 1,000 images`)
            r"(?i)\bper\s+(?:1,000|1000|100,000|10,000|100)\b",
            // short sub- and superscripts (`R^2`, `10^{-3}`)
            r"[_^](?:\{[+\-]?[0-9]{1,2}\}|[0-9])",
            // table, figure, section and equation numbers; a plural may list several
            r"(?i)(?:\b(?:tables|figures|figs\.?|sections|equations|eqs\.)[\s~]*\(?S?[0-9]+(?:\.[0-9]+)*[a-z]?\b\)?(?:(?:[\s~]*(?:,|and\b|&|to\b|-+|–)[\s~]*)+\(?S?[0-9]{1,2}[a-z]?\b\)?)*|(?:\b(?:table|figure|fig\.?|section|equation|eq\.|appendix|algorithm)|§)[\s~]*\(?S?[0-9]+(?:\.[0-9]+)*[a-z]?\b\)?(?:(?:-+|–)S?[0-9]{1,2}[a-z]?\b)?)",
            // a single bracketed citation
            r"\[\s*[0-9]{1,3}\s*\]",
        ]
        .map(|r| Regex::new(r).unwrap())
    });
    // a list in brackets cites, unless it follows a value: then it is an interval
    static CITATIONS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*[0-9]{1,3}(?:\s*(?:,|-+|–)\s*[0-9]{1,3})+\s*\]").unwrap());
    static BEFORE_INTERVAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:[0-9]%?|IQR|CI|[Rr]ange)\)?[\$\s~,:=]*$").unwrap());

    let mut text = without_markup(&plain_numbers(prose));
    for r in NOT_RESULTS.iter() {
        text = r.replace_all(&text, " ").into_owned();
    }
    let text = CITATIONS.replace_all(&text, |c: &regex::Captures| {
        let m = c.get(0).unwrap();
        if BEFORE_INTERVAL.is_match(&text[..m.start()]) { m.as_str().to_string() } else { " ".to_string() }
    });
    let mut out: Vec<String> = vec![];
    for n in numbers(&text) {
        let sign = if n.negative { "-" } else { "" };
        if !n.negative && in_a_name(&text[..n.at]) {
            continue;
        }
        let year = !n.negative
            && n.digits.len() == 4
            && n.digits.parse::<u32>().is_ok_and(|y| (1900..=2099).contains(&y))
            && !text[n.at + n.digits.len()..].trim_start().starts_with('%');
        let v = Number::value(n.digits);
        let written = format!("{sign}{}", n.digits);
        let found = known.contains(&if v == "0" { v } else { format!("{sign}{v}") })
            || text[n.at + n.digits.len()..].trim_start().starts_with('%') && is_record_share(n.digits, known);
        if !year && !found && !out.contains(&written) {
            out.push(written);
        }
    }
    out
}

/// Labels of the cards, for the reply parser.
pub fn labels(rc: &RecordCard) -> BTreeSet<String> {
    rc.cards.iter().map(|c| c.label.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_program_and_the_paper_wording_print_is_not_flagged() {
        assert!(unknown_numbers("It reached 90.1\\%.", "x 0.9012").is_empty());
        assert_eq!(unknown_numbers("It reached 90.2%.", "x 0.9012"), ["90.2"]);
        assert_eq!(unknown_numbers("It reached 90%.", "x 0.9012"), ["90"], "a whole percent is not accepted");
        let rc = RecordCard { terms: vec![Term { lab: "proxy".into(), paper: "proxy-pretrained model".into(), ..Default::default() }], ..Default::default() };
        assert!(lab_words("The Proxy-pretrained model was tested.", &rc, &[]).is_empty());
        assert_eq!(lab_words("The proxy was tested.", &rc, &[]), ["proxy"]);
    }

    #[test]
    fn no_leading_plus_and_no_long_label() {
        let row = |a: &str, b: &str| vec![a.to_string(), b.to_string()];
        let mut grid = vec![row("m", "Delta"), row("a", "+0.02 [+0.01, +0.03]"), row("b", "+0.02 [-0.01, +0.03]"), row("c", "+0.5")];
        print_intervals(&mut grid);
        assert_eq!(grid.iter().skip(1).map(|r| r[1].as_str()).collect::<Vec<_>>(), ["0.02 (0.01--0.03)", "0.02 ($-$0.01 to 0.03)", "0.5"]);
        let long = "a row label of many characters";
        let card = Card { label: "tab:a".into(), grid: vec![row("m", "a heading of many characters^1"), row(long, "v")], ..Default::default() };
        let mut out = vec![];
        check_size("tab:a", &card, &card.grid, TableLimits::default(), &mut out);
        let hit = out.iter().find(|f| f.detail.contains("24 個字元")).unwrap();
        assert!(!hit.note && hit.detail.contains(long) && hit.detail.contains("a heading of many characters") && !hit.detail.contains('^'), "{out:?}");
    }

    #[test]
    fn ragged_rows_and_repeated_labels() {
        let card = Card { label: "tab:a".into(), grid: vec![vec!["m".into(), "v".into()], vec!["a".into()]], ..Default::default() };
        let rc = RecordCard { cards: vec![card.clone(), card], ..Default::default() };
        let found = check(&rc, &CheckInput { tables: &[], headings: &[], records_text: "", banned: &[], limits: TableLimits::default(), table_limit: None });
        assert!(found.iter().any(|f| f.detail.contains("欄數不一致")) && found.iter().any(|f| f.detail.contains("同一個代號")), "{found:?}");
    }

    fn files() -> Vec<(String, String)> {
        let text = "# Results\n\n## Main\n\n| model | AUROC |\n|---|---|\n| (i) | 0.812 [0.790, 0.830] |\n| (ii) | **0.776** |\n\n## Extra\n\n| model | finding | AUROC |\n|---|---|---|\n| x | a | 0.9012 |\n| x | a | 0.9012 |\n\nThe run used 3 sites.\n";
        vec![("log.md".into(), text.into())]
    }

    fn card(grid: &[&[&str]]) -> Card {
        Card { label: "tab:a".into(), kind: "table".into(), grid: grid.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect(), ..Default::default() }
    }

    #[test]
    fn resolve_pivots_two_tables() {
        let input = files();
        let tables = source_tables(&input);
        let c = card(&[&["Source", "First", "Second"], &["Selected", "S2.r1.c3", "S1.r1.c2"]]);
        let grid = resolve(&c, &tables, &input[0].1).unwrap();
        assert_eq!(grid[1], ["Selected", "0.9012", "0.812 [0.790, 0.830]"]);
    }

    #[test]
    fn ids_unique_for_untitled_and_repeated_rows() {
        let two = "| a | b |\n|---|---|\n| x | 1 |\n| x | 1 |\n\n| a | b |\n|---|---|\n| x | 2 |\n";
        let t = source_tables(&[("n.md".into(), two.into())]);
        assert_eq!(t.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["S1", "S2"]);
        assert_eq!(resolve_cell("S1.r2.c2", &t, "").unwrap(), "1");
        assert_eq!(resolve_cell("S2.r1.c2", &t, "").unwrap(), "2");
    }

    #[test]
    fn bad_ref_is_refused() {
        let t = source_tables(&files());
        for cell in ["S9.r1.c1", "S1.r9.c1", "S1.r0.c1", "0.812", "S1.r1", "S1.r1.c2.c3"] {
            assert!(resolve_cell(cell, &t, "").is_err(), "{cell}");
        }
        let e = resolve(&card(&[&["m", "v"], &["a", "0.999"]]), &t, "").unwrap_err();
        assert_eq!((e[0].check.as_str(), e[0].card.as_str()), ("bad_ref", "tab:a"), "a typed number is not a cell");
        let mut rc = RecordCard { cards: vec![card(&[&["m", "v"], &["a", "S1.r1.c2"]]), Card { label: "tab:b".into(), ..card(&[&["m", "v"], &["a", "9"]]) }], ..Default::default() };
        assert_eq!(fill_grids(&mut rc, &t, "").len(), 1);
        assert_eq!(rc.grids.keys().collect::<Vec<_>>(), ["tab:a"]);
    }

    #[test]
    fn quote_ref_must_exist() {
        let f = files();
        assert_eq!(resolve_cell("\"3 sites\"", &[], &f[0].1).unwrap(), "3 sites");
        assert!(resolve_cell("\"4 sites\"", &[], &f[0].1).is_err());
    }

    #[test]
    fn percent_format() {
        let t = source_tables(&files());
        assert_eq!(resolve_cell("S2.r1.c3%1", &t, "").unwrap(), "90.1%");
        assert!(resolve_cell("S1.r1.c2%1", &t, "").is_err(), "a value with an interval is copied as it is");
    }

    #[test]
    fn headings_and_limits() {
        let h = source_headings(&[("a.md".into(), "# One\n```\n# not a heading\n```\n## Two\n".into()), ("b.csv".into(), "x,y\n1,2\n".into())]);
        assert_eq!(h, ["a.md#One", "a.md#Two", "b.csv#"]);
        assert_eq!(TableLimits::parse("[table_limits]\nrows = 4\n"), TableLimits { rows: 4, cols: 7, cell_words: 6 });
        assert_eq!(TableLimits::parse("x = [\"a\"]"), TableLimits::default());
    }

    #[test]
    fn confirmed_entry_ids_survive_reordering_and_expire_on_correction() {
        use crate::draft::{session::Session, skeleton::{compute_evidence_hash, Para, Point}};
        let mut rc = RecordCard { entries: vec![
            Entry { kind: "method".into(), text: "We sampled widgets.".into(), ..Default::default() },
            Entry { kind: "limit".into(), text: "One site.".into(), ..Default::default() },
        ], ..Default::default() };
        let id = rc.entries[0].evidence_id();
        assert!(!plan_block(&rc, &[], "").contains(&id));
        rc.confirmed = true;
        let p = Para { points: vec![Point { sources: vec![id.clone()], ..Default::default() }], ..Default::default() };
        let hash = |r: &RecordCard| compute_evidence_hash(&Session { record_card: Some(r.clone()), ..Default::default() }, &p);
        let before = hash(&rc);
        rc.entries.reverse();
        assert_eq!(before, hash(&rc));
        assert!(plan_block(&rc, &[], "").contains(&format!("[{id} method] We sampled widgets.")));
        assert!(!writer_block(&rc, &[], "").contains(&id));
        rc.entries[1].text = "We sampled tools.".into();
        assert_ne!(before, hash(&rc));
        assert!(!plan_block(&rc, &[], "").contains(&id));
    }

    #[test]
    fn writer_block_leaves_out_the_reasons_and_the_raw_record() {
        let f = files();
        let mut c = card(&[&["Model", "AUROC"], &["Proxy", "S1.r1.c2"]]);
        c.row_why = vec!["only the author reads this".into()];
        c.claim = "The proxy model had an AUROC of 0.812.".into();
        let rc = RecordCard { cards: vec![c], terms: vec![Term { lab: "arm (i)".into(), paper: "proxy-pretrained model".into(), ..Default::default() }], ..Default::default() };
        let b = writer_block(&rc, &source_tables(&f), &f[0].1);
        assert!(b.contains("| Proxy | 0.812 [0.790, 0.830] |") && b.contains("arm (i) → proxy-pretrained model"), "{b}");
        assert!(!b.contains("only the author reads this") && !b.contains("The run used 3 sites"));
    }

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// A table card that passes every check against `files()`.
    fn complete() -> Card {
        Card {
            caption: "AUROC of each model.".into(),
            question: "哪個模型比較好？".into(),
            measure: Measure { name: "AUROC".into(), meaning: "Ranking of cases above controls.".into(), better: "higher".into(), interval: "95% CI".into(), delta: String::new() },
            claim: "The proxy model had the higher AUROC.".into(),
            exceptions: "無".into(),
            reading: "列是模型，越高越好".into(),
            row_why: words(&["主要模型", "比較基準"]),
            col_why: words(&["主要結果"]),
            ..card(&[&["Model", "AUROC"], &["Proxy", "S1.r1.c2"], &["Other", "S1.r2.c2"]])
        }
    }

    fn run(rc: &RecordCard, headings: &[String], banned: &[String], limits: TableLimits) -> Vec<Finding> {
        let f = files();
        let t = source_tables(&f);
        check(rc, &CheckInput { tables: &t, headings, records_text: &f[0].1, banned, limits, table_limit: None })
    }

    #[test]
    fn table_limit_is_checked() {
        let f = files();
        let t = source_tables(&f);
        let tab = |label: &str| Card { label: label.into(), ..complete() };
        let fig = Card { label: "fig:flow".into(), kind: "figure".into(), question: "q".into(), claim: "c".into(), reading: "r".into(), ..Default::default() };
        let rc = RecordCard { cards: vec![tab("tab:one"), tab("tab:two"), fig], ..Default::default() };
        let at_limit = check(&rc, &CheckInput { tables: &t, headings: &[], records_text: &f[0].1, banned: &[], limits: TableLimits::default(), table_limit: Some(2) });
        assert!(at_limit.is_empty(), "two tables and one figure fit a limit of 2: {at_limit:?}");
        let over = check(&rc, &CheckInput { tables: &t, headings: &[], records_text: &f[0].1, banned: &[], limits: TableLimits::default(), table_limit: Some(1) });
        assert!(over.iter().any(|x| x.check == "oversize" && x.card.is_empty() && !x.note && x.detail.contains("2 張表") && x.detail.contains("上限是 1 張")), "{over:?}");
    }

    #[test]
    fn author_note_cannot_be_set_aside() {
        let rc = RecordCard {
            set_aside: vec![
                SetAside { source: "手寫紀錄-001.md#".into(), why: "只是備註".into() },
                SetAside { source: "log.md#Extra".into(), why: "重複".into() },
            ],
            ..Default::default()
        };
        let found = run(&rc, &[], &[], TableLimits::default());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].check == "author_note_set_aside" && !found[0].note && found[0].detail.contains("手寫紀錄-001.md#"));
    }

    fn only(cards: Vec<Card>, check: &str) -> Vec<Finding> {
        let rc = RecordCard { cards, ..Default::default() };
        run(&rc, &[], &[], TableLimits::default()).into_iter().filter(|f| f.check == check).collect()
    }

    fn details(found: &[Finding]) -> String {
        found.iter().map(|f| f.detail.as_str()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_complete_card_has_no_finding() {
        let rc = RecordCard { cards: vec![complete()], ..Default::default() };
        assert_eq!(run(&rc, &[], &[], TableLimits::default()), []);
    }

    #[test]
    fn oversize() {
        let limits = TableLimits { rows: 2, cols: 2, cell_words: 3 };
        let sizes = |c: Card| run(&RecordCard { cards: vec![c], ..Default::default() }, &[], &[], limits).into_iter().filter(|f| f.check == "oversize").collect::<Vec<_>>();
        // exactly at the limits: `0.812 [0.790, 0.830]` is three words
        assert_eq!(sizes(complete()), []);
        let big = card(&[&["Model", "one two three four", "B"], &["a", "S1.r1.c2", "—"], &["b", "—", "—"], &["a very long row label", "—", "—"]]);
        let found = sizes(big.clone());
        assert_eq!(found.len(), 3, "{found:?}");
        let d = details(&found);
        assert!(d.contains("3 列資料") && d.contains("3 欄") && d.contains("欄名第 2 欄") && d.contains("第 3 列第 1 欄"), "{d}");
        assert!(found.iter().all(|f| f.card == "tab:a" && !f.note));
        let one = TableLimits { cell_words: 2, ..limits };
        let found = run(&RecordCard { cards: vec![complete()], ..Default::default() }, &[], &[], one);
        assert!(found.iter().any(|f| f.check == "oversize" && f.detail.contains("第 1 列第 2 欄")), "a resolved cell counts, not its reference: {found:?}");
        assert_eq!(sizes(Card { kind: "figure".into(), ..big }), [], "a figure's grid is data, not a table");
    }

    #[test]
    fn missing_field() {
        let found = only(vec![Card { label: "tab:a".into(), kind: "table".into(), ..Default::default() }], "missing_field");
        let d = details(&found);
        for name in ["問題", "圖表說明", "論述", "例外", "讀法", "測度名稱", "測度意義", "區間作法", "表本體"] {
            assert!(d.contains(name), "{name}: {d}");
        }
        assert!(found.iter().all(|f| f.card == "tab:a"));

        let mut c = complete();
        c.row_why[1] = " ".into();
        c.col_why.clear();
        c.grid[0][1] = "Score".into();
        c.claim = "The proxy model ranked cases better.".into();
        let d = details(&only(vec![c], "missing_field"));
        assert!(d.contains("列理由：第 2 列") && d.contains("欄理由：第 2 欄") && d.contains("測度名稱「AUROC」"), "{d}");
        assert_eq!(d.lines().count(), 3, "{d}");

        for (heading, row) in [("Δ AUROC", "Other"), ("AUROC", "Mean difference")] {
            let mut c = complete();
            c.grid[0][1] = heading.into();
            c.grid[2][0] = row.into();
            assert!(details(&only(vec![c.clone()], "missing_field")).contains("差值定義"), "{heading} {row}");
            c.measure.delta = "Proxy minus other.".into();
            assert_eq!(only(vec![c], "missing_field"), []);
        }
        assert_eq!(only(vec![Card { claim: "The auroc was higher.".into(), ..complete() }], "missing_field"), [], "any case");

        let flow = Card { label: "fig:f".into(), kind: "figure".into(), question: "q".into(), claim: "c".into(), reading: "r".into(), ..Default::default() };
        assert_eq!(only(vec![flow.clone()], "missing_field"), []);
        assert_eq!(only(vec![Card { reading: String::new(), ..flow.clone() }], "missing_field").len(), 1);
        let plotted = Card { grid: complete().grid, ..flow };
        assert!(details(&only(vec![plotted], "missing_field")).contains("例外"), "a figure with data needs every field");

        let rc = RecordCard { set_aside: vec![SetAside { source: "log.md#Extra".into(), why: String::new() }, SetAside { source: "log.md#Main".into(), why: "重複".into() }], ..Default::default() };
        let found = run(&rc, &[], &[], TableLimits::default());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].check == "missing_field" && found[0].card.is_empty() && found[0].detail.contains("log.md#Extra"));
    }

    #[test]
    fn typed_number() {
        let c = card(&[&["m 1", "v 2"], &["a 3", "0.812"], &["b", "\"4 sites\""], &["c", "S1.r1"], &["d", "about 5"]]);
        let found = only(vec![c], "typed_number");
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[0].detail.contains("第 1 列第 2 欄") && found[0].detail.contains("0.812") && found[0].card == "tab:a");
        let fine = card(&[&["m", "v"], &["a", "S1.r1.c2"], &["b", "\"3 sites\""], &["c", "—"], &["d", ""], &["e", "S2.r1.c3%1"]]);
        assert_eq!(only(vec![fine.clone()], "typed_number"), []);
        assert_eq!(only(vec![fine], "bad_ref"), []);
        let bad = card(&[&["m", "v"], &["a", "S9.r1.c1"], &["b", "higher"], &["c", "\"not there\""], &["d", "S1.r1.c2%1"]]);
        assert_eq!(only(vec![bad.clone()], "typed_number"), []);
        let found = only(vec![bad], "bad_ref");
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[0].detail.contains("找不到這一格"), "resolve_cell's own message: {}", found[0].detail);
    }

    #[test]
    fn lab_term() {
        let rc = RecordCard { terms: vec![Term { lab: "arm".into(), paper: "group".into(), ..Default::default() }, Term { lab: "arm (i)".into(), paper: "proxy-pretrained model".into(), ..Default::default() }, Term { lab: "代理組".into(), paper: "proxy group".into(), ..Default::default() }], ..Default::default() };
        let banned = words(&["ckpt", "Arm"]);
        assert_eq!(lab_words("No harm was done to the army or the forearm; arms differ.", &rc, &banned), Vec::<String>::new());
        assert_eq!(lab_words("The ARM-level result of Arm (I), not arm (ii).", &rc, &banned), ["arm", "arm (i)"]);
        assert_eq!(lab_words("arm (ii) and warm (i)", &rc, &banned), ["arm"]);
        assert_eq!(lab_words("This arm\n(i) and 在代理組中 the best_ckpt, ckpt.", &rc, &banned), ["arm", "arm (i)", "代理組", "ckpt"]);
        assert_eq!(lab_words("See~\\ref{tab:arm} and \\cite{arm2020}.\\label{fig:ckpt} % arm ckpt", &rc, &banned), Vec::<String>::new(), "labels and comments are not prose");
        assert_eq!(lab_words("85\\% of each arm", &rc, &banned), ["arm"], "an escaped percent sign starts no comment");

        let mut c = complete();
        c.question = "arm 之間誰好？".into();
        c.exceptions = "arm".into();
        c.reading = "arm".into();
        c.measure.meaning = "arm".into();
        c.row_why = words(&["arm", "arm"]);
        c.col_why = words(&["arm"]);
        let quiet = RecordCard { cards: vec![c.clone()], terms: rc.terms.clone(), ..Default::default() };
        assert_eq!(run(&quiet, &[], &banned, TableLimits::default()), [], "the Chinese fields for the author are not read");

        c.caption = "AUROC of each arm.".into();
        c.claim = "Each arm had an AUROC.".into();
        c.measure.interval = "95% CI per arm".into();
        c.grid[0][0] = "Arm".into();
        c.grid[1][0] = "arm (i)".into();
        let loud = RecordCard { cards: vec![c], entries: vec![Entry { kind: "method".into(), text: "The ckpt was fixed.".into(), sources: vec![], ..Default::default() }], terms: rc.terms.clone(), ..Default::default() };
        let found: Vec<Finding> = run(&loud, &[], &banned, TableLimits::default()).into_iter().filter(|f| f.check == "lab_term").collect();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].card == "tab:a" && found[0].detail.contains("圖表說明、論述、區間作法、欄名、列名") && found[0].detail.contains("group"), "{}", found[0].detail);
        assert!(found[1].detail.contains("列名用了") && found[1].detail.contains("arm (i)"), "{}", found[1].detail);
        assert!(found[2].card.is_empty() && found[2].detail.contains("共用條目第 1 則") && found[2].detail.contains("ckpt"), "{}", found[2].detail);

        // a quoted record cell is printed in the paper too
        let quoted = card(&[&["m", "v"], &["a", "\"3 sites\""]]);
        let rc = RecordCard { cards: vec![quoted], ..Default::default() };
        let found = run(&rc, &[], &words(&["sites"]), TableLimits::default());
        assert!(found.iter().any(|f| f.check == "lab_term" && f.detail.contains("儲存格")), "{found:?}");
    }

    #[test]
    fn unknown_number() {
        let mut c = complete();
        c.claim = "The proxy model had an AUROC of 0.812, against 0.999.".into();
        c.caption = "AUROC at 7 sites.".into();
        let rc = RecordCard { cards: vec![c], entries: vec![Entry { kind: "population".into(), text: "There were 3 sites and 41 readers.".into(), sources: vec![], ..Default::default() }], ..Default::default() };
        let found: Vec<Finding> = run(&rc, &[], &[], TableLimits::default()).into_iter().filter(|f| f.check == "unknown_number").collect();
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].detail.contains("圖表說明") && found[0].detail.ends_with('7'), "{}", found[0].detail);
        assert!(found[1].detail.contains("論述") && found[1].detail.ends_with("0.999"), "{}", found[1].detail);
        assert!(found[2].card.is_empty() && found[2].detail.ends_with("41"), "{}", found[2].detail);
        // an unescaped percent sign in a card's sentence hides nothing after it
        let rc = RecordCard { cards: vec![Card { claim: "AUROC 3% and 77.".into(), ..complete() }], ..Default::default() };
        assert!(details(&run(&rc, &[], &[], TableLimits::default())).ends_with("77"));

        let none: Vec<String> = vec![];
        for skipped in [
            "Table 2, Fig. 3, Figure~4b, Tables 5 and 6, Figs. 7--9, Section 3.2, Supplementary Table S8, Eq. (11) and §12.",
            "Shown before \\cite{smith5}, [12], [13, 14] and [15-17].",
            "See \\ref{tab:v6}, \\label{fig:r9}, \\eqref{eq:7} and \\cite[p.~31]{a}.",
            "\\includegraphics[width=0.8\\linewidth]{figures/auc_55.pdf}",
            "\\begin{table}[t]\\setlength{\\tabcolsep}{4pt}\\begin{tabular}{p{0.92\\linewidth}} \\cmidrule(lr){2-4} \\multicolumn{5}{c}{x} \\\\[2pt] \\end{tabular}\\end{table}",
            "\\vspace{3em} \\resizebox{0.9\\textwidth}{!}{x} \\renewcommand{\\arraystretch}{1.2}",
            "Kept % 123 in a comment",
            "From 1999 to 2024, F1, ResNet50, T2 and R^2 on $10^{3}$.",
            "\\pending{P1}{external AUC}",
        ] {
            assert_eq!(unknown_numbers(skipped, "10"), none, "{skipped}");
        }
        assert_eq!(unknown_numbers("Table 2 shows 41 of 57 cases [3].", ""), ["41", "57"]);
        assert_eq!(unknown_numbers("\\ref{tab:a} [0.61, 0.62] \\multirow{2}{*}[1ex]{0.63} \\end{table} 4", "0.4"), ["0.61", "0.62", "0.63", "4"], "a bracket after a command is prose");
        assert_eq!(unknown_numbers("\\caption{AUROC 0.61} and \\multicolumn{2}{c}{0.62} and \\pm0.63", ""), ["0.61", "0.62", "0.63"]);
        assert_eq!(unknown_numbers("In 2024.5, 2100 and 1,999 cases, 2000\\% more.", ""), ["2024.5", "2100", "1,999", "2000"]);
        assert_eq!(unknown_numbers("Age 64 [55, 72], IQR [21, 22].", "64"), ["55", "72", "21", "22"], "a list after a value is an interval");
        assert_eq!(unknown_numbers("5 mm, 3-fold, 88 and 88 again", ""), ["5", "3", "88"]);
    }

    #[test]
    fn number_normalisation() {
        let record = "| n | 1,234 | 0.80 | −0.05 | 85.3% | .5 | 007 |\nseed,100,200\nDenseNet121, p < 0.001, -0.120";
        let none: Vec<String> = vec![];
        for same in [
            "1234 and 1,234 and 1{,}234 and 1\\,234",
            "0.8 and 0.800 and .80",
            "-0.05, −0.05, $-0.05$, $-$0.05, a fall of 0.05",
            "85.3\\% and 85.30 %",
            "0.50 and 7 and 100 and 200",
            "DenseNet-121, $p<.001$, -0.12",
        ] {
            assert_eq!(unknown_numbers(same, record), none, "{same}");
        }
        assert_eq!(unknown_numbers("-0.8 and −85.3 and 0.801 and 12340", record), ["-0.8", "-85.3", "0.801", "12340"]);
        assert_eq!(unknown_numbers("0.05-0.8 and 0.05--0.8 and 0.05–0.8", record), none, "a range has no minus sign");
        assert_eq!(unknown_numbers("853", record), ["853"]);
    }

    #[test]
    fn ci_crosses() {
        let c = card(&[
            &["Model", "AUROC", "Δ AUROC", "Difference"],
            &["a", "\"0.55 [0.45, 0.65]\"", "\"0.02 [-0.01, 0.05]\"", "\"+0.10 [+0.02, +0.18]\""],
            &["b", "\"0.81 [0.79, 0.83]\"", "\"−0.03 [−0.06, 0.00]\"", "\"0.40 [0.30, 0.60]\""],
            &["Mean difference", "\"0.01 [-0.02, 0.04]\"", "—", "—"],
        ]);
        let text = "0.55 [0.45, 0.65] 0.02 [-0.01, 0.05] +0.10 [+0.02, +0.18] 0.81 [0.79, 0.83] −0.03 [−0.06, 0.00] 0.40 [0.30, 0.60] 0.01 [-0.02, 0.04]";
        let notes = |name: &str| {
            let rc = RecordCard { cards: vec![Card { measure: Measure { name: name.into(), ..Default::default() }, ..c.clone() }], ..Default::default() };
            let input = CheckInput { tables: &[], headings: &[], records_text: text, banned: &[], limits: TableLimits::default(), table_limit: None };
            check(&rc, &input).into_iter().filter(|f| f.check == "ci_crosses").collect::<Vec<_>>()
        };
        let found = notes("AUROC");
        assert!(found.iter().all(|f| f.note && f.card == "tab:a"));
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[0].detail.contains("第 1 列第 2 欄") && found[0].detail.contains("跨過 0.5"), "{}", found[0].detail);
        assert!(found[1].detail.contains("Δ AUROC") && found[1].detail.contains("跨過 0："), "{}", found[1].detail);
        assert!(found[3].detail.contains("Mean difference"), "{}", found[3].detail);
        assert_eq!(notes("auc").len(), 4);
        assert_eq!(notes("Dice").len(), 3, "0.5 means nothing for another measure");
    }

    #[test]
    fn uncovered_heading() {
        let headings = source_headings(&files());
        let entry = Entry { kind: "method".into(), text: "Three sites.".into(), sources: words(&["log.md#Main"]), ..Default::default() };
        let rc = RecordCard { entries: vec![entry], set_aside: vec![SetAside { source: "log.md#Extra".into(), why: "重複".into() }], ..Default::default() };
        let found = run(&rc, &headings, &[], TableLimits::default());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].check == "uncovered_heading" && found[0].card.is_empty() && found[0].detail.contains("log.md#Results"));
        assert_eq!(run(&RecordCard::default(), &headings, &[], TableLimits::default()).len(), 3, "one per heading");
    }

    #[test]
    fn sync_plan() {
        let float = |id: &str, kind: &str, label: &str| PlannedFloat { id: id.into(), kind: kind.into(), label: label.into(), title: "原標題".into(), tool: if kind == "table" { "table" } else { "image" }.into(), ..Default::default() };
        let mut items = vec![
            float("T1", "table", "tab:main"),
            float("T3", "table", "tab:old"),
            float("F1", "figure", "fig:cam"),
            float("T2", "table", "tab:lone"),
            PlannedFloat { author_requested: true, ..float("T4", "table", "tab:mine") },
            PlannedFloat { status: Status::Removed, ..float("T5", "table", "tab:gone") },
            float("F2", "figure", "fig:extra"),
        ];
        items[0].status = Status::Kept;
        let new = |label: &str, kind: &str, grid: &[&[&str]]| Card { label: label.into(), kind: kind.into(), caption: format!("Caption of {label}."), claim: "A claim.".into(), question: "問題？".into(), ..card(grid) };
        let rc = RecordCard {
            cards: vec![
                new("tab:main", "table", &[&["m", "v"]]),
                Card { replaces: words(&["tab:old", "tab:mine", "tab:gone", "tab:main"]), ..new("tab:a", "table", &[&["m", "v"]]) },
                Card { replaces: words(&["tab:old"]), ..new("tab:b", "table", &[&["m", "v"]]) },
                new("fig:cam", "figure", &[]),
                new("fig:roc", "figure", &[&["x", "y"]]),
                new("fig:flow", "figure", &[]),
            ],
            ..Default::default()
        };
        super::sync_plan(&mut items, &rc);
        let get = |items: &[PlannedFloat], label: &str| items.iter().find(|i| i.label == label).unwrap().clone();

        let main = get(&items, "tab:main");
        assert_eq!((main.id.as_str(), main.status, main.title.as_str()), ("T1", Status::Kept, "原標題"), "a card of its own: never replaced");
        assert_eq!((main.supports.as_str(), main.question.as_str(), main.caption.as_str()), ("A claim.", "問題？", "Caption of tab:main."));
        assert!(main.warnings.is_empty());

        let added: Vec<(String, String, String, String)> = items[7..].iter().map(|i| (i.id.clone(), i.label.clone(), i.tool.clone(), i.kind.clone())).collect();
        let want = [("T6", "tab:a", "table", "table"), ("T7", "tab:b", "table", "table"), ("F3", "fig:roc", "plot", "figure"), ("F4", "fig:flow", "flow", "figure")];
        assert_eq!(added, want.map(|(a, b, c, d)| (a.to_string(), b.to_string(), c.to_string(), d.to_string())));
        assert_eq!(get(&items, "tab:a").title, "Caption of tab:a.");
        assert_eq!(get(&items, "fig:cam").tool, "image", "the author's own image stays one");

        let old = get(&items, "tab:old");
        assert_eq!(old.status, Status::Removed);
        assert_eq!(old.warnings.len(), 1);
        assert!(old.warnings[0].contains("tab:a、tab:b"), "{}", old.warnings[0]);
        let mine = get(&items, "tab:mine");
        assert!(mine.kept() && mine.warnings.len() == 1 && mine.warnings[0].contains("tab:a"));
        assert!(get(&items, "tab:gone").warnings.is_empty(), "the author had removed it already");
        let lone = get(&items, "tab:lone");
        assert!(lone.status == Status::Removed && lone.warnings.len() == 1, "no card of its own: the cards' tables are the tables");
        assert!(get(&items, "fig:extra").warnings.is_empty());

        let once = items.clone();
        super::sync_plan(&mut items, &rc);
        assert_eq!(items, once, "a second run changes nothing");

        // the cards changed: what an earlier run removed comes back, what the author removed does not
        let mut later = rc.clone();
        later.cards[1].replaces.clear();
        later.cards[2].replaces.clear();
        super::sync_plan(&mut items, &later);
        let old = get(&items, "tab:old");
        assert!(old.status == Status::Removed && old.warnings.len() == 1 && old.warnings[0].contains("沒有對應"), "{:?}", old.warnings);
        assert_eq!(get(&items, "tab:gone").status, Status::Removed);
        assert_eq!(items.len(), once.len());

        // figures alone in the cards: the planned tables are all there is, so they stay; so does one the author asked for
        let figures = RecordCard { cards: vec![new("fig:flow", "figure", &[])], ..Default::default() };
        super::sync_plan(&mut items, &figures);
        assert!(get(&items, "tab:lone").kept() && get(&items, "tab:old").kept());
        super::sync_plan(&mut items, &rc);
        assert!(get(&items, "tab:mine").kept() && get(&items, "tab:lone").status == Status::Removed);
        items.push(PlannedFloat { status: Status::Kept, ..float("T9", "table", "tab:held") });
        super::sync_plan(&mut items, &rc);
        assert!(get(&items, "tab:held").kept(), "the author kept it");
    }

    #[test]
    fn a_wide_table_gives_up_repeated_words_full_measures_and_half_empty_columns() {
        let row = |x: &[&str]| words(x);
        let grid = vec![
            row(&["Finding and model", "Positive predictive value", "Alerts per 1,000 images", "P value", "Frozen threshold"]),
            row(&["Glow, model A", "0.8", "120", "0.02", "0.11"]),
            row(&["Glow, ImageNet model", "0.7", "130", "—", "0.12"]),
            row(&["Hum, model A", "0.6", "140", "0.2 [0.1, 0.3]", "0.13"]),
            row(&["Hum, ImageNet model", "0.5", "150", "—", "0.14"]),
        ];
        let (short, said) = abbreviated(grid.clone());
        assert_eq!(short[0][1..3], ["PPV", "Alerts"]);
        assert_eq!(said, ["PPV, positive predictive value.", "Alerts per 1,000 images."]);
        let (left, moved) = sparse_to_notes(short);
        assert_eq!(left[0], ["Finding and model", "PPV", "Alerts"]);
        assert_eq!(moved[0], "P value: 0.02 for glow, model A; 0.2 [0.1, 0.3] for hum, model A.".replace("[0.1, 0.3]", "(0.1 to 0.3)"));
        assert!(moved[1].starts_with("Frozen threshold: 0.11 for glow, model A;"), "{moved:?}");
        let g = grouped(left);
        assert_eq!(g.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["Finding and model", "Glow", "Model A", "ImageNet model", "Hum", "Model A", "ImageNet model"]);
        assert!(is_group_row(&g[1]) && g[2][1] == "0.8");
        // one kind of row only: nothing to group
        assert_eq!(grouped(grid[..3].to_vec()), grid[..3].to_vec());
    }

    #[test]
    fn group_rows_are_not_data_rows() {
        let mut c = complete();
        c.grid.insert(1, words(&["First setting", ""]));
        c.row_why.insert(0, String::new());
        assert_eq!(run(&RecordCard { cards: vec![c.clone()], ..Default::default() }, &[], &[], TableLimits { rows: 2, cols: 7, cell_words: 1 }).iter().filter(|f| f.check != "oversize").count(), 0);
        let found = only(vec![c.clone()], "oversize");
        assert_eq!(found, [], "two data rows");
        let t = source_tables(&files());
        assert_eq!(resolve(&c, &t, "").unwrap()[1], ["First setting", ""], "not turned into a dash");
        c.row_why[1].clear();
        assert!(details(&only(vec![c], "missing_field")).contains("列理由：第 2 列"));
    }

    #[test]
    fn footnotes_and_headings_agree_and_hold_record_numbers() {
        assert_eq!(heading_note(" PPV^12 "), ("PPV", Some(12)));
        assert_eq!(heading_note("$R^2$"), ("$R^2$", None));
        let mut c = complete();
        c.grid[0][1] = "AUROC^1".into();
        c.notes = words(&["Intervals at 3 sites."]);
        assert_eq!(run(&RecordCard { cards: vec![c.clone()], ..Default::default() }, &[], &[], TableLimits::default()), []);
        c.grid[0][1] = "AUROC^2".into();
        c.notes = words(&["Seen in 41 readers."]);
        let found = only(vec![c.clone()], "bad_note");
        assert!(found.len() == 2 && found[0].detail.contains("第 2 條") && found[1].detail.contains("沒有任何欄名"), "{found:?}");
        assert!(details(&only(vec![c.clone()], "unknown_number")).contains("註腳"));
        let block = writer_block(&RecordCard { cards: vec![c], ..Default::default() }, &source_tables(&files()), "");
        assert!(block.contains("| Model | AUROC |") && block.contains("Table note: Seen in 41 readers."), "{block}");
    }

    #[test]
    fn common_columns_and_counts_need_no_reason() {
        let mut c = complete();
        c.col_why.clear();
        for (heading, cells, needed) in [("AUROC^1", ["0.8", "0.7"], false), ("p value", ["0.01", "—"], false), ("Alerts", ["1,200", "7"], false), ("Calibration slope", ["0.8", "0.7"], true)] {
            c.grid = vec![words(&["Model", heading]), words(&["a", cells[0]]), words(&["b", cells[1]])];
            let mut out = vec![];
            check_fields(&c, &c.grid, &mut out);
            assert_eq!(out.iter().any(|f| f.detail.contains("欄理由")), needed, "{heading} {out:?}");
        }
    }

    #[test]
    fn preserves_confirmed_grid_identity() {
        // every value of a confirmed card stays at its own row and column, equal or pending ones too
        let text = "## Main\n\n| model | AUROC | cases |\n|---|---|---|\n| m1 | 0.9012 | 999 |\n| m2 | 0.9012 | 7 |\n";
        let t = source_tables(&[("log.md".into(), text.into())]);
        let c = card(&[
            &["Model", "AUROC", "Cases"],
            &["First setting", "", ""],
            &["Zorp proxy", "S1.r1.c2", "S1.r1.c3"],
            &["Other", "S1.r2.c2", "—"],
            &["Second setting", "", ""],
            &["Zorp proxy", "S1.r2.c2%1", "S1.r2.c3"],
        ]);
        let name = Term { lab: "zorp proxy".into(), paper: "open zorp model".into(), short: "zorp model".into(), plain: true, ..Default::default() };
        let mut rc = RecordCard { cards: vec![c.clone()], terms: vec![name], confirmed: true, ..Default::default() };
        assert_eq!(fill_grids(&mut rc, &t, text), []);
        let want = |label: &str| {
            [
                vec!["Model", "AUROC", "Cases"],
                vec!["First setting", "", ""],
                vec![label, "0.9012", "999"],
                vec!["Other", "0.9012", "—"],
                vec!["Second setting", "", ""],
                vec![label, "90.1%", "7"],
            ]
            .map(|r| words(&r))
            .to_vec()
        };
        assert_eq!(rc.grids["tab:a"], want("Zorp proxy"));
        let shown = crate::draft::names::renamed(&rc);
        assert_eq!(shown.grids["tab:a"], want("Open zorp model"), "labels are renamed, values are not");
        assert_eq!(crate::draft::names::short_table(&shown, &shown.grids["tab:a"]).0, want("Zorp model"));
        assert_eq!((&rc.cards[0], rc.confirmed), (&c, true), "printing changes nothing the author confirmed");
    }

    #[test]
    fn preserves_last_measure() {
        let grid = |rows: &[&[&str]]| rows.iter().map(|r| words(r)).collect::<Vec<_>>();
        // a table of row labels alone says nothing: when every measure is half empty, all stay
        for g in [
            grid(&[&["Model", "P value", "Frozen threshold"], &["a", "0.02", "0.1"], &["b", "—", "0.2"]]),
            grid(&[&["Model", "P value"], &["a", "—"], &["b", "—"]]),
        ] {
            assert_eq!(sparse_to_notes(g.clone()), (g, vec![]));
        }
        let (left, moved) = sparse_to_notes(grid(&[&["Model", "AUROC", "P value"], &["a", "0.8", "0.02"], &["b", "0.7", "—"]]));
        assert_eq!(left, grid(&[&["Model", "AUROC"], &["a", "0.8"], &["b", "0.7"]]));
        assert_eq!(moved, ["P value: 0.02 for a."]);
    }

    #[test]
    fn preserves_note_marks_for_relettering() {
        // the footnote letters are given to the marks still on the headings: each must stay on its own
        let grid = [["Model", "Positive predictive value^1", "Alerts per 1,000 images^2", "P value^3", "AUROC^4"], ["a", "0.8", "120", "0.02", "0.9"], ["b", "0.7", "130", "—", "0.8"]].map(|r| words(&r)).to_vec();
        let (short, _) = abbreviated(grid);
        assert_eq!(short[0], ["Model", "PPV^1", "Alerts^2", "P value^3", "AUROC^4"]);
        let (left, moved) = sparse_to_notes(short);
        assert_eq!(left[0], ["Model", "PPV^1", "Alerts^2", "AUROC^4"]);
        assert_eq!(moved, ["P value: 0.02 for a."], "a moved column takes no mark into its sentence");
    }

    #[test]
    fn preserves_accepted_fact_paragraph_targets() {
        let e = Entry { kind: "finding".into(), text: "A zorp proxy glowed.".into(), paras: vec!["p4".into()], ..Default::default() };
        let name = Term { lab: "zorp proxy".into(), paper: "open zorp".into(), plain: true, ..Default::default() };
        let rc = RecordCard { entries: vec![e.clone()], terms: vec![name], ..Default::default() };
        let back: RecordCard = serde_json::from_str(&serde_json::to_string(&rc).unwrap()).unwrap();
        assert_eq!(back.entries, [e]);
        let shown = crate::draft::names::renamed(&back);
        assert_eq!((shown.entries[0].text.as_str(), shown.entries[0].paras.as_slice()), ("An open zorp glowed.", ["p4".to_string()].as_slice()));
        assert!(!serde_json::to_string(&Entry::default()).unwrap().contains("paras"), "an entry nobody placed stays as it was");
    }
}
