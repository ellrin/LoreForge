//! 表格合規: what a confirmed card's table must keep when it is made to fit the page. This module
//! holds the data and the judgements that need neither TeX nor a model; measuring and model calls
//! belong to the server.
//!
//! All coordinates are zero-based. All text here is plain, as the record confirmed it (its own math
//! included): TeX escaping, note letters and spans are applied once, by [`crate::table_layout`].
//! The ids join as `Candidate.id` <- `RenderCandidate.candidate_id`, and `RenderCandidate.id` <-
//! `MeasuredLayout.id`, `TableDecision.chosen`. No layout value is ever read out of an id.

use crate::draft::claims::{MethodSource, ReportedMethod};
use crate::draft::card::{abbreviated, grouped, heading_note, holds_interval, is_blank, is_contrast, is_group_row, is_inferential, is_threshold, mid_sentence, percent_column, printed_value, sparse_columns, Card, Measure, RecordCard, TableLimits};
use crate::draft::names;
use crate::draft::pending::PLACEHOLDER_NUM;
use crate::draft::session::content_hash;
use crate::table_layout::visible_len;
use crate::textable::TexTable;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub type SourceId = String;
/// What a candidate holds (content only); unique and reproducible within its batch.
pub type CandidateId = String;
/// One actual layout: table, content, type size, column spacing and environment; unique and reproducible.
pub type RenderId = String;
pub type NoteId = usize;

/// Zero-based (block, row, column) in [`Candidate::blocks`].
pub type NoteAnchor = (usize, usize, usize);

// Under 8 pt a table body is not comfortably read, whatever a journal would allow.
pub const BODY_FLOOR_PT: f64 = 8.0;
// Notes are read a line at a time, 7 pt still is; under it they are not.
pub const NOTE_FLOOR_PT: f64 = 7.0;
// With nothing stated or measured, a table starts a step under the running text.
pub const DEFAULT_BODY_PT: f64 = 9.0;
// Notes start a step under the body, above their floor, so they can still give way.
pub const DEFAULT_NOTE_PT: f64 = 8.0;

/// What a journal says of its tables; only what its instructions state is filled in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableTypeRules {
    pub body_min_pt: Option<f64>,
    pub body_preferred_pt: Option<f64>,
    pub body_max_pt: Option<f64>,
    pub note_min_pt: Option<f64>,
    pub note_preferred_pt: Option<f64>,
    pub note_max_pt: Option<f64>,
    pub allow_rotation: Option<bool>,
    pub source: Option<String>,
}

/// The sizes the journal's class itself sets, as measured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ClassTableSizes {
    pub body_pt: Option<f64>,
    pub note_pt: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TypeRange {
    pub min_pt: f64,
    pub preferred_pt: f64,
    pub max_pt: f64,
}

/// The sizes a paper's tables may be set in; body and notes are judged apart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TableTypePolicy {
    pub body: TypeRange,
    pub note: TypeRange,
    pub allow_rotation: bool,
    /// The journal states the note size; it was not derived from the body.
    // Told apart by its value, a stated size that equals the derived one shrank with the body.
    #[serde(default)]
    pub note_preferred_explicit: bool,
}

/// One part's range: the journal's words first, then the class as measured, then the usual size.
fn type_range(part: &str, journal: [Option<f64>; 3], class: Option<f64>, floor: f64, usual: f64) -> Result<TypeRange, String> {
    let [min, preferred, max] = journal;
    let bad = |why: String| Err(format!("表格字級設定有衝突（{part}）：{why}。請改期刊範本的 [table_type]"));
    if let Some(v) = [min, preferred, max, class].into_iter().flatten().find(|v| !v.is_finite() || *v <= 0.0) {
        return bad(format!("{v} 不是有效的字級"));
    }
    if let (Some(min), Some(max)) = (min, max) {
        if min > max {
            return bad(format!("下限 {min} pt 比上限 {max} pt 大"));
        }
    }
    let min_pt = min.map_or(floor, |m| m.max(floor));
    let wanted = preferred.or(class).unwrap_or(usual);
    let max_pt = match max {
        // a journal that asks for less than can be read is not followed silently
        Some(m) if m < min_pt => return bad(format!("上限 {m} pt 低於可讀的下限 {min_pt} pt")),
        Some(m) => m,
        None => wanted.max(min_pt),
    };
    Ok(TypeRange { min_pt, preferred_pt: wanted.clamp(min_pt, max_pt), max_pt })
}

/// The type sizes and rotation a paper's tables are held to.
pub fn resolve_table_type(rules: &TableTypeRules, class: ClassTableSizes) -> Result<TableTypePolicy, String> {
    let mut body = type_range("表身", [rules.body_min_pt, rules.body_preferred_pt, rules.body_max_pt], class.body_pt, BODY_FLOOR_PT, DEFAULT_BODY_PT)?;
    // Notes as large as the body read as running text: a step under it, whatever size the class sets.
    // A journal that states a note size is followed, also where that is the body's own.
    let journal = [rules.note_min_pt, rules.note_preferred_pt, rules.note_max_pt];
    if let (Some(min), None) = (rules.note_min_pt, rules.note_preferred_pt) {
        // its floor leaves no step under the body: the body grows where it may
        if min + 0.5 > body.preferred_pt {
            body.preferred_pt = (min + 1.0).clamp(body.preferred_pt, body.max_pt.max(body.preferred_pt));
        }
    }
    let under = (((body.preferred_pt - 1.0) * 2.0 + 1e-9).floor() / 2.0).max(NOTE_FLOOR_PT);
    let note = type_range("表註", journal, None, NOTE_FLOOR_PT, under)?;
    Ok(TableTypePolicy { body, note, allow_rotation: rules.allow_rotation.unwrap_or(true), note_preferred_explicit: rules.note_preferred_pt.is_some() })
}

/// One data cell of a confirmed card and where it stands in the card's own grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCell {
    pub id: SourceId,
    pub group: Option<String>,
    pub row: String,
    pub column: String,
    pub raw: String,
    pub displayed: String,
    pub pending: bool,
}

/// A card's table as it stood when its printing began; never changed afterwards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableSnapshot {
    pub label: String,
    pub caption: String,
    /// The renamed card as it prints: its headings and row labels carry the name sheet's short names,
    /// each pointing with `^=n` at the full name added to its notes; a heading keeps its own `^n`.
    pub card: Card,
    /// The renamed card's resolved grid with the full names: what proposals count in.
    pub grid: Vec<Vec<String>>,
    pub cells: Vec<SourceCell>,
    pub limits: TableLimits,
    pub type_policy: TableTypePolicy,
    /// Covers `limits` and `type_policy` too: a changed setting must not reuse an earlier decision.
    pub source_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Variant {
    Original,
    Compact,
    Abbreviated,
    Stacked,
    Model,
}

/// Where a source value ends up in a candidate: a cell of [`Candidate::blocks`], or the
/// zero-based `entry` of the note whose [`TableNote::id`] is `note` (an id, not a position).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destination {
    Body { block: usize, row: usize, column: usize },
    Note { note: NoteId, entry: usize },
    /// Said in the running text: `values[value]` of the [`NoteFact`] `fact`, which needs its proof.
    // A value that left the note without a proof that the text states it is a value lost.
    Text { fact: FactId, value: usize },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub source: SourceId,
    pub destination: Destination,
}

/// One way to print a snapshot: its blocks, its footnotes and where every source value went.
/// Headings carry no `^n`: that relation is in [`TableNote::anchors`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub id: CandidateId,
    pub variant: Variant,
    pub blocks: Vec<Vec<Vec<String>>>,
    pub notes: Vec<TableNote>,
    pub placements: Vec<Placement>,
    /// The caption to print in place of the card's, in the card's own plain text; the card keeps its own.
    // A unit or level no heading can take was one more note under every such table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

/// A value moved out of the body, kept as data so that it is checked without reading prose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteEntry {
    pub source: SourceId,
    pub group: Option<String>,
    pub row: String,
    pub column: String,
    pub value: String,
}

/// `id` counts from 1, may skip, and never changes: a card's `^n` is note `n`, a new note takes the
/// largest id plus one. A plain explanation has `text` only; a moved column has its measure name or
/// explanation in `text` and every value in `entries`, never repeated in `text`.
///
/// `anchors` are the places it explains, in every block they stand in. Empty: a general note, about
/// the whole table, with no letter, printed once after the last block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableNote {
    pub id: NoteId,
    pub text: String,
    pub anchors: Vec<NoteAnchor>,
    pub entries: Vec<NoteEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Violation {
    pub code: String,
    pub row: Option<usize>,
    pub column: Option<usize>,
    pub actual: f64,
    pub limit: f64,
    pub detail: String,
}

/// `triggers` start compaction; only `failures` make a candidate unacceptable.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ComplianceReport {
    pub triggers: Vec<Violation>,
    pub failures: Vec<Violation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderCandidate {
    pub id: RenderId,
    pub candidate_id: CandidateId,
    pub label: String,
    pub table: TexTable,
    pub packages: Vec<String>,
    pub font_pt: f64,
    pub colsep_pt: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasuredLayout {
    pub id: RenderId,
    pub width_pt: f64,
    pub available_pt: f64,
    pub height_pt: f64,
    pub available_height_pt: f64,
    pub body_pt: f64,
    pub note_pt: Option<f64>,
    /// Lines the notes print on the page, None without notes; the estimate from characters is only for before this.
    #[serde(default)]
    pub note_lines: Option<usize>,
    pub one_line: bool,
    pub upright: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionStatus {
    Passed,
    Rotated,
    Unplaceable,
    Unverified,
    InvalidData,
}

/// The one result that puts a table into the paper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableDecision {
    pub label: String,
    pub source_hash: String,
    pub type_policy: TableTypePolicy,
    pub status: DecisionStatus,
    pub chosen: Option<RenderId>,
    pub latex: Option<String>,
    pub packages: Vec<String>,
    pub report: ComplianceReport,
    pub measurements: Vec<MeasuredLayout>,
    pub warnings: Vec<String>,
}

/// All a model may ask for: names, groups, moves and splits. It carries no value and no LaTeX.
///
/// Every index counts from zero in the snapshot's grid as it came (row 0 the headings, column 0 the
/// row labels); all are resolved there first and applied together, so a move or an inserted group
/// never shifts what a later index means.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableProposal {
    /// `index` is a grid column, 0 allowed.
    pub headings: Vec<LabelChange>,
    /// `index` is a grid row, at least 1.
    pub rows: Vec<LabelChange>,
    pub groups: Vec<GroupChange>,
    /// Measure columns of the grid, at least 1.
    pub move_columns: Vec<usize>,
    /// The measure columns of each block, the first column left out (every block gets it). Empty: one
    /// block with every column not moved. Else each column not moved stands exactly once, in order.
    pub blocks: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelChange {
    pub index: usize,
    pub short: String,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupChange {
    /// Grid rows, both ends included.
    pub first_row: usize,
    pub last_row: usize,
    pub label: String,
}

/// The confirmed card of `label` as printing starts from it. Names are replaced here, once, and
/// nowhere later.
pub fn snapshot(rc: &RecordCard, label: &str, limits: TableLimits, type_policy: TableTypePolicy) -> Result<TableSnapshot, String> {
    if !rc.confirmed {
        return Err(format!("{label}：公版紀錄還沒確認，先按確認"));
    }
    let rc = names::renamed(rc);
    let card = rc.card(label).filter(|c| c.kind != "figure").ok_or_else(|| format!("{label}：公版紀錄裡沒有這張表的卡片"))?;
    let grid = rc.grids.get(label).filter(|g| g.len() > 1 && g[0].len() > 1).ok_or_else(|| format!("{label}：這張卡片沒有表格資料，回公版紀錄重填"))?.clone();
    let width = grid[0].len();
    if grid.len() != card.grid.len() || grid.iter().chain(&card.grid).any(|r| r.len() != width) {
        return Err(format!("{label}：表格各列的欄數和卡片不一致，回公版紀錄重填"));
    }
    let shown = shown_card(&rc, card);
    let has_formats = formats(&shown.measure, &grid);
    let mut cells = vec![];
    let mut group: Option<String> = None;
    for (r, row) in grid.iter().enumerate().skip(1) {
        if is_group_row(row) {
            group = Some(row[0].trim().to_string());
            continue;
        }
        for c in 1..width {
            let raw = row[c].clone();
            cells.push(SourceCell {
                // place and reference: two equal values are still two cells
                id: format!("{label}#r{r}c{c}={}", card.grid[r][c].trim()),
                group: group.clone(),
                row: row[0].trim().to_string(),
                column: heading_note(&grid[0][c]).0.to_string(),
                displayed: if has_formats { printed_value(&raw, false, false) } else { raw.clone() },
                pending: is_pending(&raw),
                raw,
            });
        }
    }
    if cells.is_empty() {
        return Err(format!("{label}：這張表沒有任何資料列"));
    }
    // the settings are part of it: a changed limit or type size must not reuse an earlier decision
    let plain: Vec<_> = rc.terms.iter().filter(|t| t.plain).collect();
    let text = serde_json::to_string(&(label, &grid, &shown, plain, limits, type_policy)).map_err(|e| e.to_string())?;
    Ok(TableSnapshot { label: label.to_string(), caption: shown.caption.clone(), card: shown, grid, cells, limits, type_policy, source_hash: content_hash(text.as_bytes()) })
}

/// Marks a definition of the name sheet on a label of [`TableSnapshot::card`]: `^=n` is note `n`.
/// Not `^n`, which a card writes itself and a row label may hold as a power.
const DEFINED: &str = "=";

/// The renamed card as it prints: the name sheet's short headings and row labels, each pointing at
/// the sentence that gives its full name, added to the notes.
// A short name nothing explains is a new name to the reader.
fn shown_card(rc: &RecordCard, card: &Card) -> Card {
    let mut out = card.clone();
    let mut defined: Vec<(String, NoteId)> = vec![];
    let used = |n: usize| card.notes.get(n.wrapping_sub(1)).is_some_and(|t| !t.trim().is_empty());
    for r in 0..out.grid.len() {
        for c in 0..out.grid[r].len() {
            if r > 0 && c > 0 {
                continue;
            }
            // only a heading points at the card's own notes
            let (mut label, mut own) = (out.grid[r][c].trim().to_string(), vec![]);
            while r == 0 {
                let (name, Some(n)) = heading_note(&label) else { break };
                if used(n) {
                    own.insert(0, n);
                }
                label = name.to_string();
            }
            let (short, said) = names::short_table(rc, &[vec![label.clone()]]);
            let mut text = short.into_iter().flatten().next().unwrap_or(label);
            for n in own {
                text += &format!("^{n}");
            }
            for line in said {
                // "Name, name." explains nothing
                if says_nothing(&line) {
                    continue;
                }
                let id = match defined.iter().find(|(l, _)| l.eq_ignore_ascii_case(&line)) {
                    Some((_, id)) => *id,
                    None => {
                        out.notes.push(line.clone());
                        defined.push((line, out.notes.len()));
                        out.notes.len()
                    }
                };
                text += &format!("^{DEFINED}{id}");
            }
            out.grid[r][c] = text;
        }
    }
    out
}

/// `Name, name.`, or the same words in another grammar (`Test set, set of tests.`): an automatic
/// definition that would take a letter to say nothing.
fn says_nothing(line: &str) -> bool {
    let line = line.trim_end_matches('.');
    line.match_indices(", ").any(|(at, _)| {
        let words = |s: &str| s.replace(['Δ', '∆'], "delta ").split(|c: char| !c.is_alphanumeric() && c != '-').map(str::to_lowercase).filter(|w| !w.is_empty() && !["a", "an", "the"].contains(&w.as_str())).collect::<Vec<_>>();
        let (a, b) = (words(&line[..at]), words(&line[at + 2..]));
        // `a to b` turned round is another thing, so those keep their order
        let turns = |w: &[String]| w.iter().any(|w| ["to", "vs", "versus", "minus", "over", "per", "from"].contains(&w.as_str()));
        if turns(&a) || turns(&b) {
            return a == b;
        }
        let bag = |w: Vec<String>| {
            let one = |w: String| w.strip_suffix('s').filter(|x| x.len() > 2 && !x.ends_with('s')).map(str::to_string).unwrap_or(w);
            let mut w: Vec<String> = w.into_iter().filter(|w| w != "of" && w != "for").map(one).collect();
            w.sort();
            w
        };
        bag(a) == bag(b)
    })
}

/// A label of [`TableSnapshot::card`] as (text, the card's own notes, definitions). `heading`: only a
/// heading holds `^n` marks of the card.
fn marks(label: &str, heading: bool) -> (String, Vec<NoteId>, Vec<NoteId>) {
    let (mut text, mut own, mut defined) = (label.trim().to_string(), vec![], vec![]);
    while let Some((name, mark)) = text.rsplit_once('^') {
        let number = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<usize>().ok()).flatten();
        if let Some(n) = mark.strip_prefix(DEFINED).and_then(number) {
            defined.insert(0, n);
        } else if let Some(n) = number(mark).filter(|_| heading && !name.trim().is_empty()) {
            own.insert(0, n);
        } else {
            break;
        }
        text = name.trim_end().to_string();
    }
    (text, own, defined)
}

/// The value is the placeholder of a result still to come, and no other number.
fn is_pending(value: &str) -> bool {
    let numbers = numbers_in(value);
    !numbers.is_empty() && numbers.iter().all(|n| n == PLACEHOLDER_NUM)
}

fn numbers_in(text: &str) -> Vec<String> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+(?:[.,][0-9]+)*").expect("pattern"));
    NUMBER.find_iter(text).map(|m| m.as_str().to_string()).collect()
}

/// A column of its own for an estimate's interval.
fn is_interval_heading(heading: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:[0-9]{2}\s*%\s*)?(?:ci|cri|confidence interval|credible interval|interval|iqr|range)\b").expect("pattern"));
    RE.is_match(heading)
}

/// Whether the column of the grid gives intervals, in its cells or as a column of its own.
fn column_has_intervals(grid: &[Vec<String>], c: usize) -> bool {
    let mut cells = grid.iter().skip(1).filter(|r| !is_group_row(r)).filter_map(|r| r.get(c)).map(|s| s.trim()).filter(|s| !s.is_empty() && *s != "—");
    if grid.first().and_then(|h| h.get(c)).is_some_and(|h| is_interval_heading(h)) {
        cells.next().is_some()
    } else {
        cells.any(holds_interval)
    }
}

pub fn has_intervals(grid: &[Vec<String>]) -> bool {
    (1..grid.first().map_or(0, Vec::len)).any(|c| column_has_intervals(grid, c))
}

/// Whether the values are printed the program's one way ([`printed_value`]).
fn formats(measure: &Measure, grid: &[Vec<String>]) -> bool {
    !measure.interval.trim().is_empty() || has_intervals(grid)
}

// ---- an estimate and its interval in one cell ----

/// The levels a text writes as a percentage.
fn percents(text: &str) -> BTreeSet<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b([0-9]{2}(?:\.[0-9]+)?)\s*(?:%|-?\s*percent\b)").expect("pattern"));
    RE.captures_iter(text).map(|m| m[1].to_string()).collect()
}

/// The levels a heading gives an interval; `at 90% sensitivity` gives none.
fn heading_levels(heading: &str) -> BTreeSet<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b([0-9]{2}(?:\.[0-9]+)?)\s*(?:%|percent\b)\s*(?:confidence\b|credible\b|CIs?\b|CrIs?\b|intervals?\b)").expect("pattern"));
    RE.captures_iter(heading).map(|m| m[1].to_string()).collect()
}

fn is_credible(text: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bcredible\b|\bCrIs?\b").expect("pattern"));
    RE.is_match(text)
}

/// The estimate, lower and upper bound columns that print as one (`0.91 (0.88–0.93)`), and the bound
/// columns that could not be joined. Limits of agreement are no confidence bounds, and a level the
/// card's `interval` does not name keeps its own columns.
// Joined on a guess, a bound reads as another measure's interval or under another level.
fn interval_columns(grid: &[Vec<String>], interval: &str) -> (Vec<(usize, usize, usize)>, Vec<usize>) {
    static BOUND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?P<before>lower|upper)\s+)?(?P<pre>.*?)\s*(?:(?P<level>[0-9]{2}(?:\.[0-9]+)?)\s*%\s*)?\b(?P<kind>ci|cri|confidence|credible)\b(?:\s+interval)?\s*[,:]?\s*\(?(?P<side>low(?:er)?|high|upper|bound|limit)?(?:\s+(?:bound|limit))?\)?$").expect("pattern")
    });
    static COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:n|no\.?|#.*)$|\b(?:cases|counts?|patients|positives|negatives|total|number|alerts|scans|studies|events|participants|images)\b").expect("pattern"));
    let Some(head) = grid.first() else { return Default::default() };
    let names: Vec<&str> = head.iter().map(|h| heading_note(h).0.trim()).collect();
    let bound = |c: usize| {
        let m = BOUND.captures(names[c])?;
        let side = m.name("before").or(m.name("side"))?.as_str().to_lowercase();
        let low = match side.as_str() {
            "low" | "lower" => true,
            "high" | "upper" => false,
            _ => return None,
        };
        let level = m.name("level").map_or(String::new(), |x| x.as_str().to_string());
        Some((low, m["pre"].trim().to_lowercase(), level, m["kind"].to_lowercase().starts_with("cr")))
    };
    let rows: Vec<&Vec<String>> = grid.iter().skip(1).filter(|r| !is_group_row(r)).collect();
    let none = |r: &[String], c: usize| matches!(r[c].trim(), "" | "—" | "–" | "-");
    let number = |s: &str| s.trim().replace("\\%", "").replace(['%', ','], "").replace(['−', '–'], "-").parse::<f64>().ok();
    // every row's bounds lie around its value, and the value is no count
    let owns = |c: usize, low: usize, high: usize| {
        let mut seen = false;
        let around = rows.iter().all(|r| {
            let (e, l, h) = (none(r, c), none(r, low), none(r, high));
            if l != h {
                return false;
            }
            if l {
                return e || number(&r[c]).is_some();
            }
            seen = true;
            matches!((number(&r[low]), number(&r[c]), number(&r[high])), (Some(l), Some(e), Some(h)) if l <= e && e <= h)
        });
        let whole = |c: usize| rows.iter().filter(|r| !none(r, c)).all(|r| !r[c].contains('.'));
        let counted = COUNT.is_match(names[c]) && !names[c].to_lowercase().contains(" per ") || whole(c) && !(whole(low) && whole(high));
        around && seen && !counted
    };
    let stated = percents(interval);
    let (mut joined, mut used) = (vec![], BTreeSet::new());
    for low in 1..head.len() {
        let high = low + 1;
        let (Some(a), Some(b)) = (bound(low), (high < head.len()).then(|| bound(high)).flatten()) else { continue };
        if !a.0 || b.0 || (&a.1, &a.2, a.3) != (&b.1, &b.2, b.3) || !a.2.is_empty() && !stated.is_empty() && !stated.contains(&a.2) {
            continue;
        }
        let taken = |c: usize| joined.iter().any(|j: &(usize, usize, usize)| j.0 == c);
        let owners: Vec<usize> = if a.1.is_empty() {
            (1..low).filter(|&c| bound(c).is_none() && !taken(c) && !is_threshold(names[c]) && !is_inferential(names[c]) && owns(c, low, high)).collect()
        } else {
            (1..head.len()).filter(|&c| names[c].to_lowercase() == a.1 && !taken(c) && owns(c, low, high)).collect()
        };
        if let [estimate] = owners[..] {
            joined.push((estimate, low, high));
            used.extend([low, high]);
        }
    }
    let left = (1..head.len()).filter(|c| !used.contains(c) && bound(*c).is_some()).collect();
    (joined, left)
}

/// The one cell of row `r` for an estimate and its bounds; a pair that is missing leaves the estimate.
fn joined_value(row: &[String], (estimate, low, high): (usize, usize, usize), strip: bool) -> String {
    if matches!(row[low].trim(), "" | "—" | "–" | "-") {
        return printed_value(&row[estimate], strip, false);
    }
    printed_value(&format!("{} [{}, {}]", row[estimate].trim(), row[low].trim(), row[high].trim()), strip, false)
}

/// Whether the values of the joined columns all carry `%`, so that a note may carry it for them.
fn joined_percent(grid: &[Vec<String>], (estimate, low, high): (usize, usize, usize)) -> bool {
    let cells: Vec<&str> = grid.iter().skip(1).filter(|r| !is_group_row(r)).flat_map(|r| [estimate, low, high].map(|c| r[c].as_str())).collect();
    percent_column(&cells)
}

// ---- what calls for compaction, and what is unacceptable ----

// A longer heading widens its column past the values under it.
const HEADING: (usize, usize) = (18, 3);
// A longer row label pushes an upright table past the page width.
const ROW_LABEL: (usize, usize) = (24, 5);
// A group row spans the table: longer than this it alone is wider than the narrowest text block.
const GROUP_LABEL: (usize, usize) = (48, 8);
// A longer text cell wraps once the other columns have their width; the words are `cell_words`.
const TEXT_CELL_CHARS: usize = 30;
// A whole row of more characters than this does not stand on one line at 372 pt, and in proportion elsewhere.
const ROW_CHARS_AT: (f64, f64) = (96.0, 372.0);

/// A cell as the reader sees it: no formatting command and no footnote mark.
fn seen(cell: &str) -> String {
    static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:textsuperscript|tnote|footnotemark)(?:\{[^{}]*\}|\[[^\]]*\])?|\$\^(?:\{[^{}]*\}|.)\$").expect("pattern"));
    let cell = MARK.replace_all(cell, "");
    let (name, _, _) = marks(&cell, true);
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Numbers and their interval words only: `0.900 (0.800 to 0.950)`.
fn is_numeric_cell(cell: &str) -> bool {
    cell.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).all(|w| matches!(w, "to" | "CI"))
}

fn violation(code: &str, row: Option<usize>, column: Option<usize>, actual: usize, limit: usize, detail: String) -> Violation {
    Violation { code: code.to_string(), row, column, actual: actual as f64, limit: limit as f64, detail }
}

fn triggers_of(limits: TableLimits, block: usize, grid: &[Vec<String>], available_pt: f64, out: &mut Vec<Violation>) {
    let budget = (ROW_CHARS_AT.0 * available_pt / ROW_CHARS_AT.1).floor().max(0.0) as usize;
    let at = |r: usize, c: usize| format!("第 {} 段第 {r} 列第 {} 欄", block + 1, c + 1);
    let rows = grid.iter().skip(1).filter(|r| !is_group_row(r)).count();
    if rows > limits.rows {
        out.push(violation("rows", None, None, rows, limits.rows, format!("第 {} 段有 {rows} 列資料", block + 1)));
    }
    let cols = grid.iter().map(Vec::len).max().unwrap_or(0);
    if cols > limits.cols {
        out.push(violation("columns", None, None, cols, limits.cols, format!("第 {} 段有 {cols} 欄", block + 1)));
    }
    for (r, row) in grid.iter().enumerate() {
        let group = r > 0 && is_group_row(row);
        let mut total = 0;
        for (c, cell) in row.iter().enumerate() {
            let text = seen(cell);
            let (chars, words) = (visible_len(&text), text.split_whitespace().count());
            total += chars;
            let (code, limit) = if group && c == 0 {
                ("group_label", GROUP_LABEL)
            } else if group {
                continue;
            } else if r == 0 {
                ("heading", HEADING)
            } else if c == 0 {
                ("row_label", ROW_LABEL)
            } else if !is_numeric_cell(&text) {
                ("text_cell", (TEXT_CELL_CHARS, limits.cell_words))
            } else {
                continue;
            };
            if chars > limit.0 {
                out.push(violation(code, Some(r), Some(c), chars, limit.0, format!("{}有 {chars} 個字元：{text}", at(r, c))));
            } else if words > limit.1 {
                out.push(violation(code, Some(r), Some(c), words, limit.1, format!("{}有 {words} 個詞：{text}", at(r, c))));
            }
        }
        // a group row runs across the table and sizes no column
        if !group && total > budget {
            out.push(violation("row_length", Some(r), None, total, budget, format!("第 {} 段第 {r} 列共 {total} 個字元", block + 1)));
        }
    }
}

/// What in a candidate calls for compaction, and what makes it unacceptable. A long text only calls
/// for it: the measured layout and the source check decide.
pub fn inspect(source: &TableSnapshot, candidate: &Candidate, available_pt: f64) -> ComplianceReport {
    inspect_with(source, candidate, available_pt, &[], &[])
}

/// [`inspect`] for a candidate some of whose values are said in the running text.
pub fn inspect_with(source: &TableSnapshot, candidate: &Candidate, available_pt: f64, facts: &[NoteFact], coverage: &[NoteCoverage]) -> ComplianceReport {
    let mut report = ComplianceReport::default();
    for (b, grid) in candidate.blocks.iter().enumerate() {
        triggers_of(source.limits, b, grid, available_pt, &mut report.triggers);
        let width = grid.first().map_or(0, Vec::len);
        if width < 2 || grid.len() < 2 || grid.iter().any(|r| r.len() != width) {
            report.failures.push(violation("ragged_block", None, None, grid.len(), 2, format!("第 {} 段不是完整的表格", b + 1)));
        }
    }
    if candidate.blocks.is_empty() {
        report.failures.push(violation("ragged_block", None, None, 0, 1, "這個版本沒有表格".into()));
    }
    let pointed: BTreeSet<NoteId> = source
        .card
        .grid
        .iter()
        .enumerate()
        .flat_map(|(r, row)| row.iter().take(if r == 0 { usize::MAX } else { 1 }).map(move |label| marks(label, r == 0)))
        .flat_map(|(_, own, defined)| own.into_iter().chain(defined))
        .collect();
    for note in &candidate.notes {
        let cell = |&(b, r, c): &NoteAnchor| candidate.blocks.get(b).and_then(|g| g.get(r)).and_then(|row| row.get(c)).is_some();
        // a note with a target that no letter leads to cannot be read with its place
        let lost = note.anchors.is_empty() && (!note.entries.is_empty() || pointed.contains(&note.id));
        if lost || !note.anchors.iter().all(cell) {
            report.failures.push(violation("unanchored_note", None, None, note.anchors.len(), 1, format!("第 {} 條表註沒有對到表裡的位置", note.id)));
        }
    }
    if let Err(bad) = verify_sources_with(source, candidate, facts, coverage) {
        report.failures.extend(bad);
    }
    note_warnings(source, candidate, available_pt, &mut report.triggers);
    report
}

/// Notes a reader takes in at a glance; the printed lines are counted where they are measured.
pub const NOTE_BUDGET: usize = 3;
// Longer notes outweigh the table and bury what belongs in the text.
pub const NOTE_LINES: usize = 4;
/// More letters on one heading than this and the reader hunts instead of reads.
pub const HEADING_LETTERS: usize = 2;

/// Words that speak of an interval.
static INTERVAL_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bCIs?\b|\bCrIs?\b|\bintervals?\b|\bconfidence\b|\bcredible\b").expect("pattern"));

/// A spread that is no confidence interval.
fn is_spread(text: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bIQR\b|interquartile|\brange\b|standard deviation|\bSDs?\b").expect("pattern"));
    RE.is_match(text)
}

/// Faults of quality that never make a candidate unacceptable: nothing is dropped to meet them.
fn note_warnings(source: &TableSnapshot, candidate: &Candidate, available_pt: f64, out: &mut Vec<Violation>) {
    static CALCULATED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:mean|average|sum|product|minimum|maximum) of\b").expect("pattern"));
    static DERIVED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bco-?primary\b|\btail[- ]average\b|\bcomposite\b|\bworst[- ]group\b|\bbalanced score\b").expect("pattern"));
    if candidate.notes.len() > NOTE_BUDGET {
        out.push(violation("note_budget_exceeded", None, None, candidate.notes.len(), NOTE_BUDGET, format!("這張表有 {} 條表註", candidate.notes.len())));
    }
    // merging notes into one long paragraph meets no budget: the lines are counted too (measured later)
    let line = ((ROW_CHARS_AT.0 * available_pt / ROW_CHARS_AT.1).floor() as usize).max(1) + 12;
    let lines: usize = candidate.notes.iter().map(|n| (visible_len(&n.text) + n.entries.iter().map(|e| e.row.len() + e.value.len() + 3).sum::<usize>()).div_ceil(line)).sum();
    if lines > NOTE_LINES {
        out.push(violation("note_budget_exceeded", None, None, lines, NOTE_LINES, format!("表註約 {lines} 行")));
    }
    for (b, grid) in candidate.blocks.iter().enumerate() {
        for (c, heading) in grid.first().into_iter().flatten().enumerate() {
            let notes: Vec<&TableNote> = candidate.notes.iter().filter(|n| n.anchors.contains(&(b, 0, c))).collect();
            if notes.len() > HEADING_LETTERS {
                out.push(violation("heading_letters", Some(0), Some(c), notes.len(), HEADING_LETTERS, format!("欄名「{heading}」掛了 {} 個字母", notes.len())));
            }
            // a measure built from others means nothing until its calculation is printed
            if let Some(word) = DERIVED.find(heading).map(|m| m.as_str().to_lowercase()) {
                let told = |n: &TableNote| {
                    let t = n.text.to_lowercase();
                    // a metric folded into the heading is no part of the measure's name
                    let lower = heading.to_lowercase();
                    let unbracketed = lower.rsplit_once(" (").filter(|_| lower.ends_with(')')).map_or(lower.as_str(), |(rest, _)| rest);
                    let unfolded = unbracketed.rsplit_once(' ').filter(|(_, last)| METRICS.contains(last)).map_or(unbracketed, |(rest, _)| rest).to_string();
                    let defines = CALCULATED.is_match(&t) || [unbracketed.to_string(), lower, unfolded, word.clone()].iter().any(|w| t.starts_with(&format!("{w}, ")) || t.starts_with(&format!("{w} is ")));
                    defines && (n.anchors.contains(&(b, 0, c)) || n.anchors.is_empty() && t.contains(&word))
                };
                if !candidate.notes.iter().any(told) {
                    out.push(violation("missing_measure_definition", Some(0), Some(c), 0, 1, format!("「{heading}」沒有確認過的算法說明")));
                }
            }
        }
    }
    let width = source.grid.first().map_or(0, Vec::len);
    // an interval whose level is printed nowhere cannot be read; no level is ever assumed
    let joined = interval_columns(&source.grid, &source.card.measure.interval).0;
    let mut printed: BTreeSet<(usize, usize)> = BTreeSet::new();
    for p in &candidate.placements {
        let Destination::Body { block, column, .. } = p.destination else { continue };
        let Some(i) = source.cells.iter().position(|c| c.id == p.source).filter(|_| width > 1) else { continue };
        let k = 1 + i % (width - 1);
        if joined.iter().any(|j| j.0 == k) || column_has_intervals(&source.grid, k) {
            printed.insert((block, column));
        }
    }
    for (b, c) in printed {
        let heading = candidate.blocks.get(b).and_then(|g| g.first()).and_then(|h| h.get(c)).map_or("", String::as_str);
        let said: Vec<&str> = candidate.notes.iter().filter(|n| n.anchors.is_empty() || n.anchors.contains(&(b, 0, c))).map(|n| n.text.as_str()).chain([heading]).collect();
        let level = said.iter().any(|t| !percents(t).is_empty() && INTERVAL_WORD.is_match(t));
        if !level && !said.iter().any(|t| is_spread(t)) {
            out.push(violation("missing_interval_level", Some(0), Some(c), 0, 1, format!("「{heading}」的區間沒有寫出信心水準")));
        }
    }
    for c in interval_columns(&source.grid, &source.card.measure.interval).1.into_iter().filter(|&c| c < width) {
        out.push(violation("unjoined_interval", Some(0), Some(c), 1, 0, format!("「{}」沒能和估計值併成一格", heading_note(&source.grid[0][c]).0)));
    }
    let (body, note) = (source.type_policy.body.preferred_pt, source.type_policy.note.preferred_pt);
    if note + 0.01 >= body {
        out.push(Violation { code: "journal_requires_equal_note_size".into(), row: None, column: None, actual: note, limit: body, detail: format!("期刊規定表註 {note} pt，和表身 {body} pt 同級") });
    }
}

// ---- what may leave the notes for the running text ----

/// The same fact has the same id in every table that holds it.
pub type FactId = u32;

/// What a note is about (amend8's kinds (i) to (ix)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Interval,
    Name,
    Threshold,
    Inference,
    Abbreviation,
    Unit,
    Direction,
    Definition,
    Design,
    Values,
    #[default]
    Other,
}

impl NoteKind {
    /// Whether the running text may take it over.
    // A unit, a direction or a single seed read only in the text makes the table read wrongly.
    // A threshold is looked up, not read: told one by one in the text it buries the argument.
    pub fn may_leave(self) -> bool {
        matches!(self, NoteKind::Interval | NoteKind::Name | NoteKind::Inference | NoteKind::Definition)
    }
}

/// One value a paragraph has to state, with all that tells it from another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteValue {
    pub source: SourceId,
    pub raw: String,
    pub unit: String,
    pub group: Option<String>,
    pub row: String,
    pub measure: String,
    pub condition: String,
}

/// What a note says that the running text has to say before the note may go. Made from a candidate;
/// the confirmed card is never written to.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteFact {
    pub id: FactId,
    pub table_labels: Vec<String>,
    pub kind: NoteKind,
    /// `methods` or `results`.
    pub target_section: String,
    /// `statistics`, `models`, `evaluation` (what a measure is), `endpoint` or `results`.
    pub target_para: String,
    pub full_text: String,
    /// What stays at the table once the text has the rest; empty: nothing.
    pub short_text: String,
    pub source_ids: Vec<SourceId>,
    pub required_terms: Vec<String>,
    pub values: Vec<NoteValue>,
    // What a writer composes its own sentence from: copied note sentences read as a list in the paper.
    /// The name as printed, or the column of the values; empty for the intervals.
    #[serde(default)]
    pub subject: String,
    /// What the subject is, in full.
    #[serde(default)]
    pub identity: String,
    /// What it holds for (`rates`); a value's own condition is in `values`.
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub level: String,
    // Two settings of one model are two facts: merged, one table's values are told of the other.
    #[serde(default)]
    pub operating_point: String,
    // Words the short name shares with one long name only: the long name in the text then defines it.
    #[serde(default)]
    pub label_covered: bool,
    // A name the paper shares is introduced in the text first; one table's own label stays at it.
    #[serde(default)]
    pub shared: bool,
    // A general statement of another method must not cover the columns this note stands at.
    #[serde(default)]
    pub metrics: Vec<String>,
    // A general statement may stand for a note `for rates` only where one method made every interval.
    #[serde(default)]
    pub universal: bool,
}

/// What a small model quotes of one paragraph to say that it states a fact. Only `quotes` are
/// evidence: `scope` and `status` are the model's own claim, and a claim proves nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FactEvidence {
    /// [`NoteFact::id`] in decimal.
    pub fact_id: String,
    pub quotes: Vec<String>,
    pub scope: Vec<String>,
    pub status: EvidenceStatus,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceStatus {
    Supported,
    #[default]
    Missing,
    Conflict,
    Ambiguous,
}

/// The sentences of one paragraph that state a fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteCoverage {
    pub fact_id: FactId,
    pub paragraph_id: String,
    pub matched_text: String,
    pub paragraph_hash: String,
    // Read again as it was proven: a quoted proof is not in any form the sentence check knows.
    #[serde(default)]
    pub quoted: bool,
    // Proven by a general statement: facts read anew from the table know nothing of the study.
    #[serde(default)]
    pub universal: bool,
}

impl NoteCoverage {
    // An edited paragraph proves nothing any more: the note comes back.
    pub fn holds(&self, paragraph: &str) -> bool {
        self.paragraph_hash == content_hash(paragraph.as_bytes())
    }
}

/// A definition of an abbreviation, `PPV, positive predictive value`.
fn abbreviation(item: &str) -> Option<(&str, &str)> {
    let (short, long) = item.trim().trim_end_matches('.').split_once(", ")?;
    let (up, low) = (short.chars().filter(|c| c.is_uppercase()).count(), short.chars().filter(|c| c.is_lowercase()).count());
    (!short.contains(' ') && up >= 2 && up >= low && long.contains(' ') && !long.contains(short)).then_some((short, long))
}

/// The row, group and column names a candidate prints, lower case.
fn printed_names(candidate: &Candidate) -> BTreeSet<String> {
    candidate.blocks.iter().flat_map(|g| g.iter().enumerate().flat_map(|(r, row)| row.iter().take(if r == 0 { usize::MAX } else { 1 }))).map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect()
}

fn note_kind(note: &TableNote, printed: &BTreeSet<String>) -> NoteKind {
    // what a number is counted in or how it is written is no name's definition
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)parenthes|\bmean\b|\bmedian\b|percentage|standard deviation|interquartile|\brange\b|/|\bper\b|^(?:%|percent|mm|cm|ms|kg|mg|ml|hu|years?|days?|weeks?|months?|min|h|s|fps|mb|gb|px)\b").expect("pattern"));
    static UNIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^values are percentages\.$|^[^,]+, (?:%|percent|mm|cm|ms|s|min|h|days?|weeks?|months?|years?|hu|kg|mg|ml|px|fps|mb|gb|[^.]*\bper\b[^.]*)\.$").expect("pattern"));
    static DESIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bseeds?\b|\bpost[- ]?hoc\b|\bexploratory\b|\bsingle run\b").expect("pattern"));
    static INTERVAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bCIs?\b|\bCrIs?\b|\bconfidence\b|\bcredible\b|\bbootstrap|(?:%|percent)\s*intervals?\b").expect("pattern"));
    static DEFINED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bconfirmed\b|\bdefined\b|\bregistry\b|\breference standard\b").expect("pattern"));
    let text = note.text.trim();
    if !note.entries.is_empty() {
        let all = |f: fn(&str) -> bool| note.entries.iter().all(|e| f(&e.column));
        return if all(is_inferential) {
            NoteKind::Inference
        } else if all(is_threshold) {
            NoteKind::Threshold
        } else {
            NoteKind::Values
        };
    }
    if DESIGN.is_match(text) {
        NoteKind::Design
    } else if INTERVAL.is_match(text) {
        NoteKind::Interval
    } else if states_difference(text) || text.starts_with("Values are differences") {
        NoteKind::Direction
    } else if UNIT.is_match(text) {
        NoteKind::Unit
    } else if !text.is_empty() && text.trim_end_matches('.').split("; ").all(|i| abbreviation(i).is_some()) {
        NoteKind::Abbreviation
    } else if DEFINED.is_match(text) {
        NoteKind::Definition
    } else if text.split_once(", ").is_some_and(|(name, said)| printed.contains(&name.to_lowercase()) && said.split_whitespace().count() > 1 && !FORMAT.is_match(said)) {
        NoteKind::Name
    } else {
        NoteKind::Other
    }
}

/// What each note of a candidate is about, in the notes' order.
pub fn classify_notes(candidate: &Candidate) -> Vec<(NoteId, NoteKind)> {
    let printed = printed_names(candidate);
    candidate.notes.iter().map(|n| (n.id, note_kind(n, &printed))).collect()
}

/// The operating point a caption or a sentence names.
fn operating_point(text: &str) -> Option<String> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bhigh[- ](?:sensitivity|specificity)\b|\b(?:balanced|youden|screening|rule[- ]out|rule[- ]in)\b|\b[0-9]{2}(?:\.[0-9]+)?\s*(?:\\?%|percent)\s+(?:target\s+)?(?:sensitivity|specificity)\b").expect("pattern"));
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*(?:\\?%|percent)\s+(?:target\s+)?").expect("pattern"));
    let found = RE.find(text)?.as_str().to_lowercase();
    Some(match found.as_str() {
        f if f.starts_with(|c: char| c.is_ascii_digit()) => SPACE.replace(f, "% ").into_owned(),
        f => f.replace(' ', "-"),
    })
}

fn fact_id(kind: NoteKind, full: &str, values: &[NoteValue], point: &str) -> FactId {
    // the source cell is the table's own: the same words and numbers are the same fact elsewhere
    let said: Vec<_> = values.iter().map(|v| (&v.group, &v.row, &v.measure, &v.condition, &v.raw, &v.unit)).collect();
    let text = serde_json::to_string(&(kind, canonical_fact_text(full), said, point)).unwrap_or_default();
    u32::from_str_radix(&content_hash(text.as_bytes())[..8], 16).unwrap_or_default()
}

/// What of this candidate's notes the running text could take over.
pub fn note_facts(source: &TableSnapshot, candidate: &Candidate) -> Vec<NoteFact> {
    static INTERVAL_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bCIs?\b|\bCrIs?\b|\bintervals?\b|\bconfidence\b|\bcredible\b|\bbootstrap").expect("pattern"));
    static CONFIDENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bCIs?\b|\bconfidence\b").expect("pattern"));
    static CARRIES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)percentage points?|parenthes|\bmean\b|\bmedian\b|\bSD\b|\bIQR\b|\bunits?\b|per 1,?000|\bin (?:mm|cm|percent\b|%)").expect("pattern"));
    static SENTENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^.]+(?:\.[0-9][^.]*)*\.?").expect("pattern"));
    static SCOPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bfor (?:the |all )?([a-z][a-z -]*?)\s*(?:[.,;]|$)").expect("pattern"));
    static METHOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)bootstrap|resampl|jack-?knife|percentile|monte carlo|approximation|likelihood|posterior|\b(?:BCa|exact|Wald|Wilson|Clopper|DeLong|Newcombe)\b").expect("pattern"));
    let printed = printed_names(candidate);
    let said_of = condition_words(source);
    let mut out = vec![];
    for note in &candidate.notes {
        let kind = note_kind(note, &printed);
        if !kind.may_leave() {
            continue;
        }
        let values: Vec<NoteValue> = note
            .entries
            .iter()
            .filter_map(|e| source.cells.iter().find(|c| c.id == e.source))
            .filter(|c| !matches!(c.raw.trim(), "" | "—" | "-"))
            .map(|c| {
                let (mut group, mut row) = (c.group.clone(), c.row.clone());
                if let Some((g, r)) = c.row.split_once(", ").filter(|_| group.is_none()) {
                    (group, row) = (Some(g.to_string()), r.to_string());
                }
                let (measure, unit) = match c.column.rsplit_once(" (") {
                    Some((m, u)) if u.ends_with(')') => (m.to_string(), u.trim_end_matches(')').to_string()),
                    _ => (c.column.clone(), String::new()),
                };
                NoteValue { source: c.id.clone(), raw: c.raw.clone(), unit, group, row, measure, condition: said_of(c) }
            })
            .collect();
        let (section, para, full, short) = match kind {
            NoteKind::Interval => {
                let (mut stay, mut gone) = (vec![], vec![]);
                for sentence in SENTENCE.find_iter(&note.text).map(|m| m.as_str().trim()) {
                    // only what speaks of the intervals goes; a direction stays whatever else does
                    let about = INTERVAL_WORD.is_match(sentence) || METHOD.is_match(sentence);
                    if about && !states_difference(sentence) { gone.push(sentence) } else { stay.push(sentence) }
                }
                let full = gone.join(" ");
                let levels = percents(&full);
                // no level, or two, to leave behind: the note stays whole, as does one that carries a unit
                let (Some(level), 1) = (levels.first(), levels.len()) else { continue };
                if !METHOD.is_match(&full) || !INTERVAL_WORD.is_match(&full) || CARRIES.is_match(&full) {
                    continue;
                }
                let kind = if is_credible(&full) { "CrI" } else if CONFIDENCE.is_match(&full) { "CI" } else { "intervals" };
                let short = std::iter::once(format!("{level}% {kind}.")).chain(stay.iter().map(|s| s.to_string())).collect::<Vec<_>>().join(" ");
                // a note that says no more than the level has nothing to hand over
                if short.len() + 4 >= note.text.len() {
                    continue;
                }
                ("methods", "statistics", full, short)
            }
            // what a measure is belongs where the evaluation is told, not in the list of models
            NoteKind::Name => {
                let heads: BTreeSet<String> = candidate.blocks.iter().flat_map(|g| g.first().into_iter().flatten().skip(1).map(|h| h.to_lowercase())).collect();
                // a model heads a column too, and is told with the models
                static COMPARED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:model|network|classifier|baseline|detector|ensemble)s?\b").expect("pattern"));
                let measure = !COMPARED.is_match(&note.text) && note.text.split_once(", ").is_some_and(|(name, _)| heads.contains(&name.to_lowercase()));
                ("methods", if measure { "evaluation" } else { "models" }, note.text.clone(), String::new())
            }
            // a definition that no longer names its row cannot be tied to it in the text
            NoteKind::Definition if note.text.split_whitespace().count() > 8 && printed.iter().any(|n| note.text.to_lowercase().contains(n.as_str())) => ("methods", "endpoint", note.text.clone(), String::new()),
            NoteKind::Inference => ("results", "results", note.text.clone(), String::new()),
            _ => continue,
        };
        if !note.entries.is_empty() && values.is_empty() {
            continue;
        }
        let said = full.trim().trim_end_matches('.');
        let (subject, identity) = match kind {
            _ if !values.is_empty() => (said.to_string(), said.to_string()),
            NoteKind::Interval => (String::new(), said.to_string()),
            _ => match said.split_once(", ").filter(|(name, _)| printed.contains(&name.to_lowercase())) {
                Some((name, what)) => (name.to_string(), what.to_string()),
                None => (String::new(), said.to_string()),
            },
        };
        let point = if values.is_empty() { operating_point(&full) } else { operating_point(&source.caption).or_else(|| operating_point(&full)) }.unwrap_or_default();
        let units: BTreeSet<&str> = values.iter().map(|v| v.unit.as_str()).collect();
        // the two a difference is taken between are what the paper is about
        let shared = kind == NoteKind::Name && compared(&source.card.measure.delta, &subject, &identity);
        out.push(NoteFact {
            scope: if values.is_empty() { SCOPE.captures(&full).map_or(String::new(), |m| m[1].to_string()) } else { String::new() },
            unit: units.first().filter(|_| units.len() == 1).map_or(String::new(), |u| u.to_string()),
            method: METHOD.find_iter(&full).map(|m| m.as_str()).collect::<Vec<_>>().join(", "),
            level: if kind == NoteKind::Interval { percents(&full).into_iter().next().unwrap_or_default() } else { String::new() },
            // a name is the thing it stands for: one table's shorter label of it is no second fact
            id: fact_id(kind, if kind == NoteKind::Name && !subject.is_empty() { &identity } else { &full }, &values, &point),
            operating_point: point,
            subject,
            identity,
            label_covered: kind == NoteKind::Name && para == "models" && covers_label(candidate, note, &printed),
            shared,
            metrics: if kind == NoteKind::Interval { noted_metrics(source, candidate, note) } else { vec![] },
            universal: false,
            table_labels: vec![source.label.clone()],
            kind,
            target_section: section.into(),
            target_para: para.into(),
            full_text: full,
            short_text: short,
            source_ids: note.entries.iter().map(|e| e.source.clone()).collect(),
            required_terms: values.iter().flat_map(|v| [v.row.clone(), v.measure.clone()]).collect::<BTreeSet<_>>().into_iter().collect(),
            values,
        });
    }
    out
}

/// Whether the label `note` explains is made of words of its own long name, and of no other label's or
/// long name's: the long name in the text then says which row or column is meant.
// Shared words alone say nothing: two labels one long name covers would both be read into it.
fn covers_label(candidate: &Candidate, note: &TableNote, printed: &BTreeSet<String>) -> bool {
    let words = |x: &str| words_of(&canonical_fact_text(x)).collect::<BTreeSet<_>>();
    let parts = |n: &TableNote| n.text.trim().trim_end_matches('.').split_once(", ").map(|(a, b)| (a.to_lowercase(), words(b)));
    let Some((name, long)) = parts(note).filter(|(name, _)| printed.contains(name)) else { return false };
    let own = words(&name);
    let generic = |x: &BTreeSet<String>| x.len() == 1 && x.iter().all(|w| matches!(w.trim_end_matches('s'), "model" | "network" | "classifier" | "method" | "group"));
    let another_label = printed.iter().filter(|l| **l != name).map(|l| words(l)).any(|l| !l.is_empty() && !generic(&l) && l.is_subset(&long));
    let another_long = candidate.notes.iter().filter(|n| n.id != note.id).filter_map(parts).any(|(other, x)| other != name && own.is_subset(&x));
    long.len() >= 3 && own.is_subset(&long) && !another_label && !another_long
}

/// Words, with the signs of a number kept: `95%`, `high-sensitivity`.
fn words_of(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '\'' | '%' | '.'))).map(|w| w.trim_matches(['.', '-']).to_lowercase()).filter(|w| !w.is_empty())
}

/// For each value, the words a sentence may use of it: the caption's, its group's, its row's and its
/// column's, never one that belongs to another row or column of the table.
// A sentence about another model or test set must not stand for this one.
fn condition_words(source: &TableSnapshot) -> impl Fn(&SourceCell) -> String + '_ {
    let heading = |h: &str| heading_note(h).0.to_string();
    let labels: Vec<String> = source.grid.iter().skip(1).filter_map(|r| r.first().cloned()).chain(source.grid.first().into_iter().flatten().skip(1).map(|h| heading(h))).collect();
    move |cell| {
        let own: BTreeSet<String> = [cell.group.as_deref().unwrap_or(""), &cell.row, &cell.column].iter().flat_map(|t| words_of(t)).collect();
        let others: BTreeSet<String> = labels.iter().flat_map(|t| words_of(t)).filter(|w| !own.contains(w)).collect();
        words_of(&source.caption).chain(own.iter().cloned()).filter(|w| !others.contains(w)).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(" ")
    }
}

/// A paragraph as it is compared: without TeX dress, one kind of dash and space, lower case.
fn plain_prose(text: &str) -> String {
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\(?:text[a-z]*|emph|mathrm|mathit)\s*\{").expect("pattern"));
    let text = COMMAND.replace_all(text, "").replace("\\%", "%").replace("\\,", " ").replace("\\ ", " ").replace("$-$", "-").replace("--", "-").replace(['−', '–'], "-");
    let text: String = text.chars().filter(|c| !matches!(c, '$' | '{' | '}')).map(|c| if c == '~' { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// One text as the proof compares it, on both sides: no TeX dress or citation, one spelling, a
/// compound's hyphen as a space, `90 percent` as `90%`. Nothing is stemmed or matched by likeness.
// The paper is written in the house style: a note compared letter by letter is never found there.
pub fn canonical_fact_text(text: &str) -> String {
    static CITE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[~ ]*\\cite[a-z]*\*?(?:\[[^\]]*\])*\{[^}]*\}").expect("pattern"));
    static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([0-9])\s*percent\b").expect("pattern"));
    static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([0-9]{1,3}),([0-9]{3})\b").expect("pattern"));
    static HYPHEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-z])-([a-z])").expect("pattern"));
    let plain = plain_prose(&CITE.replace_all(text, ""));
    let plain = PERCENT.replace_all(&plain, "${1}%");
    let plain = THOUSANDS.replace_all(&plain, "${1}${2}");
    let plain = HYPHEN.replace_all(&plain, "${1} ${2}");
    crate::draft::rules::unify_spelling(&plain, false)
}

/// Sentences of [`plain_prose`]; a decimal point ends none.
fn sentences(prose: &str) -> Vec<&str> {
    prose.split_inclusive(". ").map(|s| s.trim().trim_end_matches('.').trim()).filter(|s| !s.is_empty()).collect()
}

/// Whether every number of the sentence is one of the fact's values, paired with its own row, measure
/// and group; which of them it states.
fn paired(sentence: &str, values: &[NoteValue]) -> Option<BTreeSet<usize>> {
    #[derive(Clone, PartialEq)]
    enum Said {
        Row(String),
        Group(String),
        Measure(String),
        Number(String),
    }
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-?[0-9]+(?:\.[0-9]+)?%?").expect("pattern"));
    let mut marked: Vec<(usize, usize, Said)> = vec![];
    let free = |marked: &[(usize, usize, Said)], a: usize, b: usize| marked.iter().all(|m| b <= m.0 || a >= m.1);
    let mut names: Vec<(String, Said)> = values
        .iter()
        .flat_map(|v| {
            let (row, measure) = (canonical_fact_text(&v.row), canonical_fact_text(&v.measure));
            let group = v.group.as_deref().map(canonical_fact_text);
            [Some((row.clone(), Said::Row(row))), Some((measure.clone(), Said::Measure(measure))), group.map(|g| (g.clone(), Said::Group(g)))].into_iter().flatten()
        })
        .filter(|n| !n.0.is_empty())
        .collect();
    // the longest first: `small wug` is not `wug`
    names.sort_by_key(|n| std::cmp::Reverse(n.0.len()));
    let conditions: Vec<String> = values.iter().map(|v| canonical_fact_text(&v.condition)).collect();
    let allowed: BTreeSet<&str> = conditions.iter().flat_map(|c| c.split_whitespace()).collect();
    for (name, said) in &names {
        for (at, _) in sentence.match_indices(name.as_str()) {
            let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
            let end = at + name.len();
            let after = sentence[end..].strip_prefix('s').unwrap_or(&sentence[end..]);
            if !letter(sentence[..at].chars().next_back()) && !letter(after.chars().next()) && free(&marked, at, end) {
                marked.push((at, sentence.len() - after.len(), said.clone()));
            }
        }
    }
    for m in NUMBER.find_iter(sentence) {
        // `f1`, `model-2`: part of a name, not a value
        let joined = sentence[..m.start()].chars().next_back().is_some_and(|c| c.is_alphabetic());
        // a number of the caption (`at 95% sensitivity`) is no value
        let condition = allowed.contains(m.as_str()) && !values.iter().any(|v| canonical_fact_text(&v.raw) == m.as_str());
        if !joined && !condition && free(&marked, m.start(), m.end()) {
            marked.push((m.start(), m.end(), Said::Number(m.as_str().to_string())));
        }
    }
    marked.sort_by_key(|m| m.0);
    // whatever is left over may only join the names and numbers: a word of another condition, or a
    // negation, makes it no proof
    const JOINING: [&str; 40] = ["a", "an", "and", "are", "as", "at", "be", "been", "by", "for", "from", "in", "is", "of", "on", "respectively", "the", "their", "these", "this", "those", "to", "was", "were", "with", "value", "values", "follows", "following", "we", "it", "its", "each", "set", "fixed", "reported", "used", "chosen", "selected", "equal"];
    let mut rest = String::new();
    let mut from = 0;
    for m in &marked {
        rest.push_str(&sentence[from..m.0]);
        rest.push(' ');
        from = m.1;
    }
    rest.push_str(&sentence[from..]);
    let known = |w: &str| JOINING.contains(&w) || allowed.contains(w) || w.strip_suffix('s').is_some_and(|x| allowed.contains(x)) || allowed.contains(format!("{w}s").as_str());
    if words_of(&rest).any(|w| matches!(w.as_str(), "not" | "no" | "never" | "none" | "neither" | "nor" | "without" | "cannot") || w.ends_with("n't") || !known(&w)) {
        return None;
    }
    let said: Vec<Said> = marked.into_iter().map(|m| m.2).collect();
    let first = |f: fn(&Said) -> bool| said.iter().position(f);
    // one order for the whole sentence: the name before its number, or after it
    let name_first = first(|s| matches!(s, Said::Row(_)))? < first(|s| matches!(s, Said::Number(_)))?;
    let groups: BTreeSet<&String> = said.iter().filter_map(|s| if let Said::Group(g) = s { Some(g) } else { None }).collect();
    let mut out = BTreeSet::new();
    let mut used = BTreeSet::new();
    let numbers: Vec<usize> = (0..said.len()).filter(|&i| matches!(said[i], Said::Number(_))).collect();
    for &i in &numbers {
        let Said::Number(number) = &said[i] else { continue };
        let side: Box<dyn Iterator<Item = usize>> = if name_first { Box::new((0..i).rev()) } else { Box::new(i + 1..said.len()) };
        let row = side.filter_map(|j| if let Said::Row(r) = &said[j] { Some((j, r)) } else { None }).next()?;
        let before = |f: &dyn Fn(&Said) -> Option<String>| (0..i).rev().find_map(|j| f(&said[j]));
        let measure = before(&|s| if let Said::Measure(m) = s { Some(m.clone()) } else { None }).or_else(|| said.iter().find_map(|s| if let Said::Measure(m) = s { Some(m.clone()) } else { None }))?;
        let group = if groups.len() > 1 { before(&|s| if let Said::Group(g) = s { Some(g.clone()) } else { None }) } else { groups.iter().next().map(|g| (*g).clone()) };
        let value = (0..values.len()).find(|&k| {
            let v = &values[k];
            canonical_fact_text(&v.raw) == *number && canonical_fact_text(&v.row) == *row.1 && canonical_fact_text(&v.measure) == measure && v.group.as_deref().map(canonical_fact_text) == group && sentence.contains(&canonical_fact_text(&v.unit))
        })?;
        // one name, one number of a measure
        if !used.insert((row.0, measure)) {
            return None;
        }
        out.insert(value);
    }
    (!numbers.is_empty()).then_some(out)
}

fn negated(sentence: &str) -> bool {
    words_of(sentence).any(|w| matches!(w.as_str(), "not" | "no" | "never" | "none" | "neither" | "nor" | "cannot" | "without") || w.ends_with("n't"))
}

/// The words a fact itself may use.
fn own_words(fact: &NoteFact) -> BTreeSet<String> {
    let mut own: BTreeSet<String> = words_of(&canonical_fact_text(&fact.full_text)).collect();
    for v in &fact.values {
        own.extend(canonical_fact_text(&v.condition).split_whitespace().map(str::to_string));
    }
    own
}

/// Whether a sentence speaks of another set, site or model than the fact does.
fn elsewhere(own: &BTreeSet<String>, sentence: &str) -> bool {
    static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(external|internal|validation|training|development|tuning|test|held[- ]out|holdout|subgroup|cohort|site|center|centre|hospital|another|other)\b|\b([a-z0-9]+) models?\b").expect("pattern"));
    ELSEWHERE.captures_iter(sentence).any(|m| {
        let word = m.get(1).or(m.get(2)).map_or("", |x| x.as_str());
        !word.split([' ', '-']).all(|w| own.contains(w)) && !["a", "an", "the", "this", "that", "each", "our", "same", "every"].contains(&word)
    })
}

fn bare(x: &str) -> &str {
    ["the ", "a ", "an "].iter().find_map(|a| x.strip_prefix(a)).unwrap_or(x)
}

// ---- intervals, attribute by attribute ----

/// The methods a text names for an interval, one name each.
fn method_of(found: &str) -> &str {
    match found {
        "bias corrected and accelerated" | "bca" => "bca",
        "bias corrected" => "bc",
        "studentised" => "studentized",
        "percentiles" => "percentile",
        "permutations" => "permutation",
        "likelihoods" => "likelihood",
        "profile likelihoods" => "profile likelihood",
        "posteriors" => "posterior",
        "normal approximations" => "normal approximation",
        x if x.starts_with("bootstrap") => "bootstrap",
        x if x.starts_with("jack") => "jackknife",
        x if x.starts_with("clopper") => "clopper",
        x if x.starts_with("agresti") => "agresti",
        x => x,
    }
}

/// Methods of one family describe one procedure; two families are two.
fn family(method: &str) -> &str {
    match method {
        "bootstrap" | "bca" | "bc" | "percentile" | "studentized" => "bootstrap",
        x => x,
    }
}

static METHODS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:bias corrected and accelerated|bca|bias corrected|percentiles?|studenti[sz]ed|bootstrap[a-z]*|jack ?kni(?:fe[sd]?|ves)|wilson|clopper(?: pearson)?|wald|delong|newcombe|agresti(?: coull)?|normal approximations?|exact|posteriors?|monte carlo|profile likelihoods?|likelihoods?|permutations?)\b").expect("pattern"));
static RESAMPLES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b([0-9]+) (?:[a-z]+ ){0,2}?(?:resamples?|replicates?|replications?|iterations?|samples?|draws|times)\b").expect("pattern"));
/// The things a bootstrap may draw, singular or plural.
const UNITS: &str = "patient|case|cluster|image|stud(?:y|ie)|subject|participant|scan|lesion|center|centre|site|observation";
static UNIT_OF: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"\b({UNITS})s?(?: level| wise| resampl[a-z]*)\b|\b(?:resampl(?:ing|ed) (?:of )?|by |over )({UNITS})s?\b")).expect("pattern"));
// The unit as what is drawn or resampled; named only as the study's population it is no sampling unit,
// and one drawn or sampled once is a study's patient, so those verbs need `again` or a replicate.
static DRAWN: LazyLock<Regex> = LazyLock::new(|| {
    let once = "(?:draw(?:s|ing)?|drew|sampl(?:es?|ed|ing))";
    let again = "(?:again|anew|with replacement)";
    let forms = [
        format!(r"\b({UNITS})s? (?:were|was|are|is) (?:then )?(?:re ?drawn|resampled|(?:drawn|sampled) {again})\b"),
        format!(r"\b(?:resampl(?:es?|ed|ing)|re ?draw(?:s|n|ing)?|re ?drew) (?:of )?(?:the )?({UNITS})s?\b"),
        format!(r"\b{once} (?:of )?(?:the )?({UNITS})s? {again}\b"),
        format!(r"\b(?:replicates?|resamples?) (?:then )?{once} (?:the )?({UNITS})s?\b"),
    ];
    Regex::new(&forms.join("|")).expect("pattern")
});

/// The sampling units a clause names.
fn units_of(clause: &str) -> BTreeSet<String> {
    UNIT_OF.captures_iter(clause).chain(DRAWN.captures_iter(clause)).filter_map(|m| m.iter().skip(1).flatten().next()).map(|x| x.as_str().replace("studie", "study")).collect()
}
static CONFIDENCE_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:confidence|cis?)\b").expect("pattern"));

/// What one clause, or a note, says about intervals.
#[derive(Default)]
struct Told {
    methods: BTreeSet<String>,
    levels: BTreeSet<String>,
    resamples: BTreeSet<String>,
    units: BTreeSet<String>,
    /// Said of the method itself, not of one thing in its scope.
    paired: bool,
    scope: BTreeSet<String>,
    words: BTreeSet<String>,
    interval: bool,
    confidence: bool,
    credible: bool,
}

/// What `for …` names: a list that ends where the clause goes on to something else.
fn scopes(text: &str) -> Vec<&str> {
    static FOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bfor (?:the |all the )?").expect("pattern"));
    static ON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:came|were|was|are|is|be|used|using|with|by|from|via|based|computed|calculated|estimated|obtained|derived|constructed|follow|followed)\b").expect("pattern"));
    static LIST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r",? and |,? or |, ").expect("pattern"));
    let mut out = vec![];
    for at in FOR.find_iter(text) {
        let rest = &text[at.end()..];
        let rest = &rest[..ON.find(rest).map_or(rest.len(), |m| m.start())];
        for item in LIST.split(rest).map(|x| bare(x.trim().trim_end_matches([',', ';']))) {
            if item.contains('%') || INTERVAL_WORD.is_match(item) || METHODS.is_match(item) {
                break;
            }
            if !item.is_empty() {
                out.push(item);
            }
        }
    }
    out
}

fn told(clause: &str) -> Told {
    let scope: BTreeSet<String> = scopes(clause).into_iter().map(str::to_string).collect();
    let count = |x: &str| x.split_whitespace().filter(|w| *w == "paired").count();
    Told {
        methods: METHODS.find_iter(clause).map(|m| method_of(m.as_str()).to_string()).collect(),
        levels: percents(clause),
        resamples: RESAMPLES.captures_iter(clause).map(|m| m[1].to_string()).collect(),
        units: units_of(clause),
        paired: count(clause) > scope.iter().map(|x| count(x)).sum(),
        words: words_of(clause).collect(),
        interval: INTERVAL_WORD.is_match(clause),
        confidence: CONFIDENCE_WORD.is_match(clause),
        credible: is_credible(clause),
        scope,
    }
}

/// The content words of a note that no attribute holds: each has to stand in the text too.
fn other_words(want: &str) -> BTreeSet<String> {
    const FRAME: [&str; 24] = ["a", "an", "the", "for", "of", "on", "all", "and", "with", "by", "from", "using", "as", "at", "were", "was", "are", "is", "interval", "intervals", "ci", "cis", "confidence", "paired"];
    let mut rest = want.to_string();
    for pattern in [&*METHODS, &*DRAWN, &*UNIT_OF, &*RESAMPLES] {
        rest = pattern.replace_all(&rest, " ").into_owned();
    }
    let scoped: BTreeSet<String> = scopes(want).into_iter().flat_map(words_of).collect();
    words_of(&rest).filter(|w| !w.ends_with('%') && !FRAME.contains(&w.as_str()) && !scoped.contains(w)).collect()
}

/// A scope that takes in whatever a table of estimates holds.
fn general(item: &str) -> bool {
    item.split_whitespace().any(|w| matches!(w, "estimates" | "all" | "each" | "every" | "metrics" | "measures"))
}

/// Whether the clause `c` states all that the note `w` says, `rest` its other words.
// Pairing never spreads: said of one comparison, it says nothing of the estimates beside it.
fn states(w: &Told, rest: &BTreeSet<String>, c: &Told) -> bool {
    let same = |want: &BTreeSet<String>, got: &BTreeSet<String>| want.is_empty() || want == got;
    let paired_item = |x: &String| x.split_whitespace().any(|w| w == "paired");
    let covers = match w.scope.is_empty() {
        true => c.scope.is_empty() || c.scope.iter().any(|x| general(x) || w.paired && paired_item(x)),
        false => c.scope.is_empty() || w.scope.is_subset(&c.scope),
    };
    let paired = match w.paired {
        true => c.paired || c.scope.iter().any(paired_item),
        false => !c.paired,
    };
    c.interval && (!w.confidence || c.confidence) && w.credible == c.credible && w.methods == c.methods && same(&w.levels, &c.levels) && same(&w.units, &c.units) && same(&w.resamples, &c.resamples) && covers && paired && rest.is_subset(&c.words)
}

/// Whether the clause says otherwise about intervals the note also speaks of.
fn against(w: &Told, c: &Told, clause: &str) -> bool {
    static NONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bno (?:[0-9.]+% )?(?:confidence |credible )?(?:intervals?|cis?)\b|\b(?:intervals?|cis?) (?:were|was|are|is) not\b").expect("pattern"));
    let overlap = c.scope.is_empty() || w.scope.is_empty() && c.scope.iter().any(|x| general(x)) || !w.scope.is_disjoint(&c.scope);
    let differs = |want: &BTreeSet<String>, got: &BTreeSet<String>| !want.is_empty() && !got.is_empty() && want != got;
    let method = !c.methods.is_empty() && !c.methods.is_subset(&w.methods);
    c.interval && overlap && (NONE.is_match(clause) || negated(clause) && !c.methods.is_empty() || method || differs(&w.levels, &c.levels) || differs(&w.resamples, &c.resamples) || differs(&w.units, &c.units))
}

/// The sentence cut where it goes from one method to another, each with its own words.
// `bootstrap … for rates, and Wilson … for proportions` is two statements, not a conflict.
fn method_clauses(sentence: &str) -> Vec<&str> {
    static BETWEEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r",? and |; |,? while |,? whereas |,? but ").expect("pattern"));
    let found: Vec<(usize, usize, &str)> = METHODS.find_iter(sentence).map(|m| (m.start(), m.end(), family(method_of(m.as_str())))).collect();
    let mut cuts = vec![];
    for pair in found.windows(2) {
        if pair[0].2 != pair[1].2 {
            if let Some(cut) = BETWEEN.find_iter(&sentence[pair[0].1..pair[1].0]).last() {
                cuts.push((pair[0].1 + cut.start(), pair[0].1 + cut.end()));
            }
        }
    }
    let mut out = vec![];
    let mut from = 0;
    for (end, next) in cuts {
        out.push(&sentence[from..end]);
        from = next;
    }
    out.push(&sentence[from..]);
    out
}

// ---- names ----

/// Where `words` stand in `sentence` as whole words.
fn places<'a>(sentence: &'a str, words: &'a str) -> impl Iterator<Item = (usize, usize)> + 'a {
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    sentence.match_indices(words).map(|(at, m)| (at, at + m.len())).filter(move |&(a, b)| !letter(sentence[..a].chars().next_back()) && !letter(sentence[b..].chars().next()))
}

/// Whether what stands before a phrase leaves it whole: nothing, a sign, an article, `and`.
// `the older model …` is another model than `the model …`.
fn begins(before: &str) -> bool {
    let before = before.trim_end();
    before.is_empty() || before.ends_with([',', '(', ';', ':']) || matches!(before.rsplit([' ', '(']).next(), Some("a" | "an" | "the" | "our" | "this" | "that" | "and" | "or"))
}

/// Whether the sentence ties `name` to `long`, as one of the two beside the other or one said to be the
/// other; both are [`canonical_fact_text`] without their article.
// Words that only stand near each other prove nothing: each form ties the name to what is said of it.
fn ties(sentence: &str, name: &str, long: &str) -> bool {
    static FIRST_LONG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:, |,? or | \(|,? (?:called|named|termed|hereafter|henceforth|denoted|referred to as|known as|here) | as )(?:the |a |an )?$").expect("pattern"));
    static FIRST_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:, |,? or | \(|,? (?:is|was) | denotes | refers to | means | as )(?:a |an |the )?$").expect("pattern"));
    static AFTER_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:$|[,;:)(]| (?:and|was|were|is|are|in|on|for|as|respectively)\b)").expect("pattern"));
    static AFTER_LONG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:$|[,;:)]| \(| and | respectively)").expect("pattern"));
    // a table may drop the noun its names share; the text still writes `Zorp model`
    static NOUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ (?:model|network|classifier|method|group|cohort)s?\b").expect("pattern"));
    let named = |(c, d): (usize, usize)| [Some((c, d)), NOUN.find(&sentence[d..]).map(|m| (c, d + m.end()))].into_iter().flatten();
    for (a, b) in places(sentence, long) {
        for (c, d) in places(sentence, name).flat_map(named) {
            let direct = if b <= c {
                let gap = &sentence[b..c];
                FIRST_LONG.is_match(gap) && begins(&sentence[..a]) && AFTER_NAME.is_match(&sentence[d..]) && (!gap.starts_with(" (") || sentence[d..].starts_with([')', ',']))
            } else if d <= a {
                let gap = &sentence[d..a];
                // after `…, the`, the name is itself what another phrase is called
                let appositive = gap.starts_with(", ") && (sentence[..c].ends_with(", the ") || sentence[..c].ends_with(", "));
                FIRST_NAME.is_match(gap) && !appositive && AFTER_LONG.is_match(&sentence[b..])
            } else {
                false
            };
            if direct {
                return true;
            }
        }
    }
    const VERBS: [&str; 6] = [" is ", " was ", " are ", " were ", " denotes ", " denote "];
    // `a was x, and b y`: the second takes the first one's verb
    let shared = Regex::new(&format!(r" and {} (?:a |an |the )?{}(?:$|,| and |\)| \(| respectively)", regex::escape(name), regex::escape(long)));
    if shared.ok().and_then(|r| r.find(sentence)).is_some_and(|m| VERBS.iter().any(|v| sentence[..m.start()].contains(v))) {
        return true;
    }
    // `a and b were x and y, respectively`: each to its own
    let Some(both) = sentence.strip_suffix(" respectively").map(|x| x.trim_end_matches(',')) else { return false };
    let Some((subjects, objects)) = [" are ", " were ", " denote "].iter().find_map(|v| both.split_once(v)) else { return false };
    let (subjects, objects): (Vec<&str>, Vec<&str>) = (subjects.split(" and ").collect(), objects.split(" and ").collect());
    subjects.len() == objects.len() && subjects.iter().zip(&objects).any(|(s, o)| bare(s.trim()) == name && bare(o.trim()) == long)
}

/// Whether `sentence` states `want`, one sentence of a fact with no values: itself, its intervals
/// attribute by attribute, or its name tied to what it is. Both are [`canonical_fact_text`].
fn match_fact_clause(fact: &NoteFact, want: &str, sentence: &str) -> bool {
    if bare(sentence) == bare(want) {
        return true;
    }
    let own = own_words(fact);
    if fact.kind == NoteKind::Interval {
        let (w, rest) = (told(want), other_words(want));
        return method_clauses(sentence).into_iter().any(|c| {
            let mut said = told(c);
            let universal = !w.scope.is_empty() && !names_scope(&w, &said) && universal_method_covers_scope(fact, c);
            // `for all estimates` takes in whatever the note is for
            if universal {
                said.scope.clear();
            }
            !negated(c) && !elsewhere(&own, c) && states(&w, &rest, &said) && (w.scope.is_empty() || universal || names_scope(&w, &said))
        });
    }
    // `On the external set, …` names another occasion; a list of where the models ran does not
    let lead = ["on ", "in ", "for ", "at ", "within ", "during "].iter().any(|p| sentence.starts_with(p)) && sentence.split_once(", ").is_some_and(|(lead, _)| elsewhere(&own, lead));
    let Some((name, long)) = want.split_once(", ") else { return false };
    !negated(sentence) && !lead && ties(sentence, bare(name), bare(long))
}

/// The sentences that prove every part of a fact with no values, by number.
fn fact_evidence(fact: &NoteFact, said: &[&str]) -> Option<BTreeSet<usize>> {
    let full = canonical_fact_text(&fact.full_text);
    let mut out = BTreeSet::new();
    for want in sentences(&full) {
        out.insert(said.iter().position(|s| match_fact_clause(fact, want, s))?);
    }
    (!out.is_empty()).then_some(out)
}

/// Whether a sentence that is no proof speaks against the fact: it negates it, gives another number,
/// the opposite direction or another method of the same thing. A sentence about another model, set or
/// cohort is about something else. In doubt it does speak against it, and the note stays.
// The reader takes the second sentence too; a note removed beside it leaves no right value to check.
fn contradicts(fact: &NoteFact, sentence: &str) -> bool {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-?[0-9]+(?:\.[0-9]+)?%?").expect("pattern"));
    let full = canonical_fact_text(&fact.full_text);
    let own = own_words(fact);
    if fact.values.is_empty() && fact.kind == NoteKind::Interval {
        return sentences(&full).into_iter().any(|want| {
            let (w, rest) = (told(want), other_words(want));
            method_clauses(sentence).into_iter().any(|c| {
                let said = told(c);
                !elsewhere(&own, c) && !states(&w, &rest, &said) && against(&w, &said, c)
            })
        });
    }
    if elsewhere(&own, sentence) {
        return false;
    }
    let words: Vec<String> = words_of(sentence).collect();
    let negated = negated(sentence);
    let names = |name: &str| {
        let name = canonical_fact_text(name);
        !name.is_empty() && sentence.match_indices(name.as_str()).any(|(at, _)| !sentence[..at].chars().next_back().is_some_and(char::is_alphanumeric))
    };
    if !fact.values.is_empty() {
        if !fact.values.iter().any(|v| names(&v.measure)) {
            return false;
        }
        let rows: Vec<&NoteValue> = fact.values.iter().filter(|v| names(&v.row)).collect();
        let theirs: Vec<String> = if rows.is_empty() { fact.values.iter().collect() } else { rows.clone() }.iter().map(|v| canonical_fact_text(&v.raw)).collect();
        let numbers: Vec<&str> = NUMBER.find_iter(sentence).filter(|m| !sentence[..m.start()].chars().next_back().is_some_and(char::is_alphabetic) && !own.contains(m.as_str())).map(|m| m.as_str()).collect();
        return negated && (!rows.is_empty() || !numbers.is_empty()) || numbers.iter().any(|n| !theirs.iter().any(|t| t == n));
    }
    let content: BTreeSet<&String> = own.iter().filter(|w| w.len() > 3 && !["with", "from", "that", "this", "were", "into"].contains(&w.as_str())).collect();
    let shared = content.iter().filter(|w| words.contains(w)).count();
    let name = fact.full_text.split_once(", ").map(|(name, _)| name);
    let about = name.map_or(shared * 2 >= content.len().max(1), |n| names(n) && shared > 1);
    let turned = [("higher", "lower"), ("above", "below"), ("greater", "less"), ("at least", "at most")].iter().any(|(a, b)| full.contains(a) && sentence.contains(b) || full.contains(b) && sentence.contains(a));
    about && (negated && !full.contains("not ") && !full.contains("without") || turned)
}

/// The proof that a paragraph states a fact: its own sentences, a controlled other form of them, or
/// every number paired with its row, measure and group. Words that only stand near each other are none.
// A note removed on a keyword match loses a result without anyone seeing it.
pub fn verify_note_coverage(fact: &NoteFact, paragraph_id: &str, paragraph: &str) -> Option<NoteCoverage> {
    let prose = canonical_fact_text(paragraph);
    let said = sentences(&prose);
    let mut matched: BTreeSet<usize> = BTreeSet::new();
    if fact.values.is_empty() {
        if let Some(found) = definition_coverage(fact, paragraph_id, paragraph) {
            return Some(found);
        }
        matched = fact_evidence(fact, &said)?;
    } else {
        let mut stated = BTreeSet::new();
        for (i, sentence) in said.iter().enumerate() {
            if let Some(found) = paired(sentence, &fact.values) {
                stated.extend(found);
                matched.insert(i);
            }
        }
        // a value told of another setting is another value
        let other = |i: &usize| operating_point(said[*i]).is_some_and(|p| !fact.operating_point.is_empty() && canonical_fact_text(&p) != canonical_fact_text(&fact.operating_point));
        if stated.len() != fact.values.len() || matched.iter().any(other) {
            return None;
        }
    }
    // a paragraph that says it and also says otherwise proves nothing; a sentence on intervals may hold
    // both, so it is read even where it proves
    let both = fact.kind == NoteKind::Interval;
    if said.iter().enumerate().any(|(i, s)| (both || !matched.contains(&i)) && contradicts(fact, s)) {
        return None;
    }
    let matched_text = matched.into_iter().map(|i| format!("{}.", said[i])).collect::<Vec<_>>().join(" ");
    Some(NoteCoverage { fact_id: fact.id, paragraph_id: paragraph_id.to_string(), matched_text, paragraph_hash: content_hash(paragraph.as_bytes()), quoted: false, universal: fact.universal })
}

// ---- one method for the whole study ----

/// Whether what the text says of intervals is one method over the whole study: the note's own, stated
/// by the confirmed card or a record, with no other method, level, unit or count anywhere in it.
fn one_method(fact: &NoteFact, rc: &RecordCard, methods: &[ReportedMethod]) -> bool {
    let mine = told(&canonical_fact_text(&fact.full_text));
    if mine.methods.is_empty() {
        return false;
    }
    let agrees = |want: &BTreeSet<String>, got: &BTreeSet<String>| got.is_empty() || want.is_empty() || got.is_subset(want);
    let fits = |t: &Told| t.methods.is_subset(&mine.methods) && agrees(&mine.units, &t.units) && agrees(&mine.resamples, &t.resamples);
    // what was tried while developing made no reported value
    let ours = || methods.iter().filter(|m| m.family == "interval" && m.source != MethodSource::Development);
    let confirmed = ours().any(|m| m.source != MethodSource::Other && told(&canonical_fact_text(&m.method)).methods == mine.methods);
    // a table that prints another method or level is the exception, whatever the records say
    let tables = rc.cards.iter().all(|card| {
        std::iter::once(&card.measure.interval).chain(&card.notes).all(|text| {
            sentences(&canonical_fact_text(text)).into_iter().filter(|x| INTERVAL_WORD.is_match(x)).all(|x| {
                let t = told(x);
                fits(&t) && agrees(&mine.levels, &t.levels)
            })
        })
    });
    confirmed && tables && ours().all(|m| fits(&told(&canonical_fact_text(&m.method))) && fits(&told(&canonical_fact_text(&m.said))))
}

/// Marks the interval notes whose method the study's own evidence shows made every interval;
/// `methods` is [`crate::draft::claims::reported_methods`] of the same card and its records.
// A sentence that names no other method proves nothing: the other one may simply be untold.
pub fn mark_universal_methods(facts: &mut [NoteFact], rc: &RecordCard, methods: &[ReportedMethod]) {
    for fact in facts.iter_mut().filter(|f| f.kind == NoteKind::Interval && f.values.is_empty()) {
        fact.universal = one_method(fact, rc, methods);
    }
}

/// Whether a clause speaks of all the intervals and of no one kind of value.
fn speaks_of_all(clause: &str) -> bool {
    static ALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:intervals|cis)\b|\b(?:all|every|each)\b[^,;]{0,40}?\b(?:interval|ci)\b|\b(?:interval|ci)\b[^,;]{0,40}?\bfor (?:all|every|each)\b").expect("pattern"));
    static ONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:proportions?|rates?|differences?|ratios?|comparisons?|slopes?|intercepts?|calibration)\b|\b(?:intervals?|cis?)(?: \([a-z]+\))? (?:of|on|around) (?:(?:the|a|an|this) )").expect("pattern"));
    // what may stand before `intervals` without saying whose they are
    const OPEN: [&str; 24] = ["", "the", "all", "every", "each", "our", "these", "those", "as", "with", "and", "we", "of", "report", "reports", "reported", "compute", "computed", "estimated", "give", "gives", "had", "have", "show"];
    static DRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9.]+%|\b(?:confidence|credible|two sided|bootstrap)\b").expect("pattern"));
    static LIMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:only|solely|except|excepting|excluding|apart from|other than|(?:restricted|limited|confined) to)\b").expect("pattern"));
    // `the intervals, including those for rates, were …` adds an example, it does not narrow the intervals to it
    static ASIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\b(?:intervals|cis)(?: \([a-z]+\))?), including ([^,;]+)(,|$)").expect("pattern"));
    if LIMIT.is_match(clause) {
        return false;
    }
    let whole = ASIDE.replace(clause, |m: &regex::Captures| if METHODS.is_match(&m[2]) { m[0].to_string() } else { format!("{}{}", &m[1], if &m[3] == "," { "" } else { &m[3] }) });
    let clause = whole.as_ref();
    let Some(found) = ALL.find(clause) else { return false };
    let bare = DRESS.replace_all(&METHODS.replace_all(&clause[..found.start()], " "), " ").into_owned();
    let before = bare.split_whitespace().next_back().unwrap_or("").trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let quantified = words_of(found.as_str()).any(|x| matches!(x.as_str(), "all" | "every" | "each"));
    (quantified || OPEN.contains(&before.as_str())) && metric_words(clause).is_empty() && !ONE.is_match(clause) && scopes(clause).iter().all(|x| general(x))
}

/// Whether `clause`, a general statement, also covers what `fact` says of one kind of value.
// Both proof paths ask here: a note `for rates` once left by one path and stayed by the other.
pub fn universal_method_covers_scope(fact: &NoteFact, clause: &str) -> bool {
    fact.universal && speaks_of_all(clause) && !negated(clause) && !elsewhere(&own_words(fact), clause)
}

/// Whether the clause itself names what the note holds for.
fn names_scope(w: &Told, c: &Told) -> bool {
    let one = |x: &str| x.strip_suffix('s').unwrap_or(x).to_string();
    let words: BTreeSet<String> = c.words.iter().map(|x| one(x)).collect();
    w.scope.is_subset(&c.scope) || w.scope.iter().flat_map(|x| words_of(x)).all(|x| words.contains(&one(&x)))
}

// ---- a proof a model points at ----

/// The words that say which values a method was used for, when a clause has no `for …`.
const SCOPE_WORDS: [&str; 4] = ["proportions", "rates", "differences", "ratios"];

// Only words that are a measure wherever they stand: `CT` or `lung` at the end of two headings is not.
const METRICS: [&str; 24] = ["auroc", "auc", "auprc", "froc", "map", "dice", "iou", "f1", "accuracy", "sensitivity", "specificity", "precision", "recall", "ppv", "npv", "ece", "mae", "mse", "rmse", "psnr", "ssim", "kappa", "icc", "brier"];

/// The measures a text names, one name each; [`canonical_fact_text`] going in.
fn metric_words(text: &str) -> BTreeSet<String> {
    static BOTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bpositive and negative predictive values?\b").expect("pattern"));
    static PPV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bpositive predictive values?\b").expect("pattern"));
    static NPV: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bnegative predictive values?\b").expect("pattern"));
    static AREA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\barea under the (?:receiver operating characteristic )?curves?\b").expect("pattern"));
    let text = BOTH.replace_all(text, "ppv npv");
    let text = PPV.replace_all(&text, "ppv");
    let text = NPV.replace_all(&text, "npv");
    let text = AREA.replace_all(&text, "auroc");
    text.split(|c: char| !c.is_alphanumeric())
        .filter_map(|w| {
            let w = w.to_lowercase();
            let w = w.strip_suffix('s').filter(|x| METRICS.contains(x)).unwrap_or(&w);
            METRICS.contains(&w).then(|| if w == "auc" { "auroc".to_string() } else { w.to_string() })
        })
        .collect()
}

/// The measures of the columns a note stands at; a note about the whole table: of every column of
/// intervals.
fn noted_metrics(source: &TableSnapshot, candidate: &Candidate, note: &TableNote) -> Vec<String> {
    let columns: BTreeSet<(usize, usize)> = match note.anchors.iter().filter(|a| a.1 == 0 && a.2 > 0).map(|a| (a.0, a.2)).collect::<BTreeSet<_>>() {
        own if !own.is_empty() => own,
        _ => interval_targets(source, candidate),
    };
    let card = canonical_fact_text(&source.card.measure.name);
    columns
        .into_iter()
        .filter_map(|(b, c)| candidate.blocks.get(b)?.first()?.get(c))
        .flat_map(|heading| {
            let heading = canonical_fact_text(heading);
            let own = metric_words(&heading);
            let own = if own.is_empty() { metric_words(&card) } else { own };
            if own.is_empty() { BTreeSet::from([heading]) } else { own }
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The (block, column) places of `candidate` whose values carry intervals.
fn interval_targets(source: &TableSnapshot, candidate: &Candidate) -> BTreeSet<(usize, usize)> {
    let width = source.grid.first().map_or(0, Vec::len);
    let joined = interval_columns(&source.grid, &source.card.measure.interval).0;
    let holds: BTreeSet<usize> = (1..width).filter(|&c| joined.iter().any(|j| j.0 == c) || column_has_intervals(&source.grid, c)).collect();
    candidate
        .placements
        .iter()
        .filter_map(|p| {
            let Destination::Body { block, column, .. } = p.destination else { return None };
            let at = source.cells.iter().position(|c| c.id == p.source).filter(|_| width > 1)?;
            holds.contains(&(1 + at % (width - 1))).then_some((block, column))
        })
        .collect()
}

/// Where the sentences of `text` stand in it, each with its own full stop.
fn sentence_spans(text: &str) -> Vec<(usize, usize)> {
    const SHORT: [&str; 8] = ["vs", "e.g", "i.e", "al", "fig", "eq", "no", "approx"];
    let mut out = vec![];
    let mut from = 0;
    for (at, mark) in text.match_indices(['.', '?', '!']) {
        let rest = &text[at + mark.len()..];
        let next = rest.strip_prefix(' ').and_then(|r| r.chars().next());
        let word = text[from..at].rsplit([' ', '(', '~']).next().unwrap_or_default().to_lowercase();
        // `Fig. 2` and `vs. the other` go on; a sentence starts with a capital, a figure or a command
        let ends = rest.is_empty() || next.is_some_and(|c| c.is_uppercase() || c.is_ascii_digit() || matches!(c, '\\' | '('));
        if ends && !(mark == "." && SHORT.contains(&word.as_str())) {
            out.push((from, at + mark.len()));
            from = at + mark.len() + usize::from(!rest.is_empty());
        }
    }
    if from < text.len() {
        out.push((from, text.len()));
    }
    out
}

/// What of an interval note the quoted sentences state, the whole paragraph beside them: each
/// attribute on its own, the method tied to the values the note stands at.
fn interval_stated(fact: &NoteFact, quoted: &[String], paragraph: &[String]) -> Result<(), EvidenceStatus> {
    let own = own_words(fact);
    let full = canonical_fact_text(&fact.full_text);
    for want in sentences(&full) {
        let (w, rest) = (told(want), other_words(want));
        let ours: BTreeSet<&str> = w.methods.iter().map(|m| family(m)).collect();
        // said of a test, a method is no method of an interval
        let tests = |c: &str, t: &Told| !t.interval && (c.contains(" tests") || c.contains(" test ") && !c.contains(" test set"));
        let other = |c: &str, t: &Told| !t.methods.is_empty() && !t.methods.iter().any(|m| ours.contains(family(m))) && !tests(c, t);
        let named = |c: &str, t: &Told| {
            let mut out = metric_words(c);
            out.extend(t.scope.iter().flat_map(|x| words_of(x)));
            out.extend(words_of(c).filter(|x| SCOPE_WORDS.contains(&x.as_str())));
            out
        };
        // every other method of the paragraph has to say what it was for, and that not be ours
        let scoped: BTreeSet<String> = w.scope.iter().flat_map(|x| words_of(x)).collect();
        let mut others = false;
        for sentence in paragraph {
            for clause in method_clauses(sentence) {
                let said = told(clause);
                if elsewhere(&own, clause) {
                    continue;
                }
                if other(clause, &said) {
                    let theirs = named(clause, &said);
                    if said.scope.iter().any(|x| general(x)) || theirs.iter().any(|x| fact.metrics.contains(x) || scoped.contains(x)) {
                        return Err(EvidenceStatus::Conflict);
                    }
                    if theirs.is_empty() {
                        return Err(EvidenceStatus::Ambiguous);
                    }
                    others = true;
                } else if against(&w, &said, clause) {
                    return Err(EvidenceStatus::Conflict);
                }
            }
        }
        let (mut all, mut attributed, mut scopes_said) = (Told::default(), BTreeSet::new(), BTreeSet::new());
        let mut universal = false;
        for sentence in quoted {
            for clause in method_clauses(sentence) {
                let said = told(clause);
                if other(clause, &said) || !(said.interval || !said.methods.is_empty() || !said.resamples.is_empty()) || elsewhere(&own, clause) {
                    continue;
                }
                if negated(clause) {
                    return Err(EvidenceStatus::Conflict);
                }
                if !said.methods.is_empty() {
                    universal |= universal_method_covers_scope(fact, clause);
                    attributed.extend(named(clause, &said));
                    scopes_said.extend(said.scope.iter().cloned());
                }
                all.methods.extend(said.methods);
                all.levels.extend(said.levels);
                all.resamples.extend(said.resamples);
                all.units.extend(said.units);
                all.words.extend(said.words);
                all.paired |= said.paired;
                all.interval |= said.interval;
                all.confidence |= said.confidence;
                all.credible |= said.credible;
            }
        }
        let same = |want: &BTreeSet<String>, got: &BTreeSet<String>| want.is_empty() || want == got;
        // a paired note may be named by its scope (`for paired comparisons`); an unpaired one never
        let paired = if w.paired { all.paired || scopes_said.iter().any(|x| x.split_whitespace().any(|y| y == "paired")) } else { !all.paired };
        if !(all.interval && (!w.confidence || all.confidence) && w.credible == all.credible && w.methods == all.methods && same(&w.levels, &all.levels) && same(&w.units, &all.units) && same(&w.resamples, &all.resamples) && paired && rest.is_subset(&all.words)) {
            return Err(EvidenceStatus::Missing);
        }
        let metrics = fact.metrics.iter().all(|m| attributed.contains(m));
        // a general statement never takes a note of one kind of value, nor one beside another method
        if !scoped.iter().all(|x| attributed.contains(x)) && (others || !universal) || scoped.is_empty() && others && !metrics {
            return Err(EvidenceStatus::Ambiguous);
        }
        if scoped.is_empty() && !scopes_said.is_empty() && !scopes_said.iter().any(|x| general(x)) && !metrics && !w.paired {
            return Err(EvidenceStatus::Missing);
        }
    }
    Ok(())
}

/// The proof a model points at: each quote stands in the paragraph word for word, in at most two
/// adjacent sentences, and the program itself finds every attribute of the fact in them.
// A model that rewrites a sentence or names a scope of its own would delete a note on its own say-so.
pub fn verify_quoted_evidence(fact: &NoteFact, evidence: &FactEvidence, paragraph_id: &str, paragraph: &str) -> Result<NoteCoverage, EvidenceStatus> {
    if evidence.fact_id != fact.id.to_string() {
        return Err(EvidenceStatus::Missing);
    }
    if evidence.status != EvidenceStatus::Supported {
        return Err(evidence.status);
    }
    let flat = |x: &str| x.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = flat(paragraph);
    let spans = sentence_spans(&text);
    let mut at = BTreeSet::new();
    for quote in evidence.quotes.iter().map(|q| flat(q)) {
        let found = text.find(&quote).filter(|_| !quote.is_empty()).ok_or(EvidenceStatus::Missing)?;
        // the whole sentence is read: a piece cut out of it may have lost its `not`
        at.extend(spans.iter().enumerate().filter(|(_, s)| s.0 < found + quote.len() && found < s.1).map(|(i, _)| i));
    }
    let (Some(&first), Some(&last)) = (at.first(), at.last()) else { return Err(EvidenceStatus::Missing) };
    if last - first > 1 {
        return Err(EvidenceStatus::Missing);
    }
    let matched = text[spans[first].0..spans[last].1].to_string();
    let canonical = |spans: &[(usize, usize)]| spans.iter().map(|s| canonical_fact_text(&text[s.0..s.1]).trim_end_matches('.').to_string()).collect::<Vec<_>>();
    let (said, all) = (canonical(&spans[first..=last]), canonical(&spans));
    if fact.values.is_empty() && fact.kind == NoteKind::Interval {
        interval_stated(fact, &said, &all)?;
    } else {
        if all.iter().enumerate().any(|(i, s)| !(first..=last).contains(&i) && contradicts(fact, s)) {
            return Err(EvidenceStatus::Conflict);
        }
        // no new form of sentence: values and names are read as everywhere else
        verify_note_coverage(fact, paragraph_id, &matched).ok_or(EvidenceStatus::Missing)?;
    }
    Ok(NoteCoverage { fact_id: fact.id, paragraph_id: paragraph_id.to_string(), matched_text: matched, paragraph_hash: content_hash(paragraph.as_bytes()), quoted: true, universal: fact.universal })
}

/// Whether a proof kept with a layout still states its fact, read the way it was proven.
fn stands(fact: &NoteFact, proof: &NoteCoverage) -> bool {
    let fact = &NoteFact { universal: fact.universal || proof.universal, ..fact.clone() };
    if !proof.quoted {
        return verify_note_coverage(fact, &proof.paragraph_id, &proof.matched_text).is_some();
    }
    let again = FactEvidence { fact_id: fact.id.to_string(), quotes: vec![proof.matched_text.clone()], scope: vec![], status: EvidenceStatus::Supported };
    verify_quoted_evidence(fact, &again, &proof.paragraph_id, &proof.matched_text).is_ok()
}

/// Which of `facts` one paragraph states, each proven on its own: one missed does not keep the rest.
pub fn verify_facts(facts: &[NoteFact], paragraph_id: &str, paragraph: &str) -> Vec<NoteCoverage> {
    facts.iter().filter_map(|f| verify_note_coverage(f, paragraph_id, paragraph)).collect()
}

/// Whether some sentence of `paragraph` speaks against `fact`: such a paragraph is not to be taken.
pub fn contradicts_fact(fact: &NoteFact, paragraph: &str) -> bool {
    sentences(&canonical_fact_text(paragraph)).iter().any(|s| contradicts(fact, s))
}

/// The proof of a name note whose long name stands in the paragraph and alone covers the short label
/// ([`NoteFact::label_covered`]); [`verify_note_coverage`] takes it too.
pub fn definition_coverage(fact: &NoteFact, paragraph_id: &str, paragraph: &str) -> Option<NoteCoverage> {
    static CHANGES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ (?:of|from|with|without|except|only|that|which|trained|pretrained|initialized|fine)\b").expect("pattern"));
    if !fact.label_covered {
        return None;
    }
    let long = canonical_fact_text(&fact.identity);
    let long = bare(&long);
    let prose = canonical_fact_text(paragraph);
    let said = sentences(&prose);
    // the long name whole, with nothing before or after it that makes it another thing
    let at = said.iter().position(|s| !negated(s) && places(s, long).any(|(a, b)| begins(&s[..a]) && !CHANGES.is_match(&s[b..])))?;
    if said.iter().enumerate().any(|(i, s)| i != at && contradicts(fact, s)) {
        return None;
    }
    Some(NoteCoverage { fact_id: fact.id, paragraph_id: paragraph_id.to_string(), matched_text: format!("{}.", said[at]), paragraph_hash: content_hash(paragraph.as_bytes()), quoted: false, universal: false })
}

/// Facts several tables hold, each once.
pub fn merge_facts(facts: Vec<NoteFact>) -> Vec<NoteFact> {
    let mut out: Vec<NoteFact> = vec![];
    for fact in facts {
        match out.iter_mut().find(|f| f.id == fact.id) {
            Some(same) => {
                same.table_labels.extend(fact.table_labels.into_iter().filter(|l| !same.table_labels.contains(l)).collect::<Vec<_>>());
                same.source_ids.extend(fact.source_ids.into_iter().filter(|s| !same.source_ids.contains(s)).collect::<Vec<_>>());
                // a label another table makes ambiguous is ambiguous in the paper
                same.label_covered &= fact.label_covered;
                same.shared |= fact.shared || same.kind == NoteKind::Name && same.table_labels.len() > 1;
                same.metrics.extend(fact.metrics.into_iter().filter(|m| !same.metrics.contains(m)).collect::<Vec<_>>());
            }
            None => out.push(fact),
        }
    }
    out
}

/// Ends the id of a candidate whose unit moved from a note into its headings.
pub const FOLDED: &str = "+head";

/// `candidate` without what the coverage proves the text to say; unchanged where nothing is proven.
/// The result is checked with [`verify_sources_with`].
pub fn without_covered_notes(source: &TableSnapshot, candidate: &Candidate, coverage: &[NoteCoverage]) -> Candidate {
    let mut out = candidate.clone();
    for fact in note_facts(source, candidate) {
        let Some(proof) = coverage.iter().find(|c| c.fact_id == fact.id) else { continue };
        if !stands(&fact, proof) {
            continue;
        }
        let Some(i) = out.notes.iter().position(|n| note_facts(source, &Candidate { notes: vec![n.clone()], ..candidate.clone() }).first().is_some_and(|f| f.id == fact.id)) else { continue };
        // a value that is none has nothing to be said: its note stays with the rest
        if out.notes[i].entries.len() != fact.values.len() {
            continue;
        }
        let id = out.notes[i].id;
        for p in &mut out.placements {
            if let Destination::Note { note, .. } = p.destination {
                if note == id {
                    if let Some(value) = fact.values.iter().position(|v| v.source == p.source) {
                        p.destination = Destination::Text { fact: fact.id, value };
                    }
                }
            }
        }
        out.notes[i].entries.clear();
        if fact.short_text.is_empty() {
            out.notes.remove(i);
        } else {
            out.notes[i].text = fact.short_text.clone();
        }
    }
    if out != *candidate {
        // what the text took may leave a level or a list that now reads as one note
        tell_once(source, &mut out);
        let text = serde_json::to_string(&(&out.blocks, &out.notes, &out.placements)).unwrap_or_default();
        out.id = format!("{}-text-{}", candidate.id, content_hash(text.as_bytes()));
    }
    out
}

// ---- into the caption ----

/// A note that says what one column's numbers are counted per.
static PER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?) per (1,000|100,000|100) (.+?)\.$").expect("pattern"));

/// What may follow a phrase the program adds words to: the end, a mark, or a word that starts a new
/// part of the sentence.
// Before any other word the phrase is part of a longer name (`alert thresholds`).
fn closes(rest: &str) -> bool {
    let rest = rest.trim_start();
    let word = rest.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_lowercase();
    rest.is_empty() || rest.starts_with(['.', ',', ';', ':', ')']) || ["for", "of", "on", "in", "at", "across", "among", "and", "or", "by", "with", "under", "from"].contains(&word.as_str())
}

/// The caption with the unit of `note` in place of the measure it names: `alert burden` reads `alerts
/// per 1,000 wug images`. One column is meant and the caption names that measure once.
// The count per so many stood alone under every operating-point table.
fn unit_caption(candidate: &Candidate, caption: &str, note: &TableNote) -> Option<String> {
    let said = PER.captures(&note.text)?;
    let measure = canonical_fact_text(&said[1]);
    let stem = measure.strip_suffix('s').unwrap_or(&measure);
    let at = columns_of(note);
    let heads: Vec<(usize, usize, String)> = candidate.blocks.iter().enumerate().flat_map(|(b, g)| g.first().into_iter().flatten().enumerate().map(move |(c, h)| (b, c, canonical_fact_text(h)))).collect();
    // its own columns are headed by the measure, and no other heading holds the word
    let one = heads.iter().all(|(b, c, h)| if at.contains(&(*b, *c)) { *h == measure } else { !h.contains(stem) || *h == measure });
    if at.is_empty() || at.len() != note.anchors.len() || !one {
        return None;
    }
    let word = Regex::new(&format!(r"(?i)\b{}", regex::escape(stem))).ok()?;
    let phrase = Regex::new(&format!(r"(?i)\b{}s?(?: (?:burden|rate|count|volume))?\b", regex::escape(stem))).ok()?;
    let found = phrase.find(caption)?;
    let before = caption[..found.start()].trim_end();
    let last = before.rsplit(|c: char| c.is_whitespace()).next().unwrap_or_default().to_lowercase();
    // after `an`, or after a word that narrows it (`false alert`), the plural would say something else
    let free = before.is_empty() || before.ends_with([',', ':', ';', '(']) || ["and", "or", "the", "of", "with"].contains(&last.as_str());
    if word.find_iter(caption).count() != 1 || !free || !closes(&caption[found.end()..]) {
        return None;
    }
    let mut unit = format!("{} per {} {}", said[1].to_lowercase(), &said[2], &said[3]);
    if found.as_str().starts_with(char::is_uppercase) {
        unit = format!("{}{}", unit[..1].to_uppercase(), &unit[1..]);
    }
    Some(format!("{}{unit}{}", &caption[..found.start()], &caption[found.end()..]))
}

/// The caption with the level of `note` after its words for the performance, naming the measures it
/// applies to: `performance (95% CIs for sensitivity and specificity)`.
// A heading with its unit and level is wider than one line, so the level stayed one more note.
fn level_caption(source: &TableSnapshot, candidate: &Candidate, caption: &str, note: &TableNote) -> Option<String> {
    static PERFORMANCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bperformance(?: (?:metrics|measures|results|estimates))?\b").expect("pattern"));
    let level = LEVEL.captures(&note.text)?[1].to_string();
    let mut at = columns_of(note);
    if at.len() != note.anchors.len() {
        return None;
    }
    if note.anchors.is_empty() {
        at = interval_targets(source, candidate);
    }
    let found = PERFORMANCE.find(caption)?;
    if at.is_empty() || INTERVAL_WORD.is_match(caption) || PERFORMANCE.find_iter(caption).count() != 1 || !closes(&caption[found.end()..]) {
        return None;
    }
    let name = |b: usize, c: usize| {
        let head = candidate.blocks.get(b)?.first()?.get(c)?;
        let bare = head.rsplit_once(" (").filter(|_| head.ends_with(')')).map_or(head.as_str(), |(x, _)| x).trim();
        let plain = bare.split_whitespace().count() <= 3 && bare.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '\''));
        // a word of ordinary case goes on in lower case; `PPV` and a person's name do not
        let first = bare.split([' ', '-']).next().unwrap_or_default();
        let ordinary = first.chars().skip(1).all(char::is_lowercase) && !["Dice", "Brier", "Youden", "Cohen", "Hosmer"].contains(&first);
        let mut chars = bare.chars();
        let said = match chars.next() {
            Some(c) if ordinary => c.to_lowercase().chain(chars).collect(),
            _ => bare.to_string(),
        };
        (plain && !bare.is_empty()).then_some(said)
    };
    let mut names: Vec<String> = vec![];
    for &(b, c) in &at {
        let said = name(b, c)?;
        if !names.contains(&said) {
            names.push(said);
        }
    }
    // the same name over a column the level does not stand at would claim it for that one too
    let elsewhere = candidate.blocks.iter().enumerate().any(|(b, g)| (1..g.first().map_or(0, Vec::len)).any(|c| !at.contains(&(b, c)) && name(b, c).is_some_and(|x| names.contains(&x))));
    if elsewhere {
        return None;
    }
    let list = match names.as_slice() {
        [one] => one.clone(),
        [a, b] => format!("{a} and {b}"),
        [head @ .., tail] => format!("{}, and {tail}", head.join(", ")),
        [] => return None,
    };
    Some(format!("{} ({level}s for {list}){}", &caption[..found.end()], &caption[found.end()..]))
}

/// `candidate` with a unit, a level, or both said in the words of its caption instead of a note: the
/// most moved first. Empty where the caption's words take neither.
// Only the print changes. The caller measures the caption and keeps the note where it grows too long.
pub fn caption_moves(source: &TableSnapshot, candidate: &Candidate) -> Vec<Candidate> {
    // the card's own words, or what an earlier move of this very layout made of them
    let caption = candidate.caption.clone().unwrap_or_else(|| source.caption.clone());
    let moved = |from: &Candidate, caption: &str, unit: bool| {
        from.notes.iter().filter(|n| n.entries.is_empty()).find_map(|note| {
            let said = if unit { unit_caption(from, caption, note) } else { level_caption(source, from, caption, note) }?;
            let mut out = from.clone();
            out.notes.retain(|n| n.id != note.id);
            out.caption = Some(said.clone());
            let text = serde_json::to_string(&(&out.blocks, &out.notes, &out.placements, &out.caption)).unwrap_or_default();
            out.id = format!("{}-caption-{}{FOLDED}", candidate.id, &content_hash(text.as_bytes())[..8]);
            Some((out, said))
        })
    };
    let unit = moved(candidate, &caption, true);
    let level = moved(candidate, &caption, false);
    let both = unit.as_ref().and_then(|(u, said)| moved(u, said, false));
    both.into_iter().chain(unit).chain(level).map(|x| x.0).filter(|c| verify_sources(source, c).is_ok()).collect()
}

/// The two kinds of metric note of one table said as one, where every column has its metric told:
/// `Values are AUROC except for localization measures, which report FROC for wug findings.`
// Two notes on the metrics under a table of one general and one training note was one too many.
fn merge_metrics(c: &Candidate) -> Candidate {
    static ALL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Values are ([A-Za-z0-9-]+)\.$").expect("pattern"));
    static ONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([^,]+), ([A-Za-z0-9-]+) for (.+?)\.$").expect("pattern"));
    let metric = |x: &str| Some(metric_words(&x.to_lowercase())).filter(|m| m.len() == 1);
    let all: Vec<&TableNote> = c.notes.iter().filter(|n| n.entries.is_empty() && ALL.captures(&n.text).is_some_and(|m| metric(&m[1]).is_some())).collect();
    let one: Vec<&TableNote> = c.notes.iter().filter(|n| n.entries.is_empty() && ONE.captures(&n.text).is_some_and(|m| metric(&m[2]).is_some())).collect();
    let ([all], [one]) = (all.as_slice(), one.as_slice()) else { return c.clone() };
    let (Some(said), Some(other)) = (ALL.captures(&all.text), ONE.captures(&one.text)) else { return c.clone() };
    let (most, few) = (columns_of(all), columns_of(one));
    let name = canonical_fact_text(&other[1]);
    let known = most.len() == all.anchors.len() && few.len() == one.anchors.len() && !most.is_empty() && !few.is_empty() && most.is_disjoint(&few) && value_columns(&c.blocks) == most.union(&few).copied().collect();
    // the exception's name singles out exactly its columns, and no heading says another metric
    let singled = value_columns(&c.blocks).into_iter().all(|(b, k)| {
        let head = canonical_fact_text(&c.blocks[b][0][k]);
        let mine = few.contains(&(b, k));
        let own = metric(if mine { &other[2] } else { &said[1] }).unwrap_or_default();
        places(&head, &name).next().is_some() == mine && metric_words(&head).is_subset(&own)
    });
    if !known || !singled {
        return c.clone();
    }
    let text = format!("Values are {} except for {} measures, which report {} for {}.", &said[1], other[1].to_lowercase(), &other[2], &other[3]);
    let (keep, gone) = (all.id, one.id);
    let mut out = c.clone();
    out.notes.retain(|n| n.id != gone);
    for note in out.notes.iter_mut().filter(|n| n.id == keep) {
        note.text = text.clone();
        note.anchors.clear();
    }
    let text = serde_json::to_string(&(&out.blocks, &out.notes, &out.placements)).unwrap_or_default();
    out.id = format!("{}-metrics-{}", c.id, content_hash(text.as_bytes()));
    out
}

// ---- told once ----

/// Whether what stands for a name or its long name is among the words of `text`.
fn compared(text: &str, name: &str, long: &str) -> bool {
    let text = canonical_fact_text(text);
    [name, long].iter().map(|x| canonical_fact_text(x)).any(|x| !bare(&x).is_empty() && places(&text, bare(&x)).next().is_some())
}

/// Marks the names whose label or long name stands in `written` (Results and Discussion) as shared.
pub fn mark_shared_names(facts: &mut [NoteFact], written: &str) {
    for fact in facts.iter_mut().filter(|f| f.kind == NoteKind::Name) {
        fact.shared |= compared(written, &fact.subject, &fact.identity);
    }
}

/// Whether the caption already says all a note of this fact says: a name tied there to what it is, or
/// the label beside a long name that alone holds its words.
// A definition in the body alone is none: a table is read without its page.
pub fn caption_covers_fact(caption: &str, fact: &NoteFact) -> bool {
    matches!(fact.kind, NoteKind::Name | NoteKind::Definition) && fact.values.is_empty() && (fact.kind == NoteKind::Definition || compared(caption, &fact.subject, "")) && verify_note_coverage(fact, "caption", caption).is_some()
}

/// Whether the caption gives `long` for `short`, and nothing else for it.
fn caption_defines(caption: &str, short: &str, long: &str) -> bool {
    let (caption, short, long) = (canonical_fact_text(caption), canonical_fact_text(short), canonical_fact_text(long));
    let one = |x: &str| words_of(x).map(|w| w.strip_suffix('s').map(str::to_string).unwrap_or(w)).collect::<Vec<_>>();
    let want = one(&long);
    let mut found = 0;
    // `long (short)`: the words before the bracket are it
    for (at, _) in caption.match_indices(&format!("({short})")).chain(caption.match_indices(&format!("({short}s)"))) {
        let before = one(&caption[..at]);
        if !before.ends_with(&want) {
            // `short (long)` reads the same from the other side
            return false;
        }
        found += 1;
    }
    for (at, open) in caption.match_indices(&format!("{short} (")) {
        let inside = caption[at + open.len()..].split(')').next().unwrap_or_default();
        if one(inside) != want {
            return false;
        }
        found += 1;
    }
    found > 0 && !want.is_empty()
}

/// Whether the caption states what a `Values are differences in x.` note says: the measure, that
/// they are differences, and what is held against what.
fn caption_states_difference(caption: &str, measure: &str) -> bool {
    static AGAINST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b(?:relative to|versus|vs\.?|minus|against|compared (?:with|to)|between)\s+\S").expect("pattern"));
    static DIFFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bdifferences?\b|[δ∆]").expect("pattern"));
    let (caption, want) = (canonical_fact_text(caption), metric_words(&canonical_fact_text(measure)));
    !want.is_empty() && want.is_subset(&metric_words(&caption)) && DIFFERENCE.is_match(&caption) && AGAINST.is_match(&caption)
}

/// The columns, as (block, column), a note stands at; empty for one about the whole table.
fn columns_of(note: &TableNote) -> BTreeSet<(usize, usize)> {
    note.anchors.iter().filter(|a| a.1 == 0 && a.2 > 0).map(|a| (a.0, a.2)).collect()
}

fn value_columns(blocks: &[Vec<Vec<String>>]) -> BTreeSet<(usize, usize)> {
    blocks.iter().enumerate().flat_map(|(b, g)| (1..g.first().map_or(0, Vec::len)).map(move |c| (b, c))).collect()
}

/// `text` printed lines at the width of a page, as [`note_warnings`] counts them.
fn note_lines(text: &str) -> usize {
    visible_len(text).div_ceil(ROW_CHARS_AT.0 as usize + 12)
}

fn words_set(text: &str) -> BTreeSet<String> {
    words_of(&canonical_fact_text(text)).filter(|w| !["a", "an", "the"].contains(&w.as_str())).collect()
}

/// A direction note and the notes on the rows it subtracts: the rows' short names in it, or their
/// own notes gone where it names them in full, whichever prints fewer lines.
// A difference row that spells both rows out again says each name three times under one table.
fn direction_once(c: &mut Candidate) {
    static PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^(.*?\bDifferences are )(.+?) minus (.+?)(\.(?: .*)?)$").expect("pattern"));
    let label = |b: usize, r: usize| c.blocks.get(b).and_then(|g| g.get(r)).and_then(|x| x.first()).map(String::as_str);
    // elsewhere the direction is no definition of the rows' names, and they keep their own
    if !c.blocks.iter().flat_map(|g| g.iter().skip(1)).any(|r| r.first().is_some_and(|l| l.trim().to_lowercase().starts_with("difference"))) {
        return;
    }
    let found = c.notes.iter().enumerate().find_map(|(i, n)| PAIR.captures(&n.text).filter(|_| n.entries.is_empty()).map(|m| (i, [1, 2, 3, 4].map(|k| m[k].to_string()))));
    let Some((at, [lead, first, second, tail])) = found else { return };
    let sides = [words_set(&first), words_set(&second)];
    // each side's row: the one note at row names alone whose words that side holds and the other not
    let row_note = |side: usize| {
        let mut theirs = c.notes.iter().enumerate().filter(|(i, n)| {
            let words = words_set(&n.text);
            *i != at && n.entries.is_empty() && !n.anchors.is_empty() && n.anchors.iter().all(|a| a.1 > 0 && a.2 == 0) && words.len() > 2 && words.is_subset(&sides[side]) && !words.is_subset(&sides[1 - side])
        });
        let one = theirs.next()?;
        theirs.next().is_none().then_some(one.0)
    };
    let (Some(a), Some(b)) = (row_note(0), row_note(1)) else { return };
    let printed = |i: usize| c.notes[i].anchors.first().and_then(|x| label(x.0, x.1));
    let (Some(one), Some(two)) = (printed(a), printed(b)) else { return };
    let short = format!("{lead}{one} minus {two}{tail}");
    let kept = note_lines(&short) + note_lines(&c.notes[a].text) + note_lines(&c.notes[b].text);
    // the rows' names are told apart by the long sentence alone only where each side holds one of them
    let maps = |name: &str, side: usize| words_set(name).is_subset(&sides[side]) && !words_set(name).is_subset(&sides[1 - side]);
    if maps(one, 0) && maps(two, 1) && note_lines(&c.notes[at].text) <= kept {
        let mut gone = [a, b];
        gone.sort_unstable();
        c.notes.remove(gone[1]);
        c.notes.remove(gone[0]);
    } else if short.len() < c.notes[at].text.len() {
        c.notes[at].text = short;
    }
}

/// Every fact of `c` told once; see [`consolidate_notes`].
fn tell_once(source: &TableSnapshot, c: &mut Candidate) {
    // the same words twice are one note, at all their places
    let mut i = 0;
    while i < c.notes.len() {
        let mut j = i + 1;
        while j < c.notes.len() {
            if c.notes[i].entries.is_empty() && c.notes[j].entries.is_empty() && canonical_fact_text(&c.notes[i].text) == canonical_fact_text(&c.notes[j].text) {
                let again = c.notes.remove(j);
                // one about the whole table covers every place
                let whole = c.notes[i].anchors.is_empty() || again.anchors.is_empty();
                let anchors: BTreeSet<NoteAnchor> = c.notes[i].anchors.iter().copied().chain(again.anchors).collect();
                c.notes[i].anchors = if whole { vec![] } else { anchors.into_iter().collect() };
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    // what the caption already gives
    let caption = &source.caption;
    let mut i = 0;
    while i < c.notes.len() {
        let text = c.notes[i].text.trim().trim_end_matches('.').to_string();
        let items: Vec<&str> = text.split("; ").collect();
        if c.notes[i].entries.is_empty() && !text.is_empty() && items.iter().all(|x| abbreviation(x).is_some()) {
            let left: Vec<&str> = items.iter().copied().filter(|x| !abbreviation(x).is_some_and(|(short, long)| caption_defines(caption, short, long))).collect();
            if left.len() < items.len() {
                if left.is_empty() {
                    c.notes.remove(i);
                    continue;
                }
                c.notes[i].text = format!("{}.", left.join("; "));
            }
        }
        i += 1;
    }
    // the abbreviations left are one list, which takes no letter
    let lists: Vec<usize> = (0..c.notes.len()).filter(|&i| c.notes[i].entries.is_empty() && !c.notes[i].text.is_empty() && c.notes[i].text.trim_end_matches('.').split("; ").all(|x| abbreviation(x).is_some())).collect();
    if let [first, rest @ ..] = &lists[..] {
        let mut items: Vec<String> = vec![];
        for &i in &lists {
            for item in c.notes[i].text.trim_end_matches('.').split("; ") {
                if !items.iter().any(|x| x.eq_ignore_ascii_case(item)) {
                    items.push(item.to_string());
                }
            }
        }
        // one short form with two expansions stays where each is meant
        let shorts: BTreeSet<&str> = items.iter().filter_map(|x| abbreviation(x).map(|a| a.0)).collect();
        if shorts.len() == items.len() {
            c.notes[*first].text = format!("{}.", items.join("; "));
            c.notes[*first].anchors.clear();
            for &i in rest.iter().rev() {
                c.notes.remove(i);
            }
        }
    }
    let named: Vec<NoteId> = note_facts(source, c).iter().zip(c.notes.iter().filter(|n| note_kind(n, &printed_names(c)).may_leave())).filter(|(f, _)| caption_covers_fact(caption, f)).map(|(_, n)| n.id).collect();
    c.notes.retain(|n| !named.contains(&n.id));
    // the measure: said by the caption with its comparison, or by the definition of the same columns
    static VALUES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Values are (differences in )?(.+)\.$").expect("pattern"));
    let columns = value_columns(&c.blocks);
    let mut i = 0;
    while i < c.notes.len() {
        let gone = VALUES.captures(&c.notes[i].text).filter(|_| c.notes[i].entries.is_empty()).is_some_and(|m| {
            let at = columns_of(&c.notes[i]);
            let metric = metric_words(&canonical_fact_text(&m[2]));
            if m.get(1).is_some() {
                return (c.notes[i].anchors.is_empty() || columns.is_subset(&at)) && caption_states_difference(caption, &m[2]);
            }
            // `x, METRIC for …` under the name of each of those columns: more than the same word
            !at.is_empty()
                && c.notes.iter().any(|n| {
                    let Some((name, what)) = n.text.split_once(", ") else { return false };
                    let lead = what.split(" for ").next().unwrap_or_default();
                    what.contains(" for ") && !metric.is_empty() && metric_words(&canonical_fact_text(lead)) == metric && lead.split_whitespace().count() == 1 && at.is_subset(&columns_of(n)) && columns_of(n).iter().any(|&(b, k)| c.blocks[b][0][k].eq_ignore_ascii_case(name))
                })
        });
        if gone {
            c.notes.remove(i);
        } else {
            i += 1;
        }
    }
    direction_once(c);
    // a level alone is said with the number format of the very columns it stands at, and otherwise
    // stays its own note: in front of an unrelated one it read as that note's
    static FORMAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Values are (?:percentages?(?: points)?|proportions|counts|means|medians)\.$").expect("pattern"));
    if let Some((level, said)) = c.notes.iter().enumerate().filter(|(_, n)| n.entries.is_empty()).find_map(|(i, n)| Some((i, LEVEL.captures(&n.text)?[1].to_string()))) {
        let stands: BTreeSet<NoteAnchor> = c.notes[level].anchors.iter().copied().collect();
        if let Some(format) = c.notes.iter().position(|n| n.entries.is_empty() && FORMAT.is_match(&n.text) && n.anchors.iter().copied().collect::<BTreeSet<_>>() == stands) {
            c.notes[format].text = format!("{} ({said}).", c.notes[format].text.trim_end_matches('.'));
            c.notes.remove(level);
        }
    }
    level_once(c);
}

/// The level a note says and nothing else of the intervals, alone or behind a number format:
/// (percentage, `CI`, `CrI` or `intervals`).
fn level_said(text: &str) -> Option<(String, String)> {
    static SAID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:Values are [a-z ]+ \()?([0-9.]+)% (CI|CrI|intervals)(?: in parentheses)?\)?\.$").expect("pattern"));
    SAID.captures(text).map(|m| (m[1].to_string(), m[2].to_string()))
}

/// One level for the same columns stands once: what a heading or another note says of them already
/// leaves. Another percentage, a credible beside a confidence interval, or other columns stay.
// A method note cut down to `95% intervals.` stood under the `95% CI.` the program had written.
fn level_once(c: &mut Candidate) {
    // `intervals` says the least: either of the other two says it too
    let covers = |more: &str, less: &str| more == less || less == "intervals";
    let headed = |c: &Candidate, n: &TableNote, percent: &str, kind: &str| {
        static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\([^()]*?\b([0-9.]+)% (CI|CrI)\)$").expect("pattern"));
        !n.anchors.is_empty() && n.anchors.iter().all(|&(b, r, k)| r == 0 && c.blocks.get(b).and_then(|g| g.first()?.get(k)).and_then(|h| HEAD.captures(h)).is_some_and(|m| m[1] == *percent && covers(&m[2], kind)))
    };
    let mut i = 0;
    while i < c.notes.len() {
        let note = &c.notes[i];
        // one behind a number format says the format too, so it is never the one to go
        let gone = level_said(&note.text).filter(|_| note.entries.is_empty() && !note.text.starts_with("Values are")).is_some_and(|(percent, kind)| {
            let at: BTreeSet<NoteAnchor> = note.anchors.iter().copied().collect();
            headed(c, note, &percent, &kind)
                || c.notes.iter().enumerate().any(|(j, other)| {
                    j != i && other.entries.is_empty() && other.anchors.iter().copied().collect::<BTreeSet<_>>() == at && level_said(&other.text).is_some_and(|(p, k)| p == percent && covers(&k, &kind))
                })
        });
        if gone {
            c.notes.remove(i);
        } else {
            i += 1;
        }
    }
}

/// A note that names the level of the intervals and nothing else.
static LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^((?:[0-9.]+% )?(?:CI|CrI))(?: in parentheses)?\.$").expect("pattern"));

/// `head` with `unit` in its brackets, beside one already there.
fn add_unit(head: &str, unit: &str) -> String {
    match head.strip_suffix(')').filter(|x| x.ends_with("(%") || x.ends_with("CI") || x.ends_with("CrI")) {
        Some(open) => format!("{open}, {unit})"),
        None => format!("{head} ({unit})"),
    }
}

/// `candidate` with each fact told once: notes the caption covers or another note repeats are gone,
/// their anchors kept; unchanged where nothing repeats. Ids never change, and no value moves.
pub fn consolidate_notes(source: &TableSnapshot, candidate: &Candidate) -> Candidate {
    let mut out = candidate.clone();
    tell_once(source, &mut out);
    if out != *candidate {
        let text = serde_json::to_string(&(&out.blocks, &out.notes, &out.placements)).unwrap_or_default();
        out.id = format!("{}-once-{}", candidate.id, content_hash(text.as_bytes()));
    }
    out
}

/// `candidate` with a short unit, metric or level in the headings of its value columns in place of the
/// note that said it; none where nothing can move. The caller measures it, and keeps `candidate` where
/// it does not fit.
pub fn fold_into_heads(source: &TableSnapshot, candidate: &Candidate) -> Option<Candidate> {
    fold(source, candidate, true)
}

/// [`fold_into_heads`]; without `levels` the level of the intervals stays a note of its own.
fn fold(source: &TableSnapshot, candidate: &Candidate, levels: bool) -> Option<Candidate> {
    static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Values are percentages(?: \(((?:[0-9.]+% )?(?:CI|CrI))\))?\.$").expect("pattern"));
    static VALUES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Values are ([A-Za-z0-9-]+)\.$").expect("pattern"));
    let mut out = candidate.clone();
    let mut gone = vec![];
    // the level of a joined note that stays behind its unit
    let mut left: Vec<(NoteId, String)> = vec![];
    let leveled = |head: &mut String, level: &str| {
        if !INTERVAL_WORD.is_match(head) {
            *head = add_unit(head, level);
        }
    };
    // a level goes last, into the brackets a unit opened
    let mut notes: Vec<&TableNote> = candidate.notes.iter().filter(|n| n.entries.is_empty()).collect();
    notes.sort_by_key(|n| LEVEL.is_match(&n.text));
    for note in notes {
        let level = LEVEL.captures(&note.text);
        let mut at = columns_of(note);
        if at.len() != note.anchors.len() {
            continue;
        }
        // a level said of the whole table stands over every column of intervals
        if note.anchors.is_empty() && level.is_some() {
            at = interval_targets(source, candidate);
        }
        if at.is_empty() || at.iter().any(|&(b, c)| out.blocks.get(b).and_then(|g| g.first()).and_then(|h| h.get(c)).is_none()) {
            continue;
        }
        if let Some(m) = PERCENT.captures(&note.text) {
            for &(b, c) in &at {
                let head = &mut out.blocks[b][0][c];
                if !names_percent(head) {
                    *head = add_unit(head, "%");
                }
                if let Some(level) = m.get(1).filter(|_| levels) {
                    leveled(head, level.as_str());
                }
            }
            if let Some(level) = m.get(1).filter(|_| !levels) {
                left.push((note.id, format!("{}.", level.as_str())));
                continue;
            }
        } else if let Some(m) = level.filter(|_| levels) {
            for &(b, c) in &at {
                leveled(&mut out.blocks[b][0][c], &m[1]);
            }
        } else if let Some(m) = PER.captures(&note.text) {
            // what is counted per so many has to be said at the table already
            let told: BTreeSet<String> = words_set(&source.caption).into_iter().chain(at.iter().flat_map(|&(b, c)| words_set(&candidate.blocks[b][0][c]))).collect();
            let named = |b: usize, c: usize| canonical_fact_text(&candidate.blocks[b][0][c]) == canonical_fact_text(&m[1]);
            if !words_set(&m[3]).is_subset(&told) || !at.iter().all(|&(b, c)| named(b, c)) {
                continue;
            }
            for &(b, c) in &at {
                out.blocks[b][0][c] = format!("{}/{}", candidate.blocks[b][0][c], &m[2]);
            }
        } else if let Some(m) = VALUES.captures(&note.text).filter(|m| !metric_words(&m[1].to_lowercase()).is_empty()) {
            // a metric stands over the values it measured: never over the row names, which it does not
            // describe, and never beside another metric (the AUROC under `FROC` read as one of them)
            let metric = metric_words(&m[1].to_lowercase());
            let own = |head: &str| metric_words(&canonical_fact_text(head));
            if !at.iter().all(|&(b, c)| own(&out.blocks[b][0][c]).is_subset(&metric)) {
                continue;
            }
            for &(b, c) in &at {
                let head = &mut out.blocks[b][0][c];
                if !metric.is_subset(&own(head)) {
                    *head = format!("{head} {}", &m[1]);
                }
            }
        } else {
            continue;
        }
        gone.push(note.id);
    }
    if gone.is_empty() && left.is_empty() {
        return None;
    }
    out.notes.retain(|n| !gone.contains(&n.id));
    for (id, text) in left {
        if let Some(note) = out.notes.iter_mut().find(|n| n.id == id) {
            note.text = text;
        }
    }
    let text = serde_json::to_string(&(&out.blocks, &out.notes, &out.placements)).unwrap_or_default();
    out.id = format!("{}-{}{FOLDED}", candidate.id, &content_hash(text.as_bytes())[..8]);
    Some(out)
}

/// Each candidate that can say a unit in its headings, as that first and then as it was.
// The note is one more line under every such table; too wide a heading is measured and falls back, and
// a heading too long for its unit and level still takes the unit.
fn with_folded(source: &TableSnapshot, candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates
        .into_iter()
        .flat_map(|c| {
            let full = fold(source, &c, true);
            let units = fold(source, &c, false).filter(|u| full.as_ref().is_none_or(|f| f.id != u.id));
            // the headings are tried first; only then are two notes on the metrics one
            full.into_iter().chain(units).map(|f| merge_metrics(&f)).filter(|f| verify_sources(source, f).is_ok()).chain([merge_metrics(&c)])
        })
        .collect()
}

// ---- candidates ----

#[derive(Clone)]
struct Head {
    text: String,
    marks: BTreeSet<NoteId>,
}

#[derive(Clone)]
struct Line {
    /// The grid row it came from; none for a group row the program or a proposal added.
    row: Option<usize>,
    group: bool,
    text: String,
    marks: BTreeSet<NoteId>,
}

/// A table being made smaller: which notes each label points at, which columns left, where it is cut.
#[derive(Clone)]
struct Draft<'a> {
    source: &'a TableSnapshot,
    heads: Vec<Head>,
    lines: Vec<Line>,
    notes: BTreeMap<NoteId, String>,
    /// The notes the program adds: one nothing points at any more goes; the card's own stay.
    defined: BTreeSet<NoteId>,
    moved: Vec<usize>,
    /// The notes on rows now reading `Difference`, each with the row name it stands for.
    compared: Vec<(NoteId, String)>,
    /// The notes on a shared `delta x`, each with its `x`.
    difference: Vec<(NoteId, String)>,
    /// Empty: one block.
    blocks: Vec<Vec<usize>>,
    /// Estimate, lower and upper columns printed as one, under the estimate's heading.
    joined: Vec<(usize, usize, usize)>,
    /// The card's notes that only named two bounds, now said as the level.
    bounds_said: BTreeSet<NoteId>,
}

impl<'a> Draft<'a> {
    fn of(source: &'a TableSnapshot) -> Draft<'a> {
        let card = &source.card;
        let mut defined = BTreeSet::new();
        let mut label = |text: &str, heading: bool| {
            let (text, own, ids) = marks(text, heading);
            defined.extend(ids.iter().copied());
            (text, own.into_iter().chain(ids).collect::<BTreeSet<_>>())
        };
        let heads = card.grid.first().into_iter().flatten().map(|h| label(h, true)).map(|(text, marks)| Head { text, marks }).collect();
        let lines = card
            .grid
            .iter()
            .enumerate()
            .skip(1)
            .map(|(r, row)| {
                let (text, marks) = label(row.first().map_or("", String::as_str), false);
                Line { row: Some(r), group: is_group_row(&source.grid[r]), text, marks }
            })
            .collect();
        let notes = card.notes.iter().enumerate().filter(|(_, t)| !t.trim().is_empty()).map(|(i, t)| (i + 1, t.trim().to_string())).collect();
        let mut draft = Draft { source, heads, lines, notes, defined, moved: vec![], compared: vec![], difference: vec![], blocks: vec![], joined: vec![], bounds_said: BTreeSet::new() };
        draft.join_intervals();
        draft
    }

    /// Before anything is renamed or cut: what the bounds' headings said goes to the estimate's.
    fn join_intervals(&mut self) {
        self.joined = interval_columns(&self.source.grid, &self.source.card.measure.interval).0;
        for (estimate, low, high) in self.joined.clone() {
            let theirs: Vec<NoteId> = self.heads[low].marks.iter().chain(&self.heads[high].marks).copied().filter(|id| !self.defined.contains(id)).collect();
            self.heads[estimate].marks.extend(theirs);
        }
        self.restate_bounds();
    }

    /// `Lower and upper bounds of the 95% confidence interval` over one column reads `95% CI`; whatever
    /// else the note says stays. Only the printed note changes, never the card's.
    // Two columns that are one now are no longer there to be explained.
    fn restate_bounds(&mut self) {
        static BOUNDS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)^(?:the )?lower and upper (?:bounds?|limits?) (?:of|for) (?:the )?(?:(?P<level>[0-9]{2}(?:\.[0-9]+)?)\s*(?:%|percent)\s*)?(?P<kind>confidence|credible) intervals?\b").expect("pattern")
        });
        let stated = percents(&self.source.card.measure.interval);
        for (id, text) in self.notes.iter_mut().filter(|(id, _)| !self.defined.contains(id)) {
            let carriers: Vec<usize> = (0..self.heads.len()).filter(|&c| self.heads[c].marks.contains(id)).collect();
            let bounds: Vec<usize> = carriers.iter().copied().filter(|&c| self.joined.iter().any(|j| j.1 == c || j.2 == c)).collect();
            // also at a column that is no joined bound: there it still says what it says
            if bounds.is_empty() || carriers.iter().any(|c| !bounds.contains(c) && !self.joined.iter().any(|j| j.0 == *c)) || self.lines.iter().any(|l| l.marks.contains(id)) {
                continue;
            }
            let Some(m) = BOUNDS.captures(text) else { continue };
            let level = m.name("level").map(|l| l.as_str().to_string()).or_else(|| bounds.iter().flat_map(|&c| heading_levels(heading_note(&self.source.grid[0][c]).0)).next()).or_else(|| (stated.len() == 1).then(|| stated.first().cloned()).flatten());
            let kind = if m["kind"].eq_ignore_ascii_case("credible") { "CrI" } else { "CI" };
            let rest = text[m[0].len()..].to_string();
            *text = match level {
                Some(level) => format!("{level}% {kind}{rest}"),
                None => format!("{kind}{rest}"),
            };
            self.bounds_said.insert(*id);
        }
    }

    /// A column printed inside another's.
    fn hidden(&self, c: usize) -> bool {
        self.joined.iter().any(|j| j.1 == c || j.2 == c)
    }

    /// Whether the values of column `c` may leave the body: never the comparison the table is read for.
    // A difference or the main measure in a footnote hides the claim the table is there to show.
    fn may_move(&self, c: usize) -> bool {
        let heading = heading_note(&self.source.grid[0][c]).0;
        let name = self.source.card.measure.name.trim();
        let main = !name.is_empty() && !is_threshold(heading) && !is_inferential(heading) && Regex::new(&format!(r"(?i)\b{}\b", regex::escape(name))).is_ok_and(|w| w.is_match(heading));
        !(main || is_contrast(heading) || self.joined.iter().any(|j| j.0 == c))
    }

    fn next_id(&self) -> NoteId {
        self.notes.keys().next_back().copied().unwrap_or(0).max(self.source.card.notes.len()) + 1
    }

    /// The note that says `text`: the same definition is given once.
    fn define(&mut self, text: &str) -> NoteId {
        if let Some((&id, _)) = self.notes.iter().find(|(id, t)| self.defined.contains(id) && t.eq_ignore_ascii_case(text)) {
            return id;
        }
        let id = self.next_id();
        self.notes.insert(id, text.to_string());
        self.defined.insert(id);
        id
    }

    fn kept(&self) -> Vec<usize> {
        (1..self.heads.len()).filter(|&c| !self.moved.contains(&c) && !self.hidden(c)).collect()
    }

    /// The heading would read like another column's: two measures must never become one.
    fn taken(&self, c: usize, text: &str) -> bool {
        self.heads.iter().enumerate().any(|(i, h)| i != c && h.text.eq_ignore_ascii_case(text))
    }

    /// Replaces headings; a new text that another column has, or gets, is left as it was.
    fn retitle(&mut self, changes: Vec<(usize, String, Vec<String>)>) {
        let clash: BTreeSet<usize> = changes
            .iter()
            .filter(|(c, new, _)| new.is_empty() || self.taken(*c, new) || changes.iter().any(|(d, other, _)| d != c && other.eq_ignore_ascii_case(new)))
            .map(|(c, _, _)| *c)
            .collect();
        for (c, new, said) in changes.into_iter().filter(|(c, _, _)| !clash.contains(c)) {
            self.heads[c].text = new;
            for line in said {
                let id = self.define(&line);
                self.heads[c].marks.insert(id);
            }
        }
    }

    /// The ordinary abbreviations and the base of a rate.
    fn abbreviate(&mut self) {
        let changes = self
            .kept()
            .into_iter()
            .filter_map(|c| {
                let (short, said) = abbreviated(vec![vec![self.heads[c].text.clone()]]);
                let new = short.into_iter().flatten().next()?;
                (new != self.heads[c].text).then_some((c, new, said))
            })
            .collect();
        self.retitle(changes);
    }

    /// The measure every column names goes to one footnote.
    fn common_measure(&mut self) {
        let name = self.source.card.measure.name.trim().to_string();
        let kept = self.kept();
        if name.is_empty() || kept.len() < 2 {
            return;
        }
        let Ok(word) = Regex::new(&format!(r"(?i)\b{}\b", regex::escape(&name))) else { return };
        let heads: Vec<&str> = kept.iter().map(|&c| self.heads[c].text.as_str()).collect();
        let named = heads.iter().all(|h| word.is_match(h));
        // headings often say the measure in other words than the card (`delta AUROC`, `AUROC difference`);
        // some columns only: the others would read as the same measure; all or none
        let (said, rests) = match shared_measure_words(&heads, &name).filter(|(said, _)| !named || word.is_match(said)) {
            Some(shared) => shared,
            None if named => (name.clone(), heads.iter().map(|h| word.replace(h, " ").into_owned()).collect()),
            None => return,
        };
        let changes: Vec<_> = kept
            .iter()
            .zip(rests)
            .map(|(&c, rest)| {
                let rest = rest.split_whitespace().collect::<Vec<_>>().join(" ");
                let rest = rest.trim_matches(|x: char| matches!(x, ' ' | ',' | ':' | '-' | '–'));
                let rest = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')).unwrap_or(rest);
                (c, capital(rest), vec![format!("Values are {said}.")])
            })
            .collect();
        let mut seen = BTreeSet::new();
        if changes.iter().all(|(_, new, _)| !new.is_empty() && seen.insert(new.to_lowercase())) {
            self.retitle(changes);
            let what = without_difference(&said);
            if what != said && !what.is_empty() {
                let id = self.define(&format!("Values are {said}."));
                self.difference.push((id, what));
            }
        }
    }

    /// Units and the interval method at the end of a heading.
    fn units(&mut self) {
        static TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.*\S)\s*\(([^()]*)\)$|^(.*\S),\s*(%)$").expect("pattern"));
        static UNIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)%|percent|\bci\b|\bper\b|^(?:mm|cm|ms|s|min|h|days?|weeks?|months?|years?|hu|kg|mg|ml|px|fps|mb|gb)$").expect("pattern"));
        let changes = self
            .kept()
            .into_iter()
            .filter_map(|c| {
                let m = TAIL.captures(&self.heads[c].text)?;
                let (base, tail) = (m.get(1).or(m.get(3))?.as_str(), m.get(2).or(m.get(4))?.as_str().trim());
                UNIT.is_match(tail).then(|| (c, base.trim().to_string(), vec![format!("{}, {tail}.", base.trim())]))
            })
            .collect();
        self.retitle(changes);
    }

    /// Names too long to set: the words they share go to a note at those that had them, before any
    /// model is asked. Nothing is cut or coined, and two names that would read alike stay as they are.
    fn shorten_long(&mut self) {
        self.shared_metric();
        self.shared_modifier();
        self.lines = self.grouped_lines();
        self.contrast_rows();
        self.difference_rows();
    }

    /// Gives `columns` the headings `rests` under one note, all of them or none: each still has to
    /// read unlike every other column, also as the start of one, and as more than a torn phrase.
    fn part(&mut self, columns: &[usize], rests: Vec<String>, said: &str) -> bool {
        let new: Vec<String> = rests.iter().map(|r| capital(r.trim_matches(|x: char| matches!(x, ' ' | ',' | ':' | '-' | '–')))).collect();
        let others: BTreeSet<String> = self.heads.iter().enumerate().filter(|(c, _)| !columns.contains(c)).map(|(_, h)| h.text.to_lowercase()).collect();
        // `Red` beside `Red AUROC` does not say what it is
        let alike = |name: &str| others.iter().any(|o| o.starts_with(&format!("{} ", name.to_lowercase())));
        let mut seen = others.clone();
        let torn = |name: &str| [name.split_whitespace().next(), name.split_whitespace().last()].into_iter().flatten().any(|w| SMALL.contains(&w.to_lowercase().as_str()));
        if !new.iter().all(|n| !n.is_empty() && !torn(n) && !alike(n) && seen.insert(n.to_lowercase())) {
            return false;
        }
        self.retitle(columns.iter().zip(new).map(|(&c, n)| (c, n, vec![said.to_string()])).collect());
        true
    }

    /// A measure that two or more headings end in, not all of them, told once at those.
    fn shared_metric(&mut self) {
        let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
        // how many words at the end say what the values are: `delta AUROC` is not `AUROC`
        let tail = |h: &str| {
            let words: Vec<&str> = h.split_whitespace().collect();
            let metric = words.last().is_some_and(|w| METRICS.contains(&bare(w).as_str()));
            let n = if metric { 1 + words.iter().rev().skip(1).take_while(|w| CHANGE.contains(&bare(w).as_str())).count() } else { 0 };
            let said = words[words.len() - n..].join(" ");
            (n, said, words[..words.len() - n].join(" "))
        };
        let measures: BTreeSet<String> = self.kept().iter().map(|&c| tail(&self.heads[c].text).1.to_lowercase()).filter(|s| !s.is_empty()).collect();
        for measure in measures {
            let columns: Vec<usize> = self.kept().into_iter().filter(|&c| tail(&self.heads[c].text).1.to_lowercase() == measure).collect();
            if columns.len() < 2 || !columns.iter().any(|&c| too_long(&self.heads[c].text, HEADING.0)) {
                continue;
            }
            let said = tail(&self.heads[columns[0]].text).1;
            let line = format!("Values are {said}.");
            let rests = columns.iter().map(|&c| tail(&self.heads[c].text).2).collect();
            if self.part(&columns, rests, &line) {
                let what = without_difference(&said);
                if what != said && !what.is_empty() {
                    let id = self.define(&line);
                    self.difference.push((id, what));
                }
            }
        }
    }

    /// A hyphenated word two or more long headings start with (`Held-out`), told once at those. Two
    /// words that only start alike may be one name each, so nothing else is taken off the front.
    fn shared_modifier(&mut self) {
        let first = |h: &str| h.split_whitespace().next().filter(|w| w.contains('-') && h.split_whitespace().count() > 1).map(str::to_lowercase);
        let modifiers: BTreeSet<String> = self.kept().iter().filter(|&&c| too_long(&self.heads[c].text, HEADING.0)).filter_map(|&c| first(&self.heads[c].text)).collect();
        for modifier in modifiers {
            let columns: Vec<usize> = self.kept().into_iter().filter(|&c| first(&self.heads[c].text).as_ref() == Some(&modifier)).collect();
            if columns.len() < 2 {
                continue;
            }
            let said = self.heads[columns[0]].text.split_whitespace().next().unwrap_or_default().to_string();
            let rests = columns.iter().map(|&c| self.heads[c].text.split_whitespace().skip(1).collect::<Vec<_>>().join(" ")).collect();
            self.part(&columns, rests, &format!("{} values.", capital(&said)));
        }
    }

    /// The data rows of each group, as places in `lines`.
    fn sections(&self) -> Vec<Vec<usize>> {
        let mut out = vec![vec![]];
        for (i, line) in self.lines.iter().enumerate() {
            match line.group {
                true => out.push(vec![]),
                false => out.last_mut().expect("never empty").push(i),
            }
        }
        out.retain(|s| !s.is_empty());
        out
    }

    /// Gives rows of one group shorter names, each with a note at the row that says it in full (the
    /// third of `changes`); all of them or none.
    fn rename_rows(&mut self, section: &[usize], changes: Vec<(usize, String, String)>) -> bool {
        let mut seen: BTreeSet<String> = section.iter().filter(|i| changes.iter().all(|c| c.0 != **i)).map(|&i| self.lines[i].text.to_lowercase()).collect();
        if !changes.iter().all(|c| seen.insert(c.1.to_lowercase())) {
            return false;
        }
        for (i, new, full) in changes {
            // the full name says all a short name's definition said
            let defined = &self.defined;
            self.lines[i].marks.retain(|id| !defined.contains(id));
            let id = self.define(&full);
            self.lines[i].marks.insert(id);
            self.lines[i].text = new;
        }
        true
    }

    /// The row name of the record that `lines[i]` prints.
    fn full_name(&self, i: usize) -> String {
        self.lines[i].row.map_or(String::new(), |r| self.source.grid[r][0].trim().trim_end_matches('.').to_string())
    }

    /// `x without y` beside `x with y`: the `x` they share is read in each row's note.
    fn contrast_rows(&mut self) {
        static PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(.+?)\s+(with|without)\s+(\S.*)$").expect("pattern"));
        for section in self.sections() {
            let mut leads: BTreeMap<String, Vec<(usize, String, String)>> = BTreeMap::new();
            for &i in &section {
                if let Some(m) = PAIR.captures(&self.lines[i].text).filter(|m| !m[1].to_lowercase().starts_with("difference")) {
                    leads.entry(m[1].to_lowercase()).or_default().push((i, m[2].to_lowercase(), m[3].to_string()));
                }
            }
            leads.retain(|_, rows| ["with", "without"].iter().all(|kind| rows.iter().any(|r| r.1 == *kind)));
            // two such pairs: `With x` would not say which of them it belongs to
            if leads.len() != 1 {
                continue;
            }
            for rows in leads.into_values() {
                if rows.iter().any(|r| too_long(&self.lines[r.0].text, ROW_LABEL.0)) {
                    let changes = rows.into_iter().map(|(i, kind, rest)| (i, format!("{} {rest}", capital(&kind)), format!("{}.", self.full_name(i)))).collect();
                    self.rename_rows(&section, changes);
                }
            }
        }
    }

    /// The one difference row of its group reads `Difference`; what is taken from what is in its note.
    fn difference_rows(&mut self) {
        static DIFFERENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^difference\s*[,:(].*\bminus\b").expect("pattern"));
        for section in self.sections() {
            let rows: Vec<usize> = section.iter().copied().filter(|&i| DIFFERENCE.is_match(&self.lines[i].text)).collect();
            // two of them would both read `Difference`
            if let [i] = rows[..] {
                if too_long(&self.lines[i].text, ROW_LABEL.0) {
                    let full = self.full_name(i);
                    // the card's own words name the compared more fully, where they are this subtraction
                    let note = match stated(&self.source.card.measure.delta).filter(|d| says_subtraction(d, &full)) {
                        Some(delta) => format!("Difference, {}.", mid_sentence(delta)),
                        None => format!("{full}."),
                    };
                    if self.rename_rows(&section, vec![(i, "Difference".to_string(), note.clone())]) {
                        let id = self.define(&note);
                        self.compared.push((id, full));
                    }
                }
            }
        }
    }

    /// Words the table already says once taken out of its names, and nothing added to the notes for
    /// it: `delta AUROC` as `ΔAUROC` where the direction is told, and a noun the compared all end in
    /// where the table says what they are. Whether anything changed.
    // A table a few points too wide is turned on its side for words the reader has already had.
    fn shared_words(&mut self) -> bool {
        static DELTA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:\bdelta |[Δ∆] )(auroc|auc|auprc|froc|dice|f1|accuracy|sensitivity|specificity|ppv|npv|brier|ece|mae|mse|rmse)\b|\b(auroc|auc|auprc|froc|dice|f1|accuracy|sensitivity|specificity|ppv|npv|brier|ece|mae|mse|rmse) differences?\b").expect("pattern"));
        static DIRECTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\brelative to\b|\bversus\b|\bvs\b|\bminus\b|\bagainst\b|\bcompared (?:with|to)\b|\bdifferences (?:in|of|between|are)\b").expect("pattern"));
        let card = &self.source.card;
        let mut changed = false;
        // without the direction told somewhere, `Δ` says less than the words did
        if stated(&card.measure.delta).is_some() || self.notes.values().chain([&self.source.caption]).any(|t| DIRECTION.is_match(t)) {
            let changes: Vec<_> = self
                .kept()
                .into_iter()
                .filter_map(|c| {
                    let new = DELTA.replace(&self.heads[c].text, |m: &regex::Captures| format!("Δ{}", m.get(1).or(m.get(2)).map_or("", |x| x.as_str())));
                    (new != self.heads[c].text).then(|| (c, capital(&new), vec![]))
                })
                .collect();
            changed |= !changes.is_empty();
            self.retitle(changes);
        }
        self.lines = self.grouped_lines();
        const NOUNS: [&str; 6] = ["model", "network", "classifier", "method", "group", "cohort"];
        for noun in NOUNS {
            // the category is taken off only where the table itself still says it
            let word = Regex::new(&format!(r"(?i)\b{noun}s?\b")).expect("pattern");
            let told = [Some(self.source.caption.as_str()), self.heads.first().map(|h| h.text.as_str())].into_iter().flatten().chain(self.lines.iter().filter(|l| l.group).map(|l| l.text.as_str())).chain(self.notes.values().map(String::as_str)).any(|t| word.is_match(t));
            if !told {
                continue;
            }
            let short = |text: &str| {
                let (rest, last) = text.rsplit_once(' ')?;
                let torn = [rest.split_whitespace().next(), rest.split_whitespace().last()].into_iter().flatten().any(|w| SMALL.contains(&w.to_lowercase().as_str()));
                (last.eq_ignore_ascii_case(noun) && !torn).then(|| rest.to_string())
            };
            let heads: Vec<(usize, String)> = self.kept().into_iter().filter_map(|c| short(&self.heads[c].text).map(|new| (c, new))).collect();
            let unique = |new: &str, all: &[&str]| all.iter().filter(|x| x.eq_ignore_ascii_case(new)).count() == 0;
            let names: Vec<&str> = self.heads.iter().map(|h| h.text.as_str()).collect();
            if heads.len() > 1 && heads.iter().all(|(c, new)| unique(new, &names) && heads.iter().all(|(d, other)| d == c || !other.eq_ignore_ascii_case(new))) {
                changed = true;
                self.retitle(heads.into_iter().map(|(c, new)| (c, new, vec![])).collect());
            }
            for section in self.sections() {
                let rows: Vec<(usize, String)> = section.iter().filter_map(|&i| short(&self.lines[i].text).map(|new| (i, new))).collect();
                let names: Vec<&str> = section.iter().map(|&i| self.lines[i].text.as_str()).collect();
                if rows.len() > 1 && rows.iter().all(|(i, new)| unique(new, &names) && rows.iter().all(|(k, other)| k == i || !other.eq_ignore_ascii_case(new))) {
                    changed = true;
                    for (i, new) in rows {
                        self.lines[i].text = new;
                    }
                }
            }
        }
        changed
    }

    /// Half empty columns and a threshold set beforehand go to the footnotes, every value by its cell.
    fn move_sparse(&mut self) {
        // the source's headings: a shortened one no longer says what the column is
        let shown: Vec<usize> = (0..self.heads.len()).filter(|&c| !self.hidden(c)).collect();
        let grid: Vec<Vec<String>> = self
            .source
            .grid
            .iter()
            .enumerate()
            .map(|(r, row)| shown.iter().map(|&c| row.get(c).map_or(String::new(), |x| if r == 0 { heading_note(x).0.to_string() } else { x.clone() })).collect())
            .collect();
        self.moved = sparse_columns(&grid).into_iter().map(|i| shown[i]).filter(|&c| self.may_move(c) && self.series_fits(c)).collect();
    }

    /// Whether the thresholds of column `c` read as one short note; else the column stays.
    // A series of many lines under a table is a second table without columns.
    fn series_fits(&self, c: usize) -> bool {
        let heading = heading_note(&self.source.grid[0][c]).0;
        if !is_threshold(heading) || is_inferential(heading) {
            return true;
        }
        let rows: usize = self.grouped_lines().iter().map(|l| l.row.filter(|_| !l.group).map_or(l.text.chars().count() + 2, |r| l.text.chars().count() + self.source.grid[r][c].chars().count() + 3)).sum();
        series_head(&self.source.caption, heading).chars().count() + 2 + rows <= SERIES_CHARS
    }

    /// The body rows of the grid printed under a heading, in order.
    fn data_rows(&self) -> Vec<usize> {
        self.lines.iter().filter(|l| !l.group).filter_map(|l| l.row).collect()
    }

    /// Rows labelled `A, x` as groups ([`grouped`]); unchanged where that rule does not apply.
    fn grouped_lines(&self) -> Vec<Line> {
        if self.lines.iter().any(|l| l.group) {
            return self.lines.clone();
        }
        let mut grid = vec![vec![String::new(), String::new()]];
        grid.extend(self.lines.iter().enumerate().map(|(i, l)| vec![l.text.clone(), i.to_string()]));
        let mut out: Vec<Line> = grouped(grid)
            .into_iter()
            .skip(1)
            .map(|row| match row[1].parse::<usize>() {
                Ok(i) => Line { text: row[0].clone(), ..self.lines[i].clone() },
                Err(_) => Line { row: None, group: true, text: row[0].clone(), marks: BTreeSet::new() },
            })
            .collect();
        // what explains a group's name stands at the group's row, not at every row below it
        let mut head = None;
        for i in 0..out.len() {
            if out[i].group {
                head = Some(i);
                continue;
            }
            let Some(g) = head else { continue };
            let (group, own) = (out[g].text.to_lowercase(), out[i].text.to_lowercase());
            let theirs: Vec<NoteId> = out[i]
                .marks
                .iter()
                .copied()
                .filter(|id| {
                    let short = self.notes.get(id).filter(|_| self.defined.contains(id)).and_then(|t| t.split(", ").next()).map(str::to_lowercase);
                    short.is_some_and(|s| group.contains(&s) && !own.contains(&s))
                })
                .collect();
            for id in theirs {
                out[i].marks.remove(&id);
                out[g].marks.insert(id);
            }
        }
        out
    }

    fn emit(&self, variant: Variant) -> Candidate {
        let source = self.source;
        let measure = &source.card.measure;
        let width = self.heads.len();
        let lines = self.grouped_lines();
        let kept = self.kept();
        let segments: Vec<Vec<usize>> = if self.blocks.is_empty() { vec![kept.clone()] } else { self.blocks.clone() };
        let format = formats(measure, &source.grid);
        let data = self.data_rows();
        let strip: Vec<bool> = (0..width)
            .map(|c| {
                format && c > 0 && match self.joined.iter().find(|j| j.0 == c) {
                    Some(&j) => joined_percent(&source.grid, j),
                    None => percent_column(&data.iter().map(|&r| source.grid[r][c].as_str()).collect::<Vec<_>>()),
                }
            })
            .collect();
        let cell_of = |r: usize, c: usize| cell_index(source, r, c).map(|i| &source.cells[i]);
        let mut notes = self.notes.clone();
        let mut anchors: BTreeMap<NoteId, BTreeSet<NoteAnchor>> = BTreeMap::new();
        let mut entries: BTreeMap<NoteId, Vec<NoteEntry>> = BTreeMap::new();
        let mut placed: BTreeMap<SourceId, Destination> = BTreeMap::new();
        let mut at: Vec<NoteAnchor> = vec![(0, 0, 0); width];
        let mut blocks = vec![];
        for (b, columns) in segments.iter().enumerate() {
            let mut grid = vec![std::iter::once(0).chain(columns.iter().copied()).map(|c| self.heads[c].text.clone()).collect::<Vec<_>>()];
            for id in &self.heads[0].marks {
                anchors.entry(*id).or_default().insert((b, 0, 0));
            }
            for (j, &c) in columns.iter().enumerate() {
                at[c] = (b, 0, j + 1);
                for id in &self.heads[c].marks {
                    anchors.entry(*id).or_default().insert((b, 0, j + 1));
                }
            }
            for line in self.printed_in(&lines, &segments, b) {
                let row = grid.len();
                // a row name's explanation stands at its row, in every block the row is printed in
                for id in &line.marks {
                    anchors.entry(*id).or_default().insert((b, row, 0));
                }
                let mut out = vec![line.text.clone()];
                for (j, &c) in columns.iter().enumerate() {
                    let joined = self.joined.iter().copied().find(|j| j.0 == c);
                    let cell = line.row.filter(|_| !line.group).and_then(|r| Some((r, cell_of(r, c)?)));
                    out.push(match cell {
                        Some((r, cell)) => {
                            let here = Destination::Body { block: b, row, column: j + 1 };
                            placed.insert(cell.id.clone(), here);
                            match joined {
                                Some(joined) => {
                                    for bound in [joined.1, joined.2].into_iter().filter_map(|c| cell_of(r, c)) {
                                        placed.insert(bound.id.clone(), here);
                                    }
                                    joined_value(&source.grid[r], joined, strip[c])
                                }
                                None if format => printed_value(&cell.raw, strip[c], false),
                                None => cell.raw.clone(),
                            }
                        }
                        None => String::new(),
                    });
                }
                grid.push(out);
            }
            blocks.push(grid);
        }
        let mut next = self.next_id();
        // p values and the threshold they are held against are read together: one note, row by row
        let paired: Vec<usize> = self.moved.iter().copied().filter(|&c| is_inferential(heading_note(&source.grid[0][c]).0)).collect();
        let together = self.moved.iter().copied().filter(|c| !paired.contains(c)).map(|c| vec![c]).chain((!paired.is_empty()).then(|| paired.clone()));
        for columns in together {
            // the block of the column before it
            let first = columns[0];
            let b = segments.iter().position(|s| s.iter().any(|&k| Some(k) == kept.iter().rev().find(|&&k| k < first).copied())).unwrap_or(0);
            // what the card said of the column says it of the values where they went; a short name of the
            // heading left with it, the values' note has the full one
            for &c in &columns {
                for id in self.heads[c].marks.iter().filter(|id| !self.defined.contains(id)) {
                    anchors.entry(*id).or_default().insert((b, 0, 0));
                }
            }
            let mut mine = vec![];
            for &r in &data {
                // the names as the body prints them: the reader looks them up there
                let at = lines.iter().position(|l| l.row == Some(r) && !l.group);
                let row = at.map(|i| lines[i].text.clone());
                let group = at.and_then(|i| lines[..i].iter().rev().find(|l| l.group)).map(|l| l.text.clone());
                for &c in &columns {
                    let Some(cell) = cell_of(r, c) else { continue };
                    placed.insert(cell.id.clone(), Destination::Note { note: next, entry: mine.len() });
                    mine.push(NoteEntry { source: cell.id.clone(), group: group.clone(), row: row.clone().unwrap_or_else(|| cell.row.clone()), column: cell.column.clone(), value: cell.displayed.clone() });
                }
            }
            notes.insert(next, columns.iter().map(|&c| series_head(&source.caption, heading_note(&source.grid[0][c]).0)).collect::<Vec<_>>().join(", "));
            entries.insert(next, mine);
            anchors.entry(next).or_default().insert((b, 0, 0));
            next += 1;
        }
        // a column that lost its `%` says so
        let silent: Vec<usize> = kept.iter().copied().filter(|&c| strip[c] && !self.heads[c].marks.iter().any(|id| self.notes.get(id).is_some_and(|t| names_percent(t)))).collect();
        if !silent.is_empty() {
            notes.insert(next, "Values are percentages.".into());
            anchors.entry(next).or_default().extend(silent.iter().map(|&c| at[c]));
            next += 1;
        }
        // the card's own notes stand; the program's sentence joins them only where intervals are printed
        // and none of them says how they were made, or the reader never learns it
        let own: Vec<&str> = self.notes.iter().filter(|(id, _)| !self.defined.contains(id)).map(|(_, t)| t.as_str()).collect();
        let intervals = has_intervals(&source.grid);
        let sentence = if own.is_empty() {
            card_note(measure, intervals)
        } else if intervals && stated(&measure.interval).is_some_and(|i| !own.iter().any(|t| says_how(t, i))) {
            // differences a note states already are not said twice
            let mut left = measure.clone();
            if own.iter().any(|t| states_difference(t)) {
                left.delta.clear();
            }
            card_note(&left, true)
        } else {
            None
        };
        let stated_levels = percents(&measure.interval);
        // the levels the headings of a column, and of its bounds, give it
        let levels = |c: usize| -> BTreeSet<String> {
            let bounds = self.joined.iter().filter(|j| j.0 == c).flat_map(|j| [j.1, j.2]);
            bounds.chain([c]).flat_map(|i| heading_levels(heading_note(&source.grid[0][i]).0)).collect()
        };
        if let Some(sentence) = sentence {
            let about = |c: &usize| {
                let heading = &source.grid[0][*c];
                // the card's words on a 95% interval say nothing of a 90% one
                let own = levels(*c);
                let covered = stated_levels.is_empty() || own.is_empty() || !own.is_disjoint(&stated_levels);
                intervals && covered && (column_has_intervals(&source.grid, *c) || self.joined.iter().any(|j| j.0 == *c)) || sentence.contains("ifferences are") && (heading.contains(['Δ', '∆']) || heading.to_lowercase().contains("difference"))
            };
            // no column to point at: a general note
            anchors.entry(next).or_default().extend(kept.iter().filter(|c| about(c)).map(|&c| at[c]));
            notes.insert(next, sentence);
            next += 1;
        }
        // Whatever else says the method, or renamed the heading: an interval whose level is nowhere at the
        // table cannot be read.
        let mut added: BTreeMap<String, NoteId> = BTreeMap::new();
        for &c in &kept {
            let joined = self.joined.iter().any(|j| j.0 == c);
            let inside = joined || column_has_intervals(&source.grid, c);
            let mut owed = levels(c);
            // a column of quartiles or ranges has no confidence level to state
            let spread = !joined && notes.iter().filter(|(id, _)| anchors.get(id).map_or(!self.defined.contains(id), |a| a.contains(&at[c]))).map(|(_, t)| t.as_str()).chain([self.heads[c].text.as_str()]).any(is_spread);
            if owed.is_empty() && inside && !spread && stated_levels.len() == 1 {
                owed = stated_levels.clone();
            }
            let printed: Vec<&str> = std::iter::once(self.heads[c].text.as_str())
                .chain(notes.iter().filter(|(id, _)| anchors.get(id).map_or(!self.defined.contains(id), |a| a.contains(&at[c]))).map(|(_, t)| t.as_str()))
                .collect();
            let named = |level: &str| printed.iter().any(|t| INTERVAL_WORD.is_match(t) && percents(t).contains(level));
            let kind = if is_credible(&source.grid[0][c]) || is_credible(&measure.interval) { "CrI" } else { "CI" };
            let place = if inside && !is_interval_heading(&source.grid[0][c]) { " in parentheses" } else { "" };
            let mut missing: Vec<String> = owed.iter().filter(|l| !named(l)).map(|l| format!("{l}% {kind}{place}.")).collect();
            if owed.is_empty() && joined && !printed.iter().any(|t| INTERVAL_WORD.is_match(t)) {
                missing.push(format!("{kind}{place}."));
            }
            for text in missing {
                let id = *added.entry(text.clone()).or_insert_with(|| {
                    notes.insert(next, text);
                    next += 1;
                    next - 1
                });
                anchors.entry(id).or_default().insert(at[c]);
            }
        }
        // a bounds note that now says only the level, beside a note that says it too, is said once
        static LEVEL_ONLY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:([0-9.]+)% )?(?:CI|CrI)\.$").expect("pattern"));
        for id in &self.bounds_said {
            let Some(level) = notes.get(id).and_then(|t| LEVEL_ONLY.captures(t)).map(|m| m.get(1).map(|l| l.as_str().to_string())) else { continue };
            let Some(here) = anchors.get(id).cloned() else { continue };
            let again = notes.iter().any(|(other, t)| {
                other != id
                    && INTERVAL_WORD.is_match(t)
                    && level.as_deref().is_none_or(|l| percents(t).contains(l))
                    && anchors.get(other).map_or(!self.defined.contains(other), |a| here.is_subset(a))
            });
            if again {
                notes.remove(id);
                anchors.remove(id);
            }
        }
        // `differences in x` only where a note of this table says which way round they are taken
        if let Some(direction) = stated(&measure.delta).map(str::to_lowercase) {
            if notes.iter().any(|(n, text)| !self.defined.contains(n) && text.to_lowercase().contains(&direction)) {
                for (id, what) in &self.difference {
                    notes.insert(*id, format!("Values are differences in {what}."));
                }
            }
        }
        // with one difference row, a note that already says what is taken from what is enough: a second
        // one at the row would take a letter to say it again
        if data.iter().filter(|&&r| source.grid[r][0].trim().to_lowercase().starts_with("difference")).count() == 1 {
            for (id, full) in &self.compared {
                if notes.iter().any(|(n, text)| !self.defined.contains(n) && says_subtraction(text, full)) {
                    notes.remove(id);
                }
            }
        }
        self.settle_definitions(&mut notes, &anchors, &blocks);
        let listed: Vec<NoteId> = notes.iter().filter(|(id, t)| self.defined.contains(id) && anchors.contains_key(id) && !entries.contains_key(id) && abbreviation(t).is_some()).map(|(id, _)| *id).collect();
        let list: Vec<String> = listed.iter().filter_map(|id| notes.remove(id)).map(|t| t.trim_end_matches('.').to_string()).collect();
        let mut notes: Vec<TableNote> = notes
            .into_iter()
            .filter_map(|(id, text)| {
                let at = anchors.remove(&id);
                if at.is_none() && self.defined.contains(&id) {
                    return None;
                }
                Some(TableNote {
                    id,
                    text,
                    // a card's note nothing points at is about the whole table: at one cell it would show
                    // in the first block only
                    anchors: at.into_iter().flatten().collect(),
                    entries: entries.remove(&id).unwrap_or_default(),
                })
            })
            .collect();
        // one list for the whole table takes no letter; `next` is past every id in use
        if !list.is_empty() {
            notes.push(TableNote { id: next + 1, text: format!("{}.", list.join("; ")), anchors: vec![], entries: vec![] });
        }
        let placements: Vec<Placement> = source.cells.iter().filter_map(|c| placed.get(&c.id).map(|&destination| Placement { source: c.id.clone(), destination })).collect();
        let mut out = Candidate { id: String::new(), variant, blocks, notes, placements, caption: None };
        tell_once(source, &mut out);
        let text = serde_json::to_string(&(&out.blocks, &out.notes, &out.placements)).unwrap_or_default();
        let kind = serde_json::to_value(variant).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        out.id = format!("{}/{kind}-{}", source.label, content_hash(text.as_bytes()));
        out
    }

    /// The lines block `b` prints: in a cut table a row with nothing but missing values there is left
    /// out when another block prints it, and a group left with no row goes with it.
    // Rows of dashes under a second heading say nothing the first block has not.
    fn printed_in<'l>(&self, lines: &'l [Line], segments: &[Vec<usize>], b: usize) -> Vec<&'l Line> {
        let none = |line: &Line, columns: &[usize]| line.row.is_some_and(|r| !line.group && columns.iter().all(|&c| is_blank(&self.source.grid[r][c])));
        let omit = |line: &Line| segments.len() > 1 && !explains_dashes(self.source) && none(line, &segments[b]) && segments.iter().any(|s| !none(line, s));
        // a block keeps its rows where every one of them is blank in it
        if !lines.iter().any(|l| !l.group && !omit(l)) {
            return lines.iter().collect();
        }
        let kept: Vec<&Line> = lines.iter().filter(|l| l.group || !omit(l)).collect();
        (0..kept.len()).filter(|&i| !kept[i].group || kept.get(i + 1).is_some_and(|next| !next.group)).map(|i| kept[i]).collect()
    }

    /// `name, explanation.` as the name is printed now, and without saying the name twice. The card's own
    /// notes are never touched.
    // A definition of a name that is not on the page sends the reader looking for it.
    fn settle_definitions(&self, notes: &mut BTreeMap<NoteId, String>, anchors: &BTreeMap<NoteId, BTreeSet<NoteAnchor>>, blocks: &[Vec<Vec<String>>]) {
        // only these: `gait speed` ends in `ed` too, and is no participle
        const PARTICIPLES: [&str; 17] = ["confirmed", "defined", "measured", "assessed", "diagnosed", "identified", "adjudicated", "verified", "recorded", "extracted", "estimated", "computed", "annotated", "labelled", "labeled", "trained", "pretrained"];
        let words = |s: &str| s.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        let printed: BTreeSet<String> = blocks.iter().flat_map(|g| g.iter().enumerate().flat_map(|(r, row)| row.iter().take(if r == 0 { usize::MAX } else { 1 }))).map(|x| x.to_lowercase()).collect();
        for (id, text) in notes.iter_mut().filter(|(id, _)| self.defined.contains(id)) {
            let Some((name, said)) = text.split_once(", ").map(|(a, b)| (a.to_string(), b.to_string())) else { continue };
            let mut name = name;
            if !printed.contains(&name.to_lowercase()) {
                let now = anchors.get(id).into_iter().flatten().filter_map(|&(b, r, c)| blocks.get(b)?.get(r)?.get(c)).find(|h| !h.is_empty() && words(h).iter().all(|w| words(&name).contains(w)));
                if let Some(now) = now {
                    name = now.clone();
                    *text = format!("{name}, {said}");
                }
            }
            let (low, what) = (name.to_lowercase(), said.trim_end_matches('.'));
            let lower = what.to_lowercase();
            // `X, x confirmed by y.` and `X, fine-tuned x.` say x twice
            let tail = lower.strip_prefix(&format!("{low} ")).filter(|t| t.split_whitespace().next().is_some_and(|w| PARTICIPLES.contains(&w)));
            if let Some(tail) = tail {
                *text = format!("{}.", capital(&what[what.len() - tail.len()..]));
            } else if lower.strip_suffix(&format!(" {low}")).is_some_and(|before| before.split_whitespace().count() == 1 && (before.ends_with("ed") || before.ends_with("en") || before.contains('-'))) {
                *text = format!("{}.", capital(what));
            }
        }
    }

    /// The ways to cut the measures into blocks, the most even first; an estimate is never parted
    /// from a column that holds its interval.
    fn cuts(&self) -> Vec<Vec<Vec<usize>>> {
        let kept = self.kept();
        let n = kept.len();
        let may = |i: usize| !is_interval_heading(&self.source.grid[0][kept[i]]);
        let mut two: Vec<usize> = (1..n).filter(|&k| may(k) && (2 * k).abs_diff(n) <= 2).collect();
        // five measures: three over two
        two.sort_by_key(|&k| ((2 * k).abs_diff(n), std::cmp::Reverse(k)));
        let mut out: Vec<Vec<Vec<usize>>> = two.into_iter().map(|k| vec![kept[..k].to_vec(), kept[k..].to_vec()]).collect();
        if n >= 6 {
            let (a, b) = (n.div_ceil(3), n.div_ceil(3) + (n - n.div_ceil(3)).div_ceil(2));
            if may(a) && may(b) {
                out.push(vec![kept[..a].to_vec(), kept[a..b].to_vec(), kept[b..].to_vec()]);
            }
        }
        out
    }

    /// Every way to cut the kept columns, in order, into two or three parts that [`Draft::cuts`] has not.
    fn narrow_cuts(&self) -> Vec<Vec<Vec<usize>>> {
        let kept = self.kept();
        let n = kept.len();
        // an interval never leaves the estimate before it
        let may: Vec<usize> = (1..n).filter(|&i| !is_interval_heading(&self.source.grid[0][kept[i]])).collect();
        let made = self.cuts();
        let two = may.iter().map(|&a| vec![kept[..a].to_vec(), kept[a..].to_vec()]);
        let three = may.iter().flat_map(|&a| may.iter().filter(move |&&b| b > a).map(move |&b| (a, b))).map(|(a, b)| vec![kept[..a].to_vec(), kept[a..b].to_vec(), kept[b..].to_vec()]);
        two.chain(three).filter(|c| !made.contains(c)).collect()
    }
}

/// Where the value of grid row `r`, column `c` stands in [`TableSnapshot::cells`]: the data cells in
/// reading order.
fn cell_index(source: &TableSnapshot, r: usize, c: usize) -> Option<usize> {
    let width = source.grid.first()?.len();
    if r == 0 || c == 0 || c >= width || source.grid.get(r).is_none_or(|row| is_group_row(row)) {
        return None;
    }
    let before = source.grid[1..r].iter().filter(|row| !is_group_row(row)).count();
    Some(before * (width - 1) + c - 1)
}

/// Whether a note of the card gives a dash or an empty cell a meaning of its own.
fn explains_dashes(source: &TableSnapshot) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)—|\bdash(?:es)?\b|\bblank\b|\bempty\b|\bmissing\b|\bN/?A\b|\bnot (?:evaluated|applicable|available|tested|computed|reported|assessed|done|performed|measured)\b").expect("pattern"));
    source.card.notes.iter().any(|n| RE.is_match(n))
}

/// Why a missing value may have no place: its whole row was left out of one block of a cut table and
/// stands in another. A value that says anything is never left out.
fn left_out(source: &TableSnapshot, candidate: &Candidate, joined: &[(usize, usize, usize)], index: usize) -> bool {
    let width = source.grid.first().map_or(0, Vec::len);
    let cell = &source.cells[index];
    if candidate.blocks.len() < 2 || width < 2 || !is_blank(&cell.raw) || explains_dashes(source) {
        return false;
    }
    let (row, column) = (index / (width - 1), 1 + index % (width - 1));
    let column = joined.iter().find(|j| j.1 == column || j.2 == column).map_or(column, |j| j.0);
    let block_of = |i: usize| {
        candidate.placements.iter().find(|p| p.source == source.cells[i].id).and_then(|p| match p.destination {
            Destination::Body { block, .. } => Some(block),
            _ => None,
        })
    };
    let here: BTreeSet<usize> = (0..width - 1).filter_map(|c| block_of(row * (width - 1) + c)).collect();
    let column_at = (0..source.cells.len() / (width - 1)).filter(|&r| r != row).find_map(|r| block_of(r * (width - 1) + column - 1));
    !here.is_empty() && column_at.is_some_and(|b| !here.contains(&b))
}

/// Three printed lines of notes across a page.
const SERIES_CHARS: usize = 3 * 108;

/// The heading of a note that lists a column; thresholds say the operating point they belong to.
// Without it the values of two tables set at two points read as the same numbers gone wrong.
fn series_head(caption: &str, heading: &str) -> String {
    let point = operating_point(caption).filter(|p| is_threshold(heading) && !is_inferential(heading) && !heading.to_lowercase().contains(p.as_str()));
    let Some(point) = point else { return heading.to_string() };
    let plural = if heading.to_lowercase().ends_with("threshold") { "s" } else { "" };
    format!("{heading}{plural}, {point} operating point")
}

/// Words that leave a phrase torn where it is cut beside them.
const SMALL: [&str; 14] = ["a", "an", "the", "of", "in", "on", "at", "per", "to", "for", "with", "and", "or", "by"];
/// Words that only say a value is a difference.
const CHANGE: [&str; 4] = ["delta", "difference", "differences", "change"];

fn too_long(name: &str, chars: usize) -> bool {
    seen(name).chars().count() > chars
}

/// The words of the measure standing at the end, or the start, of every heading: what they say, and
/// what each heading keeps. Only words of the measure's own name and of a change in it, so a word of
/// what is measured stays in its heading.
fn shared_measure_words(heads: &[&str], name: &str) -> Option<(String, Vec<String>)> {
    let punctuation = |c: char| matches!(c, '(' | ')' | ',' | ':' | ';' | '-' | '–');
    let same = |w: &str| w.trim_matches(punctuation).to_lowercase();
    let bare = |w: &str| same(w).trim_start_matches(['δ', '∆']).to_string();
    let own: BTreeSet<String> = name.split_whitespace().map(bare).filter(|w| !w.is_empty() && !SMALL.contains(&w.as_str()) && !CHANGE.contains(&w.as_str())).collect();
    let measure = |w: &str| {
        let b = bare(w);
        b.is_empty() || own.contains(&b) || CHANGE.contains(&b.as_str())
    };
    let words: Vec<Vec<&str>> = heads.iter().map(|h| h.split_whitespace().collect()).collect();
    let run = |from_end: bool| {
        let at = |w: &[&'_ str], i: usize| if from_end { w.len().checked_sub(i + 1).map(|k| same(w[k])) } else { w.get(i).map(|x| same(x)) };
        let n = (0..)
            .take_while(|&i| {
                let first = words.first().and_then(|w| at(w, i));
                first.as_deref().is_some_and(|f| measure(f) && words.iter().all(|w| at(w, i).as_deref() == Some(f)))
            })
            .count();
        let cut = |w: &[&str]| if from_end { (w[..w.len() - n].join(" "), w[w.len() - n..].join(" ")) } else { (w[n..].join(" "), w[..n].join(" ")) };
        let parts: Vec<(String, String)> = words.iter().map(|w| cut(w)).collect();
        let said = parts.first()?.1.trim_matches(punctuation).to_string();
        // `AUROC of x` cut to `of x` is no heading
        let torn = parts.iter().any(|(rest, _)| {
            let seam = if from_end { rest.split_whitespace().last() } else { rest.split_whitespace().next() };
            seam.is_some_and(|w| SMALL.contains(&same(w).as_str()))
        });
        let ours = said.split_whitespace().any(|w| own.contains(&bare(w)));
        (ours && !torn).then(|| (n, mid_sentence(&said), parts.into_iter().map(|(rest, _)| rest).collect::<Vec<_>>()))
    };
    [run(true), run(false)].into_iter().flatten().max_by_key(|(n, _, _)| *n).map(|(_, said, rests)| (said, rests))
}

/// The measure of a shared heading without the words that only say it is a difference.
fn without_difference(said: &str) -> String {
    let words: Vec<&str> = said
        .split_whitespace()
        .map(|w| w.trim_start_matches(['Δ', '∆']))
        .filter(|w| !w.is_empty() && !["delta", "difference", "differences"].contains(&w.to_lowercase().as_str()))
        .collect();
    mid_sentence(&words.join(" "))
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Whether a note says the values are percentages; `95% CI` says nothing of them.
pub fn names_percent(note: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bpercentages?\b|\bin percent\b|(?:^|[(,:;]|\bin\b)\s*%").expect("pattern"));
    RE.is_match(note)
}

/// The uncut versions, and the two drafts that are cut: the most compact one, and the last before
/// anything left the body.
fn uncut(source: &TableSnapshot) -> (Vec<Candidate>, Vec<Draft<'_>>) {
    let mut draft = Draft::of(source);
    let mut out = vec![draft.emit(Variant::Original)];
    // one that reads the same would only be measured twice: how tight it is set is the renderer's ladder
    let compact = draft.emit(Variant::Compact);
    if (&compact.blocks, &compact.notes) != (&out[0].blocks, &out[0].notes) {
        out.push(compact);
    }
    let mut last = out[0].clone();
    // cumulative, the least change first: the selector takes the first that stands
    let steps: [fn(&mut Draft); 4] = [
        |d| d.abbreviate(),
        |d| {
            d.common_measure();
            d.units();
        },
        |d| d.shorten_long(),
        |d| d.move_sparse(),
    ];
    // cut before anything left the body too: a table may fit in blocks with every value in it
    let mut whole = draft.clone();
    for (i, step) in steps.into_iter().enumerate() {
        if i == 3 {
            whole = draft.clone();
        }
        step(&mut draft);
        let next = draft.emit(Variant::Abbreviated);
        if (&next.blocks, &next.notes) != (&last.blocks, &last.notes) {
            out.push(next.clone());
            last = next;
        }
    }
    // the same tables with the words the compared share taken out: never a note more for it
    let mut shortened = vec![];
    // the last one block stays the most compact: only its own shortening goes after it
    let mut early = 1 + usize::from(out.len() > 1 && out[1].variant == Variant::Compact);
    for (base, most) in [(Draft::of(source), false), (whole.clone(), false), (draft.clone(), true)] {
        let mut short = base.clone();
        if !short.shared_words() {
            continue;
        }
        let next = short.emit(Variant::Abbreviated);
        if next.notes.len() <= base.emit(Variant::Abbreviated).notes.len() && verify_sources(source, &next).is_ok() {
            if !out.iter().any(|c| (&c.blocks, &c.notes) == (&next.blocks, &next.notes)) {
                let at = if most { out.len() } else { early };
                out.insert(at, next);
                early += usize::from(!most);
            }
            shortened.push(short);
        }
    }
    (out, [draft, whole].into_iter().chain(shortened).collect())
}

/// `draft` cut into `blocks`, its id led by what the cut parts.
fn stacked(source: &TableSnapshot, draft: &mut Draft<'_>, blocks: Vec<Vec<usize>>) -> Candidate {
    draft.blocks = blocks;
    let mut next = draft.emit(Variant::Stacked);
    // the order an equal choice between cuts falls in: the comparison whole before the even cut
    let (parted, split) = cut_penalty(source, &next);
    next.id = next.id.replacen("/stacked-", &format!("/stacked-{}{}-", parted.min(9), split.min(9)), 1);
    next
}

/// The candidates the program can make without a model: as confirmed, each step of compaction that
/// changes something, and the most compact one cut into blocks.
pub fn variants(source: &TableSnapshot) -> Vec<Candidate> {
    let (mut out, drafts) = uncut(source);
    let first_cut = out.len();
    for mut draft in drafts {
        for blocks in draft.cuts() {
            let next = stacked(source, &mut draft, blocks);
            if !out.iter().any(|c| (&c.blocks, &c.notes) == (&next.blocks, &next.notes)) {
                out.push(next);
            }
        }
    }
    out[first_cut..].sort_by_key(|c| cut_penalty(source, c));
    with_folded(source, out)
}

/// The cuts [`variants`] does not make, two uneven parts or three, for a table none of whose versions
/// stands upright; `made` are those already tried. A cut that takes another note is no rescue.
// Without them a table a few points too wide is turned on its side, or a model is asked for shorter names.
pub fn rescue_variants(source: &TableSnapshot, made: &[Candidate]) -> Vec<Candidate> {
    let (_, drafts) = uncut(source);
    let mut out: Vec<Candidate> = vec![];
    for mut draft in drafts {
        let notes = draft.emit(Variant::Abbreviated).notes.len();
        for blocks in draft.narrow_cuts() {
            let next = stacked(source, &mut draft, blocks);
            let seen = |c: &Candidate| (&c.blocks, &c.notes) == (&next.blocks, &next.notes);
            if next.notes.len() <= notes && !made.iter().any(seen) && !out.iter().any(seen) && verify_sources(source, &next).is_ok() {
                out.push(next);
            }
        }
    }
    out.sort_by_key(|c| (cut_penalty(source, c), c.blocks.len()));
    with_folded(source, out)
}

/// What a cut table parts that is read together: (compared columns away from their difference, blocks
/// the tests' columns are spread over beyond one). The lower the better, before evenness.
// A difference in one block and the two values it compares in another cannot be checked by eye.
pub fn cut_penalty(source: &TableSnapshot, candidate: &Candidate) -> (usize, usize) {
    let width = source.grid.first().map_or(0, Vec::len);
    if width < 2 || candidate.blocks.len() < 2 {
        return (0, 0);
    }
    let block = column_blocks(source, candidate);
    let heading = |c: usize| heading_note(&source.grid[0][c]).0;
    let plain = |c: &usize| !is_contrast(heading(*c)) && !is_inferential(heading(*c)) && !is_threshold(heading(*c));
    let parted = (1..width)
        .filter(|&c| is_contrast(heading(c)))
        .filter_map(|c| block.get(&c).map(|b| (1..c).rev().filter(plain).take(2).filter(|k| block.get(k).is_some_and(|x| x != b)).count()))
        .sum();
    let tests: BTreeSet<usize> = (1..width).filter(|&c| is_inferential(heading(c))).filter_map(|c| block.get(&c).copied()).collect();
    (parted, tests.len().saturating_sub(1))
}

/// The block each source column stands in, for the columns that are in the body.
fn column_blocks(source: &TableSnapshot, candidate: &Candidate) -> BTreeMap<usize, usize> {
    let width = source.grid.first().map_or(0, Vec::len);
    if width < 2 {
        return BTreeMap::new();
    }
    let at: BTreeMap<&SourceId, usize> = candidate
        .placements
        .iter()
        .filter_map(|p| match p.destination {
            Destination::Body { block, .. } => Some((&p.source, block)),
            _ => None,
        })
        .collect();
    source.cells.iter().enumerate().filter_map(|(i, c)| at.get(&c.id).map(|&b| (1 + i % (width - 1), b))).collect()
}

/// Whether the notes of `candidate` stay within the budget: their number, their estimated lines at
/// `available_pt`, the letters on one heading.
pub fn within_note_budget(source: &TableSnapshot, candidate: &Candidate, available_pt: f64) -> bool {
    let mut out = vec![];
    note_warnings(source, candidate, available_pt, &mut out);
    !out.iter().any(|v| v.code == "note_budget_exceeded" || v.code == "heading_letters")
}

/// The comparison columns in the body: the main measure and the differences and ratios. A proposal that
/// has fewer of them than what it replaces is no improvement.
pub fn body_comparisons(source: &TableSnapshot, candidate: &Candidate) -> usize {
    let draft = Draft::of(source);
    column_blocks(source, candidate).keys().filter(|&&c| c < draft.heads.len() && !draft.may_move(c)).count()
}

/// The measure columns whose values left the body of `candidate`: what the loop keeps lowest, for any
/// measure may carry the claim. A threshold set beforehand is a setting, not a measure.
pub fn moved_measures(source: &TableSnapshot, candidate: &Candidate) -> usize {
    let width = source.grid.first().map_or(0, Vec::len);
    if width < 2 {
        return 0;
    }
    let moved: BTreeSet<&SourceId> = candidate.placements.iter().filter(|p| matches!(p.destination, Destination::Note { .. })).map(|p| &p.source).collect();
    // the cells are the data cells in reading order, a column every `width - 1`
    let left: BTreeSet<usize> = source.cells.iter().enumerate().filter(|(_, c)| moved.contains(&c.id)).map(|(i, _)| 1 + i % (width - 1)).collect();
    left.into_iter().filter(|&c| !Some(heading_note(&source.grid[0][c]).0).is_some_and(|h| is_threshold(h) && !is_inferential(h))).count()
}

// ---- nothing lost, nothing moved ----

/// The forms a row label or a heading of the source may be printed in: full, short, and the two
/// parts a group row splits it into.
fn forms(full: &str, short: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut own, mut head) = (BTreeSet::new(), BTreeSet::new());
    for text in [full, short] {
        let text = text.trim().to_lowercase();
        if let Some((a, b)) = text.split_once(", ") {
            head.insert(a.trim().to_string());
            own.insert(b.trim().to_string());
        }
        own.insert(text);
    }
    (own, head)
}

/// Every source value stands exactly once, under its own group, row and column.
pub fn verify_sources(source: &TableSnapshot, candidate: &Candidate) -> Result<(), Vec<Violation>> {
    verify_sources_with(source, candidate, &[], &[])
}

/// [`verify_sources`] for a candidate some of whose values are said in the running text.
pub fn verify_sources_with(source: &TableSnapshot, candidate: &Candidate, facts: &[NoteFact], coverage: &[NoteCoverage]) -> Result<(), Vec<Violation>> {
    let joined = interval_columns(&source.grid, &source.card.measure.interval).0;
    let mut bad: Vec<Violation> = vec![];
    let mut wrong = |code: &str, row: Option<usize>, column: Option<usize>, actual: usize, detail: String| bad.push(violation(code, row, column, actual, 1, detail));
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &candidate.placements {
        *times.entry(p.source.as_str()).or_default() += 1;
    }
    let known: BTreeMap<&str, (usize, &SourceCell)> = source.cells.iter().enumerate().map(|(i, c)| (c.id.as_str(), (i, c))).collect();
    for (i, cell) in source.cells.iter().enumerate() {
        match times.get(cell.id.as_str()) {
            None if left_out(source, candidate, &joined, i) => {}
            None => wrong("missing_source", None, None, 0, format!("少了「{}／{}」的值", cell.row, cell.column)),
            Some(&n) if n > 1 => wrong("duplicate_source", None, None, n, format!("「{}／{}」的值出現了 {n} 次", cell.row, cell.column)),
            _ => {}
        }
    }
    let width = source.grid.first().map_or(0, Vec::len);
    let data: Vec<usize> = (1..source.grid.len()).filter(|&r| !is_group_row(&source.grid[r])).collect();
    // the source's rows and columns, in every form they may be printed in
    let short = |r: usize, c: usize| source.card.grid.get(r).and_then(|row| row.get(c)).map_or(String::new(), |t| marks(t, r == 0).0);
    let rows: BTreeMap<usize, _> = data.iter().map(|&r| (r, forms(&source.grid[r][0], &short(r, 0)))).collect();
    let columns: Vec<BTreeSet<String>> = (0..width).map(|c| [heading_note(&source.grid[0][c]).0.to_lowercase(), short(0, c).to_lowercase()].into()).collect();
    let groups: BTreeMap<usize, BTreeSet<String>> = data
        .iter()
        .map(|&r| {
            let above = (1..r).rev().find(|&g| is_group_row(&source.grid[g]));
            let mut forms_of: BTreeSet<String> = rows[&r].1.clone();
            if let Some(g) = above {
                forms_of.extend([source.grid[g][0].trim().to_lowercase(), short(g, 0).to_lowercase()]);
            }
            (r, forms_of)
        })
        .collect();

    let mut targets: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
    let mut taken: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
    let mut used: BTreeSet<(NoteId, usize)> = BTreeSet::new();
    let mut at_row: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut at_column: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for p in &candidate.placements {
        let Some(&(i, cell)) = known.get(p.source.as_str()) else {
            wrong("unknown_source", None, None, 1, format!("有一個來源不明的值：{}", p.source));
            continue;
        };
        if width < 2 {
            continue;
        }
        let (r, c) = (data[i / (width - 1)], 1 + i % (width - 1));
        match p.destination {
            Destination::Body { block, row, column } => {
                let printed = candidate.blocks.get(block).filter(|g| row > 0 && column > 0 && g.get(row).is_some_and(|x| !is_group_row(x))).and_then(|g| Some((g, g[row].get(column)?)));
                let Some((grid, value)) = printed else {
                    wrong("bad_destination", Some(row), Some(column), 0, format!("「{}／{}」指到不存在的格子", cell.row, cell.column));
                    continue;
                };
                // an estimate and its two bounds are one cell, each in its place
                let pair = joined.iter().copied().find(|j| [j.0, j.1, j.2].contains(&c));
                let part = pair.map_or(0, |j| [j.0, j.1, j.2].iter().position(|&x| x == c).unwrap_or(0));
                let c = pair.map_or(c, |j| j.0);
                targets.insert((block, row, column));
                if !taken.insert((block, row, column, part)) {
                    wrong("duplicate_source", Some(row), Some(column), 2, format!("第 {} 段第 {row} 列第 {} 欄放了兩個值", block + 1, column + 1));
                }
                // without its `%` only where a note at the column says percent
                let percent = candidate.notes.iter().any(|n| names_percent(&n.text) && n.anchors.contains(&(block, 0, column))) || grid[0].get(column).is_some_and(|h| names_percent(h));
                let right = match pair {
                    Some(j) => *value == joined_value(&source.grid[r], j, false) || percent && *value == joined_value(&source.grid[r], j, true),
                    None => *value == cell.displayed || percent && *value == printed_value(&cell.raw, true, false),
                };
                if !right {
                    wrong("value_mismatch", Some(row), Some(column), 0, format!("「{}／{}」應該是 {}，印成 {value}", cell.row, cell.column, cell.displayed));
                }
                // one printed row is one source row, one printed column one source column
                if *at_row.entry((block, row)).or_insert(r) != r {
                    wrong("row_mismatch", Some(row), Some(column), 0, format!("「{}」的值放到別列了", cell.row));
                }
                if *at_column.entry((block, column)).or_insert(c) != c {
                    wrong("column_mismatch", Some(row), Some(column), 0, format!("「{}」的值放到別欄了", cell.column));
                }
                let label = grid[row].first().map_or(String::new(), |l| l.trim().to_lowercase());
                if !rows[&r].0.contains(&label) && rows.values().any(|f| f.0.contains(&label)) {
                    wrong("row_mismatch", Some(row), Some(0), 0, format!("「{}」的值印在「{}」那一列", cell.row, grid[row][0]));
                }
                let group = grid[1..row].iter().rev().find(|x| is_group_row(x)).map(|x| x[0].trim().to_lowercase());
                let lost = cell.group.is_some() && group.is_none();
                let other = group.as_ref().is_some_and(|g| !groups[&r].contains(g) && groups.values().any(|f| f.contains(g)));
                if lost || other {
                    wrong("row_mismatch", Some(row), Some(0), 0, format!("「{}」不在自己的分組下面", cell.row));
                }
                let heading = grid[0].get(column).map_or(String::new(), |h| h.trim().to_lowercase());
                if !columns[c].contains(&heading) && columns.iter().any(|f| f.contains(&heading)) {
                    wrong("column_mismatch", Some(0), Some(column), 0, format!("「{}」的值印在「{}」欄", cell.column, grid[0][column]));
                }
            }
            Destination::Text { fact, value } => {
                let said = facts.iter().find(|f| f.id == fact).filter(|f| coverage.iter().any(|x| x.fact_id == fact && stands(f, x)));
                if !said.and_then(|f| f.values.get(value)).is_some_and(|v| v.raw == cell.raw && (v.source == cell.id || said.is_some_and(|f| f.source_ids.contains(&cell.id)))) {
                    wrong("unproven_text", None, None, 0, format!("「{}／{}」移到內文，但沒有內文的證明", cell.row, cell.column));
                }
            }
            Destination::Note { note, entry } => {
                let found = candidate.notes.iter().find(|n| n.id == note).and_then(|n| n.entries.get(entry));
                let Some(found) = found else {
                    wrong("bad_destination", None, None, 0, format!("「{}／{}」指到不存在的表註", cell.row, cell.column));
                    continue;
                };
                used.insert((note, entry));
                // the body's own names, never another row's or column's
                let named = |said: &str, own: &BTreeSet<String>, all: Vec<&BTreeSet<String>>| {
                    let said = said.trim().to_lowercase();
                    own.contains(&said) || !all.iter().any(|f| f.contains(&said))
                };
                let group_ok = found.group.as_deref().map_or(cell.group.is_none(), |g| named(g, &groups[&r], groups.values().collect()));
                let row_ok = found.row == cell.row || named(&found.row, &rows[&r].0, rows.values().map(|f| &f.0).collect());
                if found.source != cell.id || !group_ok || !row_ok || found.column != cell.column {
                    wrong("row_mismatch", None, None, 0, format!("表註裡「{}／{}」的來源對不上", cell.row, cell.column));
                }
                if found.value != cell.displayed {
                    wrong("value_mismatch", None, None, 0, format!("表註裡「{}／{}」應該是 {}，寫成 {}", cell.row, cell.column, cell.displayed, found.value));
                }
            }
        }
    }
    // no value may stand that came from nowhere
    for (b, grid) in candidate.blocks.iter().enumerate() {
        for (r, row) in grid.iter().enumerate().skip(1).filter(|(_, x)| !is_group_row(x)) {
            for c in 1..row.len() {
                if !targets.contains(&(b, r, c)) {
                    wrong("untraced_value", Some(r), Some(c), 0, format!("第 {} 段第 {r} 列第 {} 欄的值沒有來源", b + 1, c + 1));
                }
            }
        }
    }
    let mut ids = BTreeSet::new();
    for note in &candidate.notes {
        if !ids.insert(note.id) {
            wrong("duplicate_note", None, None, 2, format!("兩條表註同一個編號 {}", note.id));
        }
        for k in 0..note.entries.len() {
            if !used.contains(&(note.id, k)) {
                wrong("untraced_value", None, None, 0, format!("第 {} 條表註有沒有來源的值", note.id));
            }
        }
    }
    // two different things never read the same
    for grid in &candidate.blocks {
        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for (c, head) in grid.first().into_iter().flatten().enumerate().skip(1) {
            if let Some(&source_column) = at_column.iter().find(|(k, _)| k.1 == c && std::ptr::eq(&candidate.blocks[k.0], grid)).map(|x| x.1) {
                let original = heading_note(&source.grid[0][source_column]).0;
                if seen.insert(head.trim().to_lowercase(), original).is_some_and(|other| !other.eq_ignore_ascii_case(original)) {
                    wrong("column_mismatch", Some(0), Some(c), 2, format!("兩個不同的欄都叫「{head}」"));
                }
            }
        }
        let mut seen: BTreeMap<(Option<String>, String), (Option<String>, String)> = BTreeMap::new();
        let mut groups_seen: BTreeMap<String, Option<String>> = BTreeMap::new();
        let mut group: Option<String> = None;
        for (r, row) in grid.iter().enumerate().skip(1) {
            if is_group_row(row) {
                group = Some(row[0].trim().to_lowercase());
                continue;
            }
            let Some(&source_row) = at_row.iter().find(|(k, _)| k.1 == r && std::ptr::eq(&candidate.blocks[k.0], grid)).map(|x| x.1) else { continue };
            let above = (1..source_row).rev().find(|&g| is_group_row(&source.grid[g])).map(|g| source.grid[g][0].trim().to_lowercase());
            let original = (above, source.grid[source_row][0].trim().to_lowercase());
            if let Some(g) = &group {
                if groups_seen.insert(g.clone(), original.0.clone()).is_some_and(|other| other != original.0) {
                    wrong("row_mismatch", Some(r), Some(0), 2, format!("兩個不同的分組都叫「{g}」"));
                }
            }
            let printed = (group.clone(), row.first().map_or(String::new(), |l| l.trim().to_lowercase()));
            if seen.insert(printed, original.clone()).is_some_and(|other| other != original) {
                wrong("row_mismatch", Some(r), Some(0), 2, format!("兩個不同的列都叫「{}」", row[0]));
            }
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(bad) }
}

// ---- a model's proposal ----

/// A model's proposal as a candidate, or why it cannot be one. It may rename, group, move and cut;
/// every value is still the record's.
pub fn apply_proposal(source: &TableSnapshot, proposal: &TableProposal) -> Result<Candidate, Vec<Violation>> {
    let mut bad: Vec<Violation> = vec![];
    let width = source.grid.first().map_or(0, Vec::len);
    let height = source.grid.len();
    let refuse = |bad: &mut Vec<Violation>, code: &str, row: Option<usize>, column: Option<usize>, detail: String| bad.push(violation(code, row, column, 1, 0, detail));

    // A model writes names only. A name takes no number its own label lacks, a definition none the
    // card does not say in words: either would be a new result.
    let card = &source.card;
    let labels = source.grid.iter().enumerate().flat_map(|(r, row)| row.iter().take(if r == 0 { usize::MAX } else { 1 }));
    let said = card.notes.iter().chain([&card.caption, &card.measure.name, &card.measure.meaning, &card.measure.interval, &card.measure.delta]);
    let held: BTreeSet<String> = labels.map(|t| marks(t, true).0).chain(said.cloned()).flat_map(|t| numbers_in(&t)).collect();
    let numbers_of = |r: usize, c: usize| -> BTreeSet<String> { source.grid.get(r).and_then(|row| row.get(c)).map(|t| numbers_in(&marks(t, true).0).into_iter().collect()).unwrap_or_default() };
    let mut written: Vec<(&str, BTreeSet<String>)> = vec![];
    for x in &proposal.headings {
        written.extend([(x.short.as_str(), numbers_of(0, x.index)), (x.definition.as_str(), held.clone())]);
    }
    for x in &proposal.rows {
        written.extend([(x.short.as_str(), numbers_of(x.index, 0)), (x.definition.as_str(), held.clone())]);
    }
    for g in &proposal.groups {
        written.push((g.label.as_str(), (g.first_row..=g.last_row.min(height)).flat_map(|r| numbers_of(r, 0)).collect()));
    }
    for (text, may) in written {
        if text.contains(['\\', '{', '}', '$', '^']) || text.chars().any(char::is_control) {
            refuse(&mut bad, "markup", None, None, format!("模型的名稱裡有格式指令：{text}"));
        }
        if let Some(n) = numbers_in(text).into_iter().find(|n| !may.contains(n)) {
            refuse(&mut bad, "new_number", None, None, format!("模型寫了原本沒有的數字 {n}：{text}"));
        }
    }

    let mut draft = Draft::of(source);
    for change in &proposal.headings {
        if change.index >= width || change.short.trim().is_empty() {
            refuse(&mut bad, "bad_index", None, Some(change.index), format!("沒有第 {} 欄，或新欄名是空的", change.index));
            continue;
        }
        let full = heading_note(&source.grid[0][change.index]).0.to_string();
        // the row labels' heading only loses words the rows themselves say: nothing to define
        let words = |x: &str| x.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect::<BTreeSet<_>>();
        let shorter = change.index == 0 && words(&change.short).is_subset(&words(&full));
        if let Some(new) = relabel(change, &full, &draft.heads[change.index].text).map(|line| line.filter(|_| !shorter)) {
            let id = new.map(|line| draft.define(&line));
            let head = &mut draft.heads[change.index];
            head.marks.retain(|i| !draft.defined.contains(i) || Some(*i) == id);
            head.text = change.short.trim().to_string();
            head.marks.extend(id);
        }
    }
    let grouped_already = draft.lines.iter().any(|l| l.group);
    let mut groups: Vec<&GroupChange> = proposal.groups.iter().collect();
    groups.sort_by_key(|g| g.first_row);
    if !groups.is_empty() {
        let inside = |r: usize| groups.iter().any(|g| (g.first_row..=g.last_row).contains(&r));
        let overlap = groups.windows(2).any(|w| w[1].first_row <= w[0].last_row);
        // a row left out below a group would read as part of it
        let left_out = (groups[0].first_row..height).any(|r| !inside(r));
        if grouped_already || overlap || left_out || groups.iter().any(|g| g.first_row == 0 || g.last_row >= height || g.first_row > g.last_row || g.label.trim().is_empty()) {
            refuse(&mut bad, "bad_group", None, None, "分組的列範圍不對：不能重疊、不能漏掉下面的列，也不能再包住原有的分組".into());
        } else {
            for g in &groups {
                let name = g.label.trim().to_lowercase();
                // a group factors out words the rows already hold; it claims nothing new about them
                if let Some(r) = (g.first_row..=g.last_row).find(|&r| !stands_in(&source.grid[r][0], &name) && !stands_in(&draft.lines[r - 1].text, &name)) {
                    refuse(&mut bad, "bad_group", Some(r), Some(0), format!("第 {r} 列的名稱裡沒有組名「{}」", g.label));
                }
            }
        }
    }
    let group_of = |r: usize| groups.iter().find(|g| (g.first_row..=g.last_row).contains(&r)).map(|g| g.label.trim());
    let mut renamed_rows = BTreeSet::new();
    for change in &proposal.rows {
        if change.index == 0 || change.index >= height || change.short.trim().is_empty() {
            refuse(&mut bad, "bad_index", Some(change.index), None, format!("沒有第 {} 列，或新列名是空的", change.index));
            continue;
        }
        let full = source.grid[change.index][0].trim().to_string();
        let k = change.index - 1;
        renamed_rows.insert(change.index);
        // dropping the group's words alone loses nothing: the group row still says them
        let under = group_of(change.index).and_then(|g| without_group(&full, g)).is_some_and(|rest| rest.eq_ignore_ascii_case(change.short.trim()));
        if under {
            draft.lines[k].text = change.short.trim().to_string();
            draft.lines[k].marks.retain(|id| !draft.defined.contains(id));
        // the group row says the endpoint: one model is explained once for all of them
        } else if let Some(new) = relabel(change, &group_of(change.index).and_then(|g| without_group(&full, g)).unwrap_or_else(|| full.clone()), &draft.lines[k].text) {
            let id = new.map(|text| draft.define(&text));
            let line = &mut draft.lines[k];
            line.marks.retain(|i| !draft.defined.contains(i) || Some(*i) == id);
            line.text = change.short.trim().to_string();
            line.marks.extend(id);
        }
    }
    for &c in &proposal.move_columns {
        if c == 0 || c >= width || draft.moved.contains(&c) {
            refuse(&mut bad, "bad_index", None, Some(c), format!("第 {c} 欄不能移到表註"));
        } else if !draft.hidden(c) && !draft.may_move(c) {
            refuse(&mut bad, "protected_column", None, Some(c), format!("第 {c} 欄是主要指標或比較值，要留在表身"));
        } else if !draft.hidden(c) {
            draft.moved.push(c);
        }
    }
    let kept = draft.kept();
    // a model counts every column of the record; a bound printed inside its estimate stands in no block
    let parts: Vec<Vec<usize>> = proposal.blocks.iter().map(|b| b.iter().copied().filter(|&c| !draft.hidden(c)).collect()).collect();
    if kept.is_empty() {
        refuse(&mut bad, "no_measure", None, None, "至少要留一欄數值".into());
    }
    if !proposal.blocks.is_empty() {
        let parted = parts.iter().skip(1).filter_map(|b| b.first()).any(|&c| source.grid[0].get(c).is_some_and(|h| is_interval_heading(h)));
        if parts.concat() != kept || parts.iter().any(Vec::is_empty) || parted {
            refuse(&mut bad, "bad_blocks", None, None, "分段要照原順序，每一欄剛好一次，區間不能和估計值分開".into());
        }
    }
    if !bad.is_empty() {
        return Err(bad);
    }
    draft.moved.sort_unstable();
    draft.blocks = parts.clone();
    if !groups.is_empty() {
        let mut lines = vec![];
        for (k, mut line) in draft.lines.clone().into_iter().enumerate() {
            let r = k + 1;
            if let Some(g) = groups.iter().find(|g| g.first_row == r) {
                lines.push(Line { row: None, group: true, text: g.label.trim().to_string(), marks: BTreeSet::new() });
            }
            // `External, model A` under `External` is `Model A`
            if let Some(rest) = group_of(r).filter(|_| !renamed_rows.contains(&r)).and_then(|g| without_group(&line.text, g)) {
                line.text = capital(&rest);
            }
            lines.push(line);
        }
        draft.lines = lines;
    }
    let out = draft.emit(Variant::Model);
    verify_sources(source, &out).map(|()| out)
}

/// Whether `words` (lower case) stand in `label` as whole words: `Int` is not the group of `Internal` rows.
fn stands_in(label: &str, words: &str) -> bool {
    let label = label.to_lowercase();
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '-');
    label.match_indices(words).any(|(at, _)| !part(label[..at].chars().next_back()) && !part(label[at + words.len()..].chars().next()))
}

/// `label` without the group's words at its start.
fn without_group(label: &str, group: &str) -> Option<String> {
    let head = label.get(..group.len())?;
    let rest = label[group.len()..].strip_prefix(", ")?.trim();
    (head.eq_ignore_ascii_case(group) && !rest.is_empty()).then(|| rest.to_string())
}

/// What a new label needs: None, it is the label there already; `Some(None)`, the full name again;
/// else the sentence that keeps the full name with the reader.
fn relabel(change: &LabelChange, full: &str, now: &str) -> Option<Option<String>> {
    let short = change.short.trim();
    if short.eq_ignore_ascii_case(now.trim()) {
        return None;
    }
    if short.eq_ignore_ascii_case(full) {
        return Some(None);
    }
    let said = change.definition.trim().trim_end_matches('.');
    // nothing beyond the two names: the one plain sentence, or the name is read twice
    let said = if only_names(said, full, short) { "" } else { said };
    let has = |x: &str| said.to_lowercase().contains(&x.to_lowercase());
    // the short name as the cell prints it (`n/N`, `pH`), or the note explains a name that is not there
    let plain = short.split_whitespace().next().is_some_and(|w| w.chars().all(char::is_lowercase));
    let lead = if plain { capital(short) } else { short.to_string() };
    let line = if said.is_empty() {
        format!("{lead}, {}.", mid_sentence(full))
    } else if has(full) && has(short) {
        format!("{said}.")
    } else if has(full) {
        format!("{lead}, {}.", mid_sentence(said))
    } else {
        format!("{lead}, {}. {said}.", mid_sentence(full))
    };
    Some((!says_nothing(&line)).then_some(line))
}

/// Whether a sentence of `note` takes the same from the same as `row` (`Difference, a minus b`): every
/// word of each side stands on that side and not all of them on the other.
fn says_subtraction(note: &str, row: &str) -> bool {
    let sides = |text: &str| {
        let words: Vec<String> = text.split(|c: char| !c.is_alphanumeric() && c != '-').map(str::to_lowercase).filter(|w| !w.is_empty() && !["a", "an", "the", "difference"].contains(&w.as_str())).collect();
        let at: Vec<usize> = words.iter().enumerate().filter(|(_, w)| *w == "minus").map(|(i, _)| i).collect();
        let [at] = at[..] else { return None };
        Some((words[..at].iter().cloned().collect::<BTreeSet<_>>(), words[at + 1..].iter().cloned().collect::<BTreeSet<_>>()))
    };
    let Some((a, b)) = sides(row).filter(|(a, b)| !a.is_empty() && !b.is_empty()) else { return false };
    note.split(". ").filter_map(sides).any(|(x, y)| a.is_subset(&x) && b.is_subset(&y) && !b.is_subset(&x) && !a.is_subset(&y))
}

/// Whether a definition holds no word beyond the full name, the short one and `stands for`.
fn only_names(said: &str, full: &str, short: &str) -> bool {
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let short = words(&short.to_lowercase());
    words(&said.to_lowercase().replace(&full.to_lowercase(), " "))
        .iter()
        .all(|w| short.contains(w) || ["a", "an", "the", "is", "are", "means", "denotes", "stands", "for"].contains(&w.as_str()))
}

// ---- the sentence on intervals ----

/// Whether a note says how the intervals were made. Where the card names no more than their level, a
/// note that names the intervals has said all there is.
fn says_how(note: &str, interval: &str) -> bool {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bCIs?\b|\bCrIs?\b|\bintervals?\b|\bIQR\b").expect("pattern"));
    static METHOD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)bootstrap|resampl|jack-?knife|percentile|monte carlo|normal approximation|profile.likelihood|posterior (?:distribution|interval|sample)|\b(?:BCa|exact|Wald|Wilson|Clopper|Agresti|DeLong|Newcombe|Hanley|Miettinen|Nurminen)\b|\b(?:computed|calculated|estimated|obtained|derived|constructed)\b|\b(?:intervals?|CIs?) (?:follow|from|by|use|using)\b").expect("pattern")
    });
    static LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[0-9]+(?:\.[0-9]+)?\s*(?:%|percent)|\bconfidence\b|\bcredible\b|\b(?:intervals?|CIs?|CrIs?)\b").expect("pattern"));
    if note.to_lowercase().contains(&interval.to_lowercase()) {
        return true;
    }
    let level_only = !LEVEL.replace_all(interval, "").chars().any(char::is_alphanumeric);
    NAMED.is_match(note) && (level_only || METHOD.is_match(note))
}

/// Whether a note says what is taken from what.
fn states_difference(note: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bminus\b|\bdifferences? (?:are|is)\b").expect("pattern"));
    RE.is_match(note)
}

/// A field of [`Measure`] as far as it says something that can be printed.
fn stated(field: &str) -> Option<&str> {
    let s = field.trim().trim_end_matches(['.', ';', ',', '。']);
    let chinese = s.chars().any(|c| matches!(c, '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'));
    (!(s.is_empty() || s == "—" || s == "-" || s.eq_ignore_ascii_case("none") || chinese)).then_some(s)
}

/// The sentence on how a card's intervals and differences were made, in plain text. `has_intervals`
/// comes from the source values, moved ones included, never from `measure.interval` alone.
/// The card's words on intervals stand as they are: a fixed lead-in made a sentence of them read twice.
pub fn card_note(measure: &Measure, has_intervals: bool) -> Option<String> {
    static ABSENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:no|not|none|without)\b|\bpoint estimates? only\b|\bonly point estimates?\b").expect("pattern"));
    // a phrase becomes a sentence by its first letter and a full stop; `eGFR` keeps its own
    let interval = stated(&measure.interval).map(|i| {
        let own_case = i.split(' ').next().unwrap_or("").chars().skip(1).any(|c| c.is_uppercase());
        format!("{}.", if own_case { i.to_string() } else { capital(i) })
    });
    // no interval is printed: only why there is none stays, never a claim that there are some
    let interval = interval.filter(|i| has_intervals || ABSENT.is_match(i));
    let delta = stated(&measure.delta).map(|d| format!("Differences are {}.", mid_sentence(d)));
    let said: Vec<String> = interval.into_iter().chain(delta).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::card::{is_inferential, Term};

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// A confirmed card whose resolved grid is `grid`; its data cells are references, as a card keeps them.
    fn record(grid: &[&[&str]]) -> RecordCard {
        let resolved: Vec<Vec<String>> = grid.iter().map(|r| words(r)).collect();
        let refs = resolved
            .iter()
            .enumerate()
            .map(|(r, row)| row.iter().enumerate().map(|(c, v)| if r == 0 || c == 0 || is_group_row(row) { v.clone() } else { format!("S1.r{r}.c{c}") }).collect())
            .collect();
        let measure = Measure { name: "AUROC".into(), interval: "95% CI, bootstrap".into(), ..Default::default() };
        let card = Card { label: "tab:t".into(), kind: "table".into(), caption: "Zorp models on wugs.".into(), measure, grid: refs, ..Default::default() };
        RecordCard { cards: vec![card], grids: [("tab:t".to_string(), resolved)].into(), confirmed: true, ..Default::default() }
    }

    fn name(full: &str, short: &str) -> Term {
        Term { lab: format!("lab {full}"), paper: full.into(), short: short.into(), plain: true, ..Default::default() }
    }

    fn policy() -> TableTypePolicy {
        resolve_table_type(&TableTypeRules::default(), ClassTableSizes::default()).unwrap()
    }

    fn limited(rc: &RecordCard, limits: TableLimits) -> TableSnapshot {
        snapshot(rc, "tab:t", limits, policy()).unwrap()
    }

    fn snap(rc: &RecordCard) -> TableSnapshot {
        limited(rc, TableLimits::default())
    }

    /// Every candidate of the card, each one checked against its source.
    fn all(source: &TableSnapshot) -> Vec<Candidate> {
        let out = variants(source);
        for c in &out {
            assert_eq!(verify_sources(source, c), Ok(()), "{:?} {:?}", c.variant, c.blocks);
        }
        // the twins with a unit in their headings have tests of their own
        out.into_iter().filter(|c| !c.id.ends_with(FOLDED)).collect()
    }

    /// The most compact candidate that is still one block.
    fn compact(source: &TableSnapshot) -> Candidate {
        all(source).into_iter().filter(|c| c.variant != Variant::Stacked).last().unwrap()
    }

    fn codes(bad: Result<(), Vec<Violation>>) -> BTreeSet<String> {
        bad.expect_err("must be refused").into_iter().map(|v| v.code).collect()
    }

    fn triggered(source: &TableSnapshot, c: &Candidate, width: f64) -> Vec<(String, f64)> {
        inspect(source, c, width).triggers.into_iter().map(|v| (v.code, v.limit)).collect()
    }

    fn note<'a>(c: &'a Candidate, starts: &str) -> &'a TableNote {
        c.notes.iter().find(|n| n.text.starts_with(starts)).unwrap_or_else(|| panic!("no note {starts}: {:?}", c.notes))
    }

    fn label(index: usize, short: &str, definition: &str) -> LabelChange {
        LabelChange { index, short: short.into(), definition: definition.into() }
    }

    // ---- type sizes ----

    fn resolved(rules: TableTypeRules, body: Option<f64>, note: Option<f64>) -> Result<TableTypePolicy, String> {
        resolve_table_type(&rules, ClassTableSizes { body_pt: body, note_pt: note })
    }

    fn range(r: TypeRange) -> (f64, f64, f64) {
        (r.min_pt, r.preferred_pt, r.max_pt)
    }

    #[test]
    fn body_floor_is_eight_even_when_journal_allows_seven() {
        let rules = TableTypeRules { body_min_pt: Some(7.0), body_preferred_pt: Some(7.0), ..Default::default() };
        assert_eq!(range(resolved(rules, None, None).unwrap().body), (8.0, 8.0, 8.0));
        assert_eq!(range(resolved(TableTypeRules::default(), Some(6.0), None).unwrap().body), (8.0, 8.0, 8.0), "nor does the class");
        let larger = TableTypeRules { body_min_pt: Some(9.0), ..Default::default() };
        assert_eq!(range(resolved(larger, Some(8.0), None).unwrap().body), (9.0, 9.0, 9.0), "a journal that asks for more gets it");
    }

    #[test]
    fn note_floor_remains_seven() {
        let rules = TableTypeRules { note_min_pt: Some(5.0), note_preferred_pt: Some(6.0), ..Default::default() };
        assert_eq!(range(resolved(rules, None, None).unwrap().note), (7.0, 7.0, 7.0));
        let usual = policy();
        assert_eq!((range(usual.body), range(usual.note), usual.allow_rotation), ((8.0, 9.0, 9.0), (7.0, 8.0, 8.0), true));
        let still = TableTypeRules { allow_rotation: Some(false), ..Default::default() };
        assert!(!resolved(still, None, None).unwrap().allow_rotation);
    }

    #[test]
    fn journal_rules_override_measured_class() {
        let rules = TableTypeRules { body_min_pt: Some(9.0), body_preferred_pt: Some(9.5), body_max_pt: Some(10.0), note_min_pt: Some(7.5), note_preferred_pt: Some(8.03), note_max_pt: Some(9.0), ..Default::default() };
        let p = resolved(rules, Some(11.0), Some(10.0)).unwrap();
        assert_eq!((range(p.body), range(p.note)), ((9.0, 9.5, 10.0), (7.5, 8.03, 9.0)));
        assert_eq!(range(resolved(TableTypeRules::default(), Some(8.03), None).unwrap().body), (8.0, 8.03, 8.03), "the class where the journal says nothing");
        let capped = TableTypeRules { body_max_pt: Some(9.0), ..Default::default() };
        assert_eq!(range(resolved(capped, Some(10.0), None).unwrap().body), (8.0, 9.0, 9.0), "a preference stays inside the range");
    }

    #[test]
    fn missing_note_rule_uses_independent_class_size() {
        let rules = TableTypeRules { body_preferred_pt: Some(10.0), ..Default::default() };
        let p = resolved(rules.clone(), None, Some(7.5)).unwrap();
        assert_eq!(range(p.note), (7.0, 9.0, 9.0), "a step under the body, the class's own note size is no rule");
        assert_eq!(range(resolved(rules, None, None).unwrap().note), (7.0, 9.0, 9.0));
    }

    #[test]
    fn invalid_font_range_is_rejected() {
        let rules = |min, max| TableTypeRules { body_min_pt: min, body_max_pt: max, ..Default::default() };
        for bad in [rules(Some(10.0), Some(9.0)), rules(None, Some(7.0)), rules(Some(f64::NAN), None), rules(None, Some(f64::INFINITY)), rules(Some(0.0), None), rules(Some(-9.0), None)] {
            assert!(resolved(bad.clone(), None, None).unwrap_err().contains("table_type"), "{bad:?}");
        }
        assert!(resolved(TableTypeRules { note_max_pt: Some(6.5), ..Default::default() }, None, None).unwrap_err().contains("表註"));
        assert!(resolved(TableTypeRules::default(), Some(f64::NAN), None).is_err());
    }

    #[test]
    fn changed_type_policy_invalidates_source_hash() {
        let rc = record(&[&["m", "n"], &["a", "1"]]);
        let larger = resolved(TableTypeRules { body_min_pt: Some(9.0), ..Default::default() }, None, None).unwrap();
        let (usual, other) = (snap(&rc), snapshot(&rc, "tab:t", TableLimits::default(), larger).unwrap());
        assert_eq!(other.type_policy, larger);
        assert_ne!(usual.source_hash, other.source_hash);
        let still = TableTypePolicy { allow_rotation: false, ..policy() };
        assert_ne!(usual.source_hash, snapshot(&rc, "tab:t", TableLimits::default(), still).unwrap().source_hash);
    }

    // ---- snapshot ----

    #[test]
    fn snapshot_from_confirmed_card_keeps_distinct_source_ids() {
        let mut rc = record(&[&["Model", "AUROC", "Cases"], &["a", "0.8", "10"], &["b", "0.7", "10"]]);
        let s = snap(&rc);
        assert_eq!(s.cells.len(), 4);
        assert_eq!(s.cells.iter().map(|c| c.id.as_str()).collect::<BTreeSet<_>>().len(), 4);
        assert_eq!((s.cells[1].id.as_str(), s.cells[1].row.as_str(), s.cells[1].column.as_str()), ("tab:t#r1c2=S1.r1.c2", "a", "Cases"));
        assert_eq!(s, snap(&rc), "reproducible");
        rc.confirmed = false;
        assert!(snapshot(&rc, "tab:t", TableLimits::default(), policy()).unwrap_err().contains("確認"));
        rc.confirmed = true;
        assert!(snapshot(&rc, "tab:none", TableLimits::default(), policy()).is_err());
    }

    #[test]
    fn renaming_is_applied_exactly_once() {
        // a second pass would rename the word inside the new name again
        let mut rc = record(&[&["Model", "zorp AUROC"], &["Zorp", "0.8"]]);
        rc.terms = vec![Term { lab: "zorp".into(), paper: "zorp network".into(), plain: true, ..Default::default() }];
        let s = snap(&rc);
        assert_eq!((s.grid[0][1].as_str(), s.grid[1][0].as_str()), ("zorp network AUROC", "Zorp network"));
        assert_eq!(s.card.grid[1][0], "Zorp network");
        for c in all(&s) {
            let text = serde_json::to_string(&c).unwrap();
            assert!(!text.contains("network network"), "{text}");
        }
    }

    #[test]
    fn equal_values_in_different_cells_remain_distinct() {
        let s = snap(&record(&[&["Model", "AUROC", "Recall"], &["a", "0.9", "0.9"], &["b", "0.9", "0.9"]]));
        assert_eq!(s.cells.iter().map(|c| c.id.as_str()).collect::<BTreeSet<_>>().len(), 4);
        let mut c = all(&s).remove(0);
        // the same figure at another row's place is still the wrong value
        let (a, b) = (c.placements[0].destination, c.placements[2].destination);
        (c.placements[0].destination, c.placements[2].destination) = (b, a);
        assert!(codes(verify_sources(&s, &c)).contains("row_mismatch"));
    }

    #[test]
    fn pending_values_survive_snapshot() {
        let s = snap(&record(&[&["Model", "AUROC", "Cases"], &["a", "999 [999, 999]", "999"], &["b", "0", "—"]]));
        assert_eq!(s.cells.iter().map(|c| c.pending).collect::<Vec<_>>(), [true, true, false, false]);
        assert_eq!(s.cells.iter().map(|c| c.raw.as_str()).collect::<Vec<_>>(), ["999 [999, 999]", "999", "0", "—"]);
        for c in all(&s).iter().filter(|c| c.variant == Variant::Original) {
            assert_eq!(c.blocks[0][1], ["a", "999 (999–999)", "999"]);
            assert_eq!(c.blocks[0][2], ["b", "0", "—"], "a missing value is no zero");
        }
    }

    // ---- what calls for compaction ----

    #[test]
    fn heading_triggers_at_nineteen_visible_characters() {
        for (heading, hit) in [("abcdefghijklmnopqr", false), ("abcdefghijklmnopqrs", true)] {
            let s = snap(&record(&[&["m", heading], &["a", "1"]]));
            let found = triggered(&s, &all(&s)[0], 372.0);
            assert_eq!(found.contains(&("heading".into(), 18.0)), hit, "{found:?}");
        }
        let s = snap(&record(&[&["m", "a b c d"], &["a", "1"]]));
        assert!(triggered(&s, &all(&s)[0], 372.0).contains(&("heading".into(), 3.0)), "four words");
    }

    #[test]
    fn stub_triggers_at_twenty_five() {
        for (stub, hit) in [("abcdefghijklmnopqrstuvwx", false), ("abcdefghijklmnopqrstuvwxy", true)] {
            let s = snap(&record(&[&["m", "n"], &[stub, "1"]]));
            let found = triggered(&s, &all(&s)[0], 372.0);
            assert_eq!(found.contains(&("row_label".into(), 24.0)), hit, "{found:?}");
        }
    }

    #[test]
    fn group_trigger_does_not_count_as_data() {
        let long = "abcdefghij abcdefghij abcdefghij abcdefghij abcde";
        assert_eq!(long.chars().count(), 49);
        let s = limited(&record(&[&["m", "n"], &[long, ""], &["a", "1"], &["b", "2"]]), TableLimits { rows: 2, ..Default::default() });
        // two data rows, and a row budget of 10 characters that the group row does not spend
        assert_eq!(triggered(&s, &all(&s)[0], 40.0), [("group_label".to_string(), 48.0)]);
    }

    #[test]
    fn row_budget_scales_with_available_width() {
        let cell = "abcdefghij abcdefg";
        let s = snap(&record(&[&["m", "n", "o", "p"], &["a", cell, cell, cell]]));
        let c = &all(&s)[0];
        assert!(!triggered(&s, c, 372.0).iter().any(|x| x.0 == "row_length"), "55 characters of 96");
        assert!(triggered(&s, c, 186.0).contains(&("row_length".into(), 48.0)));
        assert!(!triggered(&s, c, 744.0).iter().any(|x| x.0 == "row_length"));
    }

    #[test]
    fn short_cells_can_exceed_the_row_budget() {
        let cell = "0.812 (0.790 to 0.830)";
        let s = snap(&record(&[&["m", "n", "o", "p", "q", "r"], &["a", cell, cell, cell, cell, cell]]));
        let report = inspect(&s, &all(&s)[0], 372.0);
        assert_eq!(report.triggers.iter().map(|v| v.code.as_str()).collect::<Vec<_>>(), ["row_length"], "no cell is long on its own");
        assert_eq!(report.failures, [], "too many characters calls for compaction and fails nothing");
    }

    #[test]
    fn superscripts_do_not_consume_the_label_budget() {
        let mut rc = record(&[&["m", "abcdefghijklmnopqr^1"], &["a", "1"]]);
        rc.cards[0].notes = words(&["Seen by two readers."]);
        let s = snap(&rc);
        let mut c = all(&s).remove(0);
        assert!(!triggered(&s, &c, 372.0).iter().any(|x| x.0 == "heading"));
        for marked in ["abcdefghijklmnopqr\\textsuperscript{a,b}", "abcdefghijklmnopqr$^{a}$", "abcdefghijklmnopqr^12"] {
            c.blocks[0][0][1] = marked.into();
            assert!(!triggered(&s, &c, 372.0).iter().any(|x| x.0 == "heading"), "{marked}");
        }
    }

    #[test]
    fn legacy_confirmed_cards_are_checked_after_renaming() {
        // short enough as confirmed, too long once the name sheet spells it out
        let mut rc = record(&[&["Model", "ZP AUROC"], &["a", "0.8"]]);
        rc.terms = vec![Term { lab: "ZP".into(), paper: "zorp pretrained network".into(), plain: true, ..Default::default() }];
        let s = snap(&rc);
        assert!(triggered(&s, &all(&s)[0], 372.0).iter().any(|x| x.0 == "heading"), "{:?}", s.grid);
    }

    #[test]
    fn snapshot_limits_follow_workspace_settings() {
        let rc = record(&[&["m", "n"], &["a", "1"], &["b", "2"]]);
        let tight = TableLimits::parse("[table_limits]\nrows = 1\n");
        let (usual, mine) = (snap(&rc), limited(&rc, tight));
        assert_eq!(mine.limits.rows, 1);
        assert_ne!(usual.source_hash, mine.source_hash, "an earlier decision is not reused");
        assert!(triggered(&mine, &all(&mine)[0], 372.0).contains(&("rows".into(), 1.0)));
        assert!(!triggered(&usual, &all(&usual)[0], 372.0).iter().any(|x| x.0 == "rows"));
    }

    // ---- candidates ----

    #[test]
    fn compaction_preserves_approved_short_names() {
        let mut rc = record(&[&["Endpoint", "Model pretrained on open zorps"], &["Wug recorded in the bank", "0.8"]]);
        rc.terms = vec![name("model pretrained on open zorps", "pretrained model"), name("wug recorded in the bank", "bank wug")];
        let s = snap(&rc);
        assert_eq!(s.grid[1][0], "Wug recorded in the bank", "the source keeps the full names");
        for c in all(&s) {
            assert_eq!((c.blocks[0][0][1].as_str(), c.blocks[0][1][0].as_str()), ("Pretrained model", "Bank wug"), "{:?}", c.variant);
            assert_eq!(note(&c, "Pretrained model, model pretrained on open zorps.").anchors, [(0, 0, 1)], "at its column");
            assert_eq!(note(&c, "Bank wug, wug recorded in the bank.").anchors, [(0, 1, 0)], "a row name at its row");
        }
        // a name that says itself explains nothing
        rc.terms = vec![name("bank wug", "Bank wug")];
        rc.grids.get_mut("tab:t").unwrap()[1][0] = "bank wug".into();
        assert!(all(&snap(&rc))[0].notes.iter().all(|n| !n.text.to_lowercase().starts_with("bank wug")));
    }

    #[test]
    fn repeated_measure_moves_to_a_note_without_ambiguity() {
        let s = snap(&record(&[&["Model", "Internal AUROC", "External AUROC"], &["a", "0.8", "0.7"]]));
        let c = compact(&s);
        assert_eq!(c.blocks[0][0], ["Model", "Internal", "External"]);
        assert_eq!(note(&c, "Values are AUROC.").anchors, [(0, 0, 1), (0, 0, 2)]);
        for heads in [["AUROC", "External AUROC"], ["Internal AUROC", "Recall"], ["AUROC set", "set AUROC"]] {
            let s = snap(&record(&[&["Model", heads[0], heads[1]], &["a", "0.8", "0.7"]]));
            assert_eq!(compact(&s).blocks[0][0][1..], heads, "nothing left, only some columns, or two alike: unchanged");
        }
        let s = snap(&record(&[&["Model", "Alerts per 1,000 images", "Time (ms)", "Dice (lung)"], &["a", "120", "4", "0.9"]]));
        let c = compact(&s);
        assert_eq!(c.blocks[0][0], ["Model", "Alerts", "Time", "Dice (lung)"], "a unit moves, an organ is part of the measure");
        assert_eq!(note(&c, "Alerts per 1,000 images.").anchors, [(0, 0, 1)]);
        assert_eq!(note(&c, "Time, ms.").anchors, [(0, 0, 2)]);
    }

    #[test]
    fn grouped_sparse_notes_keep_group_and_row() {
        let s = snap(&record(&[
            &["Model", "AUROC", "P value"],
            &["Internal", "", ""],
            &["Model A", "0.8", "0.02"],
            &["Model B", "0.7", "—"],
            &["External", "", ""],
            &["Model A", "0.6", "0.04"],
            &["Model B", "0.5", "—"],
        ]));
        let c = compact(&s);
        assert_eq!(c.blocks[0][0], ["Model", "AUROC"]);
        let moved = note(&c, "P value");
        let got: Vec<(Option<&str>, &str, &str, &str)> = moved.entries.iter().map(|e| (e.group.as_deref(), e.row.as_str(), e.column.as_str(), e.value.as_str())).collect();
        assert_eq!(got, [(Some("Internal"), "Model A", "P value", "0.02"), (Some("Internal"), "Model B", "P value", "—"), (Some("External"), "Model A", "P value", "0.04"), (Some("External"), "Model B", "P value", "—")]);
        assert_eq!(moved.anchors, [(0, 0, 0)]);
        // rows grouped by the program keep their source identity too
        let s = snap(&record(&[&["Model", "AUROC", "P value"], &["Glow, A", "0.8", "0.02"], &["Glow, B", "0.7", "—"], &["Hum, A", "0.6", "—"], &["Hum, B", "0.5", "—"]]));
        let c = compact(&s);
        assert_eq!(c.blocks[0].iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["Model", "Glow", "A", "B", "Hum", "A", "B"]);
        // the names as the body prints them
        let second = &note(&c, "P value").entries[1];
        assert_eq!((second.group.as_deref(), second.row.as_str()), (Some("Glow"), "B"));
    }

    #[test]
    fn sparse_move_never_removes_every_measure() {
        let s = snap(&record(&[&["Model", "P value", "Frozen threshold"], &["a", "0.02", "0.1"], &["b", "—", "0.2"]]));
        for c in all(&s) {
            assert!(c.notes.iter().all(|n| n.entries.is_empty()), "{:?}", c.notes);
            assert!(c.blocks.iter().all(|g| g[0].len() > 1));
        }
    }

    fn intervals(columns: usize, rows: usize) -> TableSnapshot {
        let head: Vec<String> = std::iter::once("Model".into()).chain((1..=columns).map(|c| format!("Set {c}"))).collect();
        let body: Vec<Vec<String>> = (1..=rows).map(|r| std::iter::once(format!("model {r}")).chain((1..=columns).map(|c| format!("0.{r}{c} [0.{r}0, 0.{r}9]"))).collect()).collect();
        let grid: Vec<Vec<&str>> = std::iter::once(&head).chain(&body).map(|r| r.iter().map(String::as_str).collect()).collect();
        snap(&record(&grid.iter().map(Vec::as_slice).collect::<Vec<_>>()))
    }

    fn widths(c: &Candidate) -> Vec<usize> {
        c.blocks.iter().map(|g| g[0].len() - 1).collect()
    }

    #[test]
    fn six_rows_four_intervals_produce_two_balanced_blocks() {
        let s = intervals(4, 6);
        let cut: Vec<Candidate> = all(&s).into_iter().filter(|c| c.variant == Variant::Stacked).collect();
        assert_eq!(widths(&cut[0]), [2, 2]);
        assert!(cut[0].blocks.iter().all(|g| g.len() == 7 && g[0][0] == "Model" && g[1][0] == "model 1"), "each block repeats the row names");
        assert_eq!(cut[0].blocks[1][0], ["Model", "Set 3", "Set 4"], "the measures keep their order");
        assert_eq!(cut[0].placements.len(), 24);
        assert_eq!(cut[0].blocks[1][6][2], "0.64 (0.60–0.69)", "an estimate and its bounds stay in one cell");
    }

    #[test]
    fn five_measure_split_keeps_three_plus_two() {
        let s = intervals(5, 2);
        let first = all(&s).into_iter().find(|c| c.variant == Variant::Stacked).unwrap();
        assert_eq!(widths(&first), [3, 2]);
    }

    #[test]
    fn an_interval_column_stays_with_its_estimate() {
        let s = snap(&record(&[&["m", "AUROC", "95% CI", "Recall", "95% CI"], &["a", "0.8", "0.7 to 0.9", "0.6", "0.5 to 0.7"]]));
        let cut: Vec<Candidate> = all(&s).into_iter().filter(|c| c.variant == Variant::Stacked).collect();
        assert!(!cut.is_empty() && cut.iter().all(|c| c.blocks.iter().all(|g| !is_interval_heading(&g[0][1]))), "{cut:?}");
    }

    #[test]
    fn confirmed_column_is_never_silently_deleted() {
        let s = snap(&record(&[&["Model", "AUROC", "P value", "Frozen threshold", "Recall"], &["a", "0.8", "0.02", "0.1", "0.6"], &["b", "0.7", "—", "0.2", "0.5"]]));
        for c in all(&s) {
            assert_eq!(c.placements.len(), s.cells.len(), "{:?}", c.variant);
            for column in ["AUROC", "P value", "Frozen threshold", "Recall"] {
                let in_body = c.blocks.iter().any(|g| g[0].iter().any(|h| h == column));
                let in_notes = c.notes.iter().any(|n| n.entries.iter().any(|e| e.column == column));
                assert!(in_body || in_notes, "{column} in {:?}", c.variant);
            }
        }
    }

    // ---- notes and values ----

    fn marked() -> TableSnapshot {
        let mut rc = record(&[
            &["Model", "AUROC^1", "P value^2", "Positive predictive value", "Recall"],
            &["pretrained zorp network", "0.8 [0.7, 0.9]", "0.02", "0.5", "0.6"],
            &["b", "0.7 [0.6, 0.8]", "—", "0.4", "0.5"],
        ]);
        rc.cards[0].notes = words(&["Area under the curve.", "Two sided."]);
        rc.terms = vec![name("pretrained zorp network", "zorp net")];
        snap(&rc)
    }

    #[test]
    fn every_explanatory_note_has_a_valid_anchor() {
        let s = marked();
        for c in all(&s) {
            assert!(!c.notes.is_empty());
            for n in &c.notes {
                // only the abbreviation list stands without a place
                assert!(n.anchors.is_empty() == abbreviation(&n.text).is_some() && n.anchors.iter().all(|&(b, r, col)| c.blocks[b][r].len() > col), "{n:?}");
            }
            assert!(inspect(&s, &c, 372.0).failures.is_empty(), "{:?}", inspect(&s, &c, 372.0).failures);
        }
        let mut c = all(&s).remove(0);
        c.notes[0].anchors.clear();
        assert_eq!(inspect(&s, &c, 372.0).failures[0].code, "unanchored_note");
        c.notes[0].anchors = vec![(3, 0, 0)];
        assert_eq!(inspect(&s, &c, 372.0).failures[0].code, "unanchored_note");
    }

    #[test]
    fn notes_are_lettered_once_after_column_moves() {
        // letters follow the ids: one id a note, one note a definition
        for c in all(&marked()) {
            let ids: Vec<NoteId> = c.notes.iter().map(|n| n.id).collect();
            assert!(ids.windows(2).all(|w| w[0] < w[1]), "{ids:?}");
            assert_eq!(c.notes.iter().map(|n| (&n.text, n.entries.len())).collect::<BTreeSet<_>>().len(), c.notes.len(), "{:?}", c.notes);
            assert_eq!((c.notes[0].id, c.notes[0].text.as_str(), c.notes[1].text.as_str()), (1, "Area under the curve.", "Two sided."), "the card's notes keep their numbers");
        }
    }

    #[test]
    fn moved_column_keeps_its_original_definition() {
        let c = compact(&marked());
        assert_eq!(c.blocks[0][0], ["Model", "AUROC", "PPV", "Recall"]);
        assert_eq!(note(&c, "Two sided.").anchors, [(0, 0, 0)]);
        assert_eq!(note(&c, "P value").anchors, [(0, 0, 0)]);
        assert_eq!(note(&c, "Area under").anchors, [(0, 0, 1)]);
        // the abbreviation list is one general note: it takes no letter
        assert!(note(&c, "PPV, positive predictive value.").anchors.is_empty());
        // an abbreviation that left with its column explains nothing
        let s = snap(&record(&[&["Model", "AUROC", "Positive predictive value"], &["a", "0.8", "0.5"], &["b", "0.7", "—"]]));
        let c = compact(&s);
        assert!(c.notes.iter().all(|n| !n.text.starts_with("PPV,")), "{:?}", c.notes);
        assert_eq!(note(&c, "Positive predictive value").entries.len(), 2);
    }

    #[test]
    fn point_estimates_do_not_claim_intervals() {
        let mut rc = record(&[&["m", "AUROC"], &["a", "0.8"], &["b", "0.7"]]);
        for c in all(&snap(&rc)) {
            assert!(c.notes.iter().all(|n| !n.text.contains("CI")), "{:?}", c.notes);
        }
        rc.grids.get_mut("tab:t").unwrap()[1][1] = "0.8 [0.7, 0.9]".into();
        let c = all(&snap(&rc)).remove(0);
        assert_eq!(note(&c, "95% CI, bootstrap.").anchors, [(0, 0, 1)]);
    }

    #[test]
    fn point_estimate_note_suppresses_interval_sentence() {
        let m = |interval: &str, delta: &str| Measure { interval: interval.into(), delta: delta.into(), ..Default::default() };
        assert_eq!(card_note(&m("Point estimates only, no interval was computed.", ""), false).unwrap(), "Point estimates only, no interval was computed.");
        assert_eq!(card_note(&m("95% BCa CI", ""), false), None);
        assert_eq!(card_note(&m("95% CI around each point estimate", ""), false), None);
        assert_eq!(card_note(&m("95% BCa CI", "Model A minus model B"), false).unwrap(), "Differences are model A minus model B.");
        assert_eq!(card_note(&m("95% BCa CI", "model A minus model B"), true).unwrap(), "95% BCa CI. Differences are model A minus model B.");
        assert_eq!(card_note(&m("—", "none"), true), None);
        let mut rc = record(&[&["m", "AUROC"], &["a", "0.8"]]);
        rc.cards[0].measure.interval = "No interval was computed".into();
        let c = all(&snap(&rc)).remove(0);
        assert_eq!(c.notes.len(), 1);
        assert_eq!(c.notes[0].text, "No interval was computed.");
        assert!(c.notes[0].anchors.is_empty(), "about the whole table");
        // the card's words as they stand: a phrase gets its capital and full stop, nothing is put in front
        for (interval, printed) in [
            ("95% CI for mean bias; point estimates only for 95% limits of agreement", "95% CI for mean bias; point estimates only for 95% limits of agreement."),
            ("Intervals come from a bootstrap.", "Intervals come from a bootstrap."),
            ("patient-level bootstrap", "Patient-level bootstrap."),
            ("eGFR bootstrap", "eGFR bootstrap."),
        ] {
            assert_eq!(card_note(&m(interval, ""), true).unwrap(), printed);
        }
    }

    #[test]
    fn only_a_statement_of_percent_lets_a_column_drop_its_sign() {
        for says in ["Values are percentages.", "Sensitivity, %.", "Rate (%)", "All values in %.", "% of wugs."] {
            assert!(names_percent(says), "{says}");
        }
        for not in ["Intervals follow 95% CI.", "Thresholds give 90 % sensitivity.", "Area under the curve."] {
            assert!(!names_percent(not), "{not}");
        }
    }

    #[test]
    fn source_check_rejects_missing_duplicate_and_swapped_cells() {
        let s = snap(&record(&[&["Model", "AUROC", "Recall"], &["a", "0.8", "0.6"], &["b", "0.7", "0.5"]]));
        let good = all(&s).remove(0);
        let mut missing = good.clone();
        missing.placements.pop();
        let found = codes(verify_sources(&s, &missing));
        assert!(found.contains("missing_source") && found.contains("untraced_value"), "{found:?}");
        let mut twice = good.clone();
        twice.placements.push(twice.placements[0].clone());
        assert!(codes(verify_sources(&s, &twice)).contains("duplicate_source"));
        let mut swapped = good.clone();
        swapped.blocks[0][1].swap(1, 2);
        assert!(codes(verify_sources(&s, &swapped)).contains("value_mismatch"));
        let mut labels = good.clone();
        let other = labels.blocks[0][2][0].clone();
        labels.blocks[0][2][0] = std::mem::replace(&mut labels.blocks[0][1][0], other);
        assert!(codes(verify_sources(&s, &labels)).contains("row_mismatch"), "values in place under the other row's name");
        let mut heads = good.clone();
        heads.blocks[0][0].swap(1, 2);
        assert!(codes(verify_sources(&s, &heads)).contains("column_mismatch"));
        let mut extra = good.clone();
        extra.blocks[0].push(words(&["c", "0.1", "0.2"]));
        assert!(codes(verify_sources(&s, &extra)).contains("untraced_value"));
    }

    #[test]
    fn moved_values_are_verified_without_parsing_prose() {
        let s = marked();
        let good = compact(&s);
        let at = good.notes.iter().position(|n| !n.entries.is_empty()).unwrap();
        let mut reworded = good.clone();
        reworded.notes[at].text = "Anything at all.".into();
        assert_eq!(verify_sources(&s, &reworded), Ok(()));
        let mut changed = good.clone();
        changed.notes[at].entries[0].value = "0.2".into();
        assert!(codes(verify_sources(&s, &changed)).contains("value_mismatch"));
        let mut moved = good.clone();
        moved.notes[at].entries[0].row = "b".into();
        assert!(codes(verify_sources(&s, &moved)).contains("row_mismatch"));
        let mut extra = good.clone();
        let again = extra.notes[at].entries[0].clone();
        extra.notes[at].entries.push(again);
        assert!(codes(verify_sources(&s, &extra)).contains("untraced_value"));
    }

    #[test]
    fn note_destination_uses_id_not_vector_position() {
        let mut rc = record(&[&["Model", "AUROC^2", "P value"], &["a", "0.8", "0.02"], &["b", "0.7", "—"]]);
        rc.cards[0].notes = words(&["", "Area under the curve."]);
        let s = snap(&rc);
        let c = compact(&s);
        assert_eq!(c.notes.iter().map(|n| n.id).take(2).collect::<Vec<_>>(), [2, 3], "ids may skip");
        let moved = c.placements.iter().position(|p| matches!(p.destination, Destination::Note { .. })).unwrap();
        assert_eq!(c.placements[moved].destination, Destination::Note { note: 3, entry: 0 });
        let mut by_place = c.clone();
        by_place.placements[moved].destination = Destination::Note { note: 1, entry: 0 };
        assert!(codes(verify_sources(&s, &by_place)).contains("bad_destination"));
    }

    #[test]
    fn stacked_note_anchors_are_block_specific() {
        let mut rc = record(&[&["Model", "Set 1", "Set 2", "Set 3^1", "Set 4"], &["pretrained zorp network", "1", "2", "3", "4"]]);
        rc.cards[0].notes = words(&["Held out."]);
        rc.terms = vec![name("pretrained zorp network", "zorp net")];
        let s = snap(&rc);
        let c = all(&s).into_iter().find(|c| c.variant == Variant::Stacked).unwrap();
        assert_eq!(note(&c, "Held out.").anchors, [(1, 0, 1)], "the first measure of the second block");
        assert_eq!(note(&c, "Zorp net,").anchors, [(0, 1, 0), (1, 1, 0)], "row names stand in every block");
    }

    // ---- a model's proposal ----

    fn three() -> TableSnapshot {
        snap(&record(&[&["Model", "Sensitivity of wugs", "Specificity of wugs", "Recall of wugs"], &["External, model A", "1", "2", "3"], &["External, model B", "4", "5", "6"]]))
    }

    #[test]
    fn layout_proposal_cannot_create_a_number() {
        let s = three();
        // 95 stands in the card's interval method, which gives a heading no right to it
        for (short, definition, code) in [("Sens 95", "", "new_number"), ("Sens", "Sens, at 0.5 specificity.", "new_number"), ("\\textbf{Sens}", "", "markup"), ("Sens", "Sens $x$.", "markup")] {
            let bad = apply_proposal(&s, &TableProposal { headings: vec![label(1, short, definition)], ..Default::default() }).unwrap_err();
            assert!(bad.iter().any(|v| v.code == code), "{short} {definition}: {bad:?}");
        }
        let ok = apply_proposal(&s, &TableProposal { headings: vec![label(1, "Sens", "")], ..Default::default() }).unwrap();
        assert_eq!((ok.variant, ok.blocks[0][0][1].as_str()), (Variant::Model, "Sens"));
        assert_eq!(note(&ok, "Sens, sensitivity of wugs.").anchors, [(0, 0, 1)], "the full name stays with the reader");
        let ok = apply_proposal(&s, &TableProposal { headings: vec![label(1, "Sens", "The share found.")], ..Default::default() }).unwrap();
        note(&ok, "Sens, sensitivity of wugs. The share found.");
        for only_the_name in ["Sensitivity of wugs", "The sensitivity of wugs.", "Sens, sensitivity of wugs.", "Sens", "Sens stands for sensitivity of wugs"] {
            let ok = apply_proposal(&s, &TableProposal { headings: vec![label(1, "Sens", only_the_name)], ..Default::default() }).unwrap();
            assert_eq!(ok.notes.iter().filter(|n| n.anchors.contains(&(0, 0, 1))).map(|n| n.text.as_str()).collect::<Vec<_>>(), ["Sens, sensitivity of wugs."], "{only_the_name}");
        }
        let ok = apply_proposal(&s, &TableProposal { headings: vec![label(1, "Sens", "Sensitivity of wugs at the set point.")], ..Default::default() }).unwrap();
        assert_eq!(note(&ok, "Sensitivity of wugs at").anchors, [(0, 0, 1)]);
    }

    #[test]
    fn abbreviation_cannot_merge_distinct_measures() {
        let s = snap(&record(&[&["Model", "Positive predictive value", "PPV"], &["a", "0.8", "0.7"]]));
        assert_eq!(compact(&s).blocks[0][0], ["Model", "Positive predictive value", "PPV"]);
        let s = three();
        let merged = TableProposal { headings: vec![label(1, "Rate", ""), label(2, "Rate", "")], ..Default::default() };
        assert!(apply_proposal(&s, &merged).unwrap_err().iter().any(|v| v.code == "column_mismatch"));
        let rows = TableProposal { rows: vec![label(1, "Model", ""), label(2, "Model", "")], ..Default::default() };
        assert!(apply_proposal(&s, &rows).unwrap_err().iter().any(|v| v.code == "row_mismatch"));
        let two = snap(&record(&[&["Model", "AUROC"], &["Internal", ""], &["a", "1"], &["External", ""], &["b", "2"]]));
        let same = TableProposal { rows: vec![label(1, "Set", ""), label(3, "Set", "")], ..Default::default() };
        assert!(apply_proposal(&two, &same).unwrap_err().iter().any(|v| v.code == "row_mismatch"), "two groups under one name");
        let borrowed = TableProposal { headings: vec![label(1, "Recall of wugs", "")], ..Default::default() };
        assert!(apply_proposal(&s, &borrowed).is_err(), "another column's name");
    }

    #[test]
    fn proposal_indices_do_not_shift_after_moves() {
        let s = three();
        let p = TableProposal { headings: vec![label(3, "Recall", "")], move_columns: vec![1], blocks: vec![vec![2], vec![3]], ..Default::default() };
        let c = apply_proposal(&s, &p).unwrap();
        assert_eq!(c.blocks[0][0], ["Model", "Specificity of wugs"]);
        assert_eq!(c.blocks[1][0], ["Model", "Recall"], "index 3 is the third measure of the source");
        assert_eq!(note(&c, "Sensitivity of wugs").entries.iter().map(|e| e.value.as_str()).collect::<Vec<_>>(), ["1", "4"]);
        assert_eq!(note(&c, "Recall, recall of wugs.").anchors, [(1, 0, 1)]);
        for (moved, blocks, code) in [(vec![0], vec![], "bad_index"), (vec![1, 2, 3], vec![], "no_measure"), (vec![1], vec![vec![1, 2], vec![3]], "bad_blocks"), (vec![], vec![vec![2, 1], vec![3]], "bad_blocks")] {
            let bad = apply_proposal(&s, &TableProposal { move_columns: moved, blocks, ..Default::default() }).unwrap_err();
            assert!(bad.iter().any(|v| v.code == code), "{code}: {bad:?}");
        }
    }

    #[test]
    fn a_proposed_group_factors_out_only_words_the_rows_hold() {
        let s = three();
        let group = |label: &str, first_row, last_row| TableProposal { groups: vec![GroupChange { first_row, last_row, label: label.into() }], ..Default::default() };
        let c = apply_proposal(&s, &group("External", 1, 2)).unwrap();
        assert_eq!(c.blocks[0].iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["Model", "External", "Model A", "Model B"]);
        assert!(c.notes.iter().all(|n| !n.text.starts_with("Model A,")), "the group row says the dropped words");
        let mut named = group("External", 1, 2);
        named.rows = vec![label(1, "model A", ""), label(2, "model B", "")];
        assert_eq!(apply_proposal(&s, &named).unwrap().blocks[0][2][0], "model A");
        for bad in [group("Internal", 1, 2), group("Extern", 1, 2), group("model A", 1, 2), group("External", 1, 1), group("External", 0, 2), group("External", 2, 1)] {
            assert!(apply_proposal(&s, &bad).unwrap_err().iter().any(|v| v.code == "bad_group"), "{bad:?}");
        }
    }

    #[test]
    fn measure_words_shared_by_every_heading_move_to_a_note() {
        let findings = ["Zorp", "Blue wug", "Dax", "Small fep"];
        let rows = ["bank wug", "fen wug", "tor wug", "gim wug", "lut wug", "pim wug"];
        let shorts = ["Bank", "Fen", "Tor", "Gim", "Lut", "Pim"];
        let mut grid = vec![words(&["Model"])];
        grid[0].extend(findings.iter().map(|f| format!("{f} delta AUROC")));
        grid.extend(rows.iter().map(|r| words(&[r, "0.1 [0.0, 0.2]", "0.3 [0.2, 0.4]", "0.5 [0.4, 0.6]", "0.7 [0.6, 0.8]"])));
        let borrowed: Vec<Vec<&str>> = grid.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
        let mut rc = record(&borrowed.iter().map(Vec::as_slice).collect::<Vec<_>>());
        rc.terms = rows.iter().zip(shorts).map(|(full, short)| name(full, short)).collect();
        rc.cards[0].measure = Measure { name: "Mean AUROC difference".into(), interval: "95% CI, bootstrap".into(), delta: "each model minus the base model".into(), ..Default::default() };
        let s = snap(&rc);
        let c = compact(&s);
        assert_eq!(c.blocks[0][0], ["Model", "Zorp", "Blue wug", "Dax", "Small fep"]);
        let four = [(0, 0, 1), (0, 0, 2), (0, 0, 3), (0, 0, 4)];
        assert_eq!(note(&c, "Values are differences in AUROC.").anchors, four);
        assert_eq!(note(&c, "95% CI, bootstrap.").anchors, four);
        assert_eq!(c.notes.iter().filter(|n| matches!(n.anchors[..], [(0, _, 0)])).count(), 6, "{:?}", c.notes);
        // the seam is inside the measure words only: a word of the finding stays
        let s = snap(&two_heads(&["Red haze delta AUROC", "Soft haze delta AUROC"]));
        assert_eq!(compact(&s).blocks[0][0][1..], ["Red haze", "Soft haze"]);
        for heads in [["AUROC of zorps", "AUROC of wugs"], ["Zorp delta", "Wug delta"], ["delta AUROC", "Wug delta AUROC"], ["Zorp delta AUROC", "zorp delta AUROC"]] {
            let s = snap(&two_heads(&heads));
            assert_eq!(compact(&s).blocks[0][0][1..], heads, "a torn name, no measure named, nothing left, or two alike");
        }
    }

    #[test]
    fn differences_are_named_only_where_a_note_says_which_way() {
        let said = |delta: &str, own: &[&str]| {
            let mut rc = two_heads(&["Zorp delta AUROC", "Wug delta AUROC"]);
            rc.cards[0].measure.delta = delta.into();
            rc.cards[0].notes = words(own);
            note(&compact(&snap(&rc)), "Values are").text.clone()
        };
        assert_eq!(said("a minus b", &[]), "Values are differences in AUROC.");
        assert_eq!(said("a minus b", &["Each is A minus B."]), "Values are differences in AUROC.");
        for (delta, own) in [("", &[][..]), ("a minus b", &["Higher is better."]), ("a minus b", &["Differences are c minus d."])] {
            assert_eq!(said(delta, own), "Values are delta AUROC.", "{delta} {own:?}");
        }
    }

    #[test]
    fn a_general_note_has_no_anchor() {
        let mut rc = record(&[&["Model", "Set 1", "Set 2", "Set 3", "Set 4^1"], &["pretrained zorp network", "1", "2", "3", "4"]]);
        rc.cards[0].notes = words(&["Held out.", "Single seed."]);
        rc.terms = vec![name("pretrained zorp network", "zorp net")];
        let s = snap(&rc);
        let out = all(&s);
        assert!(out.iter().any(|c| c.blocks.len() > 1));
        for c in &out {
            assert!(note(c, "Single seed.").anchors.is_empty(), "no letter, printed once: {:?}", c.notes);
            assert_eq!(note(c, "Held out.").anchors.len(), 1);
            assert_eq!(note(c, "Zorp net,").anchors.len(), c.blocks.len());
            assert!(inspect(&s, c, 372.0).failures.is_empty());
        }
        // what a heading or a name points at must stand somewhere
        let mut c = out[0].clone();
        c.notes.iter_mut().for_each(|n| n.anchors.clear());
        assert_eq!(inspect(&s, &c, 372.0).failures.iter().filter(|v| v.code == "unanchored_note").count(), 2);
    }

    #[test]
    fn a_compact_that_reads_as_the_original_is_not_listed() {
        assert!(all(&marked()).iter().all(|c| c.variant != Variant::Compact), "the renderer sets the original tighter");
        assert_eq!(serde_json::from_str::<Variant>("\"compact\"").unwrap(), Variant::Compact);
    }

    fn two_heads(heads: &[&str; 2]) -> RecordCard {
        let mut rc = record(&[&["Model", heads[0], heads[1]], &["a", "0.8", "0.7"]]);
        rc.cards[0].measure.name = "Mean AUROC difference".into();
        rc
    }

    #[test]
    fn interval_sentence_joins_notes_that_do_not_say_how() {
        let said = |own: &str, interval: &str, value: &str| {
            let mut rc = record(&[&["m", "AUROC"], &["a", value]]);
            rc.cards[0].measure.interval = interval.into();
            rc.cards[0].measure.delta = "model A minus model B".into();
            rc.cards[0].notes = vec![own.into()];
            let notes = all(&snap(&rc)).remove(0).notes;
            notes.into_iter().map(|n| n.text).filter(|t| t != own).collect::<Vec<_>>()
        };
        let (value, how) = ("0.8 [0.7, 0.9]", "95% CI, bootstrap");
        let both = "95% CI, bootstrap. Differences are model A minus model B.";
        for own in ["Higher is better.", "Values are estimate [95% CI].", "P values are from a bootstrap test."] {
            assert_eq!(said(own, how, value), [both], "{own}");
        }
        for own in ["95% CI from 1,000 bootstrap resamples.", "Intervals are 95% BCa intervals."] {
            assert!(said(own, how, value).is_empty(), "{own}");
        }
        // the method is not said twice; the level the note leaves out still is
        assert_eq!(said("CIs were computed over wugs.", how, value), ["95% CI in parentheses."]);
        assert!(said("Values are estimate [95% CI].", "95% CI", value).is_empty(), "the card names no more than the level");
        assert_eq!(said("Differences are model A minus model B.", how, value), ["95% CI, bootstrap."]);
        assert!(said("Higher is better.", "", value).is_empty(), "no method to add");
        let plain = "95% CI for mean bias; point estimates only for limits";
        assert!(said(&format!("{plain}."), plain, value).is_empty(), "the card's own note already is that phrase");
        for interval in [how, "Point estimates only, no interval was computed."] {
            assert!(said("Higher is better.", interval, "0.8").is_empty(), "no interval printed, no sentence on intervals");
        }
    }

    #[test]
    fn moved_measures_counts_measures_that_left_the_body() {
        let s = snap(&record(&[
            &["Model", "AUROC", "P value", "Frozen threshold (a.u.)", "Recall"],
            &["a", "0.8", "0.02", "0.1", "0.6"],
            &["b", "0.7", "—", "0.2", "0.5"],
        ]));
        let out = all(&s);
        assert_eq!(moved_measures(&s, &out[0]), 0);
        let c = compact(&s);
        assert_eq!(c.blocks[0][0], ["Model", "AUROC", "Recall"]);
        assert_eq!(moved_measures(&s, &c), 1, "the half empty measure; the threshold is a setting");
        for c in &out {
            assert_eq!(moved_measures(&s, c), usize::from(!c.blocks.iter().any(|b| b[0].iter().any(|h| h == "P value"))), "{:?}", c.variant);
        }
    }

    // ---- long names, names at their rows ----

    fn shortened(grid: &[&[&str]]) -> (TableSnapshot, Candidate) {
        let s = snap(&record(grid));
        let c = compact(&s);
        assert!(inspect(&s, &c, 372.0).failures.is_empty(), "{:?}", inspect(&s, &c, 372.0).failures);
        (s, c)
    }

    fn headings(c: &Candidate) -> &[String] {
        &c.blocks[0][0][1..]
    }

    fn row_names(c: &Candidate) -> Vec<&str> {
        c.blocks[0].iter().skip(1).map(|r| r[0].as_str()).collect()
    }

    #[test]
    fn long_names_are_shortened_by_the_program_first() {
        let v = ["0.8", "0.7", "0.6", "0.5", "0.4", "0.3"];
        let line = |label: &'static str| std::iter::once(label).chain(v).collect::<Vec<_>>();
        let head = vec!["Setting", "Main AUROC", "Blue wug AUROC", "Red fep AUROC", "Zorp hit FROC", "Tail-average main AUROC", "Tail-average zorp hit FROC"];
        let rows = [line("Glorp-Net without wug maps"), line("Glorp-Net with wug maps"), line("Difference, with minus without wug maps"), line("DaxNet baseline")];
        let grid: Vec<&[&str]> = std::iter::once(&head).chain(&rows).map(Vec::as_slice).collect();
        let (s, c) = shortened(&grid);
        assert_eq!(headings(&c), ["Main", "Blue wug", "Red fep", "Zorp hit", "Tail-average main", "Tail-average zorp hit"]);
        assert_eq!(row_names(&c), ["Without wug maps", "With wug maps", "Difference", "DaxNet baseline"]);
        assert_eq!(note(&c, "Values are AUROC.").anchors, [(0, 0, 1), (0, 0, 2), (0, 0, 3), (0, 0, 5)]);
        assert_eq!(note(&c, "Values are FROC.").anchors, [(0, 0, 4), (0, 0, 6)]);
        for (row, full) in [(1, "Glorp-Net without wug maps."), (2, "Glorp-Net with wug maps."), (3, "Difference, with minus without wug maps.")] {
            assert_eq!(note(&c, full).anchors, [(0, row, 0)]);
        }
        assert_eq!(c.notes.len(), 5, "{:?}", c.notes);
        // the blocks of a stacked one carry the same, and no measure leaves the body
        for c in all(&s).iter().filter(|c| c.variant == Variant::Stacked) {
            assert_eq!(moved_measures(&s, c), 0);
            assert_eq!(note(c, "Difference, with minus").anchors.len(), c.blocks.len());
        }
    }

    #[test]
    fn a_name_is_kept_where_shortening_would_lose_what_tells_it_apart() {
        // two difference rows, one backbone without its pair, and a measure only one heading names
        let grid: [&[&str]; 4] = [
            &["Setting", "Mean yield of the blue wugs", "Zorp AUROC"],
            &["Difference, small minus large wug maps", "0.1", "0.2"],
            &["Difference, old minus new wug maps", "0.1", "0.2"],
            &["Glorp-Net without any wug maps", "0.1", "0.2"],
        ];
        let (_, c) = shortened(&grid);
        assert_eq!(headings(&c), &grid[0][1..]);
        assert_eq!(row_names(&c), [grid[1][0], grid[2][0], grid[3][0]]);
        // under its own group each difference reads alone
        let (_, c) = shortened(&[&["Setting", "AUROC"], &["Internal", ""], &["Difference, with minus without maps", "0.1"], &["External", ""], &["Difference, with minus without maps", "0.2"]]);
        assert_eq!(row_names(&c), ["Internal", "Difference", "External", "Difference"]);
        assert_eq!(note(&c, "Difference, with minus").anchors, [(0, 2, 0), (0, 4, 0)]);
        // two backbones with a pair each: `With maps` would not say which
        let grid: [&[&str]; 5] = [&["Setting", "AUROC"], &["Glorp-Net without any wug maps", "1"], &["Glorp-Net with any wug maps", "2"], &["Daxolotl-Net without the fep maps", "3"], &["Daxolotl-Net with the fep maps", "4"]];
        let (_, c) = shortened(&grid);
        assert_eq!(row_names(&c), [grid[1][0], grid[2][0], grid[3][0], grid[4][0]]);
        // `Red wug` beside `Red wug AUROC` would not say what it is
        let head = ["Red wug AUROC", "Red wug delta AUROC", "Blue fep delta AUROC", "Count"];
        let (_, c) = shortened(&[&["Setting", head[0], head[1], head[2], head[3]], &["a", "1", "2", "3", "4"]]);
        assert_eq!(headings(&c), head);
        // names that would read alike keep the measure that parts them
        let (_, c) = shortened(&[&["Setting", "Blue wug eyes AUROC", "Blue wug eyes FROC"], &["a", "0.1", "0.2"]]);
        assert_eq!(headings(&c), ["Blue wug eyes AUROC", "Blue wug eyes FROC"]);
    }

    #[test]
    fn a_difference_row_takes_no_letter_where_the_table_already_says_it() {
        let card = |rows: &[&[&str]], delta: &str, own: &[&str]| {
            let mut rc = record(rows);
            rc.cards[0].measure.delta = delta.into();
            rc.cards[0].notes = words(own);
            compact(&snap(&rc))
        };
        let texts = |c: &Candidate| c.notes.iter().map(|n| n.text.clone()).collect::<Vec<_>>();
        let phrase = "Difference, with minus without wug maps";
        let one: &[&[&str]] = &[&["Setting", "AUROC"], &["Glorp-Net with wug maps", "0.8"], &[phrase, "0.1"]];
        let delta = "Glorp-Net with wug maps minus Glorp-Net without wug maps";
        // the sentence under the table says which is taken from which
        let c = card(one, delta, &[]);
        assert_eq!((c.blocks[0][2][0].as_str(), texts(&c)), ("Difference", vec![format!("Differences are {delta}.")]));
        // so does the author's own note
        let own = "Each is Glorp-Net with wug maps minus it without wug maps.";
        assert_eq!(texts(&card(one, "", &[own])), [own]);
        // said by no note: the row keeps its own, with the compared names of the card where it has them
        let c = card(one, delta, &["Higher is better."]);
        assert_eq!(note(&c, &format!("Difference, {delta}.")).anchors, [(0, 2, 0)]);
        // the other way round is another subtraction, and the card's words for it are not this row's
        let turned = "Glorp-Net without wug maps minus Glorp-Net with wug maps";
        let c = card(one, turned, &[]);
        assert_eq!(note(&c, &format!("{phrase}.")).anchors, [(0, 2, 0)]);
        // several difference rows: each keeps its own
        let c = card(&[&["Setting", "AUROC"], &["Internal", ""], &[phrase, "0.1"], &["External", ""], &[phrase, "0.2"]], delta, &[]);
        assert_eq!(note(&c, &format!("Difference, {delta}.")).anchors, [(0, 2, 0), (0, 4, 0)]);
        let back = "Difference, without minus with wug maps";
        let c = card(&[&["Setting", "AUROC"], &["Internal", ""], &[phrase, "0.1"], &["External", ""], &[back, "0.2"]], delta, &[]);
        assert_eq!((note(&c, &format!("Difference, {delta}.")).anchors.clone(), note(&c, &format!("{back}.")).anchors.clone()), (vec![(0, 2, 0)], vec![(0, 4, 0)]));
    }

    #[test]
    fn a_difference_in_a_measure_is_not_told_as_the_measure() {
        let (_, c) = shortened(&[&["Setting", "Zorp AUROC", "Blue wug delta AUROC", "Red fep delta AUROC", "Count"], &["a", "0.8", "0.1", "0.2", "9"]]);
        assert_eq!(headings(&c), ["Zorp AUROC", "Blue wug", "Red fep", "Count"]);
        assert_eq!(note(&c, "Values are delta AUROC.").anchors, [(0, 0, 2), (0, 0, 3)]);
        assert!(c.notes.iter().all(|n| n.text != "Values are AUROC."), "{:?}", c.notes);
    }

    #[test]
    fn a_shared_hyphenated_modifier_goes_to_a_note_at_its_headings() {
        let (_, c) = shortened(&[&["Setting", "Held-out blue wug yield", "Held-out red zorp yield", "Count"], &["a", "1", "2", "3"]]);
        assert_eq!(headings(&c), ["Blue wug yield", "Red zorp yield", "Count"]);
        assert_eq!(note(&c, "Held-out values.").anchors, [(0, 0, 1), (0, 0, 2)]);
        // two words that only start alike are one name each; a name another column has is taken
        for head in [["Blue moon wug yield total", "Blue moon zorp yield total", "Count"], ["Held-out blue wug yield", "Held-out red zorp yield", "Blue wug yield"]] {
            let (_, c) = shortened(&[&["Setting", head[0], head[1], head[2]], &["a", "1", "2", "3"]]);
            assert_eq!(headings(&c), head);
        }
    }

    #[test]
    fn row_definitions_follow_their_rows() {
        let mut rc = record(&[
            &["Model", "Set 1", "Set 2", "Set 3", "Set 4"],
            &["Pretrained zorp network, blue", "1", "2", "3", "4"],
            &["Pretrained zorp network, red", "1", "2", "3", "4"],
            &["Plain fep network, blue", "1", "2", "3", "4"],
            &["Plain fep network, red", "1", "2", "3", "4"],
        ]);
        rc.terms = vec![name("pretrained zorp network", "zorp net"), name("plain fep network", "fep net")];
        let s = snap(&rc);
        for c in all(&s) {
            assert_eq!(c.blocks[0][1][0], "Zorp net");
            // the program's groups: the name of a group is explained at its row, not at every row below
            let each = |row: usize| (0..c.blocks.len()).map(|b| (b, row, 0)).collect::<Vec<_>>();
            assert_eq!(note(&c, "Zorp net,").anchors, each(1), "{:?}", c.variant);
            assert_eq!(note(&c, "Fep net,").anchors, each(4));
        }
    }

    #[test]
    fn redundant_definitions_do_not_consume_letters() {
        let mut rc = record(&[&["Model", "AUROC"], &["the bank wug", "1"], &["set of tests", "2"], &["fine-tuned wug net", "3"], &["ratio of wug to zorp", "4"]]);
        rc.terms = vec![name("the bank wug", "Bank wug"), name("set of tests", "test set"), name("fine-tuned wug net", "wug net"), name("ratio of wug to zorp", "zorp to wug ratio")];
        rc.cards[0].notes = words(&["Bank wug, the bank wug."]);
        let s = snap(&rc);
        for c in all(&s) {
            let texts: Vec<&str> = c.notes.iter().map(|n| n.text.as_str()).collect();
            assert_eq!(texts, ["Bank wug, the bank wug.", "Fine-tuned wug net.", "Zorp to wug ratio, ratio of wug to zorp."], "the author's own note stays");
            assert_eq!(c.notes.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 2, 3]);
        }
    }

    // ---- amend7 and amend8 ----

    fn triggered_codes(s: &TableSnapshot, c: &Candidate) -> BTreeSet<String> {
        inspect(s, c, 372.0).triggers.into_iter().map(|v| v.code).collect()
    }

    #[test]
    fn stacked_candidates_exist_before_sparse_removal() {
        let s = snap(&record(&[&["Model", "AUROC", "Dice", "Seconds"], &["a", "0.8", "0.7", "3"], &["b", "0.7", "0.6", "—"], &["c", "0.6", "0.5", "—"], &["d", "0.5", "0.4", "—"]]));
        let whole = all(&s).into_iter().any(|c| c.variant == Variant::Stacked && c.blocks.iter().any(|b| b[0].iter().any(|h| h == "Seconds")));
        assert!(whole, "a cut with every value in the body is offered");
    }

    #[test]
    fn reference_row_blanks_do_not_demote_contrasts() {
        let s = snap(&record(&[&["Model", "AUROC", "Delta AUROC", "Subset delta AUROC"], &["reference", "0.8", "—", "—"], &["a", "0.7", "-0.1", "-0.2"]]));
        for c in all(&s) {
            assert!(c.notes.iter().all(|n| n.entries.is_empty()), "{:?}", c.notes);
        }
    }

    #[test]
    fn claim_contrasts_cannot_be_moved_by_model() {
        let s = snap(&record(&[&["Model", "AUROC", "Delta AUROC", "Seconds"], &["a", "0.8", "—", "3"], &["b", "0.7", "-0.1", "4"]]));
        for column in [1, 2] {
            let bad = apply_proposal(&s, &TableProposal { move_columns: vec![column], ..Default::default() }).expect_err("kept in the body");
            assert_eq!(bad[0].code, "protected_column");
        }
        assert!(apply_proposal(&s, &TableProposal { move_columns: vec![3], ..Default::default() }).is_ok());
    }

    fn bounded() -> TableSnapshot {
        snap(&record(&[&["Method", "AUROC", "95% CI Low", "95% CI High"], &["a", "0.91", "0.88", "0.93"], &["b", "-0.2", "-0.4", "0.1"]]))
    }

    #[test]
    fn joins_estimate_and_matching_ci_bounds() {
        for c in all(&bounded()) {
            assert_eq!(c.blocks[0][0], ["Method", "AUROC"]);
            assert_eq!([&c.blocks[0][1][1], &c.blocks[0][2][1]], ["0.91 (0.88–0.93)", "−0.2 (−0.4 to 0.1)"]);
        }
    }

    #[test]
    fn joined_interval_preserves_three_source_roles() {
        let s = bounded();
        let mut c = all(&s).remove(0);
        assert_eq!(c.placements.len(), 6);
        assert!(c.placements[..3].iter().all(|p| p.destination == c.placements[0].destination));
        c.blocks[0][1][1] = "0.91 (0.93–0.88)".into();
        assert!(codes(verify_sources(&s, &c)).contains("value_mismatch"));
    }

    #[test]
    fn missing_ci_pair_keeps_point_estimate() {
        let s = snap(&record(&[&["Method", "AUROC", "95% CI Low", "95% CI High"], &["a", "0.91", "0.88", "0.93"], &["b", "0.8", "—", "—"]]));
        let c = compact(&s);
        assert_eq!(c.blocks[0][2], ["b", "0.8"]);
    }

    #[test]
    fn partial_interval_is_never_silently_joined() {
        for grid in [
            [&["Method", "AUROC", "95% CI Low", "95% CI High"], &["a", "0.91", "0.88", "—"]],
            [&["Method", "AUROC", "95% CI Low", "90% CI High"], &["a", "0.91", "0.88", "0.93"]],
        ] {
            let grid: Vec<&[&str]> = grid.iter().map(|r| &r[..]).collect();
            let s = snap(&record(&grid));
            let c = all(&s).remove(0);
            assert_eq!(c.blocks[0][0].len(), 4, "{:?}", c.blocks);
            assert!(triggered_codes(&s, &c).contains("unjoined_interval"));
        }
    }

    #[test]
    fn agreement_limits_are_not_confidence_bounds() {
        let s = snap(&record(&[&["Method", "Bias", "95% CI Low", "95% CI High", "Lower LoA", "Upper LoA"], &["a", "0.1", "0.0", "0.2", "-1.0", "1.2"]]));
        assert_eq!(all(&s)[0].blocks[0][0], ["Method", "Bias", "Lower LoA", "Upper LoA"]);
    }

    #[test]
    fn inferential_threshold_is_not_operating_setting() {
        let s = snap(&record(&[&["Finding", "AUROC", "Holm threshold"], &["a", "0.8", "0.01"], &["b", "0.7", "0.02"]]));
        for c in all(&s) {
            assert!(c.notes.iter().all(|n| n.entries.is_empty()), "{:?}", c.notes);
        }
    }

    #[test]
    fn paired_test_and_adjustment_stay_together() {
        let head: &[&str] = &["Finding", "AUROC", "DeLong p value", "Holm threshold"];
        let s = snap(&record(&[head, &["a", "0.8", "0.01", "0.02"], &["b", "0.7", "0.03", "0.05"], &["c", "0.6", "—", "—"]]));
        for c in all(&s) {
            assert!(c.notes.iter().all(|n| n.entries.is_empty()), "main inference stays: {:?}", c.notes);
        }
        // the test of a comparison column is the main inference, however many rows it leaves blank
        let compared = snap(&record(&[&["Finding", "AUROC difference", "DeLong p value", "Holm threshold"], &["a", "0.1", "0.01", "0.02"], &["b", "0.2", "—", "—"], &["c", "0.3", "—", "—"]]));
        assert!(all(&compared).iter().all(|c| c.notes.iter().all(|n| n.entries.is_empty())));
        let s = snap(&record(&[head, &["a", "0.8", "0.01", "0.02"], &["b", "0.7", "—", "—"], &["c", "0.6", "—", "—"]]));
        let c = compact(&s);
        let moved = note(&c, "DeLong p value");
        let got: Vec<(&str, &str)> = moved.entries.iter().take(4).map(|e| (e.row.as_str(), e.column.as_str())).collect();
        assert_eq!(got, [("a", "DeLong p value"), ("a", "Holm threshold"), ("b", "DeLong p value"), ("b", "Holm threshold")]);
    }

    #[test]
    fn derived_measure_without_definition_is_flagged() {
        let mut rc = record(&[&["Model", "Co-primary"], &["a", "0.8"]]);
        rc.cards[0].notes = words(&["Values are AUROC."]);
        for (note, flagged) in [("Values are AUROC.", true), ("Co-primary, the mean of two AUROCs.", false)] {
            rc.cards[0].notes = words(&[note]);
            let s = snap(&rc);
            assert_eq!(triggered_codes(&s, &all(&s)[0]).contains("missing_measure_definition"), flagged, "{note}");
        }
    }

    #[test]
    fn planning_text_cannot_supply_unconfirmed_formula() {
        let mut rc = record(&[&["Model", "Tail-average"], &["a", "0.8"]]);
        rc.cards[0].claim = "尾段兩個數的平均".into();
        let s = snap(&rc);
        for c in all(&s) {
            assert!(c.notes.iter().all(|n| n.text.is_ascii()), "{:?}", c.notes);
            assert!(triggered_codes(&s, &c).contains("missing_measure_definition"));
        }
    }

    fn defined_row(full: &str, short: &str) -> Vec<String> {
        let mut rc = record(&[&["Model", "AUROC"], &[full, "0.8"]]);
        rc.terms = vec![name(full, short)];
        compact(&snap(&rc)).notes.iter().filter(|n| !n.text.contains("CI")).map(|n| n.text.clone()).collect()
    }

    #[test]
    fn definition_keeps_confirmation_source() {
        assert_eq!(defined_row("wugitis confirmed in the zorp registry", "Wugitis"), ["Confirmed in the zorp registry."]);
    }

    #[test]
    fn definition_keeps_training_state() {
        assert_eq!(defined_row("fine-tuned wug net", "wug net"), ["Fine-tuned wug net."]);
    }

    #[test]
    fn redundant_name_prefix_is_removed() {
        assert_eq!(defined_row("frozen wug net", "wug net"), ["Frozen wug net."]);
        // not certain: the definition stays as it was
        assert_eq!(defined_row("wug net of the zorp group", "wug net"), ["Wug net, wug net of the zorp group."]);
    }

    #[test]
    fn notes_are_smaller_than_body() {
        for (body, note) in [(8.03, 7.0), (9.0, 8.0), (10.0, 9.0), (8.0, 7.0)] {
            assert_eq!(resolved(TableTypeRules::default(), Some(body), None).unwrap().note.preferred_pt, note, "body {body}");
        }
    }

    #[test]
    fn class_equal_sizes_do_not_force_equal_notes() {
        assert_eq!(resolved(TableTypeRules::default(), Some(8.03), Some(8.03)).unwrap().note.preferred_pt, 7.0);
    }

    #[test]
    fn explicit_journal_equality_is_respected() {
        let rules = TableTypeRules { body_preferred_pt: Some(8.0), note_preferred_pt: Some(8.0), ..Default::default() };
        let policy = resolved(rules, None, None).unwrap();
        assert_eq!(policy.note.preferred_pt, 8.0);
        let s = snapshot(&record(&[&["Model", "AUROC"], &["a", "0.8"]]), "tab:t", TableLimits::default(), policy).unwrap();
        assert!(triggered_codes(&s, &all(&s)[0]).contains("journal_requires_equal_note_size"));
    }

    fn card_noted(notes: &[&str]) -> TableSnapshot {
        let mut rc = record(&[&["Model", "AUROC"], &["a", "0.8"]]);
        rc.cards[0].notes = words(notes);
        snap(&rc)
    }

    #[test]
    fn note_budget_counts_general_notes() {
        let s = card_noted(&["One.", "Two.", "Three.", "Four."]);
        let c = all(&s).remove(0);
        assert!(c.notes.iter().any(|n| n.anchors.is_empty()));
        assert!(triggered_codes(&s, &c).contains("note_budget_exceeded"));
        assert!(inspect(&s, &c, 372.0).failures.is_empty(), "nothing is dropped to meet it");
    }

    #[test]
    fn long_combined_note_still_exceeds_budget() {
        let long = "Synthetic wording about the zorp measure. ".repeat(14);
        let s = card_noted(&[long.trim()]);
        assert!(triggered_codes(&s, &all(&s)[0]).contains("note_budget_exceeded"));
    }

    #[test]
    fn units_direction_and_posthoc_stay_local() {
        let s = card_noted(&["Bias, kg.", "Differences are zorp minus wug.", "Single training seed; a post hoc analysis."]);
        let c = all(&s).remove(0);
        let kinds: Vec<NoteKind> = classify_notes(&c).into_iter().map(|k| k.1).collect();
        for kind in [NoteKind::Unit, NoteKind::Direction, NoteKind::Design] {
            assert!(kinds.contains(&kind) && !kind.may_leave(), "{kinds:?}");
        }
        assert!(note_facts(&s, &c).iter().all(|f| !f.full_text.contains("seed") && !f.full_text.contains("minus")));
    }

    fn thresholds() -> (TableSnapshot, Candidate, NoteFact) {
        let s = snap(&record(&[&["Finding", "AUROC", "p value"], &["Wugitis", "0.8", "0.11"], &["Zorpitis", "0.7", "0.12"]]));
        let c = apply_proposal(&s, &TableProposal { move_columns: vec![2], ..Default::default() }).expect("a test's values may move");
        let fact = note_facts(&s, &c).into_iter().find(|f| f.kind == NoteKind::Inference).expect("the moved p values");
        (s, c, fact)
    }

    const SAID: &str = "The p value was 0.11 for wugitis and 0.12 for zorpitis.";

    #[test]
    fn note_removed_only_after_exact_coverage() {
        let (s, c, fact) = thresholds();
        assert_eq!((fact.target_section.as_str(), fact.target_para.as_str()), ("results", "results"));
        for near in ["We fixed the p value for wugitis and zorpitis.", "The p value was 0.11 for wugitis."] {
            assert_eq!(verify_note_coverage(&fact, "p1", near), None, "{near}");
        }
        assert_eq!(without_covered_notes(&s, &c, &[]), c);
        let proof = verify_note_coverage(&fact, "p1", SAID).expect("every value paired");
        let out = without_covered_notes(&s, &c, std::slice::from_ref(&proof));
        assert!(out.notes.iter().all(|n| n.entries.is_empty()), "{:?}", out.notes);
        assert!(out.notes.iter().all(|n| !n.text.starts_with("p value")), "{:?}", out.notes);
        assert_eq!(verify_sources_with(&s, &out, std::slice::from_ref(&fact), std::slice::from_ref(&proof)), Ok(()));
        assert!(codes(verify_sources(&s, &out)).contains("unproven_text"));
        assert!(inspect_with(&s, &out, 372.0, std::slice::from_ref(&fact), std::slice::from_ref(&proof)).failures.is_empty());
    }

    #[test]
    fn same_number_wrong_condition_is_not_coverage() {
        let (_, _, fact) = thresholds();
        assert_eq!(verify_note_coverage(&fact, "p1", "The p value was 0.12 for wugitis and 0.11 for zorpitis."), None);
        assert_eq!(verify_note_coverage(&fact, "p1", "The AUROC was 0.11 for wugitis and 0.12 for zorpitis."), None);
        assert!(verify_note_coverage(&fact, "p1", "p values were as follows, wugitis 0.11, zorpitis 0.12.").is_some());
    }

    #[test]
    fn editing_paragraph_restores_note() {
        let (s, c, fact) = thresholds();
        let proof = verify_note_coverage(&fact, "p1", SAID).unwrap();
        let edited = SAID.replace("0.12", "0.223");
        assert!(proof.holds(SAID) && !proof.holds(&edited));
        assert_eq!(verify_note_coverage(&fact, "p1", &edited), None);
        assert_eq!(without_covered_notes(&s, &c, &[]), c);
    }

    #[test]
    fn shared_fact_is_written_once() {
        let (_, _, fact) = thresholds();
        let other = NoteFact { table_labels: vec!["tab:u".into()], ..fact.clone() };
        let merged = merge_facts(vec![fact, other]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].table_labels, ["tab:t", "tab:u"]);
    }

    // ---- second review ----

    fn spoken(grid: &[&[&str]], interval: &str, notes: &[&str]) -> TableSnapshot {
        let mut rc = record(grid);
        rc.cards[0].measure.interval = interval.into();
        rc.cards[0].notes = words(notes);
        snap(&rc)
    }

    /// The notes of `c` that stand at column `column` of its first block, or at the whole table.
    fn said_at(c: &Candidate, column: usize) -> String {
        c.notes.iter().filter(|n| n.anchors.is_empty() || n.anchors.contains(&(0, 0, column))).map(|n| n.text.clone()).collect::<Vec<_>>().join(" ")
    }

    const MIXED: [&[&str]; 2] = [&["Model", "AUROC", "95% CI low", "95% CI high", "Difference", "90% CI low", "90% CI high"], &["a", "0.91", "0.88", "0.93", "0.02", "0.01", "0.03"]];

    #[test]
    fn each_confidence_level_keeps_its_own() {
        let s = spoken(&MIXED, "95% CI, bootstrap", &[]);
        for c in all(&s).into_iter().filter(|c| c.variant != Variant::Stacked) {
            assert_eq!(c.blocks[0][0], ["Model", "AUROC", "Difference", "90% CI low", "90% CI high"]);
            assert!(said_at(&c, 1).contains("95%"));
            assert!((2..5).all(|i| !said_at(&c, i).contains("95%")), "{:?}", c.notes);
            assert!(triggered_codes(&s, &c).contains("unjoined_interval"));
        }
        let s = spoken(&MIXED, "patient bootstrap", &[]);
        let c = all(&s).remove(0);
        assert_eq!(c.blocks[0][0], ["Model", "AUROC", "Difference"]);
        assert!(said_at(&c, 1).contains("95% CI") && !said_at(&c, 1).contains("90%"), "{:?}", c.notes);
        assert!(said_at(&c, 2).contains("90% CI") && !said_at(&c, 2).contains("95%"), "{:?}", c.notes);
    }

    #[test]
    fn a_macro_heading_is_no_credible_interval() {
        let s = spoken(&[&["Model", "Macro AUROC", "Macro AUROC 95% CI low", "Macro AUROC 95% CI high"], &["a", "0.91", "0.88", "0.93"]], "", &[]);
        let c = all(&s).remove(0);
        assert!(said_at(&c, 1).contains("95% CI") && !said_at(&c, 1).contains("CrI"), "{:?}", c.notes);
    }

    #[test]
    fn bounds_without_a_name_join_only_their_owner() {
        let s = spoken(&[&["Model", "AUROC", "Cases", "95% CI low", "95% CI high"], &["a", "0.91", "312", "0.88", "0.93"]], "95% CI", &[]);
        assert_eq!(all(&s)[0].blocks[0][1], ["a", "0.91 (0.88–0.93)", "312"]);
        for grid in [
            [&["Model", "AUROC", "AUPRC", "95% CI low", "95% CI high"], &["a", "0.91", "0.90", "0.88", "0.93"]],
            [&["Model", "Seconds", "Cases", "95% CI low", "95% CI high"], &["a", "4.1", "312", "0.88", "0.93"]],
        ] {
            let s = spoken(&grid.iter().map(|r| &r[..]).collect::<Vec<_>>(), "95% CI", &[]);
            let c = all(&s).remove(0);
            assert_eq!(c.blocks[0][0].len(), 5, "{:?}", c.blocks);
            assert!(triggered_codes(&s, &c).contains("unjoined_interval"));
        }
    }

    #[test]
    fn the_level_is_printed_whatever_else_says_the_method() {
        let grid: [&[&str]; 2] = [&["Model", "AUROC", "95% CI low^1", "95% CI high^1"], &["a", "0.91", "0.88", "0.93"]];
        let bare: [&[&str]; 2] = [&["Model", "AUROC", "95% CI low", "95% CI high"], &["a", "0.91", "0.88", "0.93"]];
        for (what, s) in [
            ("card note on the bounds", spoken(&grid, "", &["Patient bootstrap."])),
            ("interval words without a level", spoken(&bare, "patient bootstrap", &[])),
            ("own note that names the method", spoken(&[&["Model", "AUROC", "CI low", "CI high"], &["a", "0.91", "0.88", "0.93"]], "95% CI, bootstrap", &["Patient bootstrap intervals."])),
        ] {
            for c in all(&s) {
                assert!(said_at(&c, 1).contains("95%"), "{what}: {:?}", c.notes);
            }
        }
        let s = spoken(&bare, "", &[]);
        let proposal = TableProposal { headings: vec![label(1, "Area", "Area under the curve.")], ..Default::default() };
        let c = apply_proposal(&s, &proposal).unwrap();
        assert!(said_at(&c, 1).contains("95% CI"), "{:?}", c.notes);
    }

    #[test]
    fn an_interval_note_with_no_level_stays() {
        let grid: [&[&str]; 2] = [&["Model", "AUROC"], &["a", "0.91 [0.88, 0.93]"]];
        let handed = |note: &str| {
            let s = spoken(&grid, "", &[note]);
            let c = all(&s).remove(0);
            note_facts(&s, &c).into_iter().find(|f| f.kind == NoteKind::Interval).map(|f| f.short_text)
        };
        assert_eq!(handed("Patient-level bootstrap intervals."), None);
        assert_eq!(handed("Patient-level bootstrap 95% and 90% intervals."), None);
        assert_eq!(handed("Patient-level bootstrap 95% intervals."), Some("95% intervals.".into()));
        assert_eq!(handed("A 95 percent credible interval from posterior samples."), Some("95% CrI.".into()));
        assert_eq!(handed("Patient-level bootstrap 95% CI. Dashes mark cells not evaluated."), Some("95% CI. Dashes mark cells not evaluated.".into()));
        assert_eq!(handed("Patient-level bootstrap 95% CI in percentage points."), None);
    }

    #[test]
    fn another_condition_or_a_negation_is_no_proof() {
        let (_, _, fact) = thresholds();
        let rest = "0.11 for wugitis and 0.12 for zorpitis.";
        for wrong in [
            format!("On the external test set, the p value was {rest}"),
            format!("The p value of the Blicket model was {rest}"),
            format!("The p value was not {rest}"),
            format!("The p value was never {rest}"),
            format!("The AUROC at the p value was {rest}"),
            format!("The frozen threshold was {rest}"),
        ] {
            assert_eq!(verify_note_coverage(&fact, "p1", &wrong), None, "{wrong}");
        }
        assert!(verify_note_coverage(&fact, "p1", &format!("The p value of the zorp models was {rest}")).is_some(), "the caption's own words");
        let mut rc = record(&[&["Model", "AUROC"], &["net of wugs made for zorps", "0.8"]]);
        rc.terms = vec![name("net of wugs made for zorps", "wug net")];
        let s = snap(&rc);
        let fact = note_facts(&s, &compact(&s)).into_iter().find(|f| f.kind == NoteKind::Name).expect("a model's full name");
        let full = fact.full_text.trim_end_matches('.').split_once(", ").map(|(a, b)| (a.to_lowercase(), b.to_string())).unwrap();
        assert!(verify_note_coverage(&fact, "p1", &fact.full_text).is_some());
        assert!(verify_note_coverage(&fact, "p1", &format!("The {} was a {}.", full.0, full.1)).is_some());
        assert_eq!(verify_note_coverage(&fact, "p1", &format!("It is not the case that we used a {} ({}).", full.1, full.0)), None);
    }

    #[test]
    fn only_a_printed_name_makes_a_note_a_name() {
        let s = spoken(&[&["Model", "BMI"], &["wug net", "24"]], "", &["Mean, standard deviation in parentheses.", "BMI, kg/m2.", "Wugs, counted by two readers.", "wug net, a net trained on wugs."]);
        let c = all(&s).remove(0);
        let kinds: Vec<bool> = classify_notes(&c).into_iter().map(|k| k.1 == NoteKind::Name).collect();
        assert_eq!(kinds, [false, false, false, true], "{:?}", c.notes);
    }

    #[test]
    fn only_printed_text_defines_a_derived_measure() {
        let mut rc = record(&[&["Model", "Co-primary"], &["a", "0.8"]]);
        rc.cards[0].measure.meaning = "co-primary mean of two AUROCs".into();
        rc.cards[0].notes = words(&["Co-primary values are shown."]);
        let s = snap(&rc);
        assert!(triggered_codes(&s, &all(&s)[0]).contains("missing_measure_definition"));
    }

    #[test]
    fn a_word_that_only_looks_like_the_part_is_left_alone() {
        assert!(!is_inferential("Plasma p-tau217") && is_inferential("p value") && is_inferential("Adjusted p"));
        assert_eq!(defined_row("gait speed in the zorp walk", "Gait"), ["Gait, gait speed in the zorp walk."]);
    }

    // ---- amend9 ----

    #[test]
    fn empty_block_rows_omit_no_observation() {
        let grid: [&[&str]; 5] = [&["Finding", "AUROC", "Dice", "Seconds", "Views"], &["a", "0.8", "0.7", "3", "2"], &["b", "0.7", "0.6", "4", "1"], &["c", "0.6", "0.5", "—", "—"], &["d", "0.5", "0.4", "—", "—"]];
        let s = snap(&record(&grid));
        let cut = all(&s).into_iter().find(|c| c.variant == Variant::Stacked && c.blocks.len() == 2 && c.blocks[1][0].contains(&"Seconds".to_string())).expect("a cut");
        assert_eq!(cut.blocks[0].len(), 5);
        assert_eq!(cut.blocks[1].iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["Finding", "a", "b"], "two rows of dashes say nothing twice");
        // an observation may never be the one left out
        let mut lost = cut.clone();
        lost.placements.retain(|p| !p.source.starts_with("tab:t#r2c3="));
        assert!(codes(verify_sources(&s, &lost)).contains("missing_source"));
        // a card that says what a dash means keeps every dash
        let mut rc = record(&grid);
        rc.cards[0].notes = words(&["A dash marks a view not tested."]);
        let s = snap(&rc);
        for c in all(&s) {
            assert!(c.blocks.iter().all(|b| b.len() == 5), "{:?}", c.blocks);
        }
    }

    #[test]
    fn joined_bounds_note_retains_level_without_obsolete_columns() {
        let grid: [&[&str]; 2] = [&["Method", "ICC", "95% CI Low^1", "95% CI High^1"], &["a", "0.91", "0.88", "0.93"]];
        for (note, interval, want) in [
            ("Lower and upper bounds of the 95% confidence interval.", "", "95% CI."),
            ("Lower and upper bounds of the 95% confidence interval.", "95% CI, bootstrap", "95% CI, bootstrap."),
            ("Lower and upper bounds of the 95% confidence interval in percentage points.", "", "95% CI in percentage points."),
        ] {
            let s = spoken(&grid, interval, &[note]);
            for c in all(&s) {
                assert_eq!(c.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), [want], "{note}");
                assert_eq!(c.notes[0].anchors, [(0, 0, 1)]);
            }
            assert_eq!(s.card.notes[0], note, "the card is untouched");
        }
    }

    #[test]
    fn method_only_note_does_not_hide_known_level() {
        let grid: [&[&str]; 2] = [&["Model", "AUROC"], &["a", "0.8 [0.7, 0.9]"]];
        let s = spoken(&grid, "95% CI, bootstrap", &["CIs were computed by bootstrap over wugs."]);
        for c in all(&s) {
            assert_eq!(c.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["CIs were computed by bootstrap over wugs.", "95% CI in parentheses."]);
            assert!(!triggered_codes(&s, &c).contains("missing_interval_level"));
        }
        let s = spoken(&grid, "bootstrap", &["CIs were computed by bootstrap over wugs."]);
        let c = all(&s).remove(0);
        assert!(c.notes.iter().all(|n| !n.text.contains("95")), "no level is assumed: {:?}", c.notes);
        assert!(triggered_codes(&s, &c).contains("missing_interval_level"));
        // a column of quartiles is owed no confidence level
        let s = spoken(&[&["Model", "AUROC", "Dose^1"], &["a", "0.8 [0.7, 0.9]", "7.4 (3.9–14.2)"]], "95% CI, bootstrap", &["Median with interquartile range.", "CIs were computed by bootstrap over wugs."]);
        let c = all(&s).remove(0);
        assert!(said_at(&c, 1).contains("95% CI"), "{:?}", c.notes);
        assert!(c.notes.iter().filter(|n| n.anchors.contains(&(0, 0, 2))).all(|n| !n.text.contains("95")), "{:?}", c.notes);
    }

    #[test]
    fn contradictory_neighbor_invalidates_coverage() {
        let (_, _, fact) = thresholds();
        for other in ["The p value for wugitis was 0.21.", "The p value was not used for zorpitis.", "The p value was 0.21."] {
            assert_eq!(verify_note_coverage(&fact, "p1", &format!("{SAID} {other}")), None, "{other}");
        }
    }

    #[test]
    fn different_conditions_do_not_conflict() {
        let (_, _, fact) = thresholds();
        for other in ["On the external set, the p value was 0.21 for wugitis.", "For the Blicket model, the p value was 0.22 for wugitis.", "Wugitis was not common.", "Readers saw 12 wugs."] {
            assert!(verify_note_coverage(&fact, "p1", &format!("{SAID} {other}")).is_some(), "{other}");
        }
    }

    // ---- amend10 ----

    fn operating(caption: &str, grid: &[&[&str]]) -> TableSnapshot {
        let mut rc = record(grid);
        rc.cards[0].caption = caption.into();
        snap(&rc)
    }

    const CUTS: [&[&str]; 5] = [&["Model and group", "Frozen threshold", "Sensitivity"], &["Zorp, wugitis", "0.31", "71"], &["Zorp, blicketosis", "0.32", "72"], &["Wug, wugitis", "0.41", "73"], &["Wug, blicketosis", "0.42", "74"]];

    #[test]
    fn thresholds_stay_scoped_and_out_of_prose() {
        let s = operating("High-sensitivity frozen operating point of two models.", &CUTS);
        let all = all(&s);
        // the column itself is offered, and a single short note that names the operating point
        assert!(all.iter().any(|c| c.blocks[0][0].iter().any(|h| h == "Frozen threshold")));
        let c = compact(&s);
        assert_eq!(c.notes.iter().filter(|n| !n.entries.is_empty()).map(|n| n.text.as_str()).collect::<Vec<_>>(), ["Frozen thresholds, high-sensitivity operating point"]);
        for c in &all {
            assert!(note_facts(&s, c).iter().all(|f| f.kind != NoteKind::Threshold), "no threshold is a fact for the prose");
        }
        assert!(!NoteKind::Threshold.may_leave());
        let s = operating("Target 80% specificity operating point.", &CUTS);
        assert_eq!(compact(&s).notes.iter().find(|n| !n.entries.is_empty()).unwrap().text, "Frozen thresholds, 80% specificity operating point");
    }

    #[test]
    fn threshold_series_preserves_every_coordinate() {
        let s = operating("High-sensitivity operating point.", &CUTS);
        let c = compact(&s);
        let note = c.notes.iter().find(|n| !n.entries.is_empty()).unwrap();
        let said: Vec<(&str, &str, &str)> = note.entries.iter().map(|e| (e.group.as_deref().unwrap_or(""), e.row.as_str(), e.value.as_str())).collect();
        assert_eq!(said, [("Zorp", "Wugitis", "0.31"), ("Zorp", "Blicketosis", "0.32"), ("Wug", "Wugitis", "0.41"), ("Wug", "Blicketosis", "0.42")]);
        // past three printed lines it is no short note: the column stays
        let rows: Vec<Vec<String>> = (0..14).map(|i| words(&[&format!("Zorp, deep wugitis of region {i}"), "0.31", "71"])).collect();
        let mut grid = vec![words(&["Model and group", "Frozen threshold", "Sensitivity"])];
        grid.extend(rows);
        let borrowed: Vec<Vec<&str>> = grid.iter().map(|r| r.iter().map(String::as_str).collect()).collect();
        let s = operating("High-sensitivity operating point.", &borrowed.iter().map(Vec::as_slice).collect::<Vec<_>>());
        for c in super::variants(&s) {
            assert!(c.notes.iter().all(|n| n.entries.is_empty()), "{:?}", c.notes);
        }
    }

    #[test]
    fn distinct_operating_points_never_merge() {
        let fact = |caption: &str| {
            let s = operating(caption, &[&["Finding", "AUROC", "p value"], &["Wugitis", "0.8", "0.11"], &["Zorpitis", "0.7", "0.12"]]);
            let c = apply_proposal(&s, &TableProposal { move_columns: vec![2], ..Default::default() }).unwrap();
            note_facts(&s, &c).remove(0)
        };
        let (a, b) = (fact("High-sensitivity operating point."), fact("High-specificity operating point."));
        assert_eq!((a.operating_point.as_str(), b.operating_point.as_str()), ("high-sensitivity", "high-specificity"));
        assert_ne!(a.id, b.id);
        assert_eq!(merge_facts(vec![a, b]).len(), 2);
    }

    fn named(notes: &[&str], rows: &[&str]) -> Vec<NoteFact> {
        let mut grid: Vec<Vec<&str>> = vec![vec!["Model", "AUROC"]];
        grid.extend(rows.iter().map(|r| vec![*r, "0.8"]));
        let mut rc = record(&grid.iter().map(Vec::as_slice).collect::<Vec<_>>());
        rc.cards[0].notes = words(notes);
        let s = snap(&rc);
        note_facts(&s, &all(&s)[0])
    }

    const ZORP: &str = "Zorp net, zero-shot network initialized on wugs.";

    #[test]
    fn proof_survives_house_style() {
        let facts = named(&[ZORP], &["Zorp net"]);
        let fact = &facts[0];
        assert_eq!((fact.subject.as_str(), fact.identity.as_str(), fact.target_para.as_str()), ("Zorp net", "zero-shot network initialized on wugs", "models"));
        for said in [
            "Zorp net denotes a zero shot network initialised on wugs.",
            "The Zorp net was a zero-shot network initialised on wugs~\\cite{zorp2024}.",
            "We also tested Zorp net, a zero shot network initialised on wugs, on the same images.",
            "A zero shot network initialised on wugs (Zorp net) was tested.",
        ] {
            assert!(verify_note_coverage(fact, "p", said).is_some(), "{said}");
        }
        // an interval told in the writer's own order, every part of it there
        let mut rc = record(&[&["Model", "AUROC"], &["a", "0.8 [0.7, 0.9]"]]);
        rc.cards[0].notes = words(&["Cluster-level studentized 90 percent bootstrap confidence interval with 1500 resamples for rates."]);
        let s = snap(&rc);
        let fact = note_facts(&s, &all(&s)[0]).into_iter().find(|f| f.kind == NoteKind::Interval).unwrap();
        assert_eq!((fact.level.as_str(), fact.target_para.as_str()), ("90", "statistics"));
        let natural = "For rates, 90\\% confidence intervals came from a cluster level studentized bootstrap with 1,500 resamples.";
        assert!(verify_note_coverage(&fact, "p", natural).is_some(), "{natural}");
        for wrong in [natural.replace("90", "80"), natural.replace("1,500", "1,000"), natural.replace("rates", "ratios"), natural.replace("bootstrap", "Wilson")] {
            assert_eq!(verify_note_coverage(&fact, "p", &wrong), None, "{wrong}");
        }
    }

    #[test]
    fn coordinated_clause_proves_two_models() {
        let facts = named(&["Zorp net, network initialized on zorps.", "Wug net, network initialized on wugs."], &["Zorp net", "Wug net"]);
        assert_eq!(facts.len(), 2);
        for said in [
            "Zorp net was a network initialised on zorps, and Wug net a network initialised on wugs.",
            "Zorp net and Wug net were a network initialised on zorps and a network initialised on wugs, respectively.",
        ] {
            for fact in &facts {
                assert!(verify_note_coverage(fact, "p", said).is_some(), "{} · {said}", fact.subject);
            }
        }
        // swapped: neither is proven
        for fact in &facts {
            assert_eq!(verify_note_coverage(fact, "p", "Zorp net and Wug net were a network initialised on wugs and a network initialised on zorps, respectively."), None);
        }
    }

    #[test]
    fn wrong_condition_or_negation_fails() {
        let fact = named(&[ZORP], &["Zorp net"]).remove(0);
        for wrong in [
            "Zorp net was not a zero shot network initialised on wugs.",
            "On the external set, Zorp net was a zero shot network initialised on wugs.",
            "Zorp net was a zero shot network initialised on zorps.",
            "Zorp net was a zero shot network initialised on wugs of the external cohort.",
            "Zorp net was compared with a zero shot network initialised on wugs.",
        ] {
            assert_eq!(verify_note_coverage(&fact, "p", wrong), None, "{wrong}");
        }
    }

    #[test]
    fn contradiction_elsewhere_in_paragraph_fails() {
        let fact = named(&[ZORP], &["Zorp net"]).remove(0);
        let said = "Zorp net was a zero shot network initialised on wugs.";
        assert!(verify_note_coverage(&fact, "p", said).is_some());
        assert_eq!(verify_note_coverage(&fact, "p", &format!("{said} Zorp net was not initialised on wugs.")), None);
    }

    fn three_rows() -> (TableSnapshot, TableProposal) {
        let s = snap(&record(&[
            &["Finding and model", "Positive per total", "AUROC"],
            &["Wugitis, network pretrained on zorps", "1/9", "0.8"],
            &["Wugitis, network started on wugs", "1/9", "0.7"],
            &["Zorpitis, network pretrained on zorps", "2/9", "0.6"],
            &["Zorpitis, network started on wugs", "2/9", "0.5"],
        ]));
        let rows = [(1, "Zorp pretrained", "network pretrained on zorps"), (2, "Wug start", "network started on wugs"), (3, "Zorp pretrained", "network pretrained on zorps"), (4, "Wug start", "network started on wugs")];
        let proposal = TableProposal {
            headings: vec![label(0, "Model", "Finding and model"), label(1, "n/N", "Positive per total")],
            rows: rows.iter().map(|r| label(r.0, r.1, r.2)).collect(),
            groups: vec![GroupChange { label: "Wugitis".into(), first_row: 1, last_row: 2 }, GroupChange { label: "Zorpitis".into(), first_row: 3, last_row: 4 }],
            ..Default::default()
        };
        (s, proposal)
    }

    #[test]
    fn definitions_share_identity_across_groups() {
        let (s, proposal) = three_rows();
        let c = apply_proposal(&s, &proposal).unwrap();
        let note = note(&c, "Zorp pretrained");
        assert_eq!(note.text, "Zorp pretrained, network pretrained on zorps.");
        assert_eq!(note.anchors, [(0, 2, 0), (0, 5, 0)]);
    }

    #[test]
    fn proposal_rejects_tautology_and_case_drift() {
        let (s, proposal) = three_rows();
        let c = apply_proposal(&s, &proposal).unwrap();
        let texts: Vec<&str> = c.notes.iter().map(|n| n.text.as_str()).filter(|t| !t.contains("CI")).collect();
        assert_eq!(texts, ["n/N, positive per total.", "Zorp pretrained, network pretrained on zorps.", "Wug start, network started on wugs."]);
    }

    #[test]
    fn contrast_stays_with_compared_measures() {
        let s = snap(&record(&[&["Finding", "Zorp AUROC", "Wug AUROC", "AUROC difference", "p value", "Holm threshold"], &["a", "0.8", "0.7", "0.1", "0.01", "0.02"], &["b", "0.6", "0.5", "0.1", "0.03", "0.06"]]));
        let cut = all(&s).into_iter().filter(|c| c.variant == Variant::Stacked && c.blocks.len() == 2).min_by(|a, b| cut_penalty(&s, a).cmp(&cut_penalty(&s, b)).then(a.id.cmp(&b.id))).unwrap();
        assert_eq!(cut.blocks[0][0].len(), 4, "three over two: {:?}", cut.blocks);
        assert_eq!(cut_penalty(&s, &cut), (0, 0));
        let others: Vec<_> = all(&s).into_iter().filter(|c| c.variant == Variant::Stacked && c.blocks.len() == 2 && c.blocks[0][0].len() == 3).collect();
        assert!(others.iter().all(|c| cut_penalty(&s, c) > (0, 0) && c.id > cut.id), "a cut that parts the comparison sorts last");
    }

    #[test]
    fn the_budget_and_the_comparisons_of_a_candidate_are_counted() {
        let s = card_noted(&["One.", "Two.", "Three.", "Four."]);
        let c = all(&s).remove(0);
        assert!(!within_note_budget(&s, &c, 372.0));
        assert!(within_note_budget(&s, &Candidate { notes: c.notes[..2].to_vec(), ..c.clone() }, 372.0));
        let s = snap(&record(&[&["Model", "AUROC", "Delta AUROC", "Seconds"], &["a", "0.8", "0.1", "3"]]));
        assert_eq!(body_comparisons(&s, &all(&s)[0]), 2);
    }

    // ---- amend11: the proof reads well written prose ----

    fn proves(fact: &NoteFact, text: &str) -> bool {
        verify_note_coverage(fact, "p", text).is_some()
    }

    const NETS: [&str; 3] = ["Zorp net, fine-tuned network from Blick.", "Wug net, zero-shot network from Flim.", "Dax net, small classifier tuned on Flim."];

    #[test]
    fn reverse_apposition_proves_identity() {
        let facts = named(&NETS, &["Zorp net", "Wug net", "Dax net"]);
        assert!(facts.iter().all(|f| !f.label_covered), "the long names do not hold these labels");
        let first = "Six comparators on the held out set included the fine-tuned network from Blick, the Zorp net~\\cite{a2030}. Another was the zero-shot network from Flim, the Wug net~\\cite{b2031}. Others were the small classifier tuned on Flim, the Dax net.";
        assert_eq!(verify_facts(&facts, "p", first).len(), 3);
        for said in [
            "We used the Zorp net as a fine-tuned network from Blick.",
            "We used a fine-tuned network from Blick as the Zorp net.",
            "The fine-tuned network from Blick, called the Zorp net, was tested.",
            "A fine-tuned network from Blick, hereafter the Zorp net, was tested.",
            "The fine-tuned network from Blick (the Zorp net) was tested.",
            "We tested the fine-tuned network from Blick, the Zorp net model.",
            "Others were the zero-shot network from Flim, the Wug net, and the fine-tuned network from Blick, the Zorp net.",
        ] {
            assert!(proves(&facts[0], said), "{said}");
        }
        // swapped objects, a negated naming, another object in front of the name
        for wrong in [
            "Included were the fine-tuned network from Blick, the Wug net, and the zero-shot network from Flim, the Zorp net.",
            "The fine-tuned network from Blick, not the Zorp net, was tested.",
            "We compared the Zorp net with a fine-tuned network from Blick.",
            "The Zorp net and the fine-tuned network from Blick were tested.",
            "A copy of the fine-tuned network from Blick of older wugs, the Zorp net, was tested.",
        ] {
            assert!(!proves(&facts[0], wrong) && !proves(&facts[1], wrong), "{wrong}");
        }
    }

    fn interval_fact(note: &str) -> NoteFact {
        let mut rc = record(&[&["Model", "AUROC"], &["a", "0.8 [0.7, 0.9]"]]);
        rc.cards[0].notes = words(&[note]);
        let s = snap(&rc);
        note_facts(&s, &all(&s)[0]).into_iter().find(|f| f.kind == NoteKind::Interval).expect("an interval fact")
    }

    /// (plain, for ratios, paired)
    fn bootstraps() -> [NoteFact; 3] {
        [
            interval_fact("Cluster-level studentized 90 percent bootstrap confidence interval with 1500 resamples."),
            interval_fact("Cluster-level studentized 90 percent bootstrap confidence interval with 1500 resamples for ratios."),
            interval_fact("Cluster-level paired studentized 90 percent bootstrap confidence interval with 1500 resamples."),
        ]
    }

    const SHARED: &str = "We report 90\\% studentized confidence intervals, drawn by cluster-level bootstrap with 1,500 shared resamples for every estimate, paired comparisons and ratios~\\cite{x2001}, and 90\\% Wilson intervals for proportions~\\cite{y1927}.";

    #[test]
    fn shared_bootstrap_scopes_exclude_wilson() {
        let paragraph = format!("Two networks were compared by paired DeLong tests with a Holm step. {SHARED} Power was 80\\% at a difference of 0.2. When a 90\\% confidence interval included zero, the direction could not be determined.");
        for fact in &bootstraps() {
            assert!(proves(fact, &paragraph), "{}", fact.full_text);
        }
        // the same, told the other way round and in two sentences
        for said in [
            "Wilson intervals were used for proportions, while 90\\% studentized bootstrap confidence intervals with 1500 cluster-level resamples were used for ratios.",
            "Confidence intervals for proportions used the Wilson method. The 90\\% studentized confidence intervals for ratios came from a cluster level bootstrap with 1500 resamples.",
        ] {
            assert!(proves(&bootstraps()[1], said), "{said}");
        }
    }

    #[test]
    fn wrong_method_or_scope_never_proves() {
        let [plain, ratios, paired] = bootstraps();
        let good = "90\\% studentized confidence intervals were estimated via cluster-level bootstrap using 1,500 resamples for ratios.";
        assert!(proves(&ratios, good) && !proves(&paired, good), "pairing is not told");
        assert!(!proves(&plain, good), "told of ratios alone");
        for wrong in [
            good.replace("1,500", "1,000"),
            good.replace("90\\%", "80\\%"),
            good.replace("studentized", "percentile"),
            good.replace("cluster-level", "image-level"),
            good.replace("bootstrap", "jackknife"),
            good.replace("were estimated", "were not estimated"),
            "90\\% studentized confidence intervals via cluster-level bootstrap using 1,500 resamples for proportions, and 90\\% Wilson intervals for ratios.".to_string(),
            "90\\% studentized cluster-level bootstrap rather than Wilson confidence intervals with 1500 resamples for ratios.".to_string(),
            "No 90\\% studentized confidence intervals came from a cluster-level bootstrap with 1500 resamples for ratios.".to_string(),
            format!("{good} Confidence intervals for ratios used the Wilson method."),
            format!("{good} The intervals for ratios were not bootstrap intervals."),
        ] {
            assert!(!proves(&ratios, &wrong), "{wrong}");
        }
        assert!(contradicts_fact(&ratios, "Confidence intervals for ratios used the Wilson method."));
        assert!(!contradicts_fact(&ratios, "Confidence intervals for proportions used the Wilson method."));
        // a method said paired outright holds for everything in its clause, never the other way round
        let all_paired = "90\\% paired studentized confidence intervals came from a cluster-level bootstrap with 1500 resamples.";
        assert!(proves(&paired, all_paired) && !proves(&plain, all_paired));
    }

    #[test]
    fn partial_proof_removes_only_covered_facts() {
        let mut grid: Vec<Vec<&str>> = vec![vec!["Model", "AUROC"]];
        let rows = ["Zorp net", "Wug net", "Dax net", "Flim net"];
        grid.extend(rows.iter().map(|r| vec![*r, "0.8"]));
        let mut rc = record(&grid.iter().map(Vec::as_slice).collect::<Vec<_>>());
        rc.cards[0].notes = words(&[NETS[0], NETS[1], NETS[2], "Flim net, small network trained on zorps."]);
        let s = snap(&rc);
        let c = all(&s).remove(0);
        let facts = note_facts(&s, &c);
        let paragraph = "We tested the fine-tuned network from Blick, the Zorp net, the zero-shot network from Flim, the Wug net, and the small classifier tuned on Flim, the Dax net. The Flim net was small.";
        let coverage = verify_facts(&facts, "p", paragraph);
        assert_eq!(coverage.len(), 3);
        let out = without_covered_notes(&s, &c, &coverage);
        assert_eq!(out.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["Flim net, small network trained on zorps."]);
        assert!(verify_sources_with(&s, &out, &facts, &coverage).is_ok());
    }

    const PRETRAINED: [&str; 2] = ["Public pretrained model, model pretrained on public wugs.", "Blicket model, model initialized on Blicket."];

    #[test]
    fn unique_long_name_covers_short_label() {
        let facts = named(&PRETRAINED, &["Public pretrained model", "Blicket model"]);
        assert!(facts.iter().all(|f| f.label_covered));
        let text = "We compared the model pretrained on public wugs and the model initialised on Blicket, alongside calibration.";
        assert_eq!(verify_facts(&facts, "p", text).len(), 2);
        assert!(definition_coverage(&facts[0], "p", text).is_some());
        for other in [
            "We compared the older model pretrained on public wugs.",
            "We compared the model pretrained on public wugs of an older set.",
            "We compared a model pretrained on public zorps.",
            "The model pretrained on public wugs was not evaluated.",
        ] {
            assert!(!proves(&facts[0], other), "{other}");
        }
        // two labels that one long name would both explain: neither is told by it
        let both = named(&["Public model, model pretrained on public wugs.", "Pretrained model, network kept from wugs."], &["Public model", "Pretrained model"]);
        assert!(!both[0].label_covered, "{:?}", both[0]);
        // one model under two short names in two tables is one fact, told once
        let two = |label: &str| {
            let mut rc = record(&[&["Model", "AUROC"], &[label, "0.8"]]);
            rc.cards[0].notes = words(&[&format!("{label}, model initialized on Blicket.")]);
            let s = snap(&rc);
            note_facts(&s, &all(&s)[0]).remove(0)
        };
        let one = merge_facts(vec![two("Blicket model"), two("Blicket")]);
        assert_eq!(one.len(), 1, "{one:?}");
        // a model at the head of a column is still a model
        let mut rc = record(&[&["Finding", "Blicket model"], &["a", "0.8"]]);
        rc.cards[0].notes = words(&[PRETRAINED[1]]);
        let s = snap(&rc);
        let column = note_facts(&s, &all(&s)[0]).remove(0);
        assert!(column.target_para == "models" && column.label_covered, "{column:?}");
        // what a measure is has to be said as such
        let mut rc = record(&[&["Finding", "Blicket score"], &["a", "0.8"]]);
        rc.cards[0].notes = words(&["Blicket score, score of Blicket agreement."]);
        let s = snap(&rc);
        let measure = note_facts(&s, &all(&s)[0]).remove(0);
        assert!(!measure.label_covered && !proves(&measure, "We report the score of Blicket agreement."));
    }

    #[test]
    fn shared_tokens_do_not_erase_training_condition() {
        let facts = named(&PRETRAINED, &["Public pretrained model", "Blicket model"]);
        for said in ["We used the Blicket model.", "We used the Blicket model with Blicket initialisation.", "We used a model trained on Blicket.", "The model was initialised on public wugs, not on Blicket."] {
            assert!(!proves(&facts[1], said), "{said}");
        }
    }

    fn heads(c: &Candidate) -> Vec<&str> {
        c.blocks.iter().flat_map(|g| g[0].iter().skip(1).map(String::as_str)).collect()
    }

    #[test]
    fn shared_category_shortens_headers_losslessly() {
        let mut rc = record(&[&["Finding", "Public pretrained model", "Blicket model", "Paired AUROC difference", "p value"], &["a", "0.8", "0.7", "0.1", "0.02"], &["b", "0.6", "0.5", "0.1", "0.04"]]);
        rc.cards[0].notes = words(&["Differences are public pretrained model minus Blicket model."]);
        let s = snap(&rc);
        let all = all(&s);
        let short = all.iter().find(|c| heads(c) == ["Public pretrained", "Blicket", "Paired ΔAUROC", "p value"]).expect("a candidate without the shared noun");
        assert!(verify_sources(&s, short).is_ok());
        assert_eq!(short.notes.len(), all[0].notes.len(), "no note is added for it: {:?}", short.notes);
        // row labels under their groups, the category told at the head of the label column
        let s = snap(&record(&[&["Finding and model", "AUROC"], &["Wugitis, public pretrained model", "0.8"], &["Wugitis, Blicket model", "0.7"], &["Zorpitis, public pretrained model", "0.6"], &["Zorpitis, Blicket model", "0.5"]]));
        let labels = |c: &Candidate| c.blocks[0].iter().skip(1).map(|r| r[0].clone()).collect::<Vec<_>>();
        assert!(super::variants(&s).iter().any(|c| labels(c) == ["Wugitis", "Public pretrained", "Blicket", "Zorpitis", "Public pretrained", "Blicket"] && verify_sources(&s, c).is_ok()));
    }

    #[test]
    fn semantic_modifier_survives_compression() {
        let grid: &[&[&str]] = &[&["Finding", "Primary wug model", "Secondary wug model", "Whole-set delta AUROC", "Trimmed delta AUROC"], &["a", "0.8", "0.7", "0.1", "0.2"]];
        let mut rc = record(grid);
        rc.cards[0].notes = words(&["Differences are primary minus secondary."]);
        let s = snap(&rc);
        let all = all(&s);
        assert!(all.iter().any(|c| heads(c) == ["Primary wug", "Secondary wug", "Whole-set ΔAUROC", "Trimmed ΔAUROC"]), "{:?}", all.iter().map(|c| heads(c)).collect::<Vec<_>>());
        // no word said which way the difference is taken, or what the compared are: the heads stay
        let mut rc = record(&[&["Finding", "Zorp model", "Wug model", "Delta AUROC"], &["a", "0.8", "0.7", "0.1"]]);
        rc.cards[0].caption = "Wugs.".into();
        let s = snap(&rc);
        assert!(super::variants(&s).iter().all(|c| heads(c) == ["Zorp model", "Wug model", "Delta AUROC"]));
        // a noun only one of them ends in, or a name that would then be read twice, is kept
        let s = snap(&record(&[&["Finding", "Zorp model", "Zorp", "Wug network"], &["a", "0.8", "0.7", "0.6"]]));
        assert!(super::variants(&s).iter().all(|c| heads(c) == ["Zorp model", "Zorp", "Wug network"]));
    }

    #[test]
    fn rescue_cuts_are_new_lossless_and_the_whole_comparison_first() {
        let rc = record(&[&["Model", "First", "Second", "Difference", "Precision", "Recall"], &["a", "0.81", "0.71", "0.10", "0.6", "0.5"], &["b", "0.83", "0.73", "0.10", "0.7", "0.4"]]);
        let s = snap(&rc);
        let usual = all(&s);
        let more = rescue_variants(&s, &usual);
        assert!(more.iter().any(|c| c.blocks.len() == 3), "{more:?}");
        for c in &more {
            assert_eq!(verify_sources(&s, c), Ok(()), "{:?}", c.blocks);
            assert!(usual.iter().all(|u| (&u.blocks, &u.notes) != (&c.blocks, &c.notes)));
        }
        assert!(more.windows(2).all(|w| (cut_penalty(&s, &w[0]), w[0].blocks.len()) <= (cut_penalty(&s, &w[1]), w[1].blocks.len())));
    }

    // ---- amend12: quoted proofs ----

    /// A card of intervals under `heads`, `note` printed at those that carry `^1`.
    fn noted_intervals(heads: &[&str], note: &str) -> (TableSnapshot, Candidate, NoteFact) {
        let mut grid = vec![[&["Model"][..], heads].concat()];
        for name in ["a", "b"] {
            grid.push(std::iter::once(name).chain(heads.iter().map(|_| "0.8 [0.7, 0.9]")).collect());
        }
        let grid: Vec<&[&str]> = grid.iter().map(Vec::as_slice).collect();
        let mut rc = record(&grid);
        rc.cards[0].measure.interval = "90% CI".into();
        rc.cards[0].notes = words(&[note]);
        let s = snap(&rc);
        let c = all(&s).remove(0);
        let fact = note_facts(&s, &c).into_iter().find(|f| f.kind == NoteKind::Interval).expect("an interval fact");
        (s, c, fact)
    }

    fn quoted(fact: &NoteFact, quotes: &[&str]) -> FactEvidence {
        FactEvidence { fact_id: fact.id.to_string(), quotes: words(quotes), scope: vec![], status: EvidenceStatus::Supported }
    }

    fn judged(fact: &NoteFact, paragraph: &str, quotes: &[&str]) -> Result<(), EvidenceStatus> {
        verify_quoted_evidence(fact, &quoted(fact, quotes), "p", paragraph).map(|_| ())
    }

    #[test]
    fn quoted_evidence_rejects_wrong_scope() {
        let (s, c, fact) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% Wilson confidence intervals for rates.");
        for wrong in [
            "We report 90\\% confidence intervals. Those for differences used the Wilson method.",
            // without the study's own evidence, a statement about everything covers no note of one kind
            "All intervals were 90\\% Wilson confidence intervals.",
            "On the external set, 90\\% Wilson confidence intervals were used for rates.",
        ] {
            assert!(judged(&fact, wrong, &[wrong]).is_err(), "{wrong}");
        }
        let said = "We report 90\\% confidence intervals, with Wilson intervals for rates~\\cite{x2001}.";
        let proof = verify_quoted_evidence(&fact, &quoted(&fact, &[said]), "p", said).expect("stated");
        assert!(proof.quoted && proof.holds(said));
        let out = without_covered_notes(&s, &c, std::slice::from_ref(&proof));
        assert_eq!(out.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["90% CI."]);
        assert_eq!(verify_sources_with(&s, &out, std::slice::from_ref(&fact), std::slice::from_ref(&proof)), Ok(()));
    }

    #[test]
    fn different_methods_with_disjoint_scopes() {
        let (_, _, fact) = noted_intervals(&["AUROC^1", "Sensitivity"], "90% bootstrap confidence intervals with 1500 resamples.");
        let first = "We report 90\\% confidence intervals.";
        let second = "AUROC intervals used a bootstrap with 1,500 resamples, and proportions used Wilson intervals.";
        let paragraph = format!("Two networks were compared. {first} {second} Power was low.");
        // the sentence check alone reads the other method as a conflict
        assert!(!proves(&fact, &paragraph));
        assert_eq!(judged(&fact, &paragraph, &[first, second]), Ok(()));
        let other = "Intervals for sensitivity used the Wilson method, while 90\\% bootstrap confidence intervals with 1500 resamples were used for AUROC.";
        assert_eq!(judged(&fact, other, &[other]), Ok(()));
    }

    #[test]
    fn ambiguous_proportion_method_keeps_note() {
        let (_, _, fact) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% bootstrap confidence intervals with 1500 resamples.");
        let plain = "All estimates had 90\\% bootstrap confidence intervals with 1500 resamples.";
        assert_eq!(judged(&fact, plain, &[plain]), Ok(()), "one method, said of everything");
        let both = "All intervals were 90\\% bootstrap confidence intervals with 1500 resamples, and proportions used Wilson intervals.";
        assert_eq!(judged(&fact, both, &[both]), Err(EvidenceStatus::Ambiguous));
        // told elsewhere in the paragraph it is as unclear
        let paragraph = format!("{plain} Power was low. Proportions used Wilson intervals.");
        assert_eq!(judged(&fact, &paragraph, &[plain]), Err(EvidenceStatus::Ambiguous));
        // one of the two columns named is not both
        let one = "Sensitivity had 90\\% bootstrap confidence intervals with 1500 resamples, and proportions used Wilson intervals.";
        assert_eq!(judged(&fact, one, &[one]), Err(EvidenceStatus::Ambiguous));
    }

    #[test]
    fn fabricated_quote_never_removes_note() {
        let (s, c, fact) = noted_intervals(&["Wugitis^1"], "90% bootstrap confidence intervals with 1500 resamples.");
        let real = "Intervals were 90\\% confidence intervals from a bootstrap with 1500 resamples.";
        assert_eq!(judged(&fact, real, &[real]), Ok(()));
        // rewritten by the model, or nowhere
        for quote in ["Intervals were 90\\% bootstrap confidence intervals with 1500 resamples.", ""] {
            assert_eq!(judged(&fact, real, &[quote]), Err(EvidenceStatus::Missing), "{quote}");
        }
        assert_eq!(judged(&fact, real, &[]), Err(EvidenceStatus::Missing));
        // a piece that leaves the negation out is read with its sentence
        let negated = "No 90\\% confidence intervals from a bootstrap with 1500 resamples were computed.";
        assert_eq!(judged(&fact, negated, &["90\\% confidence intervals from a bootstrap with 1500 resamples"]), Err(EvidenceStatus::Conflict));
        // another number
        let other = "Intervals were 90\\% confidence intervals from a bootstrap with 1000 resamples.";
        assert!(judged(&fact, other, &[other]).is_err());
        let beside = format!("{real} Intervals used 1000 resamples.");
        assert_eq!(judged(&fact, &beside, &[real]), Err(EvidenceStatus::Conflict));
        // three sentences, or two apart
        let long = "Intervals were 90\\% confidence intervals. Wugs were counted. A bootstrap with 1500 resamples was used.";
        assert!(judged(&fact, long, &["Intervals were 90\\% confidence intervals.", "A bootstrap with 1500 resamples was used."]).is_err());
        assert!(judged(&fact, long, &[long]).is_err());
        // what the model says of its own quote counts for nothing but a no
        let mut claimed = quoted(&fact, &[real]);
        claimed.status = EvidenceStatus::Ambiguous;
        assert_eq!(verify_quoted_evidence(&fact, &claimed, "p", real).map(|_| ()), Err(EvidenceStatus::Ambiguous));
        let unsaid = "Wugs were counted by hand.";
        let mut claimed = quoted(&fact, &[unsaid]);
        claimed.scope = words(&["all 90% bootstrap confidence intervals with 1500 resamples"]);
        assert!(verify_quoted_evidence(&fact, &claimed, "p", unsaid).is_err());
        assert_eq!(verify_quoted_evidence(&fact, &FactEvidence { fact_id: "1".into(), ..quoted(&fact, &[real]) }, "p", real).map(|_| ()), Err(EvidenceStatus::Missing));
        let forged = NoteCoverage { fact_id: fact.id, paragraph_id: "p".into(), matched_text: unsaid.into(), paragraph_hash: String::new(), quoted: true, universal: false };
        assert_eq!(without_covered_notes(&s, &c, &[forged]), c);
    }

    // ---- amend12, r16: a general statement, the study's evidence, plain word forms ----

    /// What the study's own card and records say of its methods, marked onto `fact`.
    fn marked_by(fact: &NoteFact, records: &[(&str, &str)], table_note: &str, interval: &str) -> NoteFact {
        let mut rc = record(&[&["Model", "Sensitivity"], &["a", "0.8 [0.7, 0.9]"]]);
        rc.cards[0].measure.interval = interval.into();
        rc.cards[0].notes = words(&[table_note]);
        let mut facts = [fact.clone()];
        let methods = crate::draft::claims::reported_methods(&rc, records);
        mark_universal_methods(&mut facts, &rc, &methods);
        let [fact] = facts;
        fact
    }

    const HANDOFF: (&str, &str) = ("handoff.md", "# Handoff\nAll 90% confidence intervals used a bootstrap.\n");

    // the note `for rates` stayed under a table although Methods said `including proportion intervals`
    #[test]
    fn including_does_not_narrow_universal_scope() {
        let (_, _, bare) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% bootstrap confidence intervals for rates.");
        let fact = marked_by(&bare, &[HANDOFF], "Wugs.", "90% CI");
        assert!(fact.universal, "{fact:?}");
        for said in [
            "The 90\\% confidence intervals, including proportion intervals, were estimated with a bootstrap.",
            "All 90\\% confidence intervals (CIs), including those for sensitivity, were estimated with a bootstrap.",
        ] {
            assert!(proves(&fact, said) && judged(&fact, said, &[said]).is_ok(), "{said}");
            // without the study's own evidence it is one more general sentence
            assert!(judged(&bare, "The 90\\% confidence intervals were estimated with a bootstrap.", &["The 90\\% confidence intervals were estimated with a bootstrap."]).is_err());
        }
    }

    #[test]
    fn including_does_not_expand_limited_scope() {
        let (_, _, bare) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% bootstrap confidence intervals for rates.");
        let fact = marked_by(&bare, &[HANDOFF], "Wugs.", "90% CI");
        for said in [
            "The AUROC 90\\% confidence intervals, including subgroup intervals, were estimated with a bootstrap.",
            "Only the 90\\% confidence intervals, including slope intervals, were estimated with a bootstrap.",
            "The 90\\% confidence intervals, except proportion intervals, were estimated with a bootstrap.",
            "The 90\\% confidence intervals of the slopes, including the pooled slope, were estimated with a bootstrap.",
            "The 90\\% confidence intervals, restricted to slopes, were estimated with a bootstrap.",
            "The 90\\% confidence intervals, including Wilson intervals for proportions, were estimated with a bootstrap.",
        ] {
            assert!(!proves(&fact, said) && judged(&fact, said, &[said]).is_err(), "{said}");
        }
    }

    #[test]
    fn general_statement_covers_rates_only_with_study_evidence() {
        let (s, c, bare) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% bootstrap confidence intervals for rates.");
        let general = [
            "All intervals were 90\\% bootstrap confidence intervals.",
            "The 90\\% confidence intervals (CIs) were estimated with a bootstrap.",
            "A 90\\% bootstrap confidence interval was computed for all estimates.",
        ];
        // that the text names no other method is not enough
        for said in general {
            assert!(!proves(&bare, said) && judged(&bare, said, &[said]).is_err(), "{said}");
        }
        let fact = marked_by(&bare, &[HANDOFF], "Wugs.", "90% CI");
        assert!(fact.universal, "{fact:?}");
        assert_eq!(fact.id, bare.id);
        for said in general {
            assert!(proves(&fact, said), "{said}");
            assert_eq!(judged(&fact, said, &[said]), Ok(()), "{said}");
        }
        // one that names one kind of value, or another method beside it, is no general statement
        for narrow in [
            "The 90\\% confidence intervals of the wug score were estimated with a bootstrap.",
            "The wug score intervals were 90\\% bootstrap confidence intervals.",
            "For differences, the 90\\% confidence intervals were estimated with a bootstrap.",
            "A 90\\% bootstrap confidence interval was computed for the AUROC.",
            "A 90\\% bootstrap confidence interval was computed.",
            "On the external set, the 90\\% confidence intervals were estimated with a bootstrap.",
            "The 90\\% confidence intervals were not estimated with a bootstrap.",
        ] {
            assert!(!proves(&fact, narrow) && judged(&fact, narrow, &[narrow]).is_err(), "{narrow}");
        }
        let beside = format!("{} Wug counts used Wilson intervals.", general[0]);
        assert!(judged(&fact, &beside, &[general[0]]).is_err(), "{beside}");
        // the proof made so holds when it is read again beside facts read anew
        for proof in [verify_note_coverage(&fact, "p", general[1]).unwrap(), verify_quoted_evidence(&fact, &quoted(&fact, &[general[1]]), "p", general[1]).unwrap()] {
            assert!(proof.universal);
            let out = without_covered_notes(&s, &c, std::slice::from_ref(&proof));
            assert_eq!(texts(&out), ["90% CI."]);
            assert_eq!(verify_sources_with(&s, &out, std::slice::from_ref(&bare), std::slice::from_ref(&proof)), Ok(()));
        }
    }

    #[test]
    fn one_exception_or_no_confirmed_evidence_keeps_the_rates_note() {
        let (_, _, bare) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% bootstrap confidence intervals for rates.");
        let other = ("notes.md", "# Notes\nSensitivity used Wilson intervals.\n");
        let development = ("development.md", "# Development\nSensitivity used Wilson intervals.\n");
        let percentile = ("results.md", "# Results\nAll intervals used a percentile bootstrap.\n");
        for (records, note, interval) in [
            (vec![], "Wugs.", "90% CI"),
            (vec![("notes.md", HANDOFF.1.trim_start_matches("# Handoff\n"))], "Wugs.", "90% CI"),
            (vec![HANDOFF, other], "Wugs.", "90% CI"),
            (vec![HANDOFF, percentile], "Wugs.", "90% CI"),
            // a table of its own method or level is an exception
            (vec![HANDOFF], "Wilson intervals.", "90% CI"),
            (vec![HANDOFF], "Intervals from Wilson.", "90% CI"),
            (vec![HANDOFF], "Wugs.", "95% CI"),
            (vec![HANDOFF], "Wugs.", "90% CI, DeLong"),
        ] {
            assert!(!marked_by(&bare, &records, note, interval).universal, "{records:?} {note} {interval}");
        }
        // what was tried while developing is no method of the reported values
        assert!(marked_by(&bare, &[HANDOFF, development], "Wugs.", "90% CI").universal);
        // a method the records never give is not the study's
        let (_, _, wilson) = noted_intervals(&["Sensitivity^1", "Specificity^1"], "90% Wilson confidence intervals for rates.");
        assert!(!marked_by(&wilson, &[HANDOFF], "Wugs.", "90% CI").universal);
    }

    #[test]
    fn plain_word_forms_of_methods_and_units_are_read() {
        let (_, _, fact) = noted_intervals(&["Wugitis^1"], "90% percentile bootstrap confidence intervals with 1500 resamples over patients.");
        for said in [
            "The 90\\% confidence intervals were percentiles of 1500 bootstrap replicates in which patients were drawn again.",
            "The 90\\% confidence intervals were percentiles of 1500 bootstrap replicates, and each replicate drew patients.",
            "Patients were resampled in a bootstrap with 1500 resamples, and its percentiles gave the 90\\% confidence intervals.",
            "We resampled patients in a bootstrap with 1500 resamples, and its percentiles gave the 90\\% confidence intervals.",
            "Bootstraps with 1500 resamples drawing patients with replacement gave percentiles as 90\\% confidence intervals.",
        ] {
            assert!(proves(&fact, said), "{said}");
            assert_eq!(judged(&fact, said, &[said]), Ok(()), "{said}");
        }
        // patients named only as the study population are no sampling unit
        for population in [
            "The 90\\% confidence intervals of 200 patients were percentiles of a bootstrap with 1500 resamples.",
            "Patients were sampled from three sites, and 90\\% confidence intervals were bootstrap percentiles with 1500 resamples.",
            "Blood was drawn from patients, and 90\\% confidence intervals were bootstrap percentiles with 1500 resamples.",
        ] {
            assert!(told(&canonical_fact_text(population)).units.is_empty(), "{population}");
            assert!(!proves(&fact, population), "{population}");
        }
        for (said, unit) in [("studies were resampled", "study"), ("resampled lesions", "lesion"), ("scans were drawn with replacement", "scan"), ("drawing centres again", "centre")] {
            assert_eq!(told(said).units, BTreeSet::from([unit.to_string()]), "{said}");
        }
        for (said, method) in [("percentiles", "percentile"), ("permutations", "permutation"), ("likelihoods", "likelihood"), ("jackknives", "jackknife"), ("bootstraps", "bootstrap")] {
            assert_eq!(told(said).methods, BTreeSet::from([method.to_string()]), "{said}");
        }
    }

    // ---- amend12, r17: into the caption, and one metric note ----

    /// The card of two models with its operating point, `note` beside the level the program adds.
    fn operating_card(caption: &str, heads: &[&str], note: &str) -> (TableSnapshot, Candidate) {
        let mut grid = vec![[&["Model"][..], heads].concat()];
        for name in ["a", "b"] {
            grid.push(std::iter::once(name).chain(heads.iter().map(|h| if h.contains("Alert") { "57" } else { "91.0% [88.0%, 93.0%]" })).collect());
        }
        let grid: Vec<&[&str]> = grid.iter().map(Vec::as_slice).collect();
        let mut rc = record(&grid);
        rc.cards[0].caption = caption.into();
        rc.cards[0].measure.interval = "90% CI".into();
        rc.cards[0].notes = words(&[note]);
        let s = snap(&rc);
        // a heading too long for both: the unit is in it and the level a note of its own
        let c = fold(&s, &all(&s)[0], false).expect("the percent moves");
        (s, c)
    }

    const SPOKEN: &str = "Wug dax reading performance and alert burden for two zorp models.";
    const RATES: [&str; 3] = ["Sensitivity", "Specificity", "Alerts^1"];

    #[test]
    fn a_unit_and_a_level_move_into_the_words_of_the_caption() {
        let (s, c) = operating_card(SPOKEN, &RATES, "Alerts per 1,000 wug images.");
        assert_eq!(texts(&c), ["Alerts per 1,000 wug images.", "90% CI."]);
        let moved = caption_moves(&s, &c);
        let want: [(&str, &[&str]); 3] = [
            ("Wug dax reading performance (90% CIs for sensitivity and specificity) and alerts per 1,000 wug images for two zorp models.", &[]),
            ("Wug dax reading performance and alerts per 1,000 wug images for two zorp models.", &["90% CI."]),
            ("Wug dax reading performance (90% CIs for sensitivity and specificity) and alert burden for two zorp models.", &["Alerts per 1,000 wug images."]),
        ];
        assert_eq!(moved.iter().map(|m| (m.caption.as_deref().unwrap(), texts(m))).collect::<Vec<_>>(), want.map(|(a, b)| (a, b.to_vec())));
        for m in &moved {
            assert_eq!((&m.blocks, verify_sources(&s, m)), (&c.blocks, Ok(())));
            assert!(m.id.ends_with(FOLDED) && m.id != c.id);
        }
        assert_eq!(moved.iter().map(|m| &m.id).collect::<BTreeSet<_>>().len(), 3);
        assert_eq!((s.caption.as_str(), &c.caption), (SPOKEN, &None), "the card keeps its own");
        // one move after the other is both at once
        let after: Vec<Candidate> = caption_moves(&s, &moved[1]);
        assert_eq!(after.iter().map(|m| (m.caption.clone(), m.notes.clone())).collect::<Vec<_>>(), [(moved[0].caption.clone(), moved[0].notes.clone())]);
        assert!(caption_moves(&s, &moved[0]).is_empty());
        // at a sentence's start the unit keeps the capital
        let (s, c) = operating_card("Alert rate of two zorp models on wugs.", &RATES, "Alerts per 100 wug images.");
        assert_eq!(caption_moves(&s, &c)[0].caption.as_deref(), Some("Alerts per 100 wug images of two zorp models on wugs."));
    }

    #[test]
    fn a_caption_whose_words_do_not_take_it_keeps_the_note() {
        let moves = |caption: &str, heads: &[&str]| {
            let (s, c) = operating_card(caption, heads, "Alerts per 1,000 wug images.");
            caption_moves(&s, &c).iter().map(|m| texts(m).join(" | ")).collect::<Vec<_>>()
        };
        for caption in [
            "Wug results of two zorp models.",
            // another noun, an article, a narrower measure, or said twice
            "Alert thresholds of two zorp models.",
            "Sensitivity and an alert burden of two zorp models.",
            "Sensitivity and false alert burden of two zorp models.",
            "Alerts and alert burden of two zorp models.",
            "Wug images behind each alert burden.",
        ] {
            assert!(moves(caption, &RATES).iter().all(|n| n.contains("Alerts per")), "{caption}: {:?}", moves(caption, &RATES));
        }
        // another column of that measure: which one is meant is not told
        assert!(moves("Alert burden of two zorp models.", &["Sensitivity", "False alerts", "Alerts^1"]).iter().all(|n| n.contains("Alerts per")));
        for caption in [
            "Wug performance estimation of two zorp models.",
            "Performance and calibration performance of two zorp models.",
            "Performance (held out) of two zorp models.",
            // it speaks of intervals already
            "Performance with confidence intervals of two zorp models.",
            "A summary of two zorp models.",
        ] {
            assert!(moves(caption, &RATES).iter().all(|n| n.contains("90% CI")), "{caption}: {:?}", moves(caption, &RATES));
        }
    }

    #[test]
    fn metric_notes_merge_only_where_every_column_has_its_metric() {
        let card = |heads: &[&str], notes: &[&str]| {
            let grid = [[&["Setting"][..], heads].concat(), std::iter::once("a").chain(heads.iter().map(|_| "0.5")).collect()];
            let grid: Vec<&[&str]> = grid.iter().map(Vec::as_slice).collect();
            let mut rc = record(&grid);
            rc.cards[0].notes = words(notes);
            let s = snap(&rc);
            (all(&s).remove(0), variants(&s), s)
        };
        let notes = ["Values are AUROC.", "Localization, FROC for wug finding.", "Blick net saw wugs only."];
        let heads = ["Wugitis^1", "Zorpitis^1", "Localization^2", "Tail localization^2^3"];
        let (merged, every, s) = card(&heads, &notes);
        assert_eq!(texts(&merged), ["Values are AUROC except for localization measures, which report FROC for wug finding.", "Blick net saw wugs only."]);
        assert!(merged.notes[0].anchors.is_empty(), "about the whole table");
        assert_eq!(verify_sources(&s, &merged), Ok(()));
        // the headings are tried first, and there nothing is merged away
        let folded = every.iter().find(|c| c.id.ends_with(FOLDED)).expect("folds");
        assert_eq!(heads_of(folded)[0][1..3], ["Wugitis AUROC", "Zorpitis AUROC"]);
        assert_eq!(texts(folded), ["Localization, FROC for wug finding.", "Blick net saw wugs only."]);
        for (heads, notes) in [
            // a column of no told metric
            (&["Wugitis^1", "Zorpitis^1", "Localization^2", "Count"][..], &notes[..]),
            // the exception's name does not single its columns out
            (&["Wugitis^1", "Zorpitis^1", "Boxes^2", "Tail localization^2"], &notes),
            (&["Wugitis localization^1", "Zorpitis^1", "Localization^2", "Tail localization^2"], &notes),
            // a heading that names another metric
            (&["Wugitis^1", "Accuracy^1", "Localization^2", "Tail localization^2"], &notes),
        ] {
            let (plain, _, _) = card(heads, notes);
            assert!(plain.notes.iter().any(|n| n.text == "Values are AUROC."), "{heads:?}: {:?}", plain.notes);
        }
    }

    // the program's `95% CI.` and what the text left of the method note said one level twice
    #[test]
    fn one_level_stands_once_for_the_same_columns() {
        let mut rc = record(&[&["Method", "Sensitivity", "Specificity"], &["a", "61.0% [56.0, 66.0]", "62.0% [57.0, 67.0]"]]);
        let said = "90 percent percentile bootstrap with 1500 patient resamples.";
        rc.cards[0].measure.interval = said.trim_end_matches('.').into();
        let s = snap(&rc);
        let mut tried = 0;
        for c in variants(&s) {
            let proofs: Vec<NoteCoverage> = note_facts(&s, &c).iter().filter_map(|f| verify_note_coverage(f, "p", said)).collect();
            let out = consolidate_notes(&s, &without_covered_notes(&s, &c, &proofs));
            let heads = out.blocks.iter().flat_map(|g| g[0].clone()).collect::<Vec<_>>().join(" ");
            let told = texts(&out).iter().filter(|t| t.contains("90%")).count() + usize::from(heads.contains("90%"));
            assert_eq!(told, 1, "{:?} -> {heads} {:?}", c.notes, out.notes);
            assert!(!proofs.is_empty());
            tried += 1;
        }
        assert!(tried > 2);
        // another level, another kind of interval or other columns are other facts
        let kept = |notes: &[(&str, &[usize])]| {
            let s = snap(&record(&[&["Method", "Sensitivity", "Specificity"], &["a", "0.8", "0.7"]]));
            let mut c = all(&s).remove(0);
            c.notes = notes.iter().enumerate().map(|(i, (text, at))| TableNote { id: i + 1, text: text.to_string(), anchors: at.iter().map(|&c| (0, 0, c)).collect(), entries: vec![] }).collect();
            consolidate_notes(&s, &c).notes.len()
        };
        assert_eq!(kept(&[("90% CI.", &[1, 2]), ("90% intervals.", &[1, 2])]), 1);
        assert_eq!(kept(&[("90% intervals.", &[1, 2]), ("90% CrI.", &[1, 2])]), 1);
        for apart in [[("90% CI.", &[1, 2][..]), ("95% intervals.", &[1, 2][..])], [("90% CI.", &[1][..]), ("90% intervals.", &[2][..])], [("90% CI.", &[1, 2][..]), ("90% intervals.", &[2][..])], [("90% CI.", &[1, 2][..]), ("90% CrI.", &[1, 2][..])]] {
            assert_eq!(kept(&apart), 2, "{apart:?}");
        }
    }

    // ---- amend12: told once ----

    fn heads_of(c: &Candidate) -> Vec<Vec<String>> {
        c.blocks.iter().map(|g| g[0].clone()).collect()
    }

    fn texts(c: &Candidate) -> Vec<&str> {
        c.notes.iter().map(|n| n.text.as_str()).collect()
    }

    #[test]
    fn mixed_units_never_share_percent() {
        let grid: &[&[&str]] = &[&["Model", "Sensitivity", "Specificity", "Alarms^1"], &["a", "91.2% [88.0%, 94.0%]", "40.1% [36.0%, 44.0%]", "57"], &["b", "88.0% [84.0%, 92.0%]", "52.3% [48.0%, 56.0%]", "61"]];
        let mut rc = record(grid);
        rc.cards[0].measure.interval = String::new();
        rc.cards[0].notes = words(&["Alarms per 1,000 wug images."]);
        let s = snap(&rc);
        let plain = all(&s).remove(0);
        assert!(texts(&plain).contains(&"Values are percentages."), "{:?}", plain.notes);
        // the caption does not say what is counted per 1,000: the note stays whole
        let folded = fold_into_heads(&s, &plain).expect("the percent moves");
        assert!(folded.id.ends_with(FOLDED) && verify_sources(&s, &folded) == Ok(()), "{:?}", verify_sources(&s, &folded));
        assert_eq!(heads_of(&folded), [["Model", "Sensitivity (%)", "Specificity (%)", "Alarms"]]);
        assert_eq!(texts(&folded), ["Alarms per 1,000 wug images."]);
        rc.cards[0].caption = "Zorp models on wug images.".into();
        let s = snap(&rc);
        let folded = fold_into_heads(&s, &plain).expect("both move");
        assert_eq!(heads_of(&folded), [["Model", "Sensitivity (%)", "Specificity (%)", "Alarms/1,000"]]);
        assert!(folded.notes.is_empty() && verify_sources(&s, &folded) == Ok(()), "{:?}", folded.notes);
        // the variants offer it first, and the plain one to fall back on
        let all = variants(&s);
        assert!(all[0].id.ends_with(FOLDED) && !all[1].id.ends_with(FOLDED), "{:?}", all.iter().map(|c| &c.id).collect::<Vec<_>>());
    }

    #[test]
    fn a_metric_is_said_over_its_values_never_over_the_row_names() {
        let mut rc = record(&[&["Setting", "Wugitis^1", "Zorpitis^1"], &["a", "0.8", "0.7"]]);
        rc.cards[0].notes = words(&["Values are AUROC."]);
        let s = snap(&rc);
        let folded = fold_into_heads(&s, &all(&s)[0]).expect("moves");
        assert_eq!(heads_of(&folded), [["Setting", "Wugitis AUROC", "Zorpitis AUROC"]]);
        assert!(folded.notes.is_empty() && verify_sources(&s, &folded) == Ok(()));
        // one measure never goes into the heading of another: the note stays, at exactly its columns
        let mut rc = record(&[&["Setting", "FROC^1", "Zorpitis^1"], &["a", "0.8", "0.7"]]);
        rc.cards[0].notes = words(&["Values are AUROC."]);
        let s = snap(&rc);
        let plain = all(&s).remove(0);
        assert_eq!(fold_into_heads(&s, &plain), None);
        assert_eq!((plain.notes[0].text.as_str(), columns_of(&plain.notes[0])), ("Values are AUROC.", BTreeSet::from([(0, 1), (0, 2)])));
        // another measure in the block: each heading says its own, the block's label nothing
        let mut rc = record(&[&["Setting", "Wugitis^1", "Zorpitis"], &["a", "0.8", "0.7"]]);
        rc.cards[0].notes = words(&["Values are AUROC."]);
        let s = snap(&rc);
        let folded = fold_into_heads(&s, &all(&s)[0]).expect("moves");
        assert_eq!(heads_of(&folded), [["Setting", "Wugitis AUROC", "Zorpitis"]]);
        assert!(folded.notes.is_empty() && verify_sources(&s, &folded) == Ok(()));
        // a measure built from others keeps its definition under the longer heading
        let mut rc = record(&[&["Setting", "Tail-average wugitis^1^2", "Zorpitis"], &["a", "0.8", "0.7"]]);
        rc.cards[0].notes = words(&["Values are AUROC.", "Tail-average wugitis, taken over the last wugs."]);
        let s = snap(&rc);
        let folded = fold_into_heads(&s, &all(&s)[0]).expect("moves");
        assert_eq!(heads_of(&folded)[0][1], "Tail-average wugitis AUROC");
        assert!(!triggered_codes(&s, &folded).contains("missing_measure_definition"), "{:?}", folded.notes);
    }

    #[test]
    fn caption_definition_removes_only_matching_note() {
        let card = |caption: &str, notes: &[&str]| {
            let mut rc = record(&[&["Model", "ECE^1", "NPV^2"], &["a", "0.1", "0.7"]]);
            rc.cards[0].caption = caption.into();
            rc.cards[0].notes = words(notes);
            let s = snap(&rc);
            let c = all(&s).remove(0);
            c.notes.iter().map(|n| n.text.clone()).collect::<Vec<_>>()
        };
        let apart = ["ECE, expected calibration error.", "NPV, negative predictive value."];
        for caption in ["Expected calibration error (ECE) of zorp models.", "ECE (expected calibration error) of zorp models."] {
            assert_eq!(card(caption, &apart), ["NPV, negative predictive value."], "{caption}");
        }
        // one list keeps what the caption does not say
        assert_eq!(card("Expected calibration error (ECE) of zorp models.", &["ECE, expected calibration error; NPV, negative predictive value.", "Wugs."]), ["NPV, negative predictive value.", "Wugs."]);
        // another expansion, the words alone, or two of them
        for caption in ["Estimated cluster error (ECE) of zorp models.", "Expected calibration error of zorp models.", "Expected calibration error (ECE) and early call error (ECE)."] {
            assert_eq!(card(caption, &apart), ["ECE, expected calibration error; NPV, negative predictive value."], "{caption}");
        }
        // one short form with two expansions is not listed once
        let two = ["ECE, expected calibration error.", "ECE, early call error."];
        assert_eq!(card("Wugs.", &two), two);
        let facts = named(&NETS, &["Zorp net", "Wug net", "Dax net"]);
        assert!(caption_covers_fact("Values of the fine-tuned network from Blick (Zorp net).", &facts[0]));
        assert!(!caption_covers_fact("Values of the fine-tuned network from Blick.", &facts[0]));
        assert!(!caption_covers_fact("Values of the fine-tuned network from Blick (Zorp net).", &facts[1]));
    }

    #[test]
    fn difference_keeps_operands_and_direction() {
        let card = |caption: &str| {
            let mut rc = record(&[&["Comparator", "Wugitis^1^2", "Zorpitis^1^2"], &["Blick net", "0.1", "0.2"]]);
            rc.cards[0].caption = caption.into();
            rc.cards[0].notes = words(&["Values are differences in AUROC.", "Differences are comparator minus wug net."]);
            let s = snap(&rc);
            all(&s).remove(0).notes.iter().map(|n| n.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(card("Paired AUROC differences of zorp comparators relative to the wug net."), ["Differences are comparator minus wug net."]);
        // no metric, no difference or no compared in the caption
        for caption in ["Paired differences relative to the wug net.", "AUROC of zorp comparators and the wug net.", "Paired AUROC differences."] {
            assert_eq!(card(caption).len(), 2, "{caption}");
        }
        // the direction note that names both rows in full makes their own notes a repeat
        let grid: &[&[&str]] = &[&["Setting", "AUROC"], &["Zorp net without blick masks", "0.7"], &["Zorp net with blick masks", "0.8"], &["Difference", "0.1"]];
        let mut rc = record(grid);
        rc.terms = vec![name("Zorp net without blick masks", "Without masks"), name("Zorp net with blick masks", "With masks")];
        rc.cards[0].notes = words(&["Differences are Zorp net with blick masks minus Zorp net without blick masks."]);
        let s = snap(&rc);
        let c = all(&s).remove(0);
        assert_eq!(c.blocks[0].iter().skip(1).map(|r| r[0].as_str()).collect::<Vec<_>>(), ["Without masks", "With masks", "Difference"]);
        assert_eq!(texts(&c), ["Differences are Zorp net with blick masks minus Zorp net without blick masks."]);
        // one short name neither side holds alone: the rows keep their own notes
        rc.terms = vec![name("Zorp net without blick masks", "Plain"), name("Zorp net with blick masks", "With masks")];
        let s = snap(&rc);
        assert_eq!(all(&s)[0].notes.len(), 3);
    }

    #[test]
    fn metric_note_requires_matching_scope() {
        let card = |grid: &[&[&str]], notes: &[&str]| {
            let mut rc = record(grid);
            rc.cards[0].notes = words(notes);
            let s = snap(&rc);
            all(&s).remove(0).notes.iter().map(|n| n.text.clone()).collect::<Vec<_>>()
        };
        let grid: &[&[&str]] = &[&["Setting", "Finding^1^2", "Tail finding^1^2", "Overall"], &["a", "0.5", "0.4", "0.9"]];
        let notes = ["Finding, FROC for wug finding.", "Values are FROC."];
        assert_eq!(card(grid, &notes), ["Finding, FROC for wug finding."]);
        // the metric is said of a column the definition does not explain
        let wider: &[&[&str]] = &[&["Setting", "Finding^1^2", "Tail finding^1^2", "Counting^2"], &["a", "0.5", "0.4", "0.9"]];
        assert_eq!(card(wider, &notes), notes);
        // a word in common is not a definition of the metric
        let other = ["Finding, network tuned for FROC.", "Values are FROC."];
        assert_eq!(card(grid, &other), other);
        // the same note twice is one
        assert_eq!(card(grid, &["Values are FROC.", "Values are FROC."]), ["Values are FROC."]);
    }

    #[test]
    fn a_level_never_opens_an_unrelated_note() {
        let told = |heads: &[&str], other: &str| {
            let (s, c, fact) = noted_intervals(heads, "90% bootstrap confidence intervals with 1500 resamples.");
            let said = "Intervals were 90\\% confidence intervals from a bootstrap with 1500 resamples.";
            let proof = verify_quoted_evidence(&fact, &quoted(&fact, &[said]), "p", said).expect("stated");
            let mut out = without_covered_notes(&s, &c, &[proof]);
            out.notes.push(TableNote { id: 9, text: other.into(), anchors: vec![], entries: vec![] });
            let out = consolidate_notes(&s, &out);
            (s, out)
        };
        for other in ["Wugs were held out.", "NPV, negative predictive value."] {
            let (s, out) = told(&["Wugitis^1", "Zorpitis^1"], other);
            assert_eq!(texts(&out), ["90% CI.", other]);
            assert_eq!(columns_of(&out.notes[0]), BTreeSet::from([(0, 1), (0, 2)]), "its own note keeps its letter");
            // first choice: over its values
            let folded = fold_into_heads(&s, &out).expect("moves");
            assert_eq!(heads_of(&folded), [["Model", "Wugitis (90% CI)", "Zorpitis (90% CI)"]]);
            assert_eq!(texts(&folded), [other]);
            assert_eq!(verify_sources(&s, &folded), Ok(()));
        }
        // at some columns only: those and no other
        let (s, mut out) = told(&["Wugitis^1", "Zorpitis^1"], "Wugs were held out.");
        out.notes[0].anchors = vec![(0, 0, 1)];
        let folded = fold_into_heads(&s, &out).expect("moves");
        assert_eq!(heads_of(&folded), [["Model", "Wugitis (90% CI)", "Zorpitis"]]);
    }

    #[test]
    fn a_level_joins_the_number_format_note_of_its_own_columns() {
        let card = |values: [&str; 2]| {
            let mut rc = record(&[&["Model", "Sensitivity^1", "Specificity^1"], &["a", values[0], values[1]]]);
            rc.cards[0].measure.interval = "90% CI".into();
            rc.cards[0].notes = words(&["90% bootstrap confidence intervals with 1500 resamples."]);
            let s = snap(&rc);
            let c = all(&s).remove(0);
            let fact = note_facts(&s, &c).into_iter().find(|f| f.kind == NoteKind::Interval).unwrap();
            let said = "Intervals were 90\\% confidence intervals from a bootstrap with 1500 resamples.";
            let proof = verify_quoted_evidence(&fact, &quoted(&fact, &[said]), "p", said).expect("stated");
            let out = without_covered_notes(&s, &c, &[proof]);
            (s, out)
        };
        // second choice: with the number format of the same columns
        let (s, out) = card(["91.0% [88.0, 93.0]", "40.0% [36.0, 44.0]"]);
        assert_eq!(texts(&out), ["Values are percentages (90% CI)."]);
        assert_eq!(verify_sources(&s, &out), Ok(()));
        // and first choice still over the values
        let folded = fold_into_heads(&s, &out).expect("moves");
        assert_eq!(heads_of(&folded), [["Model", "Sensitivity (%, 90% CI)", "Specificity (%, 90% CI)"]]);
        assert!(folded.notes.is_empty() && verify_sources(&s, &folded) == Ok(()), "{:?}", folded.notes);
        // a heading too long for both still has its unit, and the level is a note of its own
        let units = fold(&s, &out, false).expect("moves");
        assert_eq!(heads_of(&units), [["Model", "Sensitivity (%)", "Specificity (%)"]]);
        assert_eq!(texts(&units), ["90% CI."]);
        assert!(units.id.ends_with(FOLDED) && units.id != folded.id && verify_sources(&s, &units) == Ok(()), "{}", units.id);
        // another scope keeps the two apart
        let (_, out) = card(["91.0% [88.0, 93.0]", "4.0 [3.6, 4.4]"]);
        assert_eq!(texts(&out), ["90% CI.", "Values are percentages."], "{:?}", out.notes);
    }

    #[test]
    fn main_compared_and_two_table_names_are_shared() {
        let mut rc = record(&[&["Finding", "Fine-tuned wug network", "Zero-shot blick network"], &["a", "0.8", "0.7"]]);
        rc.terms = vec![name("Fine-tuned wug network", "Wug net"), name("Zero-shot blick network", "Blick net")];
        rc.cards[0].measure.delta = "fine-tuned wug network minus the other".into();
        let s = snap(&rc);
        let facts = note_facts(&s, &all(&s)[0]);
        let shared = |facts: &[NoteFact], name: &str| facts.iter().find(|f| f.subject == name).map(|f| f.shared);
        assert_eq!((shared(&facts, "Wug net"), shared(&facts, "Blick net")), (Some(true), Some(false)), "{facts:?}");
        let mut again = facts.clone();
        again.iter_mut().for_each(|f| f.table_labels = vec!["tab:u".into()]);
        let merged = merge_facts(facts.iter().cloned().chain(again).collect());
        assert_eq!(shared(&merged, "Blick net"), Some(true));
        let mut told = facts.clone();
        mark_shared_names(&mut told, "The Blick net was held against it.");
        assert_eq!(shared(&told, "Blick net"), Some(true));
    }
}
