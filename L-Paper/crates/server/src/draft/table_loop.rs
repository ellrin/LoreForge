//! 逐表修復: every confirmed card table is laid out by the program, measured with TeX in one batch,
//! given to a model only when nothing the program can make fits (at most two calls a table), and
//! written into the paper from one decision. No step here waits for TeX or a model while it holds
//! [`super::LOCK`].

use super::{ds, engine, engines, Ctx, Session};
use crate::Shared;
use pc_core::compose::Prompt;
use pc_core::draft::card::{heading_note, RecordCard, TableLimits};
use pc_core::draft::session::content_hash;
use pc_core::table_compliance::{
    self as tc, Candidate, ClassTableSizes, ComplianceReport, DecisionStatus, Destination, MeasuredLayout, RenderCandidate, TableDecision, TableProposal, TableSnapshot, TableTypePolicy, TableTypeRules, Variant, Violation,
};
use pc_core::table_layout::DocGeometry;
use pc_core::textable::{self, TexTable};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

pub(crate) type TableDecisions = HashMap<String, TableDecision>;

// ── what the loop drives ─────────────────────────────────

type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// The layout and TeX functions the loop drives; tests put stand-ins here (no TeX, no journal class).
#[derive(Clone, Copy)]
pub(crate) struct Tools {
    pub render: fn(&Candidate, &TexTable, &DocGeometry, &TableTypePolicy) -> Result<Vec<RenderCandidate>, String>,
    pub fits: fn(&MeasuredLayout, &TableTypePolicy) -> bool,
    pub caption: fn(&str) -> String,
    pub class_sizes: fn(PathBuf) -> Later<Result<ClassTableSizes, String>>,
    pub measure: fn(PathBuf, Vec<RenderCandidate>) -> Later<Result<Vec<MeasuredLayout>, String>>,
    /// The lines each layout's caption takes at the width its table is set in.
    pub caption_lines: fn(PathBuf, Vec<RenderCandidate>) -> Later<Result<Vec<usize>, String>>,
    /// A table the author put in by hand: why it does not fit, if it does not.
    pub manual: fn(PathBuf, TexTable) -> Later<Result<Option<String>, String>>,
}

fn real_class_sizes(paper: PathBuf) -> Later<Result<ClassTableSizes, String>> {
    Box::pin(async move { crate::texmeasure::measure_class_sizes(&paper).await })
}

fn real_measure(paper: PathBuf, renders: Vec<RenderCandidate>) -> Later<Result<Vec<MeasuredLayout>, String>> {
    Box::pin(async move { crate::texmeasure::measure_batch(&paper, &renders).await })
}

fn real_caption_lines(paper: PathBuf, renders: Vec<RenderCandidate>) -> Later<Result<Vec<usize>, String>> {
    Box::pin(async move { crate::texmeasure::caption_lines(&paper, &renders).await })
}

fn real_manual(paper: PathBuf, table: TexTable) -> Later<Result<Option<String>, String>> {
    Box::pin(async move {
        let style = table.style.as_deref().and_then(crate::find_style).or_else(|| crate::find_style("booktabs")).expect("booktabs style");
        let base = if table.style.is_some() { style.look.env.clone() } else { "table".into() };
        let measured = crate::texmeasure::measure(&paper, &table).await?;
        let advice = textable::advise(&table, &style.limits, &base, &measured);
        Ok((!advice.ok).then_some(advice.reason))
    })
}

const REAL: Tools = Tools {
    render: pc_core::table_layout::render_candidates,
    fits: pc_core::table_layout::fits,
    caption: pc_core::table_layout::tex_safe,
    class_sizes: real_class_sizes,
    measure: real_measure,
    caption_lines: real_caption_lines,
    manual: real_manual,
};

#[cfg(test)]
thread_local! {
    pub(crate) static STAND_INS: std::cell::Cell<Option<Tools>> = const { std::cell::Cell::new(None) };
}

fn tools() -> Tools {
    #[cfg(test)]
    if let Some(t) = STAND_INS.with(std::cell::Cell::get) {
        return t;
    }
    REAL
}

// ── choosing ─────────────────────────────────────────────

/// Candidate order: a threshold note or total notes over their line limit, moved measures, cut penalty,
/// blocks, spanning, body size, note size, main column moved, triggers, footnote
/// text, column spacing, imbalance, then the fixed ids. Smaller is better.
type Rank = ((bool, bool, bool, usize, usize), usize, i64, bool, i64, bool, usize, usize, i64, ((usize, usize), usize), String, String);

/// The column the card's measure names, else the first one of values.
fn main_column(source: &TableSnapshot) -> usize {
    let name = source.card.measure.name.trim().to_lowercase();
    let head = source.grid.first().map(Vec::as_slice).unwrap_or_default();
    (1..head.len()).find(|&c| !name.is_empty() && heading_note(&head[c]).0.to_lowercase().contains(&name)).unwrap_or(1)
}

/// Whether a value of the main column went to a footnote.
// the measure the table is there for must not be read in small print under it
fn main_noted(source: &TableSnapshot, candidate: &Candidate) -> bool {
    let column = main_column(source);
    let Some(name) = source.grid.first().and_then(|r| r.get(column)).map(|h| heading_note(h).0.to_string()) else { return false };
    let main: BTreeSet<&str> = source.cells.iter().filter(|c| c.column == name).map(|c| c.id.as_str()).collect();
    candidate.placements.iter().any(|p| main.contains(p.source.as_str()) && matches!(p.destination, Destination::Note { .. }))
}

/// Whether a value of the main column left its place (another block, another column, a footnote).
fn main_moved(source: &TableSnapshot, candidate: &Candidate) -> bool {
    let column = main_column(source);
    let Some(name) = source.grid.first().and_then(|r| r.get(column)).map(|h| heading_note(h).0.to_string()) else { return false };
    let main: BTreeSet<&str> = source.cells.iter().filter(|c| c.column == name).map(|c| c.id.as_str()).collect();
    candidate.placements.iter().any(|p| main.contains(p.source.as_str()) && !matches!(p.destination, Destination::Body { block: 0, column: c, .. } if c == column))
}

fn footnote_chars(candidate: &Candidate) -> usize {
    candidate.notes.iter().map(|n| n.text.chars().count() + n.entries.iter().map(|e| e.row.chars().count() + e.column.chars().count() + e.value.chars().count()).sum::<usize>()).sum()
}

fn rank(source: &TableSnapshot, candidate: &Candidate, render: &RenderCandidate, m: &MeasuredLayout, report: &ComplianceReport) -> Rank {
    let widths: Vec<usize> = candidate.blocks.iter().map(|b| b.first().map_or(0, Vec::len)).collect();
    let imbalance = widths.iter().max().copied().unwrap_or(0) - widths.iter().min().copied().unwrap_or(0);
    let thousandth = |x: f64| (x * 1000.0).round() as i64;
    (
        // amend10: thresholds that do not fit a short note go to a part of the table instead;
        // Without preferring layouts within NOTE_LINES before fewer blocks, an abbreviated 1-block
        // table with 5-line notes beats a 2-block table whose notes fit within 4 lines.
        // Astra: every measure in the body goes before fewer blocks; which one carries a claim is not known
        // compared values part from their difference only where no layout that stands keeps them together
        // Without also preferring layouts within NOTE_BUDGET when note_lines exceeds NOTE_LINES,
        // an abbreviated 1-block table with 5 notes & 7 lines beats a 2-block table within 3 notes.
        // Keeping this gated on note_lines > NOTE_LINES preserves 1-block tables whose notes can move into captions.
        (
            series_over(candidate, m),
            m.note_lines.is_some_and(|n| n > tc::NOTE_LINES),
            m.note_lines.is_some_and(|n| n > tc::NOTE_LINES) && candidate.notes.len() > tc::NOTE_BUDGET,
            tc::moved_measures(source, candidate),
            tc::cut_penalty(source, candidate).0,
        ),
        candidate.blocks.len(),
        // Astra: spanning both columns goes before a smaller type; at one size a single column goes first
        -thousandth(render.font_pt),
        render.table.env == "table*",
        // a note as large as the body reads as part of the table: any smaller one goes before it
        // A folded twin that left no note lost to its own small note, so no unit ever reached a heading.
        -(m.note_pt.filter(|n| n + 0.05 < m.body_pt).or((m.note_pt.is_none() && candidate.id.ends_with(tc::FOLDED)).then_some(m.body_pt)).unwrap_or(0.0) * 10.0).round() as i64,
        main_moved(source, candidate),
        // lines over the budget count one each: the longer the notes, the further back
        report.triggers.len() + m.note_lines.map_or(0, |n| n.saturating_sub(tc::NOTE_LINES)),
        footnote_chars(candidate),
        -thousandth(render.colsep_pt),
        // what is read together stays in one block before the blocks are even
        (tc::cut_penalty(source, candidate), imbalance),
        candidate.id.clone(),
        render.id.clone(),
    )
}

/// Lines a note listing the thresholds may take.
// amend10: a longer series under a narrow table reads as a second table in small print.
const SERIES_LINES: usize = 3;

/// Whether thresholds stand in a note under the table.
fn thresholds_noted(candidate: &Candidate) -> bool {
    tc::classify_notes(candidate).iter().any(|(_, kind)| *kind == pc_core::table_compliance::NoteKind::Threshold)
}

/// The verdict on the lines of the chosen layout's notes: the whole area as TeX set it against
/// [`tc::NOTE_LINES`], the threshold note's own lines counted apart and held to [`SERIES_LINES`].
// Ranking takes every other note for one line, which blames a long footnote on the threshold note.
fn verdict(report: &mut ComplianceReport, total: usize, series: usize) {
    // the number of notes stays as it was counted: only what was said about lines is said again
    report.triggers.retain(|v| !(v.code == "note_budget_exceeded" && (v.detail.starts_with("表註") || v.detail.starts_with("閾值表註"))));
    let mut over = |lines: usize, limit: usize, detail: String| {
        if lines > limit {
            report.triggers.push(Violation { code: "note_budget_exceeded".into(), row: None, column: None, actual: lines as f64, limit: limit as f64, detail });
        }
    };
    over(series, SERIES_LINES, format!("閾值表註超過 {SERIES_LINES} 行"));
    let rest = total.saturating_sub(series);
    over(rest, tc::NOTE_LINES, format!("表註 {rest} 行"));
}

/// The chosen layout with only its threshold note under it: the same body, so the note is as wide.
fn series_probe(w: &Work, geom: &DocGeometry, candidate: &Candidate, render: &RenderCandidate) -> Option<RenderCandidate> {
    let thresholds: BTreeSet<usize> = tc::classify_notes(candidate).into_iter().filter(|(_, kind)| *kind == pc_core::table_compliance::NoteKind::Threshold).map(|(id, _)| id).collect();
    let only = Candidate { notes: candidate.notes.iter().filter(|n| thresholds.contains(&n.id)).cloned().collect(), ..candidate.clone() };
    let set = (tools().render)(&only, &w.base, geom, &w.source.type_policy).ok()?;
    let same = set.into_iter().find(|r| r.table.env == render.table.env && r.font_pt == render.font_pt && r.colsep_pt == render.colsep_pt)?;
    Some(RenderCandidate { id: format!("{}|series", render.id), table: TexTable { after: same.table.after, ..render.table.clone() }, ..render.clone() })
}

/// Gives every placed table with a threshold note its [`verdict`]; one TeX batch for the whole paper.
async fn note_verdicts(paper: &Path, geom: &DocGeometry, decided: &mut [(Work, TableDecision)]) {
    let mut asked: Vec<(usize, usize)> = vec![];
    let mut probes = vec![];
    for (i, (w, d)) in decided.iter_mut().enumerate() {
        if !matches!(d.status, DecisionStatus::Passed | DecisionStatus::Rotated) {
            continue;
        }
        let Some(render) = d.chosen.as_ref().and_then(|id| w.renders.iter().find(|r| &r.id == id)) else { continue };
        let Some(candidate) = w.candidates.iter().find(|c| c.id == render.candidate_id) else { continue };
        let Some(total) = w.measured.iter().find(|m| m.id == render.id).and_then(|m| m.note_lines) else { continue };
        if !thresholds_noted(candidate) {
            continue;
        }
        if tc::classify_notes(candidate).iter().all(|(_, kind)| *kind == pc_core::table_compliance::NoteKind::Threshold) {
            verdict(&mut d.report, total, total);
        } else if let Some(probe) = series_probe(w, geom, candidate, render) {
            asked.push((i, total));
            probes.push(probe);
        }
    }
    if probes.is_empty() {
        return;
    }
    let ids: Vec<String> = probes.iter().map(|p| p.id.clone()).collect();
    let measured = (tools().measure)(paper.to_path_buf(), probes).await.unwrap_or_default();
    for ((i, total), id) in asked.into_iter().zip(ids) {
        let d = &mut decided[i].1;
        match measured.iter().find(|m| m.id == id).and_then(|m| m.note_lines) {
            Some(series) => verdict(&mut d.report, total, series),
            // the estimate of the ranking then stands, and it is said to be one
            None => d.warnings.push(format!("{} · 閾值表註的行數量不到，表註行數按其他表註各一行估計", d.label)),
        }
    }
}

/// Which of `moved`, layouts whose caption took over a note, print a caption at most one line longer
/// than the card's own (`base`'s), set at the same width and size. None does where that cannot be counted.
// A unit bought with two more lines of caption is no gain on the note it replaces.
async fn captions_hold(paper: &Path, moved: &[(&TexTable, &RenderCandidate)]) -> Vec<bool> {
    if moved.is_empty() {
        return vec![];
    }
    let pairs: Vec<RenderCandidate> = moved
        .iter()
        .flat_map(|&(base, r)| [RenderCandidate { id: format!("{}|card", r.id), table: TexTable { caption: base.caption.clone(), ..r.table.clone() }, ..r.clone() }, r.clone()])
        .collect();
    match (tools().caption_lines)(paper.to_path_buf(), pairs).await {
        Ok(lines) if lines.len() == 2 * moved.len() => lines.chunks(2).map(|x| x[1] <= x[0] + 1).collect(),
        _ => vec![false; moved.len()],
    }
}

/// A placed table over the note budget may say a unit or a level in its caption instead: the layout that
/// stands, in the same environment, type and spacing, with those notes gone. One TeX batch for the
/// layouts of all tables and one for their captions; a table inside the budget costs neither.
async fn move_into_captions(paper: &Path, geom: &DocGeometry, decided: &mut [(Work, TableDecision)]) {
    let mut asked: Vec<(usize, Candidate, RenderCandidate)> = vec![];
    for (i, (w, d)) in decided.iter().enumerate() {
        if d.status != DecisionStatus::Passed {
            continue;
        }
        let Some(render) = d.chosen.as_ref().and_then(|id| w.renders.iter().find(|r| &r.id == id)) else { continue };
        let (Some(candidate), Some(m)) = (w.candidates.iter().find(|c| c.id == render.candidate_id), w.measured.iter().find(|m| m.id == render.id)) else { continue };
        // the lines TeX counted take the place of the estimate from the characters
        let over = candidate.notes.len() > tc::NOTE_BUDGET || m.note_lines.map_or_else(|| !tc::within_note_budget(&w.source, candidate, m.available_pt), |n| n > tc::NOTE_LINES);
        if !over {
            continue;
        }
        for moved in tc::caption_moves(&w.source, candidate) {
            let set = (tools().render)(&moved, &w.base, geom, &w.source.type_policy).unwrap_or_default();
            let same = set.into_iter().filter(|r| r.table.env == render.table.env && r.font_pt == render.font_pt && r.colsep_pt == render.colsep_pt).min_by_key(|r| (note_size(r) - note_size(render)).abs());
            asked.extend(same.map(|r| (i, moved, r)));
        }
    }
    if asked.is_empty() {
        return;
    }
    let measured = (tools().measure)(paper.to_path_buf(), asked.iter().map(|x| x.2.clone()).collect()).await.unwrap_or_default();
    let mut fitting = vec![];
    for (i, candidate, render) in asked {
        match measured.iter().find(|m| m.id == render.id) {
            Some(m) => fitting.push((i, candidate, render, m.clone())),
            None => decided[i].0.reject(&candidate.id, "版面量不到，表註留著"),
        }
    }
    // fewest notes, then fewest lines, then as the moves are listed
    fitting.sort_by_key(|(i, c, _, m)| (*i, c.notes.len(), m.note_lines));
    let pairs: Vec<(&TexTable, &RenderCandidate)> = fitting.iter().map(|(i, _, r, _)| (&decided[*i].0.base, r)).collect();
    let holds = captions_hold(paper, &pairs).await;
    let mut done = BTreeSet::new();
    for ((i, candidate, render, m), holds) in fitting.into_iter().zip(holds) {
        let (w, d) = &mut decided[i];
        if done.contains(&i) {
            continue;
        }
        if !holds {
            w.reject(&candidate.id, "表題會多出超過一行，或量不到，表註留著");
            continue;
        }
        let id = candidate.id.clone();
        w.candidates.push(candidate);
        w.renders.push(render);
        w.measured.push(m);
        match w.choose_only(&id) {
            Some(mut next) => {
                next.warnings = std::mem::take(&mut d.warnings);
                *d = next;
                done.insert(i);
            }
            None => {
                w.candidates.pop();
                w.renders.pop();
                w.measured.pop();
                w.reject(&id, "量出來放不下，表註留著");
            }
        }
    }
}

/// Whether a threshold note may be over [`SERIES_LINES`]. TeX counts the notes together, so every other
/// note is taken for one line: alone the count is exact, beside long notes it can only err as over.
fn series_over(candidate: &Candidate, m: &MeasuredLayout) -> bool {
    thresholds_noted(candidate) && m.note_lines.is_some_and(|n| n.saturating_sub(candidate.notes.len() - 1) > SERIES_LINES)
}

/// The lines TeX counted take the place of the estimate from the characters. More than the budget marks
/// the layout and never rejects it: nothing is dropped to meet a number.
fn counted(mut report: ComplianceReport, candidate: &Candidate, m: &MeasuredLayout) -> ComplianceReport {
    let Some(lines) = m.note_lines else { return report };
    if series_over(candidate, m) {
        report.triggers.push(Violation { code: "note_budget_exceeded".into(), row: None, column: None, actual: lines as f64, limit: SERIES_LINES as f64, detail: format!("閾值表註超過 {SERIES_LINES} 行") });
    }
    report.triggers.retain(|v| !(v.code == "note_budget_exceeded" && v.limit == tc::NOTE_LINES as f64));
    if lines > tc::NOTE_LINES {
        report.triggers.push(Violation { code: "note_budget_exceeded".into(), row: None, column: None, actual: lines as f64, limit: tc::NOTE_LINES as f64, detail: format!("表註 {lines} 行") });
    }
    report
}

/// One candidate's layout in the running.
type Standing<'a> = (Rank, &'a RenderCandidate, ComplianceReport);

/// `new` replaces its candidate's layout only with a larger type, the same type in one column instead
/// of two, or notes smaller than the body instead of as large: otherwise the one listed first stays.
fn stand<'a>(of: &mut BTreeMap<&'a str, Standing<'a>>, id: &'a str, new: Standing<'a>) {
    let level = |r: &RenderCandidate| pc_core::table_layout::note_pt(r).is_some_and(|n| n + 0.05 >= r.font_pt);
    let place = |x: &Standing| (-(x.1.font_pt * 1000.0).round() as i64, x.1.table.env == "table*", level(x.1));
    if of.get(id).is_none_or(|old| place(&new) < place(old)) {
        of.insert(id, new);
    }
}

/// A decision that puts nothing into the paper.
fn refused(label: &str, source_hash: &str, status: DecisionStatus, warning: String, policy: TableTypePolicy) -> TableDecision {
    TableDecision {
        label: label.into(),
        source_hash: source_hash.into(),
        status,
        chosen: None,
        latex: None,
        packages: vec![],
        report: ComplianceReport::default(),
        measurements: vec![],
        warnings: vec![warning],
        type_policy: policy,
    }
}

fn default_policy() -> TableTypePolicy {
    tc::resolve_table_type(&TableTypeRules::default(), ClassTableSizes::default()).expect("the default sizes agree")
}

fn codes(found: &[Violation]) -> String {
    let mut codes: Vec<&str> = found.iter().map(|v| v.code.as_str()).collect();
    codes.sort_unstable();
    codes.dedup();
    codes.join("、")
}

/// The one way a table's layout is chosen. Every id must join: a measurement of another table, or a
/// missing one, refuses the whole choice. The winner's table is printed exactly as it was measured.
pub(crate) fn choose_table(source: &TableSnapshot, candidates: &[Candidate], renders: &[RenderCandidate], measured: &[MeasuredLayout]) -> Result<TableDecision, String> {
    let label = source.label.as_str();
    let mut by_id: BTreeMap<&str, &Candidate> = BTreeMap::new();
    for c in candidates {
        if by_id.insert(&c.id, c).is_some() {
            return Err(format!("{label}：兩個版本同一個代號 {}", c.id));
        }
    }
    let mut sizes: BTreeMap<&str, &MeasuredLayout> = BTreeMap::new();
    for m in measured {
        if sizes.insert(&m.id, m).is_some() {
            return Err(format!("{label}：同一個排版量了兩次 {}", m.id));
        }
    }
    let mut seen = BTreeSet::new();
    for r in renders {
        if !seen.insert(r.id.as_str()) {
            return Err(format!("{label}：兩個排版同一個代號 {}", r.id));
        }
        if r.label != label || !by_id.contains_key(r.candidate_id.as_str()) {
            return Err(format!("{label}：排版 {} 不屬於這張表的任何版本", r.id));
        }
        if !sizes.contains_key(r.id.as_str()) {
            return Err(format!("{label}：排版 {} 沒有量測結果", r.id));
        }
    }
    if let Some(m) = measured.iter().find(|m| !seen.contains(m.id.as_str())) {
        return Err(format!("{label}：量測結果 {} 對不到任何排版", m.id));
    }

    let (policy, fits) = (source.type_policy, tools().fits);
    let mut reports: BTreeMap<(&str, u64), ComplianceReport> = BTreeMap::new();
    let (mut tried, mut only_width, mut content_ok) = (0, true, false);
    let mut failures: Vec<Violation> = vec![];
    // one candidate's layouts come in the renderer's order of preference: among those that fit, the first one
    // of the largest type in one column stands for it; the renderer lists every column size before the wide one
    let (mut stands, mut turns): (BTreeMap<&str, Standing>, BTreeMap<&str, Standing>) = Default::default();
    for r in renders {
        let (candidate, m) = (by_id[r.candidate_id.as_str()], sizes[r.id.as_str()]);
        let report = reports.entry((candidate.id.as_str(), m.available_pt.to_bits())).or_insert_with(|| tc::inspect(source, candidate, m.available_pt)).clone();
        if !report.failures.is_empty() {
            failures.extend(report.failures);
            continue;
        }
        if main_noted(source, candidate) {
            failures.push(Violation { code: "main_measure_noted".into(), row: None, column: Some(main_column(source)), actual: 1.0, limit: 0.0, detail: "主要測度不能放進表註".into() });
            continue;
        }
        content_ok = true;
        let report = counted(report, candidate, m);
        let ranked = rank(source, candidate, r, m, &report);
        if m.upright {
            tried += 1;
            if fits(m, &policy) {
                stand(&mut stands, &candidate.id, (ranked, r, report));
            } else {
                // would it fit a wider page? then the width is all that is wrong with it
                only_width &= fits(&MeasuredLayout { width_pt: 0.0, one_line: true, ..m.clone() }, &policy);
            }
        } else if policy.allow_rotation && fits(&MeasuredLayout { upright: true, ..m.clone() }, &policy) {
            stand(&mut turns, &candidate.id, (ranked, r, report));
        }
    }
    let mut upright: Vec<Standing> = stands.into_values().collect();
    let mut turned: Vec<Standing> = turns.into_values().collect();
    upright.sort_by(|a, b| a.0.cmp(&b.0));
    turned.sort_by(|a, b| a.0.cmp(&b.0));

    let measurements = measured.to_vec();
    let won = |status: DecisionStatus, r: &RenderCandidate, report: ComplianceReport| {
        let m = sizes[r.id.as_str()];
        let mut warnings: Vec<String> = m.warnings.iter().map(|w| format!("{label} · {w}")).collect();
        if status == DecisionStatus::Rotated {
            warnings.push(format!("{label} · 直式 {} pt 仍放不下，這張表已轉成橫向", m.body_pt));
        }
        // a size under the one the journal or class prefers passes, but the author is told
        for (part, got, wanted) in [("表身", Some(m.body_pt), policy.body.preferred_pt), ("表註", m.note_pt, policy.note.preferred_pt)] {
            if let Some(got) = got.filter(|g| *g < wanted - 0.05) {
                warnings.push(format!("{label} · {part} {got} pt，小於建議的 {wanted} pt"));
            }
        }
        TableDecision {
            label: label.into(),
            source_hash: source.source_hash.clone(),
            status,
            chosen: Some(r.id.clone()),
            latex: Some(textable::render(&r.table).trim_end().to_string()),
            packages: r.packages.clone(),
            report,
            measurements: measurements.clone(),
            warnings,
            type_policy: policy,
        }
    };
    if let Some((_, r, report)) = upright.into_iter().next() {
        return Ok(won(DecisionStatus::Passed, r, report));
    }
    // turning the page is for width alone: a layout that is narrow enough but too tall stays out
    if content_ok && tried > 0 && only_width {
        if let Some((_, r, report)) = turned.into_iter().next() {
            return Ok(won(DecisionStatus::Rotated, r, report));
        }
    }
    let (status, warning) = if content_ok {
        (DecisionStatus::Unplaceable, format!("{label} · 直式放不下（寬度或高度超出版面），保留待補框"))
    } else if failures.is_empty() {
        (DecisionStatus::Unplaceable, format!("{label} · 沒有任何排版可以試，保留待補框"))
    } else {
        (DecisionStatus::InvalidData, format!("{label} · 資料核對沒過（{}），沒有放入", codes(&failures)))
    };
    let mut d = refused(label, &source.source_hash, status, warning, policy);
    d.report.failures = failures;
    d.measurements = measurements;
    Ok(d)
}

// ── asking a model ───────────────────────────────────────

/// The whole input of one call: system, shape asked for and the one table.
// More than this and a small fast model loses the table it is to shorten.
const MODEL_INPUT_CHARS: usize = 10_000;
// The one re-ask of an unusable reply adds a sentence to the input; it stays inside the limit.
const RETRY_ROOM: usize = 400;

const SYSTEM: &str = concat!(
    "You make one table of a research paper fit its page. You only propose names, groups, moves and splits.\n",
    // the program copies every value: a model that writes one can change a result
    "The program copies every value. Never write a number, a value, LaTeX or markup.\n",
    // a short name nobody can read back is a new name to the reader
    "Shorten a heading or row name only with its full wording as `definition`; never merge two different meanings.\n",
    // indices are resolved in the given table, so one change never shifts another
    "Indices count from 0 in the given table; row 0 and column 0 are the labels.\n",
    // every confirmed column stays: moved to the footnote or in exactly one block
    "`blocks` lists the measure columns of each stacked block, in the given order, each column not moved exactly once; empty keeps one block.\n",
    "Reply with one JSON object of the shape asked for.",
);

fn proposal_schema() -> Value {
    let labels = json!({"type": "array", "items": {"type": "object", "additionalProperties": false, "required": ["index", "short", "definition"], "properties": {"index": {"type": "integer"}, "short": {"type": "string"}, "definition": {"type": "string"}}}});
    json!({"type": "object", "additionalProperties": false, "required": ["headings", "rows", "groups", "move_columns", "blocks"], "properties": {
        "headings": labels,
        "rows": labels,
        "groups": {"type": "array", "items": {"type": "object", "additionalProperties": false, "required": ["first_row", "last_row", "label"], "properties": {"first_row": {"type": "integer"}, "last_row": {"type": "integer"}, "label": {"type": "string"}}}},
        "move_columns": {"type": "array", "items": {"type": "integer"}},
        "blocks": {"type": "array", "items": {"type": "array", "items": {"type": "integer"}}},
    }})
}

fn variants_schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["proposals"], "properties": {"proposals": {"type": "array", "maxItems": 3, "items": proposal_schema()}}})
}

fn judge_schema() -> Value {
    let mut proposal = proposal_schema();
    proposal["type"] = json!(["object", "null"]);
    json!({"type": "object", "additionalProperties": false, "required": ["candidate", "proposal"], "properties": {"candidate": {"type": ["string", "null"]}, "proposal": proposal}})
}

fn parse_variants(reply: &str) -> Result<Vec<TableProposal>, String> {
    let v: Value = lore_llm::json::extract_json(reply).ok_or("回覆不是 JSON")?;
    let list = v["proposals"].as_array().ok_or("回覆沒有 proposals")?;
    list.iter().take(3).map(|x| serde_json::from_value(x.clone()).map_err(|e| e.to_string())).collect()
}

enum Ruling {
    Pick(String),
    Propose(Box<TableProposal>),
    Neither,
}

fn parse_ruling(reply: &str) -> Result<Ruling, String> {
    let v: Value = lore_llm::json::extract_json(reply).ok_or("回覆不是 JSON")?;
    if let Some(id) = v["candidate"].as_str().filter(|x| !x.trim().is_empty()) {
        return Ok(Ruling::Pick(id.trim().into()));
    }
    match &v["proposal"] {
        Value::Null if v.get("candidate").is_some() => Ok(Ruling::Neither),
        Value::Object(_) => serde_json::from_value(v["proposal"].clone()).map(|p| Ruling::Propose(Box::new(p))).map_err(|e| e.to_string()),
        _ => Err("回覆沒有 candidate 也沒有 proposal".into()),
    }
}

/// One table as a model reads it: its own names, notes and failed checks, no other table and nothing
/// of the record. `level` drops detail until it fits.
fn table_text(work: &Work, level: usize) -> Value {
    let (source, grid) = (&work.source, &work.source.grid);
    let cut = |s: &str| s.chars().take(if level < 2 { 200 } else { 60 }).collect::<String>();
    let columns: Vec<Value> = grid[0].iter().enumerate().map(|(c, h)| json!([c, cut(heading_note(h).0), grid.iter().skip(1).filter_map(|r| r.get(c)).map(|x| x.chars().count()).max().unwrap_or(0)])).collect();
    let rows: Vec<Value> = grid.iter().enumerate().skip(1).map(|(r, row)| if pc_core::draft::card::is_group_row(row) { json!([r, cut(&row[0]), "group"]) } else { json!([r, cut(&row[0])]) }).collect();
    let mut problems: Vec<String> = work.problems.clone();
    problems.truncate(if level < 1 { 20 } else { 6 });
    let mut out = json!({
        "caption": cut(&source.caption),
        "width_pt": work.width_pt,
        "limits": {"rows": source.limits.rows, "columns": source.limits.cols, "cell_words": source.limits.cell_words},
        "columns [index, name, longest cell]": columns,
        "rows [index, name]": rows,
        "notes": source.card.notes.iter().filter(|n| !n.trim().is_empty()).map(|n| cut(n)).collect::<Vec<_>>(),
        "problems": problems,
    });
    if level < 1 {
        if let Some(row) = grid.iter().skip(1).find(|r| !pc_core::draft::card::is_group_row(r)) {
            out["first row"] = json!(row);
        }
    }
    out
}

/// The prompt within the limit, or none: a table too large is not sent cut in the middle.
fn prompt_within(schema: &Value, user: impl Fn(usize) -> String) -> Option<Prompt> {
    let room = MODEL_INPUT_CHARS - RETRY_ROOM - SYSTEM.chars().count() - schema.to_string().chars().count();
    (0..3).map(user).find(|u| u.chars().count() <= room).map(|user| Prompt { system: SYSTEM.into(), user })
}

/// Counts the calls that really reach an engine (re-asks and fallbacks included).
struct Counted<'a> {
    inner: engine::Live<'a>,
    calls: AtomicUsize,
    /// The table asked about, for its share of a ceiling.
    table: String,
}

#[async_trait::async_trait]
impl engine::Engines for Counted<'_> {
    fn candidates(&self, task: &str, picked: Option<&str>) -> Vec<String> {
        self.inner.candidates(task, picked)
    }
    async fn complete(&self, task: &str, model_ref: &str, prompt: &Prompt, extra: Option<&str>, schema: Value) -> Result<String, String> {
        self.inner.llm.limit.take_rescue(&self.table)?;
        self.calls.fetch_add(1, Ordering::Relaxed);
        self.inner.complete(task, model_ref, prompt, extra, schema).await
    }
    async fn local_context(&self, task: &str) -> Option<u32> {
        self.inner.local_context(task).await
    }
}

/// One table on its way to a decision.
struct Work {
    source: TableSnapshot,
    base: TexTable,
    candidates: Vec<Candidate>,
    renders: Vec<RenderCandidate>,
    measured: Vec<MeasuredLayout>,
    width_pt: f64,
    problems: Vec<String>,
    /// What TeX reads to set this paper's page: the key of its measurements.
    setting: String,
    trace: Trace,
    /// The page's geometry while the rescue cuts are still untried.
    rescue: Option<DocGeometry>,
}

/// What `table-layout.json` keeps beside the decision.
#[derive(Default)]
struct Trace {
    fast_calls: usize,
    strong_calls: usize,
    attempts: usize,
    models: Vec<String>,
    model_seconds: f64,
    probe_seconds: f64,
    rounds: usize,
    rejected: Vec<Value>,
    /// Candidates left before the smallest type: one already measured ranks before anything they could do.
    left: BTreeSet<String>,
    over_budget: bool,
}

/// Layouts of one table past which only those that can still change whether it passes are measured.
// a table that already passes is not set a hundred more ways for a slightly wider spacing
const RENDER_LIMIT: usize = 64;

/// What one TeX, engine and page setup has already measured, by the table as it is set.
// the same layout is not typeset twice
static MEASURED: LazyLock<Mutex<HashMap<(PathBuf, String, String), MeasuredLayout>>> = LazyLock::new(Default::default);

/// The size of a layout's notes, in thousandths of a point; 0 without notes and for notes as large as
/// the body, which are only taken when nothing smaller is there.
fn note_size(r: &RenderCandidate) -> i64 {
    pc_core::table_layout::note_pt(r).filter(|pt| pt + 0.05 < r.font_pt).map_or(0, |pt| (pt * 1000.0).round() as i64)
}

fn turned(r: &RenderCandidate) -> bool {
    r.table.env.starts_with("sideways")
}

/// Type larger first, one column before two: the order in which a candidate's sizes are tried.
fn rung(r: &RenderCandidate) -> (i64, bool) {
    (-(r.font_pt * 1000.0).round() as i64, r.table.env == "table*")
}

impl Work {
    /// Only what was measured can be chosen.
    fn choose(&self) -> Result<TableDecision, String> {
        let ids: BTreeSet<&str> = self.measured.iter().map(|m| m.id.as_str()).collect();
        let renders: Vec<RenderCandidate> = self.renders.iter().filter(|r| ids.contains(r.id.as_str())).cloned().collect();
        choose_table(&self.source, &self.candidates, &renders, &self.measured)
    }

    /// The layouts to measure next, empty when nothing left to measure could change the choice. Upright
    /// first: at the largest type, the widest and the tightest spacing; a wrong width goes to smaller type,
    /// a wrong height first to smaller notes; then the widest spacing that still fits. Turned pages only
    /// when no upright layout passes.
    fn wanted(&mut self) -> Vec<RenderCandidate> {
        let (policy, fits) = (self.source.type_policy, tools().fits);
        let sizes: BTreeMap<&str, &MeasuredLayout> = self.measured.iter().map(|m| (m.id.as_str(), m)).collect();
        // as `fits` for a turned page, whose own upright flag is false by design
        let passes = |m: &MeasuredLayout| fits(&MeasuredLayout { upright: true, ..m.clone() }, &policy);
        let narrow_enough = |m: &MeasuredLayout| fits(&MeasuredLayout { upright: true, height_pt: 0.0, ..m.clone() }, &policy);
        let able: BTreeMap<&str, (usize, usize)> = self
            .candidates
            .iter()
            .filter(|c| tc::inspect(&self.source, c, self.width_pt).failures.is_empty() && !main_noted(&self.source, c))
            .map(|c| (c.id.as_str(), (tc::moved_measures(&self.source, c), c.blocks.len())))
            .collect();
        let spent = self.measured.len() >= RENDER_LIMIT;
        let mut left = BTreeSet::new();
        let mut again = false;
        for sideways in [false, true] {
            let best = self
                .renders
                .iter()
                .filter(|r| turned(r) == sideways && sizes.get(r.id.as_str()).is_some_and(|m| (sideways || m.upright) && passes(m)))
                .filter_map(|r| able.get(r.candidate_id.as_str()).map(|&(moved, blocks)| (moved, blocks, rung(r).0, rung(r).1)))
                .min();
            let mut ask: Vec<RenderCandidate> = vec![];
            for candidate in &self.candidates {
                let own: Vec<&RenderCandidate> = self.renders.iter().filter(|r| r.candidate_id == candidate.id && turned(r) == sideways).collect();
                let rungs: BTreeSet<(i64, bool)> = own.iter().map(|r| rung(r)).collect();
                for (i, step) in rungs.into_iter().enumerate() {
                    let content = able.get(candidate.id.as_str());
                    // every candidate is tried once, so that a failed check is on record
                    if i > 0 && content.is_none() {
                        break;
                    }
                    if let (Some(&(moved, blocks)), Some(best)) = (content, best)
                        && (moved, blocks, step.0, step.1) > best
                    {
                        left.insert(candidate.id.clone());
                        break;
                    }
                    let at: Vec<&RenderCandidate> = own.iter().copied().filter(|r| rung(r) == step).collect();
                    let top = at.iter().map(|r| note_size(r)).max().unwrap_or(0);
                    let seps = || at.iter().filter(|r| note_size(r) == top).map(|r| r.colsep_pt);
                    let (widest, tightest) = (seps().fold(f64::MIN, f64::max), seps().fold(f64::MAX, f64::min));
                    let probes: Vec<&RenderCandidate> = at.iter().copied().filter(|r| note_size(r) == top && (r.colsep_pt == widest || r.colsep_pt == tightest) && !sizes.contains_key(r.id.as_str())).collect();
                    if !probes.is_empty() {
                        ask.extend(probes.into_iter().cloned());
                        break;
                    }
                    let passing = at.iter().filter_map(|r| sizes.get(r.id.as_str()).filter(|m| passes(m)).map(|_| (r.colsep_pt, note_size(r)))).max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                    if let Some((sep, note)) = passing {
                        // the widest spacing that fits: nothing from the narrowest one that was too wide upward
                        let too_wide = at.iter().filter(|r| sizes.get(r.id.as_str()).is_some_and(|m| !narrow_enough(m))).map(|r| r.colsep_pt).fold(f64::MAX, f64::min);
                        ask.extend(at.iter().filter(|r| note_size(r) == note && r.colsep_pt > sep && r.colsep_pt < too_wide && !sizes.contains_key(r.id.as_str())).map(|r| (*r).clone()));
                        break;
                    }
                    let tight = at.iter().find(|r| note_size(r) == top && r.colsep_pt == tightest).and_then(|r| sizes.get(r.id.as_str()));
                    if tight.is_some_and(|m| narrow_enough(m)) {
                        // only too tall: smaller notes can still help
                        let smaller: Vec<RenderCandidate> = at.iter().filter(|r| r.colsep_pt == tightest && note_size(r) > 0 && note_size(r) < top && !sizes.contains_key(r.id.as_str())).map(|r| (*r).clone()).collect();
                        if !smaller.is_empty() {
                            ask.extend(smaller);
                            break;
                        }
                    }
                }
            }
            if spent && best.is_some() {
                self.trace.over_budget |= !ask.is_empty();
                ask.clear();
            }
            // turned pages only when every upright layout failed
            if !ask.is_empty() || best.is_some() {
                self.trace.left = left;
                return ask;
            }
            // nothing upright is narrow enough: other cuts are tried before the page is turned
            let narrow = |r: &RenderCandidate| !turned(r) && sizes.get(r.id.as_str()).is_some_and(|m| m.upright && narrow_enough(m));
            if !sideways && self.rescue.is_some() && !self.renders.iter().any(narrow) {
                again = true;
                break;
            }
        }
        // the rescue cuts are spent by this, so the second round goes on to the turned pages
        if again {
            self.cut_again();
            return self.wanted();
        }
        self.trace.left = left;
        vec![]
    }

    /// Adds [`tc::rescue_variants`] to the running, once.
    fn cut_again(&mut self) {
        let Some(geom) = self.rescue.take() else { return };
        for c in tc::rescue_variants(&self.source, &self.candidates) {
            if let Ok(renders) = (tools().render)(&c, &self.base, &geom, &self.source.type_policy) {
                self.renders.extend(renders);
                self.candidates.push(c);
            }
        }
    }

    /// The choice among one candidate's own layouts.
    fn choose_only(&self, id: &str) -> Option<TableDecision> {
        let candidates: Vec<Candidate> = self.candidates.iter().filter(|c| c.id == id).cloned().collect();
        let renders: Vec<RenderCandidate> = self.renders.iter().filter(|r| r.candidate_id == id && self.measured.iter().any(|m| m.id == r.id)).cloned().collect();
        let measured: Vec<MeasuredLayout> = self.measured.iter().filter(|m| renders.iter().any(|r| r.id == m.id)).cloned().collect();
        choose_table(&self.source, &candidates, &renders, &measured).ok().filter(|d| d.status == DecisionStatus::Passed).map(|mut d| {
            d.measurements = self.measured.clone();
            d
        })
    }

    fn reject(&mut self, candidate: &str, why: impl Into<String>) {
        self.trace.rejected.push(json!({"candidate": candidate, "why": why.into()}));
    }

    /// A model's proposal as a candidate, laid out and measured; its id when the data checks passed.
    async fn add(&mut self, paper: &Path, geom: &DocGeometry, proposals: Vec<TableProposal>) -> Vec<String> {
        let t = tools();
        let (mut added, mut renders) = (vec![], vec![]);
        for p in proposals {
            let id = format!("{}:model{}", self.source.label, self.candidates.len() + 1);
            let mut candidate = match tc::apply_proposal(&self.source, &p) {
                Ok(c) => c,
                Err(bad) => {
                    self.reject(&id, format!("提案不能用（{}）", codes(&bad)));
                    continue;
                }
            };
            candidate.id = id.clone();
            candidate.variant = Variant::Model;
            let report = tc::inspect(&self.source, &candidate, self.width_pt);
            if !report.failures.is_empty() {
                self.reject(&id, format!("資料核對沒過（{}）", codes(&report.failures)));
                continue;
            }
            // a long threshold column moved under the table passes the data checks: only the note budget sees it
            if thresholds_noted(&candidate) && !tc::within_note_budget(&self.source, &candidate, self.width_pt) {
                self.reject(&id, "閾值移進表註後超過預算");
                continue;
            }
            match (t.render)(&candidate, &self.base, geom, &self.source.type_policy) {
                Ok(r) => {
                    renders.extend(r);
                    self.candidates.push(candidate);
                    added.push(id);
                }
                Err(e) => self.reject(&id, e),
            }
        }
        if renders.is_empty() {
            return vec![];
        }
        self.renders.extend(renders);
        let setting = self.setting.clone();
        if let Some(why) = measure_stages(paper, &setting, std::slice::from_mut(self)).await.pop().flatten() {
            self.candidates.retain(|c| !added.contains(&c.id));
            self.renders.retain(|r| !added.contains(&r.candidate_id));
            added.iter().for_each(|id| self.reject(id, why.clone()));
            return vec![];
        }
        added
    }
}

/// Measure what each table asks for, stage after stage, all tables of a stage in one TeX batch.
/// Returns why a table could not be measured.
async fn measure_stages(paper: &Path, setting: &str, works: &mut [Work]) -> Vec<Option<String>> {
    let t = tools();
    let mut failed: Vec<Option<String>> = vec![None; works.len()];
    let as_set = |r: &RenderCandidate| {
        let printed = TexTable { label: None, ..r.table.clone() };
        (paper.to_path_buf(), setting.to_string(), content_hash(format!("{} {}\n{}\n{:?}", r.font_pt, r.colsep_pt, textable::render(&printed), r.packages).as_bytes()))
    };
    loop {
        let mut ask: Vec<(usize, RenderCandidate)> = vec![];
        for (i, w) in works.iter_mut().enumerate() {
            if failed[i].is_none() {
                ask.extend(w.wanted().into_iter().map(|r| (i, r)));
            }
        }
        if ask.is_empty() {
            return failed;
        }
        let known: Vec<Option<MeasuredLayout>> = {
            let cache = MEASURED.lock().ok();
            ask.iter().map(|(_, r)| cache.as_ref().and_then(|c| c.get(&as_set(r))).map(|m| MeasuredLayout { id: r.id.clone(), ..m.clone() })).collect()
        };
        let fresh: Vec<RenderCandidate> = ask.iter().zip(&known).filter(|(_, k)| k.is_none()).map(|((_, r), _)| r.clone()).collect();
        let start = Instant::now();
        let measured = if fresh.is_empty() {
            Ok(vec![])
        } else {
            (t.measure)(paper.to_path_buf(), fresh.clone()).await.and_then(|m| {
                let whole = m.len() == fresh.len() && fresh.iter().all(|r| m.iter().filter(|x| x.id == r.id).count() == 1);
                if whole { Ok(m) } else { Err("量測結果不齊".into()) }
            })
        };
        let seconds = start.elapsed().as_secs_f64();
        let mut asked: BTreeSet<usize> = BTreeSet::new();
        for ((i, r), known) in ask.iter().zip(known) {
            // rounds and seconds are those of TeX: a stage answered from what was measured costs none
            if known.is_none() && asked.insert(*i) {
                works[*i].trace.rounds += 1;
                works[*i].trace.probe_seconds += seconds;
            }
            let found = known.or_else(|| {
                let m = measured.as_ref().ok()?.iter().find(|m| m.id == r.id)?.clone();
                if let Ok(mut c) = MEASURED.lock() {
                    c.insert(as_set(r), m.clone());
                }
                Some(m)
            });
            match found {
                Some(m) => works[*i].measured.push(m),
                None => failed[*i] = Some(measured.as_ref().err().cloned().unwrap_or_else(|| "量測結果不齊".into())),
            }
        }
    }
}

/// The two model steps for a table nothing the program made can carry: the fast one proposes up to
/// three layouts; the judge rules only when that did not give exactly one usable layout.
async fn repair(s: &Shared, paper: &Path, geom: &DocGeometry, work: &mut Work, before: TableDecision) -> TableDecision {
    let label = work.source.label.clone();
    let eng = Counted { inner: engines(s), calls: AtomicUsize::new(0), table: label.clone() };
    let mut said: Vec<String> = vec![];

    let schema = variants_schema();
    let Some(prompt) = prompt_within(&schema, |level| table_text(work, level).to_string()) else {
        let mut d = before;
        d.warnings.push(format!("{label} · 這張表太大，沒有交給模型"));
        return d;
    };
    let start = Instant::now();
    work.trace.fast_calls += 1;
    let fast = engine::structured(&eng, "pc-table-variants", &prompt, schema, None, parse_variants).await;
    work.trace.model_seconds += start.elapsed().as_secs_f64();
    let (mut added, fast_failed) = (vec![], fast.as_ref().err().cloned());
    match fast {
        Ok((proposals, used)) => {
            work.trace.models.push(used.label);
            added = work.add(paper, geom, proposals).await;
        }
        Err(e) => said.push(format!("快模型沒有回覆（{}）", e.chars().take(120).collect::<String>())),
    }
    let usable: Vec<String> = added.iter().filter(|id| work.choose_only(id).is_some()).cloned().collect();
    if let [only] = usable.as_slice() {
        work.trace.attempts = eng.calls.load(Ordering::Relaxed);
        return match work.choose_only(only) {
            Some(d) => adopt(work, before, d),
            None => before,
        };
    }

    let schema = judge_schema();
    let layouts: Vec<Value> = work
        .candidates
        .iter()
        .map(|c| json!({"id": c.id, "blocks": c.blocks.len(), "columns": c.blocks.first().and_then(|b| b.first()), "usable": work.choose_only(&c.id).is_some()}))
        .collect();
    let prompt = prompt_within(&schema, |level| {
        let mut t = table_text(work, level);
        let mut shown = layouts.clone();
        if level > 0 {
            shown.retain(|x| x["usable"] == json!(true));
        }
        t["layouts"] = json!(shown);
        t["first model"] = json!(fast_failed.as_ref().map_or_else(|| format!("{} usable layouts", usable.len()), |_| "failed".into()));
        t["task"] = json!("Give `candidate`, the id of a usable layout, or `proposal` for a better one; the other is null.");
        t.to_string()
    });
    let mut chosen = None;
    if let Some(prompt) = prompt {
        let start = Instant::now();
        work.trace.strong_calls += 1;
        let ruling = engine::structured(&eng, "pc-table-judge", &prompt, schema, None, parse_ruling).await;
        work.trace.model_seconds += start.elapsed().as_secs_f64();
        match ruling {
            Ok((ruling, used)) => {
                work.trace.models.push(used.label);
                match ruling {
                    // a model cannot overrule the checks: only a layout that passed them is taken
                    Ruling::Pick(id) => match work.choose_only(&id) {
                        Some(d) => chosen = Some(d),
                        None => said.push("模型選的版本沒有通過檢查".into()),
                    },
                    Ruling::Propose(p) => match work.add(paper, geom, vec![*p]).await.first() {
                        Some(id) => chosen = work.choose_only(id),
                        None => said.push("模型改的版本沒有通過檢查".into()),
                    },
                    Ruling::Neither => {}
                }
            }
            Err(e) => said.push(format!("模型沒有回覆（{}）", e.chars().take(120).collect::<String>())),
        }
    } else {
        said.push("這張表太大，沒有交給模型".into());
    }
    work.trace.attempts = eng.calls.load(Ordering::Relaxed);
    let mut d = match chosen.or_else(|| work.choose().ok()) {
        Some(d) => adopt(work, before, d),
        None => before,
    };
    // a layout the program passed may stand, but a model call the ceiling refused is still said
    if d.status != DecisionStatus::Passed || said.iter().any(|x| x.contains(crate::llm::CALL_LIMIT_SAID)) {
        d.warnings.extend(said.into_iter().map(|x| format!("{label} · {x}")));
    }
    d
}

/// Width or height is what is wrong, or two names collide: a different layout or wording can help.
/// Wrong or missing data cannot be helped by a model.
fn wants_model(d: &TableDecision) -> bool {
    match d.status {
        DecisionStatus::Rotated | DecisionStatus::Unplaceable => true,
        DecisionStatus::InvalidData => !d.report.failures.is_empty() && d.report.failures.iter().all(|v| matches!(v.code.as_str(), "row_mismatch" | "column_mismatch") && v.actual > 1.0),
        _ => false,
    }
}

// ── a stacked table that one block nearly holds ──────────

/// A single block this little too wide may only need shorter names.
const NEAR_MISS: f64 = 1.05;
/// A stacked layout this much of the page high is worth saying so.
const TALL_STACK: f64 = 0.7;

/// How wide, against the line, the single block with the same measures is, when a tall stacked layout
/// passed only for want of it.
fn near_miss(w: &Work, d: &TableDecision) -> Option<f64> {
    if d.status != DecisionStatus::Passed {
        return None;
    }
    let id = d.chosen.as_ref()?;
    let render = w.renders.iter().find(|r| &r.id == id)?;
    let measured = w.measured.iter().find(|m| &m.id == id)?;
    let chosen = w.candidates.iter().find(|c| c.id == render.candidate_id)?;
    if chosen.blocks.len() < 2 || measured.height_pt <= TALL_STACK * measured.available_height_pt {
        return None;
    }
    let moved = tc::moved_measures(&w.source, chosen);
    let single: BTreeSet<&str> = w
        .candidates
        .iter()
        .filter(|c| c.blocks.len() == 1 && tc::moved_measures(&w.source, c) <= moved && !main_noted(&w.source, c) && tc::inspect(&w.source, c, w.width_pt).failures.is_empty())
        .map(|c| c.id.as_str())
        .collect();
    let (policy, fits) = (w.source.type_policy, tools().fits);
    w.measured
        .iter()
        .filter(|m| m.upright && w.renders.iter().any(|r| r.id == m.id && single.contains(r.candidate_id.as_str())))
        .filter(|m| !fits(&MeasuredLayout { height_pt: 0.0, ..(*m).clone() }, &policy))
        .map(|m| m.width_pt / m.available_pt)
        .min_by(f64::total_cmp)
        .filter(|&x| x <= NEAR_MISS)
}

// ── the one gate for a model's layout ────────────────────

/// What becomes of the table when a model's layout is put forward; every adoption goes through here.
/// Against a layout that passed, it has to win the full comparison. In a rescue (nothing upright stood)
/// only the note budget is excused, and [`quality_lines`] then says so.
// A rescue or a single block bought with nine notes is taken only with the data and the type intact.
fn adopt(w: &Work, standing: TableDecision, proposed: TableDecision) -> TableDecision {
    let render = w.renders.iter().find(|r| Some(&r.id) == proposed.chosen.as_ref());
    let Some(candidate) = render.and_then(|r| w.candidates.iter().find(|c| c.id == r.candidate_id)).filter(|c| c.variant == Variant::Model) else { return proposed };
    let (policy, fits) = (w.source.type_policy, tools().fits);
    // a turned page's own upright flag is false by design
    let sizes_kept = w.measured.iter().find(|m| Some(&m.id) == proposed.chosen.as_ref()).is_some_and(|m| fits(&MeasuredLayout { upright: true, ..m.clone() }, &policy));
    let kept = sizes_kept && tc::inspect(&w.source, candidate, w.width_pt).failures.is_empty();
    // a turned page is no layout that stands: getting it upright is what the model was asked for
    if kept && (standing.status != DecisionStatus::Passed || proposal_improves(w, &standing, &proposed)) {
        return proposed;
    }
    // every measurement made is on record with the layout that stays
    TableDecision { measurements: w.measured.clone(), ..standing }
}

/// Whether a model's layout may take the place of one the program made that already stands: nothing a
/// reader meets gets worse, and something gets plainly better.
// One block bought with nine notes won over a stack with three.
fn proposal_improves(w: &Work, program: &TableDecision, model: &TableDecision) -> bool {
    let parts = |d: &TableDecision| {
        let render = w.renders.iter().find(|r| Some(&r.id) == d.chosen.as_ref())?;
        let candidate = w.candidates.iter().find(|c| c.id == render.candidate_id)?;
        Some((render, candidate, w.measured.iter().find(|m| m.id == render.id)?))
    };
    let (Some((pr, pc, pm)), Some((mr, mc, mm))) = (parts(program), parts(model)) else { return false };
    let letters = |c: &Candidate| c.blocks.iter().enumerate().flat_map(|(b, g)| (0..g.first().map_or(0, Vec::len)).map(move |x| (b, 0, x))).map(|at| c.notes.iter().filter(|n| n.anchors.contains(&at)).count()).max().unwrap_or(0);
    let worse = tc::moved_measures(&w.source, mc) > tc::moved_measures(&w.source, pc)
        || tc::body_comparisons(&w.source, mc) < tc::body_comparisons(&w.source, pc)
        || mc.notes.len() > pc.notes.len()
        || mm.note_lines.zip(pm.note_lines).is_some_and(|(model, program)| model > program)
        || mr.font_pt + 0.01 < pr.font_pt
        || letters(mc) > letters(pc);
    // a layout inside the note budget is never given up for one outside it
    !worse
        && (within_budget(&w.source, mc, mm) || !within_budget(&w.source, pc, pm))
        && (mc.blocks.len() < pc.blocks.len() || mm.height_pt + mm.body_pt <= pm.height_pt || (mr.colsep_pt >= pr.colsep_pt + 0.5 && mm.height_pt <= pm.height_pt))
}

/// The note budget as counted and, once TeX has set the notes, as measured.
fn within_budget(source: &TableSnapshot, c: &Candidate, m: &MeasuredLayout) -> bool {
    tc::within_note_budget(source, c, m.available_pt) && m.note_lines.is_none_or(|n| n <= tc::NOTE_LINES) && !series_over(c, m)
}

/// The stacked layout passes, so it stays and no model is asked for shorter names.
// an improvement that was not made is said, or the author never learns a smaller table was possible
fn say_near_miss(mut d: TableDecision, label: &str, excess: f64) -> TableDecision {
    d.warnings.push(format!("{label} · 不分段只超寬 {:.1}%，用了分段版", ((excess - 1.0) * 100.0).max(0.0)));
    d
}

// ── preparing ────────────────────────────────────────────

/// Class sizes by paper and page setup: the class is measured once, not once a table.
static CLASS_SIZES: LazyLock<Mutex<HashMap<String, ClassTableSizes>>> = LazyLock::new(Default::default);
/// Decisions that passed, by paper and label: an unchanged card on an unchanged page is not laid out again.
static DECIDED: LazyLock<Mutex<HashMap<(PathBuf, String), (String, TableDecision)>>> = LazyLock::new(Default::default);

fn table_limits(ws: Option<&Path>) -> TableLimits {
    let toml = ws.and_then(|w| std::fs::read_to_string(w.join(pc_core::draft::STYLE_DIR).join(pc_core::stylecheck::FILE)).ok()).unwrap_or_default();
    TableLimits::parse(&toml)
}

pub(crate) fn type_rules(ws: Option<&Path>, paper: &Path) -> TableTypeRules {
    let journal = pc_core::meta::read_meta(paper).journal;
    journal.zip(ws).and_then(|(j, w)| pc_core::journal::load(&w.join("publishers"), &j)).map(|j| j.meta.table_type).unwrap_or_default()
}

/// What TeX reads to set a page of this paper: engine, preamble, the files it reads, the paper's own
/// class, style and font files, and for a Unicode engine the fonts standing in.
// a layout measured before any of these changed says nothing about the page now
fn page_setup(paper: &Path, main: &str) -> String {
    let engine = crate::export::engine_for(main);
    let preamble = main.split("\\begin{document}").next().unwrap_or_default();
    let mut read = format!("{engine}\n{preamble}\n");
    // the program's own path and date: an updated TeX sets type differently
    if let Some(tex) = crate::texmeasure::tool(engine) {
        read += &stamp(&tex);
    }
    preamble_files(paper, preamble, 0, &mut read);
    own_setting_files(paper, 0, &mut read);
    if engine != "pdflatex" {
        let home = crate::loreforge_home();
        if let Some(rules) = home.shared_file("fonts.toml") {
            read += &std::fs::read_to_string(rules).unwrap_or_default();
        }
        if let Some(dir) = home.shared_file("fonts") {
            let mut fonts: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| stamp(&f.path())).collect();
            fonts.sort();
            read += &fonts.concat();
        }
    }
    content_hash(read.as_bytes())
}

/// A file as far as it tells whether it changed, without reading a large one.
fn stamp(path: &Path) -> String {
    let meta = std::fs::metadata(path).ok();
    let changed = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    format!("{} {} {changed}\n", path.display(), meta.map_or(0, |m| m.len()))
}

/// The files a preamble reads with `\input` or `\include`, and what those read.
fn preamble_files(paper: &Path, text: &str, depth: usize, out: &mut String) {
    for line in text.lines() {
        let code = line.split('%').next().unwrap_or_default();
        for command in ["\\input{", "\\include{"] {
            for after in code.split(command).skip(1) {
                let name = after.split('}').next().unwrap_or_default().trim();
                let path = paper.join(if Path::new(name).extension().is_some() { name.to_string() } else { format!("{name}.tex") });
                if let Ok(inner) = std::fs::read_to_string(&path) {
                    *out += &format!("{name}\n{inner}\n");
                    if depth < 3 {
                        preamble_files(paper, &inner, depth + 1, out);
                    }
                }
            }
        }
    }
}

/// The paper's own class, style and font files, in its folder and the ones below.
fn own_setting_files(dir: &Path, depth: usize, out: &mut String) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        let kind = path.extension().and_then(|x| x.to_str()).unwrap_or_default().to_ascii_lowercase();
        if path.is_dir() {
            if !hidden && depth < 3 {
                own_setting_files(&path, depth + 1, out);
            }
        } else if matches!(kind.as_str(), "cls" | "sty" | "clo" | "def" | "fd" | "cfg") {
            *out += &format!("{}\n{}\n", path.display(), content_hash(&std::fs::read(&path).unwrap_or_default()));
        } else if matches!(kind.as_str(), "ttf" | "otf" | "tfm") {
            *out += &stamp(&path);
        }
    }
}

/// Everything a kept layout was made under, besides the card and the sizes (its source hash).
fn setting_key(paper: &Path, ws: Option<&Path>, main: &str, rules: &TableTypeRules) -> String {
    let journal = pc_core::meta::read_meta(paper).journal;
    let template = journal.as_ref().zip(ws).and_then(|(j, w)| std::fs::read_to_string(w.join("publishers").join(j).join("template.toml")).ok()).unwrap_or_default();
    let style = super::autofloats::choose_table_style(paper, journal.as_deref()).1;
    let said = format!("{journal:?}\n{template}\n{}\n{}\n{}", serde_json::to_string(&style).unwrap_or_default(), serde_json::to_string(rules).unwrap_or_default(), page_setup(paper, main));
    content_hash(said.as_bytes())
}

/// The table sizes of a paper for a table set without the loop (a record table, a one-click fix): the
/// journal's rules, and the class's sizes where they are already measured.
// one paper, one set of sizes: a second table must not come out in the program's own defaults
pub(crate) fn paper_policy(paper: &Path) -> TableTypePolicy {
    let journal = pc_core::meta::read_meta(paper).journal;
    let ws = journal.as_ref().and_then(|_| workspace_of(paper));
    let main = std::fs::read_to_string(pc_core::open::main_file(paper)).unwrap_or_default();
    let key = format!("{}|{}", paper.display(), page_setup(paper, &main));
    let class = CLASS_SIZES.lock().ok().and_then(|c| c.get(&key).copied()).unwrap_or_default();
    // a journal whose sizes conflict is reported where the loop lays a table out
    tc::resolve_table_type(&type_rules(ws.as_deref(), paper), class).unwrap_or_else(|_| default_policy())
}

/// The sizes the class sets, and a warning when they could not be measured.
pub(crate) async fn class_sizes(paper: &Path, main: &str) -> (ClassTableSizes, Option<String>) {
    let key = format!("{}|{}", paper.display(), page_setup(paper, main));
    if let Some(x) = CLASS_SIZES.lock().ok().and_then(|c| c.get(&key).copied()) {
        return (x, None);
    }
    match (tools().class_sizes)(paper.to_path_buf()).await {
        Ok(x) => {
            if let Ok(mut c) = CLASS_SIZES.lock() {
                c.insert(key, x);
            }
            (x, None)
        }
        Err(e) => (ClassTableSizes::default(), Some(format!("量不到期刊類別的表格字級，先用一般字級（{e}）"))),
    }
}

/// Lay out the card tables `labels`, all in one TeX batch, and decide each. Writes nothing into the
/// paper and takes no lock; [`printing`] checks each decision again before it is written.
pub(super) async fn prepare_tables(s: &Shared, c: &Ctx, sess: &Session, labels: &[String]) -> Result<TableDecisions, String> {
    lay_out(s, c, sess, labels, true).await
}

/// [`prepare_tables`], or with `models` off the program's own layouts alone: what the writer is told a
/// table hands to the text, before anything is placed. No model call is spent twice for one table.
async fn lay_out(s: &Shared, c: &Ctx, sess: &Session, labels: &[String], models: bool) -> Result<TableDecisions, String> {
    let mut out = TableDecisions::new();
    let Some(rc) = confirmed_card(sess) else { return Ok(out) };
    let labels: BTreeSet<&str> = labels.iter().map(String::as_str).filter(|l| card_table(rc, l)).collect();
    if labels.is_empty() {
        return Ok(out);
    }
    let t = tools();
    let main = std::fs::read_to_string(pc_core::open::main_file(&c.dir)).map_err(|_| "論文沒有主檔".to_string())?;
    let geom = DocGeometry::from_main_tex(&main);
    let journal = pc_core::meta::read_meta(&c.dir).journal;
    let rules = type_rules(Some(&c.ws), &c.dir);
    let (class, class_warning) = class_sizes(&c.dir, &main).await;
    let policy = match tc::resolve_table_type(&rules, class) {
        Ok(p) => p,
        // a size conflict is never settled silently
        Err(e) => {
            for label in labels {
                out.insert(label.into(), refused(label, "", DecisionStatus::Unverified, format!("{label} · {e}"), default_policy()));
            }
            return Ok(out);
        }
    };
    let limits = table_limits(Some(&c.ws));
    let setting = setting_key(&c.dir, Some(&c.ws), &main, &rules);

    let mut works: Vec<Work> = vec![];
    for label in labels {
        let source = match tc::snapshot(rc, label, limits, policy) {
            Ok(x) => x,
            Err(e) => {
                out.insert(label.into(), refused(label, "", DecisionStatus::InvalidData, format!("{label} · {e}"), policy));
                continue;
            }
        };
        let key = format!("{}|{setting}", source.source_hash);
        let kept = DECIDED.lock().ok().and_then(|m| m.get(&(c.dir.clone(), label.to_string())).filter(|(k, _)| *k == key).map(|(_, d)| d.clone()));
        if let Some(d) = kept {
            out.insert(label.into(), d);
            continue;
        }
        let base = base_table(&c.dir, journal.as_deref(), &source, label);
        let mut work = Work { candidates: tc::variants(&source), source, base, renders: vec![], measured: vec![], width_pt: geom.single_pt, problems: vec![], setting: setting.clone(), trace: Trace::default(), rescue: Some(geom.clone()) };
        let mut rejected = vec![];
        for candidate in &work.candidates {
            match (t.render)(candidate, &work.base, &geom, &policy) {
                Ok(r) => work.renders.extend(r),
                Err(e) => rejected.push((candidate.id.clone(), e)),
            }
        }
        rejected.into_iter().for_each(|(id, e)| work.reject(&id, e));
        if work.renders.is_empty() {
            let why = work.trace.rejected.first().map(|x| x["why"].as_str().unwrap_or_default().to_string()).unwrap_or_default();
            out.insert(label.into(), refused(label, &work.source.source_hash, DecisionStatus::Unverified, format!("{label} · 排不出任何版本（{why}），保留原內容或待補框"), policy));
            continue;
        }
        works.push(work);
    }

    // one batch a stage for every table of the paper: TeX starts once a stage, not once a table or a size
    let failed = measure_stages(&c.dir, &setting, &mut works).await;
    let mut measured = vec![];
    for (w, why) in works.into_iter().zip(failed) {
        match why {
            None => measured.push(w),
            Some(e) => {
                let label = w.source.label.clone();
                out.insert(label.clone(), refused(&label, &w.source.source_hash, DecisionStatus::Unverified, format!("{label} · 版面無法驗證（{e}），保留原內容或待補框"), policy));
            }
        }
    }
    let works = measured;

    let mut decided = futures_util::future::join_all(works.into_iter().map(|mut w| {
        let (geom, paper) = (&geom, c.dir.as_path());
        async move {
            let d = match w.choose() {
                Ok(first) => {
                    if let Some(m) = w.measured.first() {
                        w.width_pt = m.available_pt;
                    }
                    w.problems = problems(&w, &first);
                    if !models {
                        first
                    } else if wants_model(&first) {
                        repair(s, paper, geom, &mut w, first).await
                    } else if let Some(excess) = near_miss(&w, &first) {
                        // a model is asked only when no upright layout passed or the names are ambiguous
                        say_near_miss(first, &w.source.label, excess)
                    } else {
                        first
                    }
                }
                Err(e) => refused(&w.source.label, &w.source.source_hash, DecisionStatus::Unverified, format!("版面無法驗證：{e}"), w.source.type_policy),
            };
            (w, d)
        }
    }))
    .await;

    move_into_captions(c.dir.as_path(), &geom, &mut decided).await;
    note_verdicts(c.dir.as_path(), &geom, &mut decided).await;

    let mut traces = serde_json::Map::new();
    for (w, mut d) in decided {
        if let Some(warning) = &class_warning {
            d.warnings.push(format!("{} · {warning}", d.label));
        }
        let placeable = matches!(d.status, DecisionStatus::Passed | DecisionStatus::Rotated);
        if placeable {
            d.warnings.extend(quality_lines(&d.label, &d.report));
            notes::remember(&c.dir, &w, &d);
        }
        traces.insert(d.label.clone(), report_of(&w, &d, &rules, class));
        if placeable && models && class_warning.is_none() {
            if let Ok(mut m) = DECIDED.lock() {
                m.insert((c.dir.clone(), d.label.clone()), (format!("{}|{setting}", d.source_hash), d.clone()));
            }
        }
        out.insert(d.label.clone(), d);
    }
    if let (true, Err(e)) = (models, write_report(&c.draft_dir, traces)) {
        for d in out.values_mut() {
            d.warnings.push(format!("{} · 排版紀錄沒有存下來（{e}）", d.label));
        }
    }
    Ok(out)
}

fn base_table(paper: &Path, journal: Option<&str>, source: &TableSnapshot, label: &str) -> TexTable {
    let (style_id, style) = super::autofloats::choose_table_style(paper, journal);
    let caption = lore_notation::unicode::prose_to_latex(&(tools().caption)(&pc_core::table_layout::print_signs(source.caption.trim())));
    let mut base = textable::from_grid(&source.grid, &caption, label, &style);
    if style_id == "springer-nature" {
        base.caption_below = false;
        base.placement = Some("t".into());
    }
    base
}

/// The quality marks of a layout, said once with the table's warnings. They fail nothing and ask no model.
const QUALITY: [&str; 5] = ["note_budget_exceeded", "heading_letters", "missing_measure_definition", "unjoined_interval", "journal_requires_equal_note_size"];

fn quality_lines(label: &str, report: &ComplianceReport) -> Vec<String> {
    let mut out: Vec<String> = report.triggers.iter().filter(|v| QUALITY.contains(&v.code.as_str())).map(|v| format!("{label} · {}", v.detail)).collect();
    out.dedup();
    out
}

/// What a model is told went wrong: the failed checks and what TeX measured.
fn problems(w: &Work, d: &TableDecision) -> Vec<String> {
    let mut out: Vec<String> = d.report.failures.iter().map(|v| format!("{}: {}", v.code, v.detail)).collect();
    if let Some(c) = w.candidates.first() {
        // the quality marks are the author's to see, never a model's to repair
        out.extend(tc::inspect(&w.source, c, w.width_pt).triggers.into_iter().filter(|v| !QUALITY.contains(&v.code.as_str())).map(|v| format!("{}: {}", v.code, v.detail)));
    }
    if let Some(m) = w.measured.iter().filter(|m| m.upright).min_by(|a, b| a.width_pt.total_cmp(&b.width_pt)) {
        out.push(format!("narrowest upright layout: {} pt wide of {} pt, {} pt high of {} pt", m.width_pt, m.available_pt, m.height_pt, m.available_height_pt));
    }
    out.dedup();
    out
}

/// One table's entry of `table-layout.json`.
fn report_of(w: &Work, d: &TableDecision, rules: &TableTypeRules, class: ClassTableSizes) -> Value {
    let render = d.chosen.as_ref().and_then(|id| w.renders.iter().find(|r| &r.id == id));
    let m = d.chosen.as_ref().and_then(|id| w.measured.iter().find(|m| &m.id == id));
    let candidate = render.and_then(|r| w.candidates.iter().find(|c| c.id == r.candidate_id));
    let count = |code: &str| d.report.failures.iter().filter(|v| v.code == code).count();
    let passed = d.status == DecisionStatus::Passed;
    let mut rejected = w.trace.rejected.clone();
    for c in &w.candidates {
        let report = tc::inspect(&w.source, c, w.width_pt);
        let why = if !report.failures.is_empty() {
            format!("資料核對沒過（{}）", codes(&report.failures))
        } else if w.choose_only(&c.id).is_none() {
            if w.trace.left.contains(&c.id) { "沒有再量更小的字：已有排序更前的版本".into() } else { "量出來放不下".into() }
        } else {
            continue;
        };
        rejected.push(json!({"candidate": c.id, "variant": c.variant, "why": why}));
    }
    json!({
        "label": d.label, "source_hash": d.source_hash, "status": d.status,
        "variant": candidate.map(|c| c.variant), "blocks": candidate.map(|c| c.blocks.len()),
        "source_cells": w.source.cells.len(),
        "verified_cells": if candidate.is_some() { w.source.cells.len() } else { 0 },
        "missing_cells": count("missing_source"), "duplicated_cells": count("duplicate_source"),
        "misplaced_cells": count("row_mismatch") + count("column_mismatch") + count("value_mismatch"),
        "available_pt": m.map(|m| m.available_pt), "width_pt": m.map(|m| m.width_pt),
        "height_pt": m.map(|m| m.height_pt), "available_height_pt": m.map(|m| m.available_height_pt),
        "body_pt": m.map(|m| m.body_pt), "note_pt": m.and_then(|m| m.note_pt), "upright": m.map(|m| m.upright),
        // a layout that passed has one line a cell and no overfull box; otherwise not known
        "wrapped_cells": passed.then_some(0), "wrapped_headers": passed.then_some(0), "overfull_boxes": passed.then_some(0),
        "unanchored_notes": count("unanchored_note"),
        "fast_calls": w.trace.fast_calls, "strong_calls": w.trace.strong_calls, "engine_attempts": w.trace.attempts,
        "models": w.trace.models, "model_seconds": w.trace.model_seconds, "probe_seconds": w.trace.probe_seconds,
        "measurement_rounds": w.trace.rounds, "renders_made": w.renders.len(), "renders_measured": w.measured.len(),
        "over_budget": w.trace.over_budget.then(|| format!("超過 {RENDER_LIMIT} 次，只再量能改變是否放得下的版本")),
        "type": {"source": rules.source, "class": class, "policy": d.type_policy},
        "triggers": w.candidates.first().map(|c| tc::inspect(&w.source, c, w.width_pt).triggers).unwrap_or_default(),
        "rejected": rejected, "warnings": d.warnings,
        "notes": candidate.map(|c| notes::record(&w.source, c, m, &[])),
    })
}

fn write_report(draft_dir: &Path, tables: serde_json::Map<String, Value>) -> Result<(), String> {
    if tables.is_empty() {
        return Ok(());
    }
    let path = draft_dir.join("table-layout.json");
    let mut all: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({"tables": {}}));
    if !all["tables"].is_object() {
        all["tables"] = json!({});
    }
    for (label, entry) in tables {
        all["tables"][label] = entry;
    }
    std::fs::create_dir_all(draft_dir).map_err(|e| e.to_string())?;
    pc_core::paper::write_atomic(&path, &serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// The card whose tables are printed from decisions.
pub(crate) fn confirmed_card(sess: &Session) -> Option<&RecordCard> {
    super::card::confirmed(sess)
}

fn card_table(rc: &RecordCard, label: &str) -> bool {
    rc.card(label).is_some_and(|c| c.kind != "figure") && rc.grids.get(label).is_some_and(|g| g.len() > 1)
}

/// Every card table not yet a real table in the paper: what a placing may need.
pub(super) async fn prepare_for_place(s: &Shared, c: &Ctx, sess: &Session) -> (TableDecisions, Vec<String>) {
    let Some(rc) = confirmed_card(sess) else { return Default::default() };
    let labels: Vec<String> = rc.cards.iter().map(|x| x.label.clone()).filter(|l| card_table(rc, l) && !super::autofloats::paper_has_real_float(&c.dir, l)).collect();
    let prepared = prepare_tables(s, c, sess, &labels).await;
    s.llm.limit.tables_settled();
    match prepared {
        Ok(d) => (d, vec![]),
        Err(e) => {
            let why = format!("表格沒有排版：{e}");
            // kept table by table, so the reason can still be looked up after the reply is gone
            let out = labels.iter().map(|l| (l.clone(), refused(l, "", DecisionStatus::Unverified, format!("{l} · {why}"), default_policy()))).collect();
            (out, vec![why])
        }
    }
}

// ── writing into the paper ───────────────────────────────

/// The decided table: none when `label` has no decision, an error when it stays out.
pub(crate) fn prepared_table(decisions: &TableDecisions, label: &str) -> Result<Option<String>, String> {
    let Some(d) = decisions.get(label) else { return Ok(None) };
    match (d.status, &d.latex) {
        (DecisionStatus::Passed | DecisionStatus::Rotated, Some(latex)) => Ok(Some(latex.clone())),
        _ => Err(if d.warnings.is_empty() { format!("{label} · 這張表沒有放進論文") } else { d.warnings.join("；") }),
    }
}

/// The same checks as other generated LaTeX, under the notation the paper is written with.
fn gate(dir: &Path, ws: Option<&Path>, label: &str, latex: &str) -> Result<(), String> {
    if super::autofloats::has_cjk(latex) {
        return Err(format!("{label} · 表格裡有中文，論文的表要用英文：改好這張卡片再放一次"));
    }
    notation_check(dir, ws, label, latex)
}

fn notation_check(dir: &Path, ws: Option<&Path>, label: &str, latex: &str) -> Result<(), String> {
    let checked = match ws {
        Some(w) => crate::notation::check(dir, &crate::notation::load(w, dir), &crate::notation::options(w, dir), &[], latex),
        None => {
            let own = lore_notation::Notation::load(&pc_core::paper::app_dir(dir).join("notation.json")).unwrap_or_default();
            crate::notation::check(dir, &own, &lore_notation::CheckOptions::default(), &[], latex)
        }
    };
    if !checked.blocking.is_empty() {
        return Err(format!("{label} · 表格沒有通過 LaTeX 檢查：{}", checked.blocking.join("；")));
    }
    Ok(())
}

/// What a confirmed card's table is at the moment of writing it, and the decision to keep.
pub(crate) enum Printing {
    Ready { latex: String, decision: Box<TableDecision> },
    Out { why: String, decision: Box<TableDecision> },
}

/// The caller holds [`super::LOCK`] and `sess` is the session as it is now.
pub(crate) fn printing(dir: &Path, ws: Option<&Path>, sess: &Session, decisions: &TableDecisions, label: &str) -> Printing {
    let out = |mut decision: TableDecision, status: DecisionStatus, why: String| {
        decision.status = status;
        decision.latex = None;
        decision.chosen = None;
        decision.warnings = vec![why.clone()];
        Printing::Out { why, decision: Box::new(decision) }
    };
    let Some(d) = decisions.get(label) else {
        let why = format!("{label} · 這張表沒有排版（卡片剛改過？），再放一次");
        return out(refused(label, "", DecisionStatus::Unverified, why.clone(), default_policy()), DecisionStatus::Unverified, why);
    };
    let latex = match prepared_table(decisions, label) {
        Ok(Some(latex)) => latex,
        Ok(None) => return out(d.clone(), DecisionStatus::Unverified, format!("{label} · 這張表沒有排版")),
        Err(why) => return Printing::Out { why, decision: Box::new(d.clone()) },
    };
    let now = confirmed_card(sess).and_then(|rc| tc::snapshot(rc, label, table_limits(ws), d.type_policy).ok());
    if now.is_none_or(|x| x.source_hash != d.source_hash) {
        return out(d.clone(), DecisionStatus::Unverified, format!("{label} · 卡片在排版時改過了，這次沒有放進去，再放一次"));
    }
    if let Err(why) = gate(dir, ws, label, &latex) {
        return out(d.clone(), DecisionStatus::InvalidData, why);
    }
    Printing::Ready { latex, decision: Box::new(d.clone()) }
}

/// Load what the table that was written needs; only the chosen layout ever does.
pub(crate) fn install(dir: &Path, decision: &TableDecision) -> Option<String> {
    if !dir.join("main.tex").is_file() {
        return None;
    }
    pc_core::paper::ensure_packages(dir, &decision.packages).err().map(|e| format!("{} · 表格需要的套件沒有補進主檔：{e}", decision.label))
}

// ── what was decided, kept ───────────────────────────────

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct DecisionStore {
    pub version: u32,
    pub tables: BTreeMap<String, StoredDecision>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct StoredDecision {
    pub decision: TableDecision,
    pub placed: bool,
    pub rendered_hash: Option<String>,
    /// The full layout and what its notes hand to the text; none: nothing to hand over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<notes::NoteState>,
}

fn store_path(paper: &Path) -> PathBuf {
    pc_core::paper::app_dir(paper).join("table-decisions.json")
}

pub(crate) fn read_store(paper: &Path) -> Result<Option<DecisionStore>, String> {
    let path = store_path(paper);
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// The table float holding `label`, as the paper has it now.
pub(crate) fn written_table(paper: &Path, label: &str) -> Option<String> {
    let needle = format!("\\label{{{label}}}");
    for file in pc_core::open::source_files(paper) {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        let Some(at) = text.find(&needle) else { continue };
        let (start, env) = ["table", "table*", "sidewaystable"]
            .iter()
            .filter_map(|env| text[..at].rfind(&format!("\\begin{{{env}}}")).map(|i| (i, *env)))
            .max_by_key(|x| x.0)?;
        let close = format!("\\end{{{env}}}");
        let end = at + text[at..].find(&close)? + close.len();
        return Some(text[start..end].trim().to_string());
    }
    None
}

/// Keep what became of each table: `(decision, was it written)`. `all_labels`, given by a full
/// rebuild only, drops tables that are gone from the card and the paper. The caller holds [`super::LOCK`].
pub(crate) fn keep(paper: &Path, outcomes: &[(TableDecision, bool)], all_labels: Option<&BTreeSet<String>>) -> Option<String> {
    if outcomes.is_empty() && all_labels.is_none() {
        return None;
    }
    let (mut store, mut warning) = match read_store(paper) {
        Ok(Some(s)) => (s, None),
        Ok(None) if outcomes.is_empty() => return None,
        Ok(None) => (DecisionStore { version: 1, tables: BTreeMap::new() }, None),
        Err(e) => (DecisionStore { version: 1, tables: BTreeMap::new() }, Some(format!("舊的版面紀錄讀不到，重新建立（{e}）"))),
    };
    if let Some(all) = all_labels {
        // another chapter's table and one put in by hand are in no card here, yet still in the paper
        store.tables.retain(|label, _| all.contains(label) || written_table(paper, label).is_some());
    }
    for (decision, placed) in outcomes {
        let rendered_hash = placed.then(|| written_table(paper, &decision.label)).flatten().map(|t| content_hash(t.as_bytes()));
        let notes = placed.then(|| notes::remembered(paper, decision)).flatten();
        store.tables.insert(decision.label.clone(), StoredDecision { decision: decision.clone(), placed: *placed, rendered_hash, notes });
    }
    let written = serde_json::to_string_pretty(&store).map_err(|e| e.to_string()).and_then(|t| pc_core::paper::write_atomic(&store_path(paper), &t).map_err(|e| e.to_string()));
    if let Err(e) = written {
        warning = Some(format!("版面紀錄沒有存下來（{e}）"));
    }
    warning
}

/// The labels of the card's tables, for a full rebuild.
pub(crate) fn card_labels(sess: &Session) -> Option<BTreeSet<String>> {
    confirmed_card(sess).map(|rc| rc.cards.iter().map(|c| c.label.clone()).filter(|l| card_table(rc, l)).collect())
}

// ── a table put in by hand ───────────────────────────────

/// Check a table the author inserted: never rewritten, kept as `manual`, not as a card's layout.
pub(crate) async fn check_manual(paper: &Path, ws: &Path, label: &str) -> Option<TableDecision> {
    let tex = written_table(paper, label)?;
    let mut warnings = vec![format!("{label} · manual：手動插入的表，不是確認卡的排版")];
    let mut status = DecisionStatus::Unverified;
    match textable::parse(&tex) {
        Ok(table) => {
            let small = |s: &str| ["scriptsize", "tiny"].iter().any(|x| s.contains(x));
            if table.font.as_deref().is_some_and(small) || table.cols.iter().any(|c| small(c)) {
                warnings.push(format!("{label} · 表身小於 8 pt"));
            }
            match (tools().manual)(paper.to_path_buf(), table).await {
                Ok(None) => status = DecisionStatus::Passed,
                Ok(Some(why)) => {
                    status = DecisionStatus::Unplaceable;
                    warnings.push(format!("{label} · 手動插入的表放不進版面（{why}），沒有自動改寫"));
                }
                Err(e) => warnings.push(format!("{label} · 版面無法驗證（{e}）")),
            }
        }
        Err(e) => warnings.push(format!("{label} · 版面無法驗證（{e}）")),
    }
    // a hand insert writes LaTeX too: the notation checks say what is wrong, the table stays as asked
    if let Err(why) = notation_check(paper, Some(ws), label, &tex) {
        status = DecisionStatus::InvalidData;
        warnings.push(why);
    }
    let mut d = refused(label, "", status, String::new(), default_policy());
    d.warnings = warnings;
    Some(d)
}

// ── checked again at export ──────────────────────────────

pub(crate) fn workspace_of(paper: &Path) -> Option<PathBuf> {
    if let Some(ws) = paper.ancestors().skip(1).find(|a| a.join("publishers").is_dir()) {
        return Some(ws.to_path_buf());
    }
    // a paper opened from its own folder: the workspace the app is set to
    crate::chosen_workspace(|k| std::env::var(k).ok().map(PathBuf::from), crate::read_config(), &crate::loreforge_home()).and_then(|x| x.1)
}

/// The paper's own draft session and those of its chapters, each with its draft folder: a book's cards
/// live with their chapter.
fn card_sessions(paper: &Path) -> Vec<(PathBuf, Session)> {
    let own = ds::draft_dir(paper);
    let mut chapters: Vec<PathBuf> = std::fs::read_dir(own.join("chapters")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    chapters.sort();
    std::iter::once(own).chain(chapters).filter_map(|d| Session::load_in(&d).ok().map(|s| (d, s))).collect()
}

/// Compare what the paper holds with what was decided and with the journal's sizes as they are
/// now. Writes nothing; a paper that cannot be verified still builds.
pub(crate) fn export_warnings(paper: &Path) -> Vec<String> {
    let store = match read_store(paper) {
        Ok(s) => s,
        Err(e) => return vec![format!("版面紀錄讀不到，表格版面沒有驗證（Unverified：{e}）")],
    };
    let mut out = vec![];
    let tables = store.map(|s| s.tables).unwrap_or_default();
    for label in card_sessions(paper).iter().filter_map(|x| card_labels(&x.1)).flatten().collect::<BTreeSet<_>>() {
        if !tables.contains_key(&label) && written_table(paper, &label).is_some() && super::autofloats::paper_has_real_float(paper, &label) {
            out.push(format!("{label} · Unverified：這張表沒有版面紀錄"));
        }
    }
    let rules = type_rules(workspace_of(paper).as_deref(), paper);
    for (label, kept) in &tables {
        let d = &kept.decision;
        if !kept.placed {
            out.push(format!("{label} · Unverified：上次沒有放進論文（{}）", d.warnings.join("；")));
            continue;
        }
        let now = written_table(paper, label).map(|t| content_hash(t.as_bytes()));
        if now.is_none() || now != kept.rendered_hash {
            out.push(format!("{label} · Unverified：論文裡的表在排版後改過或不見了"));
            continue;
        }
        if d.source_hash.is_empty() {
            if d.status != DecisionStatus::Passed {
                out.extend(d.warnings.iter().cloned());
            }
            continue;
        }
        if d.status == DecisionStatus::Rotated {
            out.push(format!("{label} · 這張表直式放不下，是橫向的"));
        }
        // the journal's rules may have changed since; the class preference stays as measured then
        let class = ClassTableSizes { body_pt: Some(d.type_policy.body.preferred_pt), note_pt: Some(d.type_policy.note.preferred_pt) };
        let policy = match tc::resolve_table_type(&rules, class) {
            Ok(p) => p,
            Err(e) => {
                out.push(format!("{label} · Unverified：{e}"));
                continue;
            }
        };
        let Some(m) = d.chosen.as_ref().and_then(|id| d.measurements.iter().find(|m| &m.id == id)) else {
            out.push(format!("{label} · Unverified：版面紀錄沒有這個排版的量測"));
            continue;
        };
        let outside = |got: f64, r: tc::TypeRange| got < r.min_pt - 0.05 || got > r.max_pt + 0.05;
        if outside(m.body_pt, policy.body) || m.note_pt.is_some_and(|n| outside(n, policy.note)) || (!m.upright && !policy.allow_rotation) {
            out.push(format!("{label} · Unverified：和目前期刊的表格規定不符，重新放一次這張表"));
        }
    }
    out
}


mod notes;
pub(crate) use notes::{ask_evidence, finalize_table_notes};
pub(super) use notes::{add_names, brief_names, facts_for_writing, handover_note, handover_proved, name_brief, names_missing, names_of, record_handover, worth_a_rewrite};

// ── the finished product ─────────────────────────────────

/// One table float as the paper's files have it.
struct Printed {
    file: String,
    name: String,
    first_line: usize,
    last_line: usize,
    tex: String,
}

/// Every table in the paper's own files, stand-ins and commented-out ones aside.
fn printed_tables(paper: &Path) -> Vec<Printed> {
    let mut out: Vec<Printed> = vec![];
    for path in pc_core::open::source_files(paper) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let file = path.strip_prefix(paper).unwrap_or(&path).display().to_string();
        for env in ["table", "table*", "sidewaystable", "sidewaystable*"] {
            let (open, close) = (format!("\\begin{{{env}}}"), format!("\\end{{{env}}}"));
            for (at, _) in text.match_indices(&open) {
                let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                let before = &text[line_start..at];
                if before.replace("\\%", "").contains('%') {
                    continue;
                }
                let Some(end) = text[at..].find(&close).map(|i| at + i + close.len()) else { continue };
                let tex = text[at..end].to_string();
                if tex.contains("Table placeholder") {
                    continue;
                }
                let line = |i: usize| text[..i].matches('\n').count() + 1;
                let label = tex.split("\\label{").nth(1).and_then(|x| x.split('}').next());
                let name = label.map_or_else(|| format!("{file} 第 {} 行的表", line(at)), str::to_string);
                out.push(Printed { file: file.clone(), name, first_line: line(at), last_line: line(end), tex });
            }
        }
    }
    out.sort_by(|a, b| (&a.file, a.first_line).cmp(&(&b.file, b.first_line)));
    out
}

/// Boxes the compile log found too large: `(file when the log says it, first line, last line, what)`.
fn overfull(log: &str) -> Vec<(Option<String>, usize, usize, String)> {
    let mut open: Vec<Option<String>> = vec![];
    let mut out = vec![];
    let mut dump = false;
    for line in log.lines() {
        // the text of an overfull box follows its message; its brackets name no files
        if dump {
            dump = !matches!(line.trim(), "" | "[]");
            continue;
        }
        let said = line.starts_with("Overfull \\") || line.starts_with("LaTeX Warning: Float too large");
        if said {
            dump = line.starts_with("Overfull \\hbox") && line.contains(" at line");
            let numbers = |from: &str| {
                let tail = line.split(from).nth(1)?;
                let mut found = tail.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).filter_map(|x| x.parse::<usize>().ok());
                let first = found.next()?;
                Some((first, if tail.contains("--") { found.next().unwrap_or(first) } else { first }))
            };
            if let Some((a, b)) = numbers(" at lines ").or_else(|| numbers(" at line ")).or_else(|| numbers(" on input line ")) {
                let file = open.iter().rev().find_map(Clone::clone);
                out.push((file, a, b, line.trim().to_string()));
            }
            continue;
        }
        // TeX names each file it opens after a bracket, and closes the bracket when it is done with it
        for (i, c) in line.char_indices() {
            match c {
                '(' => {
                    let name: String = line[i + 1..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '(' | ')')).collect();
                    let is_file = name.starts_with("./") || name.starts_with('/') || name.ends_with(".tex");
                    open.push(is_file.then(|| name.trim_start_matches("./").to_string()));
                }
                ')' => {
                    open.pop();
                }
                _ => {}
            }
        }
    }
    out
}

/// Whether words stand under the tabular outside a tablenotes block.
fn unmeasured_note(tex: &str) -> bool {
    // the arguments of these print nothing of their own, and a caption is measured with the float
    const SILENT: [&str; 7] = ["begin", "end", "label", "vspace", "vskip", "setlength", "caption"];
    let Some(at) = tex.rfind("\\end{tabular") else { return false };
    let mut rest = notes::uncommented_text(&tex[at..]);
    while let Some(from) = rest.find("\\begin{tablenotes}") {
        let close = "\\end{tablenotes}";
        let to = rest[from..].find(close).map_or(rest.len(), |i| from + i + close.len());
        rest.replace_range(from..to, " ");
    }
    let mut chars = rest.chars().peekable();
    let mut words = String::new();
    while let Some(c) = chars.next() {
        if c != '\\' {
            words.push(c);
            continue;
        }
        let mut name = String::new();
        while chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            name.extend(chars.next());
        }
        if name.is_empty() {
            chars.next();
        }
        words.push(' ');
        if SILENT.contains(&name.as_str()) {
            while chars.peek().is_some_and(|&c| matches!(c, '{' | '[' | '*')) {
                let mut depth = 0i32;
                for c in chars.by_ref() {
                    depth += match c {
                        '{' | '[' => 1,
                        '}' | ']' => -1,
                        _ => 0,
                    };
                    if depth <= 0 {
                        break;
                    }
                }
            }
        }
    }
    // lengths left in brackets are no words
    words.split(|c: char| !c.is_alphabetic()).any(|w| w.len() > 1 && !["pt", "em", "ex", "mm", "cm", "in", "bp"].contains(&w))
}

/// The table read back as something that can be set again; None when it cannot be told that what
/// would be measured is what the paper holds.
fn read_back(label: &str, tex: &str, policy: &TableTypePolicy) -> Option<RenderCandidate> {
    let table = textable::parse(tex).ok()?;
    let bare = |s: &str| s.lines().map(|l| l.split(" %").next().unwrap_or_default()).flat_map(str::chars).filter(|c| !c.is_whitespace()).collect::<String>();
    if bare(&textable::render(&table)) != bare(tex) {
        return None;
    }
    let font_pt = table.font.as_deref().and_then(textable::explicit_pt).or_else(|| table.cols.iter().find_map(|c| textable::explicit_pt(c.split(">{\\").nth(1)?.split("\\selectfont").next().map(|x| format!("{x}\\selectfont"))?.as_str()))).unwrap_or(policy.body.preferred_pt);
    let colsep_pt = table.colsep.as_deref().and_then(|c| c.trim_end_matches("pt").parse().ok()).unwrap_or(6.0);
    let packages = textable::needed_packages(&table);
    Some(RenderCandidate { id: String::new(), candidate_id: "export".into(), label: label.into(), table, packages, font_pt, colsep_pt })
}

/// What is wrong with a measured table of the finished paper.
fn faults(m: &MeasuredLayout, policy: &TableTypePolicy) -> Vec<String> {
    let mut out = vec![];
    if m.width_pt > m.available_pt + 0.5 {
        out.push(format!("比版面寬（{:.0} pt，版面 {:.0} pt）", m.width_pt, m.available_pt));
    }
    if m.height_pt > m.available_height_pt + 0.5 {
        out.push(format!("比一頁高（{:.0} pt，頁面 {:.0} pt）", m.height_pt, m.available_height_pt));
    }
    for (part, got, range) in [("表身", Some(m.body_pt), policy.body), ("表註", m.note_pt, policy.note)] {
        if let Some(got) = got.filter(|&g| g < range.min_pt - 0.05 || g > range.max_pt + 0.05) {
            out.push(format!("{part} {got:.1} pt，規定是 {}–{} pt", range.min_pt, range.max_pt));
        }
    }
    if !m.upright && !policy.allow_rotation {
        out.push("期刊不允許橫向的表".into());
    }
    out
}

/// Check the tables that are in the built paper: their width, type sizes, orientation and overflow, set
/// again with the paper's own class, and the compile log's boxes at them. What there is no evidence for
/// is Unverified, never passed. Writes nothing; the PDF stands either way.
pub(crate) async fn check_exported(paper: &Path, log: Option<&str>) -> Vec<String> {
    let tables = printed_tables(paper);
    if tables.is_empty() {
        return vec![];
    }
    let unverified = |name: &str, why: &str| format!("{name} · 成品檢查 Unverified：{why}");
    let Some(log) = log else { return tables.iter().map(|t| unverified(&t.name, "論文沒有編譯完成")).collect() };
    let main = std::fs::read_to_string(pc_core::open::main_file(paper)).unwrap_or_default();
    let rules = type_rules(workspace_of(paper).as_deref(), paper);
    let (class, class_warning) = class_sizes(paper, &main).await;
    let policy = match tc::resolve_table_type(&rules, class) {
        Ok(p) => p,
        Err(e) => return tables.iter().map(|t| unverified(&t.name, &e)).collect(),
    };
    let mut out: Vec<String> = class_warning.map(|w| format!("表格成品檢查 · {w}")).into_iter().collect();
    let mut renders = vec![];
    for (i, t) in tables.iter().enumerate() {
        // only a tablenotes block is measured: other words under the tabular have no size on record
        if unmeasured_note(&t.tex) {
            out.push(unverified(&t.name, "表格下面手寫的表註字級沒有量到"));
        }
        match read_back(&t.name, &t.tex, &policy) {
            Some(r) => renders.push(RenderCandidate { id: i.to_string(), ..r }),
            None => out.push(unverified(&t.name, "這張表的寫法讀不回來，寬度和字級沒有量")),
        }
    }
    let measure = tools().measure;
    // one batch; a table TeX cannot set must not take the others' evidence with it
    let measured: Vec<(RenderCandidate, Result<MeasuredLayout, String>)> = if renders.is_empty() {
        vec![]
    } else {
        match measure(paper.to_path_buf(), renders.clone()).await {
            Ok(all) => renders.into_iter().map(|r| {
                let found = all.iter().find(|m| m.id == r.id).cloned().ok_or_else(|| "量測結果不齊".to_string());
                (r, found)
            }).collect(),
            Err(_) => {
                let mut one_by_one = vec![];
                for r in renders {
                    let found = measure(paper.to_path_buf(), vec![r.clone()]).await.and_then(|m| m.into_iter().find(|m| m.id == r.id).ok_or_else(|| "量測結果不齊".to_string()));
                    one_by_one.push((r, found));
                }
                one_by_one
            }
        }
    };
    for (r, found) in measured {
        let name = &r.label;
        match found {
            Ok(m) => {
                out.extend(faults(&m, &policy).into_iter().map(|f| format!("{name} · 成品檢查：{f}")));
                let noted = r.table.after.iter().any(|l| l.contains("Note"));
                if noted && m.note_pt.is_none() {
                    out.push(unverified(name, "表註的字級沒有量到"));
                }
            }
            Err(e) => out.push(unverified(name, &format!("寬度和字級量不到（{e}）"))),
        }
    }
    out.extend(notes::unproven(paper));
    for (file, first, last, what) in overfull(log) {
        let at = |t: &&Printed| first >= t.first_line && last <= t.last_line && file.as_deref().is_none_or(|f| f.ends_with(&t.file));
        out.extend(tables.iter().filter(at).map(|t| format!("{} · 成品檢查：編譯紀錄有溢出（{what}）", t.name)));
    }
    out
}

#[cfg(test)]
pub(in crate::draft) mod tests {
    //! Synthetic cards; TeX is a stand-in that reports the size each test gives a layout.
    use super::*;
    use crate::draft::autofloats::{materialize_figures_in, tests::shared};
    use pc_core::draft::card::{Card, Measure};
    use pc_core::draft::figures::{FigurePlan, PlannedFloat, Status};
    use std::cell::RefCell;

    type Size = fn(&RenderCandidate) -> (f64, f64);

    thread_local! {
        static SIZE: std::cell::Cell<Size> = const { std::cell::Cell::new(narrow) };
        /// Layouts per TeX batch.
        static BATCHES: RefCell<Vec<usize>> = const { RefCell::new(vec![]) };
        static CLASS_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    fn narrow(_: &RenderCandidate) -> (f64, f64) {
        (200.0, 100.0)
    }

    /// Too wide upright and on a turned page, whatever the program does with four measures.
    fn only_two_columns(r: &RenderCandidate) -> (f64, f64) {
        (if r.table.cols.len() <= 2 { 200.0 } else { 700.0 }, 100.0)
    }

    fn never(_: &RenderCandidate) -> (f64, f64) {
        (700.0, 100.0)
    }

    fn fake_render(c: &Candidate, base: &TexTable, _: &DocGeometry, p: &TableTypePolicy) -> Result<Vec<RenderCandidate>, String> {
        let style = crate::find_style("booktabs").expect("booktabs");
        let width = c.blocks.iter().flatten().map(Vec::len).max().unwrap_or(0);
        let grid: Vec<Vec<String>> = c.blocks.iter().flatten().map(|r| {
            let mut r = r.clone();
            r.resize(width, String::new());
            r
        }).collect();
        let label = base.label.clone().unwrap_or_default();
        let mut fonts = vec![p.body.preferred_pt, p.body.min_pt];
        fonts.dedup();
        let mut layouts: Vec<(&str, f64, f64)> = fonts.iter().flat_map(|&f| [("table", f, 4.0), ("table", f, 3.5)]).collect();
        if p.allow_rotation {
            layouts.push(("sidewaystable", p.body.min_pt, 4.0));
        }
        Ok(layouts
            .into_iter()
            .map(|(env, font, colsep)| {
                let mut table = textable::from_grid(&grid, base.caption.as_deref().unwrap_or_default(), &label, &style);
                table.env = env.into();
                table.colsep = Some(format!("{colsep}pt"));
                let mut packages = vec!["booktabs".to_string()];
                if env == "sidewaystable" {
                    packages.push("rotating".into());
                }
                if c.variant == Variant::Stacked {
                    packages.push("multirow".into());
                }
                RenderCandidate { id: format!("{label}|{}|{env}|{font}|{colsep}", c.id), candidate_id: c.id.clone(), label: label.clone(), table, packages, font_pt: font, colsep_pt: colsep }
            })
            .collect())
    }

    fn measured_of(r: &RenderCandidate, width: f64, height: f64) -> MeasuredLayout {
        let upright = r.table.env != "sidewaystable";
        MeasuredLayout {
            id: r.id.clone(),
            width_pt: width,
            available_pt: if upright { 372.0 } else { 620.0 },
            height_pt: height,
            available_height_pt: if upright { 600.0 } else { 372.0 },
            body_pt: r.font_pt,
            note_pt: Some(8.0),
            note_lines: None,
            one_line: true,
            upright,
            warnings: vec![],
        }
    }

    fn fake_fits(m: &MeasuredLayout, p: &TableTypePolicy) -> bool {
        m.upright && m.one_line && m.width_pt <= m.available_pt - 1.0 && m.height_pt <= m.available_height_pt && m.body_pt >= p.body.min_pt - 0.05 && m.body_pt <= p.body.max_pt + 0.05
    }

    fn fake_class(_: PathBuf) -> Later<Result<ClassTableSizes, String>> {
        let fails = CLASS_FAILS.get();
        Box::pin(async move { if fails { Err("探測失敗".into()) } else { Ok(ClassTableSizes { body_pt: Some(9.0), note_pt: Some(8.0) }) } })
    }

    thread_local! {
        /// The lines a stand-in TeX counts for a caption; none: it cannot tell.
        static CAPTION: std::cell::Cell<fn(&str) -> Option<usize>> = const { std::cell::Cell::new(|_| Some(1)) };
        /// The times captions were asked for.
        static CAPTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn fake_caption_lines(_: PathBuf, renders: Vec<RenderCandidate>) -> Later<Result<Vec<usize>, String>> {
        CAPTIONS.set(CAPTIONS.get() + 1);
        let count = CAPTION.get();
        let out: Option<Vec<usize>> = renders.iter().map(|r| count(r.table.caption.as_deref().unwrap_or_default())).collect();
        Box::pin(async move { out.ok_or_else(|| "量不到表題".to_string()) })
    }

    fn fake_measure(_: PathBuf, renders: Vec<RenderCandidate>) -> Later<Result<Vec<MeasuredLayout>, String>> {
        BATCHES.with_borrow_mut(|b| b.push(renders.len()));
        let size = SIZE.get();
        let out: Vec<MeasuredLayout> = renders.iter().map(|r| {
            let (w, h) = size(r);
            measured_of(r, w, h)
        }).collect();
        Box::pin(async move { Ok(out) })
    }

    fn fake_manual(_: PathBuf, _: TexTable) -> Later<Result<Option<String>, String>> {
        Box::pin(async { Ok(None) })
    }

    /// TeX and the journal class replaced for this test's thread.
    pub(in crate::draft) fn stand_ins(size: Size) {
        SIZE.set(size);
        CAPTION.set(|c| Some(c.len().div_ceil(60)));
        CAPTIONS.set(0);
        STAND_INS.set(Some(Tools { render: fake_render, fits: fake_fits, caption: |s| s.to_string(), class_sizes: fake_class, measure: fake_measure, caption_lines: fake_caption_lines, manual: fake_manual }));
    }

    /// The real layouts of 17.2 with a stand-in for TeX.
    pub(in crate::draft) fn real_layouts(size: Size) {
        stand_ins(size);
        STAND_INS.set(STAND_INS.get().map(|t| Tools { render: pc_core::table_layout::render_candidates, fits: pc_core::table_layout::fits, caption: pc_core::table_layout::tex_safe, ..t }));
    }

    /// What a confirmed card's table is in the paper at `dir`: set, chosen and checked by the loop.
    pub(in crate::draft) async fn printed(dir: &Path, rc: &RecordCard, label: &str) -> Result<String, String> {
        real_layouts(narrow);
        let sess = Session { record_card: Some(rc.clone()), ..Default::default() };
        sess.save_in(&dir.join("draft")).unwrap();
        let c = Ctx { dir: dir.into(), draft_dir: dir.join("draft"), scope: ds::DraftScope::Paper, ws: dir.into(), key_value: String::new() };
        let decisions = prepare_tables(&shared("{}"), &c, &sess, &[label.to_string()]).await?;
        match printing(dir, None, &sess, &decisions, label) {
            Printing::Ready { latex, .. } => Ok(latex),
            Printing::Out { why, .. } => Err(why),
        }
    }

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Four measures with their intervals, three rows of made-up methods.
    fn card_of(label: &str, headings: &[&str], rows: usize) -> (Card, Vec<Vec<String>>) {
        let mut grid = vec![words(headings)];
        for i in 0..rows {
            let mut row = vec![format!("Wug method {i}")];
            row.extend((1..headings.len()).map(|c| format!("{}.0% [{}.0, {}.0]", 60 + c + i, 55 + c + i, 65 + c + i)));
            grid.push(row);
        }
        let card = Card { label: label.into(), kind: "table".into(), caption: format!("Measures of the wug methods in {label}"), grid: grid.clone(), measure: Measure { interval: "95% CI".into(), ..Default::default() }, ..Default::default() };
        (card, grid)
    }

    const HEADINGS: [&str; 5] = ["Method", "Sensitivity", "Specificity", "Precision", "Recall"];

    fn main_card() -> (Card, Vec<Vec<String>>) {
        card_of("tab:main", &HEADINGS, 3)
    }

    struct Paper {
        ws: tempfile::TempDir,
        dir: PathBuf,
        sess: Session,
    }

    impl Paper {
        fn draft_dir(&self) -> PathBuf {
            ds::DraftScope::Paper.dir(&self.dir)
        }

        fn ctx(&self) -> Ctx {
            Ctx { dir: self.dir.clone(), draft_dir: self.draft_dir(), scope: ds::DraftScope::Paper, ws: self.ws.path().into(), key_value: String::new() }
        }

        fn save(&self) {
            self.sess.save_in(&self.draft_dir()).unwrap();
        }

        fn results(&self) -> String {
            std::fs::read_to_string(self.dir.join("sections/results.tex")).unwrap()
        }

        fn main(&self) -> String {
            std::fs::read_to_string(self.dir.join("main.tex")).unwrap()
        }

        fn journal(&self, table_type: &str) {
            let pubs = self.ws.path().join("publishers/wug-journal");
            std::fs::create_dir_all(&pubs).unwrap();
            std::fs::write(pubs.join("template.toml"), format!("name = \"Wug Journal\"\n{table_type}")).unwrap();
            std::fs::write(self.dir.join("paper.toml"), "journal = \"wug-journal\"\n").unwrap();
        }

        fn grid(&mut self, label: &str) -> &mut Vec<Vec<String>> {
            self.sess.record_card.as_mut().unwrap().grids.get_mut(label).unwrap()
        }

        async fn decide(&self, mock: &str, labels: &[&str]) -> (Shared, TableDecisions) {
            let s = shared(mock);
            let d = prepare_tables(&s, &self.ctx(), &self.sess, &words(labels)).await.unwrap();
            (s, d)
        }

        async fn materialize(&self, decisions: &TableDecisions, only: Option<&str>) -> crate::draft::autofloats::MaterializeReport {
            materialize_figures_in(&shared("{}"), &self.dir, Some(self.ws.path()), &self.sess, &self.draft_dir(), only, decisions).await
        }

        fn stored(&self) -> DecisionStore {
            read_store(&self.dir).unwrap().unwrap()
        }

        fn report(&self) -> Value {
            serde_json::from_str(&std::fs::read_to_string(self.draft_dir().join("table-layout.json")).unwrap()).unwrap()
        }
    }

    fn paper(cards: Vec<(Card, Vec<Vec<String>>)>) -> Paper {
        let ws = tempfile::tempdir().unwrap();
        let dir = ws.path().join("papers/p1");
        std::fs::create_dir_all(dir.join("sections")).unwrap();
        std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        let mut text = "\\section{Results}\n".to_string();
        let mut rc = RecordCard { confirmed: true, ..Default::default() };
        let mut items = vec![];
        for (i, (card, grid)) in cards.into_iter().enumerate() {
            text += &format!("Table~\\ref{{{}}} shows it.\n", card.label);
            items.push(PlannedFloat { id: format!("T{i}"), kind: "table".into(), label: card.label.clone(), tool: "table".into(), status: Status::Kept, ..Default::default() });
            rc.grids.insert(card.label.clone(), grid);
            rc.cards.push(card);
        }
        std::fs::write(dir.join("sections/results.tex"), text).unwrap();
        let sess = Session { record_card: Some(rc), figures: Some(FigurePlan { items, ..Default::default() }), ..Default::default() };
        let p = Paper { ws, dir, sess };
        p.save();
        p
    }

    fn snap(p: &Paper) -> TableSnapshot {
        tc::snapshot(p.sess.record_card.as_ref().unwrap(), "tab:main", TableLimits::default(), default_policy()).unwrap()
    }

    /// A hand-made layout of one candidate with its measured width.
    fn hand(source: &TableSnapshot, c: &Candidate, env: &str, font: f64, colsep: f64, width: f64) -> (RenderCandidate, MeasuredLayout) {
        let style = crate::find_style("booktabs").unwrap();
        let mut table = textable::from_grid(&c.blocks.concat(), "Hand", &source.label, &style);
        table.env = env.into();
        table.colsep = Some(format!("{colsep}pt"));
        let r = RenderCandidate { id: format!("{}|{env}|{font}|{colsep}", c.id), candidate_id: c.id.clone(), label: source.label.clone(), table, packages: vec!["booktabs".into()], font_pt: font, colsep_pt: colsep };
        let m = measured_of(&r, width, 100.0);
        (r, m)
    }

    fn choose(source: &TableSnapshot, candidates: &[Candidate], made: Vec<(RenderCandidate, MeasuredLayout)>) -> Result<TableDecision, String> {
        let (renders, measured): (Vec<_>, Vec<_>) = made.into_iter().unzip();
        choose_table(source, candidates, &renders, &measured)
    }

    fn chosen(d: &TableDecision) -> &str {
        d.chosen.as_deref().unwrap_or_default()
    }

    fn asked(s: &Shared, task: &str) -> Vec<String> {
        crate::draft::autofloats::tests::asked(s, task)
    }

    fn proposal(move_columns: &[usize], blocks: &[&[usize]]) -> Value {
        json!({"headings": [], "rows": [], "groups": [], "move_columns": move_columns, "blocks": blocks})
    }

    fn two_columns_each() -> Value {
        proposal(&[3, 4], &[&[1], &[2]])
    }

    fn replies(variants: Value, judge: Value) -> String {
        json!({"pc-table-variants": [variants], "pc-table-judge": [judge]}).to_string()
    }

    fn nothing() -> Value {
        json!({"candidate": null, "proposal": null})
    }

    // ── step 1 ───────────────────────────────────────────

    #[tokio::test]
    async fn one_batch_measures_the_papers_initial_candidates() {
        stand_ins(narrow);
        let p = paper(vec![main_card(), card_of("tab:second", &HEADINGS, 2)]);
        let (s, d) = p.decide("{}", &["tab:main", "tab:second"]).await;
        assert!(d.values().all(|d| d.status == DecisionStatus::Passed) && d.len() == 2, "{d:?}");
        let batches = BATCHES.with_borrow(Clone::clone);
        assert_eq!(batches.len(), 1, "{batches:?}");
        assert_eq!(batches[0], d.values().map(|d| d.measurements.len()).sum::<usize>());
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn unchanged_card_is_not_rendered_twice() {
        stand_ins(narrow);
        let mut p = paper(vec![main_card()]);
        let (_, first) = p.decide("{}", &["tab:main"]).await;
        let (_, again) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(first, again);
        assert_eq!(BATCHES.with_borrow(Vec::len), 1);
        p.grid("tab:main")[1][1] = "99.0% [98.0, 100.0]".into();
        let (_, changed) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(BATCHES.with_borrow(Vec::len), 2);
        assert_ne!(changed["tab:main"].source_hash, first["tab:main"].source_hash);
    }

    #[tokio::test]
    async fn stale_snapshot_cannot_replace_newer_table() {
        stand_ins(narrow);
        let mut p = paper(vec![main_card()]);
        let (_, old) = p.decide("{}", &["tab:main"]).await;
        p.grid("tab:main")[1][1] = "99.0% [98.0, 100.0]".into();
        p.save();
        let report = p.materialize(&old, None).await;
        assert!(report.tables_built.is_empty() && report.warnings.iter().any(|w| w.contains("改過了")), "{report:?}");
        assert!(!p.results().contains("61.0"), "{}", p.results());
        assert!(!p.stored().tables["tab:main"].placed);
    }

    #[tokio::test]
    async fn background_work_does_not_hold_the_write_lock() {
        stand_ins(only_two_columns);
        let p = paper(vec![main_card()]);
        let _held = crate::draft::LOCK.lock().await;
        let done = tokio::time::timeout(std::time::Duration::from_secs(10), p.decide(&replies(json!({"proposals": [two_columns_each()]}), nothing()), &["tab:main"])).await;
        assert_eq!(done.expect("TeX and the model ran while the lock was held").1["tab:main"].status, DecisionStatus::Passed);
    }

    // ── step 2 ───────────────────────────────────────────

    #[tokio::test]
    async fn narrow_table_needs_no_model() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (s, d) = p.decide("{}", &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(d.status, DecisionStatus::Passed, "{d:?}");
        assert!(chosen(d).ends_with("|table|9|4"), "one block, preferred size, widest spacing: {}", chosen(d));
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty());
        assert_eq!(p.report()["tables"]["tab:main"]["fast_calls"], 0);
        assert!(BATCHES.with_borrow(Vec::len) == 1);
    }

    #[test]
    fn small_width_excess_tightens_spacing_first() {
        stand_ins(narrow);
        let p = paper(vec![card_of("tab:main", &["Method", "Positive predictive value", "Negative predictive value"], 3)]);
        let source = snap(&p);
        let all = tc::variants(&source);
        let short = all.iter().find(|c| c.variant == Variant::Abbreviated && footnote_chars(c) > footnote_chars(&all[0])).expect("an abbreviated version");
        let both = [all[0].clone(), short.clone()];
        let d = choose(&source, &both, vec![hand(&source, &all[0], "table", 9.0, 4.0, 372.5), hand(&source, &all[0], "table", 9.0, 3.5, 366.5), hand(&source, short, "table", 9.0, 4.0, 300.0)]).unwrap();
        // the original has no trigger-free rival only when its long headings ask for compaction
        let triggers = |c: &Candidate| tc::inspect(&source, c, 372.0).triggers.len();
        let want = if triggers(short) < triggers(&all[0]) { &short.id } else { &all[0].id };
        assert!(chosen(&d).starts_with(want.as_str()), "{}", chosen(&d));
        let plain = paper(vec![main_card()]);
        let source = snap(&plain);
        let original = tc::variants(&source).remove(0);
        let d = choose(&source, std::slice::from_ref(&original), vec![hand(&source, &original, "table", 9.0, 4.0, 372.5), hand(&source, &original, "table", 9.0, 3.5, 366.5), hand(&source, &original, "table", 8.0, 4.0, 340.0)]).unwrap();
        assert!(chosen(&d).ends_with("|table|9|3.5"), "spacing before type: {}", chosen(&d));
    }

    #[test]
    fn upright_overflow_is_not_mistaken_for_success() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let original = tc::variants(&source).remove(0);
        let d = choose(&source, std::slice::from_ref(&original), vec![hand(&source, &original, "table", 9.0, 4.0, 421.2)]).unwrap();
        assert_eq!((d.status, d.latex.as_deref(), d.chosen.as_deref()), (DecisionStatus::Unplaceable, None, None), "{d:?}");
    }

    #[tokio::test]
    async fn four_interval_columns_choose_balanced_stack() {
        // five columns are too wide; a block of four or three fits
        stand_ins(|r| (r.table.cols.len() as f64 * 80.0, 100.0));
        let p = paper(vec![main_card()]);
        let (s, d) = p.decide("{}", &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(d.status, DecisionStatus::Passed, "{d:?}");
        let report = p.report();
        assert_eq!((report["tables"]["tab:main"]["variant"].as_str(), report["tables"]["tab:main"]["blocks"].as_u64()), (Some("stacked"), Some(2)), "{report}");
        let cols = textable::parse(d.latex.as_deref().unwrap()).unwrap().cols.len();
        assert_eq!(cols, 3, "two measures over two: {d:?}");
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty());
    }

    #[test]
    fn larger_readable_type_wins_equivalent_layouts() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let twin = Candidate { id: format!("{}-twin", c.id), ..c.clone() };
        let d = choose(&source, &[c.clone(), twin.clone()], vec![hand(&source, &c, "table", 8.0, 4.0, 300.0), hand(&source, &twin, "table", 9.0, 3.5, 300.0)]).unwrap();
        assert!(chosen(&d).starts_with(&twin.id) && chosen(&d).ends_with("|table|9|3.5"), "{}", chosen(&d));
    }

    #[test]
    fn note_lines_within_budget_beats_fewer_blocks() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let all = tc::variants(&source);
        let one_block = all.iter().find(|c| c.blocks.len() == 1).unwrap().clone();
        let two_blocks = all.iter().find(|c| c.blocks.len() == 2).unwrap().clone();
        let (r1, mut m1) = hand(&source, &one_block, "table", 9.0, 4.0, 300.0);
        m1.note_lines = Some(tc::NOTE_LINES + 1); // 5 lines: over 4-line budget
        let (r2, mut m2) = hand(&source, &two_blocks, "table", 9.0, 4.0, 300.0);
        m2.note_lines = Some(tc::NOTE_LINES - 1); // 3 lines: within budget
        let d = choose(&source, &[one_block, two_blocks.clone()], vec![(r1, m1), (r2, m2)]).unwrap();
        assert!(chosen(&d).starts_with(&two_blocks.id), "layout within NOTE_LINES must beat 1-block layout with 5-line notes: {}", chosen(&d));
    }

    #[test]
    fn first_fitting_layout_of_a_candidate_is_taken() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let d = choose(&source, std::slice::from_ref(&c), vec![hand(&source, &c, "table", 9.0, 4.0, 500.0), hand(&source, &c, "table", 9.0, 2.5, 300.0), hand(&source, &c, "table", 8.0, 4.0, 300.0)]).unwrap();
        assert!(chosen(&d).ends_with("|table|9|2.5"), "{}", chosen(&d));
    }

    #[test]
    fn first_rotated_candidate_is_not_automatically_restored() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let all = tc::variants(&source);
        let stacked = all.iter().find(|c| c.variant == Variant::Stacked).expect("a stacked version");
        let both = [all[0].clone(), stacked.clone()];
        let d = choose(&source, &both, vec![hand(&source, &all[0], "sidewaystable", 9.0, 4.0, 500.0), hand(&source, &all[0], "table", 9.0, 4.0, 500.0), hand(&source, stacked, "table", 8.0, 4.0, 300.0)]).unwrap();
        assert_eq!(d.status, DecisionStatus::Passed, "an upright layout beats the turned one tried first");
        assert!(chosen(&d).starts_with(&stacked.id), "{}", chosen(&d));
        // nothing upright: the best turned one, not the first
        let twin = Candidate { id: format!("{}-twin", all[0].id), ..all[0].clone() };
        let both = [all[0].clone(), twin.clone()];
        let d = choose(&source, &both, vec![hand(&source, &all[0], "sidewaystable", 8.0, 4.0, 500.0), hand(&source, &twin, "sidewaystable", 9.0, 4.0, 500.0), hand(&source, &all[0], "table", 9.0, 4.0, 500.0)]).unwrap();
        assert_eq!(d.status, DecisionStatus::Rotated, "{d:?}");
        assert!(chosen(&d).ends_with("|sidewaystable|9|4") && d.warnings.iter().any(|w| w.contains("橫向")), "{d:?}");
    }

    // Astra, fourth round: at one size a single column goes first; spanning goes before shrinking
    #[test]
    fn spanning_both_columns_goes_before_a_smaller_type() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        // one candidate: the renderer lists every column size before the wide one
        let d = choose(&source, std::slice::from_ref(&c), vec![hand(&source, &c, "table", 9.0, 4.0, 500.0), hand(&source, &c, "table", 8.0, 4.0, 300.0), hand(&source, &c, "table*", 9.0, 4.0, 300.0)]).unwrap();
        assert!(chosen(&d).ends_with("|table*|9|4"), "{}", chosen(&d));
        // two candidates of one content
        let twin = Candidate { id: format!("{}-twin", c.id), ..c.clone() };
        let d = choose(&source, &[c.clone(), twin.clone()], vec![hand(&source, &c, "table", 8.0, 4.0, 300.0), hand(&source, &twin, "table*", 9.0, 4.0, 300.0)]).unwrap();
        assert!(chosen(&d).starts_with(&twin.id), "{}", chosen(&d));
    }

    #[test]
    fn one_column_goes_before_both_at_the_same_type_size() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let twin = Candidate { id: format!("{}-twin", c.id), ..c.clone() };
        let d = choose(&source, &[c.clone(), twin.clone()], vec![hand(&source, &c, "table*", 9.0, 4.0, 300.0), hand(&source, &twin, "table", 9.0, 3.5, 300.0)]).unwrap();
        assert!(chosen(&d).starts_with(&twin.id), "{}", chosen(&d));
        let d = choose(&source, std::slice::from_ref(&c), vec![hand(&source, &c, "table*", 9.0, 4.0, 300.0), hand(&source, &c, "table", 9.0, 3.5, 300.0)]).unwrap();
        assert!(chosen(&d).ends_with("|table|9|3.5"), "{}", chosen(&d));
    }

    // the key covers what TeX reads: a changed template or style file must not reuse an old layout
    #[tokio::test]
    async fn changed_template_or_page_setup_is_laid_out_again() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let main = p.main().replace("\\usepackage{graphicx}", "\\usepackage{graphicx}\n\\input{setup}");
        std::fs::write(p.dir.join("main.tex"), main).unwrap();
        std::fs::write(p.dir.join("setup.tex"), "% one\n").unwrap();
        p.journal("");
        let batches = || BATCHES.with_borrow(Vec::len);
        p.decide("{}", &["tab:main"]).await;
        p.decide("{}", &["tab:main"]).await;
        assert_eq!(batches(), 1);
        std::fs::write(p.ws.path().join("publishers/wug-journal/template.toml"), "name = \"Wug Journal, second edition\"\n").unwrap();
        p.decide("{}", &["tab:main"]).await;
        assert_eq!(batches(), 2, "the journal template changed");
        std::fs::write(p.dir.join("wug.sty"), "% one\n").unwrap();
        p.decide("{}", &["tab:main"]).await;
        assert_eq!(batches(), 3, "a style file of the paper changed");
        std::fs::write(p.dir.join("setup.tex"), "% two\n").unwrap();
        p.decide("{}", &["tab:main"]).await;
        assert_eq!(batches(), 4, "a file the preamble reads changed");
        p.journal("[table_type]\nsource = \"instructions, second edition\"\n");
        p.decide("{}", &["tab:main"]).await;
        assert_eq!(batches(), 5, "the journal's type rules changed");
        std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\nAnother sentence, Table~\\ref{tab:main}.\n").unwrap();
        p.decide("{}", &["tab:main"]).await;
        assert_eq!(batches(), 5, "the text is not page setup");
    }

    #[tokio::test]
    async fn a_kept_decision_still_hands_on_its_warnings() {
        stand_ins(|_| (500.0, 100.0));
        let p = paper(vec![main_card()]);
        let (_, first) = p.decide("{}", &["tab:main"]).await;
        let batches = BATCHES.with_borrow(Vec::len);
        let (_, again) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(BATCHES.with_borrow(Vec::len), batches, "nothing measured again");
        assert_eq!(first["tab:main"].status, DecisionStatus::Rotated, "{first:?}");
        assert_eq!(again["tab:main"].warnings, first["tab:main"].warnings);
        let report = p.materialize(&again, None).await;
        assert!(report.warnings.iter().any(|w| w.contains("橫向")), "{report:?}");
    }

    // Astra, amend6: a claim's measure read in a footnote costs more than a table in two blocks
    #[test]
    fn claim_measures_in_body_outrank_single_block() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let made = |v: Value| tc::apply_proposal(&source, &serde_json::from_value(v).unwrap()).unwrap();
        let mut noted = made(proposal(&[3, 4], &[]));
        let mut stacked = made(proposal(&[], &[&[1, 2], &[3, 4]]));
        (noted.id, stacked.id) = ("noted".into(), "stacked".into());
        assert_eq!((tc::moved_measures(&source, &noted), tc::moved_measures(&source, &stacked), noted.blocks.len(), stacked.blocks.len()), (2, 0, 1, 2));
        let d = choose(&source, &[noted.clone(), stacked.clone()], vec![hand(&source, &noted, "table", 9.0, 4.0, 300.0), hand(&source, &stacked, "table", 9.0, 4.0, 300.0)]).unwrap();
        assert!(chosen(&d).starts_with("stacked"), "{}", chosen(&d));
        // and even a larger type does not buy a footnote
        let d = choose(&source, &[noted.clone(), stacked.clone()], vec![hand(&source, &noted, "table", 9.0, 4.0, 300.0), hand(&source, &stacked, "table", 8.0, 4.0, 300.0)]).unwrap();
        assert!(chosen(&d).starts_with("stacked"), "{}", chosen(&d));
    }

    #[test]
    fn main_measure_never_goes_to_a_note() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::apply_proposal(&source, &serde_json::from_value(proposal(&[1], &[])).unwrap()).unwrap();
        let d = choose(&source, std::slice::from_ref(&c), vec![hand(&source, &c, "table", 9.0, 4.0, 300.0)]).unwrap();
        assert_eq!((d.status, d.latex.as_deref()), (DecisionStatus::InvalidData, None), "{d:?}");
    }

    /// Layouts of one card measured with a stand-in that tells them apart.
    fn measured_renders(d: &TableDecision) -> Vec<(String, f64, f64, bool)> {
        d.measurements.iter().map(|m| (m.id.clone(), m.body_pt, m.width_pt, m.upright)).collect()
    }

    // TeX time: a layout that fits at once is not set in every smaller size
    #[tokio::test]
    async fn a_table_that_fits_at_once_is_set_only_in_the_preferred_size() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let made = measured_renders(&d["tab:main"]);
        assert!(!made.is_empty() && made.iter().all(|m| m.1 == 9.0 && m.3), "{made:?}");
        assert_eq!(BATCHES.with_borrow(Vec::len), 1);
    }

    #[tokio::test]
    async fn turned_layouts_are_measured_only_after_every_upright_one_failed() {
        stand_ins(|r| (if r.table.env == "sidewaystable" { 300.0 } else { 500.0 }, 100.0));
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let made = measured_renders(&d["tab:main"]);
        let first_turned = made.iter().position(|m| !m.3).expect("a turned layout");
        assert!(made[first_turned..].iter().all(|m| !m.3), "{made:?}");
        assert!(made[..first_turned].iter().any(|m| m.1 == 8.0), "the smallest upright type was tried first: {made:?}");
        assert_eq!(d["tab:main"].status, DecisionStatus::Rotated, "{:?}", d["tab:main"].warnings);
    }

    // the other two ways a table is set (a record table, the one-click fix) keep the journal's sizes too
    #[tokio::test]
    async fn every_table_is_set_in_the_journals_points() {
        let p = paper(vec![main_card()]);
        p.journal("[table_type]\nbody_preferred_pt = 8.5\nbody_max_pt = 8.5\nnote_preferred_pt = 7.5\n");
        let headings: Vec<String> = (0..8).map(|c| format!("Unabbreviated wug measure {c}")).collect();
        let sess = Session { tables: vec![ds::ResultTable { id: "R1".into(), caption: "Zorp record table".into(), columns: headings.clone(), rows: vec![vec!["0.91".into(); 8]], note: "Scores of the wug methods.".into(), ..Default::default() }], ..Default::default() };
        let tex = crate::draft::autofloats::render_planned_table(&p.dir, Some("wug-journal"), &sess, "tab:r", "Zorp record table", &["R1".to_string()]).unwrap();
        assert!(tex.contains("\\fontsize{7.5pt}{9pt}\\selectfont\\textit{Note:}"), "{tex}");
        assert!(!["\\tiny", "\\scriptsize", "\\footnotesize", "\\small{"].iter().any(|x| tex.contains(x)), "{tex}");

        let s = shared("{}");
        s.loaded.write().await.workspace = Some(p.ws.path().to_path_buf());
        let table = textable::from_grid(&[words(&["Method", "Score"]), words(&["A", "0.91"])], "Zorp", "tab:r", &crate::find_style("booktabs").unwrap());
        let fixed = crate::tablefix::run_table_fix(&s, &p.dir, &crate::tablefix::FixRequest { table, section_index: None, paragraph_index: None, engine: None, mode: Some("layout_only".into()) }).await.unwrap();
        assert_eq!(serde_json::to_value(&fixed).unwrap()["table"]["font"], "fontsize{8.5pt}{10.2pt}\\selectfont");
    }

    // a kept hash says the table is unchanged, not that the finished page holds it
    #[tokio::test]
    async fn export_measures_the_tables_that_are_in_the_paper() {
        real_layouts(narrow);
        let p = paper(vec![main_card()]);
        p.journal("");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        assert_eq!(check_exported(&p.dir, Some("")).await, Vec::<String>::new());
        SIZE.set(never);
        let said = check_exported(&p.dir, Some("")).await;
        assert!(said.iter().any(|w| w.starts_with("tab:main · 成品檢查：比版面寬")), "{said:?}");
        SIZE.set(|_| (200.0, 900.0));
        let said = check_exported(&p.dir, Some("")).await;
        assert!(said.iter().any(|w| w.contains("比一頁高")), "{said:?}");
    }

    #[tokio::test]
    async fn export_without_evidence_is_unverified_never_passed() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        p.journal("");
        let hand = "\\section{Results}\n\\begin{table}[t]\n\\caption{Typed by hand.}\\label{tab:hand}\n\\begin{tabular}{l}\n\\mystery{x}\n\\end{tabular}\n\\end{table}\n% \\begin{table} commented out \\end{table}\n\\begin{table}\nTable placeholder\n\\end{table}\n";
        std::fs::write(p.dir.join("sections/results.tex"), hand).unwrap();
        let said = check_exported(&p.dir, None).await;
        assert!(said.len() == 1 && said[0].starts_with("tab:hand · 成品檢查 Unverified"), "{said:?}");
        let said = check_exported(&p.dir, Some("")).await;
        assert!(said.iter().any(|w| w.starts_with("tab:hand · 成品檢查 Unverified")), "{said:?}");
    }

    #[tokio::test]
    async fn export_reads_overfull_boxes_at_the_tables() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        p.journal("");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        let first = p.results().lines().position(|l| l.contains("\\begin{table}")).unwrap() + 1;
        let log = |a: usize, b: usize| format!("(./main.tex (./sections/results.tex\nOverfull \\hbox (3pt too wide) in paragraph at lines 1--1\n []\\OT1/cmr/m/n/10 a) b)\n []\n\nOverfull \\hbox (12.5pt too wide) in paragraph at lines {a}--{b}\n []\n))");
        let said = check_exported(&p.dir, Some(&log(first + 2, first + 4))).await;
        assert!(said.iter().any(|w| w.starts_with("tab:main · 成品檢查：編譯紀錄有溢出") && w.contains("12.5pt")), "{said:?}");
        let said = check_exported(&p.dir, Some(&log(1, 1))).await;
        assert!(!said.iter().any(|w| w.contains("12.5pt")), "{said:?}");
        // the same lines of another file are not this table
        let other = log(first + 2, first + 4).replace("sections/results.tex", "sections/methods.tex");
        assert!(!check_exported(&p.dir, Some(&other)).await.iter().any(|w| w.contains("12.5pt")));
    }

    #[tokio::test]
    async fn export_checks_a_hand_typed_tables_type_size() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        p.journal("");
        let mut table = textable::from_grid(&[words(&["Method", "Score"]), words(&["A", "0.91"])], "Zorp", "tab:hand", &crate::find_style("booktabs").unwrap());
        table.font = Some(textable::size_command(7.0));
        std::fs::write(p.dir.join("sections/results.tex"), format!("\\section{{Results}}\n{}\n", textable::render(&table))).unwrap();
        let said = check_exported(&p.dir, Some("")).await;
        assert!(said.iter().any(|w| w.starts_with("tab:hand · 成品檢查：表身 7.0 pt")), "{said:?}");
    }

    #[tokio::test]
    async fn workspace_limits_reach_confirmed_card_rendering() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (_, usual) = p.decide("{}", &["tab:main"]).await;
        std::fs::create_dir_all(p.ws.path().join("style")).unwrap();
        std::fs::write(p.ws.path().join("style/checks.toml"), "[table_limits]\nrows = 2\n").unwrap();
        let (_, strict) = p.decide("{}", &["tab:main"]).await;
        assert_ne!(usual["tab:main"].source_hash, strict["tab:main"].source_hash);
        assert!(strict["tab:main"].report.triggers.iter().any(|v| v.code == "rows" && v.limit == 2.0), "{:?}", strict["tab:main"].report);
        assert!(!usual["tab:main"].report.triggers.iter().any(|v| v.code == "rows"));
        // the decision made under these limits can be written
        let report = p.materialize(&strict, None).await;
        assert_eq!(report.tables_built, ["tab:main"], "{report:?}");
    }

    #[test]
    fn selection_joins_render_and_measurement_by_id() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let (a, b) = (hand(&source, &c, "table", 9.0, 4.0, 500.0), hand(&source, &c, "table", 8.0, 4.0, 300.0));
        let d = choose_table(&source, std::slice::from_ref(&c), &[a.0.clone(), b.0.clone()], &[b.1.clone(), a.1.clone()]).unwrap();
        assert_eq!(chosen(&d), b.0.id);
    }

    #[test]
    fn selection_rejects_duplicate_or_unknown_render_ids() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let (r, m) = hand(&source, &c, "table", 9.0, 4.0, 300.0);
        let one = std::slice::from_ref(&c);
        assert!(choose_table(&source, one, &[r.clone()], &[m.clone()]).is_ok());
        assert!(choose_table(&source, one, &[r.clone(), r.clone()], &[m.clone()]).is_err(), "two layouts, one id");
        assert!(choose_table(&source, one, &[r.clone()], &[m.clone(), m.clone()]).is_err(), "measured twice");
        assert!(choose_table(&source, one, &[r.clone()], &[]).is_err(), "not measured");
        let stray = MeasuredLayout { id: "other".into(), ..m.clone() };
        assert!(choose_table(&source, one, &[r.clone()], &[m.clone(), stray]).is_err(), "a measurement of nothing");
        let foreign = RenderCandidate { label: "tab:other".into(), ..r.clone() };
        assert!(choose_table(&source, one, &[foreign], &[m.clone()]).is_err(), "another table's layout");
        let unknown = RenderCandidate { candidate_id: "nowhere".into(), ..r.clone() };
        assert!(choose_table(&source, one, &[unknown], &[m.clone()]).is_err());
        assert!(choose_table(&source, &[c.clone(), c.clone()], &[r], &[m]).is_err());
    }

    #[test]
    fn wider_spacing_wins_otherwise_equal_candidates() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let (twin, third) = (Candidate { id: format!("{}-twin", c.id), ..c.clone() }, Candidate { id: format!("{}-third", c.id), ..c.clone() });
        let d = choose(&source, &[c.clone(), twin.clone(), third.clone()], vec![hand(&source, &c, "table", 9.0, 3.5, 300.0), hand(&source, &twin, "table", 9.0, 4.0, 300.0), hand(&source, &third, "table", 9.0, 2.5, 300.0)]).unwrap();
        assert!(chosen(&d).starts_with(&twin.id) && chosen(&d).ends_with("|9|4"), "{}", chosen(&d));
    }

    #[test]
    fn winner_latex_and_packages_match_measured_render() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let (mut r, m) = hand(&source, &c, "table", 9.0, 4.0, 300.0);
        r.packages = words(&["booktabs", "multirow"]);
        r.table.stretch = Some("1.1".into());
        let d = choose(&source, std::slice::from_ref(&c), vec![(r.clone(), m)]).unwrap();
        assert_eq!(d.latex.as_deref(), Some(textable::render(&r.table).trim_end()));
        assert_eq!(d.packages, r.packages);
    }

    // ── step 3 ───────────────────────────────────────────

    #[tokio::test]
    async fn variant_prompt_contains_only_one_table() {
        stand_ins(never);
        let mut p = paper(vec![main_card(), card_of("tab:second", &["Method", "Blicketness", "Daxness"], 2)]);
        p.sess.tables.push(ds::ResultTable { id: "R1".into(), caption: "Zorp record table".into(), columns: words(&["Zorp"]), rows: vec![words(&["0.123456"])], ..Default::default() });
        p.sess.record_summary = "Zorp summary of the whole record".into();
        p.save();
        let (s, _) = p.decide(&replies(json!({"proposals": []}), nothing()), &["tab:main", "tab:second"]).await;
        let sent = asked(&s, "pc-table-variants");
        assert_eq!(sent.len(), 2, "one call a table: {sent:?}");
        for prompt in &sent {
            assert!(prompt.contains("Sensitivity") != prompt.contains("Blicketness"), "{prompt}");
            assert!(!prompt.contains("Zorp") && !prompt.contains("0.123456"), "{prompt}");
            assert!(SYSTEM.chars().count() + variants_schema().to_string().chars().count() + prompt.chars().count() <= MODEL_INPUT_CHARS);
        }
    }

    #[tokio::test]
    async fn unambiguous_measured_candidate_skips_strong_model() {
        stand_ins(only_two_columns);
        let p = paper(vec![main_card()]);
        let (s, d) = p.decide(&replies(json!({"proposals": [two_columns_each(), proposal(&[], &[])]}), nothing()), &["tab:main"]).await;
        assert_eq!(d["tab:main"].status, DecisionStatus::Passed, "{:?}", d["tab:main"]);
        assert!(chosen(&d["tab:main"]).contains(":model"));
        assert_eq!((asked(&s, "pc-table-variants").len(), asked(&s, "pc-table-judge").len()), (1, 0));
        let report = p.report();
        assert_eq!((report["tables"]["tab:main"]["fast_calls"].as_u64(), report["tables"]["tab:main"]["strong_calls"].as_u64()), (Some(1), Some(0)));
        // one TeX batch a stage, the model's layouts after the program's
        assert_eq!(report["tables"]["tab:main"]["measurement_rounds"].as_u64(), Some(BATCHES.with_borrow(Vec::len) as u64));
    }

    // one block 3 % too wide, a stack near a page high that passes
    fn nearly_one_block(r: &RenderCandidate) -> (f64, f64) {
        match r.table.cols.len() {
            // five columns: 3 % over the 372 pt line, unless a model's names made them short
            5.. if r.table.rows[0].iter().any(|c| c.text.contains("Sens.")) => (300.0, 100.0),
            5.. => (383.0, 100.0),
            _ => (300.0, 500.0),
        }
    }

    fn shorter_names() -> Value {
        let short = |i: usize, short: &str, full: &str| json!({"index": i, "short": short, "definition": full});
        json!({"headings": [short(1, "Sens.", "Sensitivity"), short(2, "Spec.", "Specificity"), short(3, "Prec.", "Precision"), short(4, "Rec.", "Recall")], "rows": [], "groups": [], "move_columns": [], "blocks": []})
    }

    #[tokio::test]
    async fn passing_stack_skips_model() {
        stand_ins(nearly_one_block);
        let p = paper(vec![main_card()]);
        // shorter names are on offer, and would fit one block: they are not asked for
        let (s, d) = p.decide(&replies(json!({"proposals": [shorter_names()]}), nothing()), &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!((asked(&s, "pc-table-variants").len(), asked(&s, "pc-table-judge").len()), (0, 0));
        assert!(d.status == DecisionStatus::Passed && d.chosen.as_deref().is_some_and(|x| x.contains("stacked")), "{d:?}");
        assert!(!d.latex.as_deref().unwrap().contains("Sens."), "{d:?}");
        assert!(d.warnings.iter().any(|w| w.contains("只超寬 3.0%") && w.contains("分段版")), "{:?}", d.warnings);
        let report = p.report();
        assert_eq!((report["tables"]["tab:main"]["fast_calls"].as_u64(), report["tables"]["tab:main"]["strong_calls"].as_u64()), (Some(0), Some(0)));
    }

    #[tokio::test]
    async fn without_a_model_the_stack_stays_and_the_miss_is_said() {
        stand_ins(nearly_one_block);
        let p = paper(vec![main_card()]);
        let (s, d) = p.decide("{}", &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!((d.status, asked(&s, "pc-table-judge").len()), (DecisionStatus::Passed, 0), "{d:?}");
        assert!(d.chosen.as_deref().is_some_and(|x| x.contains("stacked")), "{d:?}");
        assert!(d.warnings.iter().any(|w| w.contains("只超寬 3.0%") && w.contains("分段版")), "{:?}", d.warnings);
        let report = p.materialize(&[("tab:main".to_string(), d.clone())].into_iter().collect(), None).await;
        assert!(report.tables_built == ["tab:main"] && report.warnings.iter().any(|w| w.contains("分段版")), "{report:?}");
        // and it is still there to look up after the job is gone
        let kept = &p.stored().tables["tab:main"].decision.warnings;
        assert!(kept.iter().any(|w| w.contains("分段版")), "{kept:?}");
    }

    #[tokio::test]
    async fn a_wider_miss_or_a_low_stack_asks_nothing() {
        for size in [(|r: &RenderCandidate| if r.table.cols.len() >= 5 { (400.0, 100.0) } else { (300.0, 500.0) }) as Size, |r| if r.table.cols.len() >= 5 { (383.0, 100.0) } else { (300.0, 300.0) }] {
            stand_ins(size);
            let p = paper(vec![main_card()]);
            let (s, d) = p.decide("{}", &["tab:main"]).await;
            assert_eq!((d["tab:main"].status, asked(&s, "pc-table-variants").len()), (DecisionStatus::Passed, 0), "{:?}", d["tab:main"]);
        }
    }

    #[tokio::test]
    async fn failed_fast_model_escalates_once() {
        stand_ins(only_two_columns);
        let p = paper(vec![main_card()]);
        let mock = json!({"_when": {"pc-table-variants": [{"has": "", "fail": "model down"}]}, "pc-table-judge": [{"candidate": null, "proposal": two_columns_each()}]}).to_string();
        let (s, d) = p.decide(&mock, &["tab:main"]).await;
        assert_eq!(d["tab:main"].status, DecisionStatus::Passed, "{:?}", d["tab:main"]);
        assert_eq!(asked(&s, "pc-table-judge").len(), 1);
        let report = p.report();
        assert_eq!((report["tables"]["tab:main"]["fast_calls"].as_u64(), report["tables"]["tab:main"]["strong_calls"].as_u64()), (Some(1), Some(1)));
    }

    // a rescue is placed whatever its notes take, so the author has to hear of it
    #[tokio::test]
    async fn a_rescue_over_the_note_budget_is_said() {
        fn nine_lines(_: PathBuf, renders: Vec<RenderCandidate>) -> Later<Result<Vec<MeasuredLayout>, String>> {
            let size = SIZE.get();
            let out = renders.iter().map(|r| MeasuredLayout { note_lines: Some(9), ..measured_of(r, size(r).0, size(r).1) }).collect();
            Box::pin(async move { Ok(out) })
        }
        stand_ins(only_two_columns);
        STAND_INS.set(STAND_INS.get().map(|t| Tools { measure: nine_lines, ..t }));
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide(&replies(json!({"proposals": [two_columns_each()]}), nothing()), &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(d.status, DecisionStatus::Passed, "{d:?}");
        assert!(d.warnings.iter().any(|w| w.contains("表註 9 行")), "{:?}", d.warnings);
    }

    #[tokio::test]
    async fn a_refused_call_is_said_even_when_a_layout_passes() {
        stand_ins(only_two_columns);
        let p = paper(vec![main_card()]);
        let mock = json!({"_when": {"pc-table-variants": [{"has": "", "fail": crate::llm::CALL_LIMIT_SAID}]}, "pc-table-judge": [{"candidate": null, "proposal": two_columns_each()}]}).to_string();
        let (_, d) = p.decide(&mock, &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(d.status, DecisionStatus::Passed, "{d:?}");
        assert!(d.warnings.iter().any(|w| w.contains(crate::llm::CALL_LIMIT_SAID)), "{:?}", d.warnings);
    }

    #[tokio::test]
    async fn model_cannot_select_an_invalid_candidate() {
        stand_ins(never);
        let p = paper(vec![main_card()]);
        let id = tc::variants(&snap(&p))[0].id.clone();
        let (s, d) = p.decide(&replies(json!({"proposals": []}), json!({"candidate": id, "proposal": null})), &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(asked(&s, "pc-table-judge").len(), 1);
        assert!(d.status != DecisionStatus::Passed && d.latex.is_none(), "{d:?}");
        assert!(d.warnings.iter().any(|w| w.contains("沒有通過檢查")), "{d:?}");
    }

    #[tokio::test]
    async fn model_cannot_drop_a_confirmed_column() {
        stand_ins(only_two_columns);
        let p = paper(vec![main_card()]);
        let dropped = json!({"proposals": [proposal(&[], &[&[1]])]});
        let (_, d) = p.decide(&replies(dropped, nothing()), &["tab:main"]).await;
        assert!(d["tab:main"].status != DecisionStatus::Passed && d["tab:main"].latex.is_none(), "{:?}", d["tab:main"]);
        let rejected = p.report()["tables"]["tab:main"]["rejected"].to_string();
        assert!(rejected.contains(":model") && rejected.contains("提案不能用"), "{rejected}");
    }

    #[tokio::test]
    async fn proposal_cannot_inject_latex() {
        stand_ins(only_two_columns);
        let p = paper(vec![main_card()]);
        let mut bad = two_columns_each();
        bad["headings"] = json!([{"index": 1, "short": "\\input{secret}", "definition": "Sensitivity"}]);
        let (_, d) = p.decide(&replies(json!({"proposals": [bad]}), nothing()), &["tab:main"]).await;
        let d = &d["tab:main"];
        assert!(d.status != DecisionStatus::Passed && d.latex.is_none(), "{d:?}");
        assert!(p.report()["tables"]["tab:main"]["rejected"].to_string().contains("markup"));
    }

    #[tokio::test]
    async fn model_budget_is_bounded() {
        stand_ins(never);
        let p = paper(vec![main_card()]);
        let (s, d) = p.decide(&replies(json!("not the shape"), json!("nor this")), &["tab:main"]).await;
        assert!(d["tab:main"].latex.is_none());
        let report = p.report();
        let entry = &report["tables"]["tab:main"];
        assert_eq!((entry["fast_calls"].as_u64(), entry["strong_calls"].as_u64()), (Some(1), Some(1)), "one logical call each");
        // each engine of a task is asked twice at most: the reply and one re-ask
        for (task, schema) in [("pc-table-variants", variants_schema()), ("pc-table-judge", judge_schema())] {
            let sent = asked(&s, task);
            assert!((1..=4).contains(&sent.len()), "{task}: {}", sent.len());
            assert!(sent.iter().all(|u| SYSTEM.chars().count() + schema.to_string().chars().count() + u.chars().count() <= MODEL_INPUT_CHARS), "{task}");
        }
        // a table too large for one call is not sent cut in two
        let big = paper(vec![card_of("tab:main", &HEADINGS, 400)]);
        let (s, d) = big.decide("{}", &["tab:main"]).await;
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty());
        assert!(d["tab:main"].warnings.iter().any(|w| w.contains("太大")), "{:?}", d["tab:main"].warnings);
    }

    // ── steps 4 and 5 ────────────────────────────────────

    #[tokio::test]
    async fn layout_failure_reaches_every_job_report() {
        stand_ins(never);
        let mut p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let report = p.materialize(&d, None).await;
        assert!(report.warnings.iter().any(|w| w.starts_with("tab:main") && w.contains("放不下")), "{report:?}");
        assert_eq!(report.placeholders_kept, ["tab:main"]);
        assert!(!p.stored().tables["tab:main"].placed);
        std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\nOld text.\n").unwrap();
        p.sess.drafts = vec![draft("Results", "Table~\\ref{tab:main} shows it.")];
        p.save();
        let done = crate::draft::topaper::place_prepared(&p.dir, &p.draft_dir(), Some(p.ws.path()), &Default::default(), &p.sess, None, &Default::default(), &d).unwrap();
        assert!(done.notation_warnings.iter().any(|w| w.contains("tab:main") && w.contains("放不下")), "{:?}", done.notation_warnings);
        assert!(p.results().contains("Table placeholder"), "{}", p.results());
    }

    fn draft(section: &str, text: &str) -> ds::DraftSection {
        ds::DraftSection { section: section.into(), paras: vec![ds::DraftPara { text: text.into(), ..Default::default() }], ..Default::default() }
    }

    #[tokio::test]
    async fn rotation_is_visible_in_sync_and_background_jobs() {
        stand_ins(|_| (500.0, 100.0));
        let mut p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(d["tab:main"].status, DecisionStatus::Rotated, "{:?}", d["tab:main"]);
        let report = p.materialize(&d, None).await;
        assert_eq!(report.tables_built, ["tab:main"], "{report:?}");
        assert!(report.warnings.iter().any(|w| w.contains("tab:main") && w.contains("橫向")), "{report:?}");
        assert!(p.results().contains("sidewaystable") && p.main().contains("rotating"));
        std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\nOld text.\n").unwrap();
        p.sess.drafts = vec![draft("Results", "Table~\\ref{tab:main} shows it.")];
        p.save();
        let done = crate::draft::topaper::place_prepared(&p.dir, &p.draft_dir(), Some(p.ws.path()), &Default::default(), &p.sess, None, &Default::default(), &d).unwrap();
        assert!(done.notation_warnings.iter().any(|w| w.contains("tab:main") && w.contains("橫向")), "{:?}", done.notation_warnings);
    }

    #[tokio::test]
    async fn notation_failure_blocks_the_selected_table() {
        stand_ins(narrow);
        let (mut card, grid) = main_card();
        card.caption = "Measures, extending Table 1".into();
        let p = paper(vec![(card, grid)]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(d["tab:main"].status, DecisionStatus::Passed);
        let report = p.materialize(&d, None).await;
        assert!(report.tables_built.is_empty() && report.warnings.iter().any(|w| w.contains("tab:main · 表格沒有通過 LaTeX 檢查")), "{report:?}");
        assert!(!p.results().contains("61.0") && !p.main().contains("booktabs"), "nothing of it reaches the paper");
        let kept = &p.stored().tables["tab:main"];
        assert!(!kept.placed && kept.rendered_hash.is_none() && kept.decision.latex.is_none());
    }

    #[tokio::test]
    async fn only_the_winner_installs_packages() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert!(!p.main().contains("booktabs"), "laying out changes nothing");
        p.materialize(&d, None).await;
        let main = p.main();
        assert!(main.contains("booktabs") && !main.contains("rotating"), "{main}");
    }

    #[tokio::test]
    async fn only_selected_candidate_installs_packages() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert!(d["tab:main"].measurements.len() > 1, "stacked and turned layouts were measured too");
        p.materialize(&d, None).await;
        let main = p.main();
        assert!(main.contains("booktabs") && !main.contains("multirow") && !main.contains("rotating"), "{main}");
    }

    #[tokio::test]
    async fn manual_table_is_never_replaced_by_background_generation() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let own = "\\section{Results}\nTable~\\ref{tab:main} shows it.\n\n\\begin{table}\n\\caption{Typed by hand.}\\label{tab:main}\n\\begin{tabular}{l}x\\end{tabular}\n\\end{table}\n";
        std::fs::write(p.dir.join("sections/results.tex"), own).unwrap();
        let report = p.materialize(&d, None).await;
        assert!(report.tables_built.is_empty(), "{report:?}");
        assert_eq!(p.results(), own);
    }

    #[tokio::test]
    async fn confirmed_table_does_not_fall_back_to_unrelated_record_data() {
        stand_ins(narrow);
        let mut p = paper(vec![main_card()]);
        p.sess.tables.push(ds::ResultTable { id: "R1".into(), caption: "Measures of the wug methods".into(), columns: words(&["Method", "Accuracy"]), rows: vec![words(&["A", "0.11"]), words(&["B", "0.12"])], ..Default::default() });
        p.sess.figures.as_mut().unwrap().items[0].evidence = words(&["R1"]);
        p.save();
        // no decision for it: a stand-in, never the record table
        let report = p.materialize(&Default::default(), None).await;
        assert!(report.tables_built.is_empty() && report.placeholders_kept == ["tab:main"], "{report:?}");
        assert!(!p.results().contains("0.11") && report.warnings.iter().any(|w| w.contains("tab:main")), "{report:?}");
        assert!(prepared_table(&Default::default(), "tab:main").unwrap().is_none());
    }

    #[tokio::test]
    async fn oversized_stack_is_not_silently_rotated() {
        // one block is too wide; the stacked ones are narrow enough and too tall; turned it would fit
        stand_ins(|r| if r.table.env == "sidewaystable" { (500.0, 100.0) } else if r.table.cols.len() > 4 { (500.0, 100.0) } else { (300.0, 700.0) });
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(d["tab:main"].status, DecisionStatus::Unplaceable, "{:?}", d["tab:main"]);
        assert!(d["tab:main"].latex.is_none());
    }

    #[tokio::test]
    async fn sync_and_background_surface_table_warnings() {
        stand_ins(never);
        let mut p = paper(vec![main_card()]);
        p.sess.drafts = vec![draft("Results", "Table~\\ref{tab:main} shows it.")];
        p.save();
        let s = shared("{}");
        s.loaded.write().await.workspace = Some(p.ws.path().to_path_buf());
        let body = |r: crate::draft::Resp| async move { serde_json::from_slice::<Value>(&axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap()).unwrap() };
        let query = || axum::extract::Query(Default::default());
        // the background report
        let r = crate::draft::autofloats::materialize_floats_route(axum::extract::State(s.clone()), axum::extract::Path("p1".into()), query()).await;
        let report = body(r).await;
        assert!(report["warnings"].to_string().contains("放不下"), "{report}");
        // the request the author waits for
        std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\nOld text.\n").unwrap();
        let r = crate::draft::insert_drafts(axum::extract::State(s), axum::extract::Path("p1".into()), query(), None).await;
        assert!(r.status().is_success());
        let shown = body(r).await;
        assert!(shown["warnings"].to_string().contains("tab:main") && shown["warnings"].to_string().contains("放不下"), "{}", shown["warnings"]);
    }

    /// `p` with its Results text as a skeleton, as the app writes a paper now.
    fn with_skeleton(p: &mut Paper) -> Shared {
        use pc_core::draft::skeleton::{Block, Para, Section, Skeleton, State};
        let para = Para { id: "p1".into(), say: "Show it".into(), text: "Table~\\ref{tab:main} shows it.".into(), state: State::Text, ..Default::default() };
        let section = Section { id: "s1".into(), title: "Results".into(), role: "results".into(), blocks: vec![Block { id: "b1".into(), title: "B".into(), paras: vec![para], ..Default::default() }] };
        p.sess.skeleton = Some(Skeleton { sections: vec![section], ..Default::default() });
        p.sess.drafts = vec![draft("Results", "Table~\\ref{tab:main} shows it.")];
        p.save();
        // a workspace of its own: nothing is read from the one the app is set to
        p.journal("");
        let s = shared("{}");
        s.loaded.try_write().unwrap().workspace = Some(p.ws.path().to_path_buf());
        s
    }

    /// What can be looked up later: the card's findings and the skeleton's notes.
    fn kept_notes(p: &Paper) -> String {
        let sess = Session::load_in(&p.draft_dir()).unwrap();
        let found = sess.record_card.iter().flat_map(|c| c.findings.iter().map(|f| format!("card {}\n", f.detail)));
        found.chain(sess.skeleton.iter().flat_map(|k| k.threads.iter().map(|t| format!("note {}\n", t.conclusion)))).collect()
    }

    // a request's warnings are gone with the reply unless they are kept
    #[tokio::test]
    async fn inserting_keeps_its_warnings_where_they_can_be_looked_up() {
        stand_ins(never);
        let mut p = paper(vec![main_card()]);
        let s = with_skeleton(&mut p);
        let query = axum::extract::Query(Default::default());
        let r = crate::draft::insert_drafts(axum::extract::State(s), axum::extract::Path("p1".into()), query, None).await;
        let (status, body) = (r.status(), axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap());
        assert!(status.is_success(), "{}", String::from_utf8_lossy(&body));
        let kept = kept_notes(&p);
        assert!(kept.contains("tab:main") && kept.contains("放不下"), "{kept}");
        let said = export_warnings(&p.dir);
        assert!(said.iter().any(|w| w.starts_with("tab:main") && w.contains("放不下")), "{said:?}");
    }

    #[tokio::test]
    async fn a_hand_insert_keeps_its_warnings_and_passes_the_notation_check() {
        stand_ins(narrow);
        let mut p = paper(vec![main_card()]);
        p.sess.tables = vec![ds::ResultTable { id: "T9".into(), caption: "Hand table, extending Table 1".into(), columns: words(&["Method", "Score"]), rows: vec![words(&["A", "0.91"])], note: String::new(), from: vec![], inserted: false }];
        let s = with_skeleton(&mut p);
        let r = crate::draft::insert_table(axum::extract::State(s), axum::extract::Path(("p1".into(), "T9".into())), None).await;
        assert!(r.status().is_success());
        assert!(p.results().contains("Hand table"), "the author's table goes in as asked");
        let kept = kept_notes(&p);
        assert!(kept.contains("manual") && kept.contains("沒有通過 LaTeX 檢查"), "{kept}");
        let said = export_warnings(&p.dir);
        assert!(said.iter().any(|w| w.contains("沒有通過 LaTeX 檢查")), "{said:?}");
    }

    #[tokio::test]
    async fn a_failed_layout_run_is_kept_with_its_reason() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        std::fs::remove_file(p.dir.join("main.tex")).unwrap();
        let (d, said) = prepare_for_place(&shared("{}"), &p.ctx(), &p.sess).await;
        assert!(said.iter().any(|w| w.contains("表格沒有排版")), "{said:?}");
        let why = &d["tab:main"].warnings;
        assert!(why.iter().any(|w| w.starts_with("tab:main · 表格沒有排版：")), "{why:?}");
    }

    // ── notes that belong in the running text ─────────────

    const STATED: &str = "95 percent percentile bootstrap with 1000 patient resamples.";

    fn noted_card(label: &str) -> (Card, Vec<Vec<String>>) {
        let (mut card, grid) = card_of(label, &HEADINGS, 3);
        card.measure.interval = STATED.trim_end_matches('.').into();
        (card, grid)
    }

    /// A paper whose table is placed in full and whose Methods say `text`.
    async fn placed_with_methods(cards: Vec<(Card, Vec<Vec<String>>)>, labels: &[&str], text: &str) -> Paper {
        let p = paper(cards);
        p.journal("");
        methods(&p, text);
        let (_, d) = p.decide("{}", labels).await;
        p.materialize(&d, None).await;
        p
    }

    fn methods(p: &Paper, text: &str) {
        std::fs::write(p.dir.join("sections/methods.tex"), format!("\\section{{Methods}}\n\n{text}\n")).unwrap();
        let main = p.main();
        if !main.contains("sections/methods") {
            std::fs::write(p.dir.join("main.tex"), main.replace("\\input{sections/results}", "\\input{sections/methods}\n\\input{sections/results}")).unwrap();
        }
    }

    async fn finalize(p: &Paper) -> Vec<String> {
        finalize_table_notes(&p.dir, Some(p.ws.path())).await
    }

    // a note removed on words that only stand near each other loses what it said
    #[tokio::test]
    async fn note_removed_only_after_exact_coverage() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], "Patient resamples gave the intervals by a percentile method.").await;
        let full = p.results();
        assert!(full.contains("percentile bootstrap"), "{full}");
        assert_eq!(finalize(&p).await, Vec::<String>::new());
        assert_eq!(p.results(), full);
        methods(&p, &format!("We compared the methods. {STATED}"));
        finalize(&p).await;
        let short = p.results();
        assert!(!short.contains("percentile bootstrap") && short.contains("61.0") && short.contains("\\label{tab:main}"), "{short}");
        let kept = &p.stored().tables["tab:main"];
        assert_eq!(kept.rendered_hash, written_table(&p.dir, "tab:main").map(|t| content_hash(t.as_bytes())));
        assert!(export_warnings(&p.dir).is_empty(), "{:?}", export_warnings(&p.dir));
        let report = p.report();
        assert_eq!(report["tables"]["tab:main"]["notes"]["moved_to_text"].as_array().map(Vec::len), Some(1), "{report}");
    }

    #[tokio::test]
    async fn same_number_wrong_condition_is_not_coverage() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], "95 percent percentile bootstrap with 100 patient resamples.").await;
        let full = p.results();
        for wrong in ["95 percent percentile bootstrap with 100 patient resamples.", "90 percent percentile bootstrap with 1000 patient resamples.", "95 percent percentile bootstrap with 1000 image resamples."] {
            methods(&p, wrong);
            finalize(&p).await;
            assert_eq!(p.results(), full, "{wrong}");
        }
        // words in a comment or in the Results prove nothing about the Methods
        methods(&p, &format!("% {STATED}"));
        std::fs::write(p.dir.join("sections/results.tex"), format!("{full}\n{STATED}\n")).unwrap();
        finalize(&p).await;
        assert!(p.results().contains(&full));
    }

    /// Two rows called by short names the card's notes spell out.
    fn named_card(label: &str) -> (Card, Vec<Vec<String>>) {
        let (mut card, mut grid) = card_of(label, &HEADINGS, 2);
        (grid[1][0], grid[2][0]) = ("Dax net".into(), "Toma net".into());
        card.grid = grid.clone();
        card.notes = words(&["Dax net, model pretrained on public wug scans.", "Toma net, model initialized on GizmoSet."]);
        (card, grid)
    }

    // one introduction in the Methods serves every table that uses the short name
    #[tokio::test]
    async fn one_definition_covers_multiple_tables() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![named_card("tab:main"), named_card("tab:second")], &["tab:main", "tab:second"], "Two networks were trained.").await;
        assert_eq!(p.results().matches("public wug scans").count(), 2, "{}", p.results());
        methods(&p, "Networks started from pretraining on public wug scans (Dax net) or GizmoSet (Toma net).");
        finalize(&p).await;
        let short = p.results();
        assert!(!short.contains("wug scans") && !short.contains("GizmoSet") && short.matches("Dax net").count() == 2, "{short}");
    }

    /// Says what the note says in words no rule reads.
    const PARAPHRASE: &str = "Intervals were 95 percent percentile bootstrap intervals. Each used 1000 patient resamples.";

    fn fact_id_of(p: &Paper) -> String {
        serde_json::to_value(&p.stored().tables["tab:main"].notes).unwrap()["facts"][0]["id"].to_string()
    }

    fn quoting(p: &Paper, quote: &str) -> String {
        json!({"_when": {"pc-table-evidence": [{"has": "", "reply": {"facts": [{"fact_id": fact_id_of(p), "quotes": [quote], "scope": [], "status": "supported"}]}}]}}).to_string()
    }

    // a question costs a call: one a paragraph, and none again while it reads the same
    #[tokio::test]
    async fn evidence_is_asked_once_a_paragraph_and_kept() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], PARAPHRASE).await;
        std::fs::write(p.dir.join("sections/results.tex"), format!("{}\nA sentence of the Results only.\n", p.results())).unwrap();
        let s = shared(&quoting(&p, "words that are not there"));
        for _ in 0..2 {
            assert_eq!(notes::ask_evidence(&s, &p.dir, Some(p.ws.path())).await, Vec::<String>::new());
        }
        let sent = asked(&s, "pc-table-evidence");
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(sent[0].contains(PARAPHRASE) && sent[0].contains(&fact_id_of(&p)) && !sent[0].contains("Results only") && sent[0].chars().count() <= 6000, "{}", sent[0]);
        finalize(&p).await;
        assert!(p.results().contains("percentile bootstrap"), "a quote that is not in the paragraph removes nothing");
        methods(&p, &format!("{PARAPHRASE} Nothing else."));
        notes::ask_evidence(&s, &p.dir, Some(p.ws.path())).await;
        assert_eq!(asked(&s, "pc-table-evidence").len(), 2);
    }

    #[tokio::test]
    async fn a_failed_question_keeps_the_note() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], PARAPHRASE).await;
        let s = shared(&json!({"_when": {"pc-table-evidence": [{"has": "", "fail": "model down"}]}}).to_string());
        let full = p.results();
        let said = notes::ask_evidence(&s, &p.dir, Some(p.ws.path())).await;
        assert!(said.iter().any(|w| w.contains("表註")), "{said:?}");
        finalize(&p).await;
        assert_eq!(p.results(), full);
        // nothing was learnt: it is asked again next time
        let before = asked(&s, "pc-table-evidence").len();
        notes::ask_evidence(&s, &p.dir, Some(p.ws.path())).await;
        assert!(asked(&s, "pc-table-evidence").len() > before);
    }

    // the export reads the quote again and asks nobody
    #[tokio::test]
    async fn a_quoted_statement_removes_the_note() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], PARAPHRASE).await;
        let s = shared(&quoting(&p, PARAPHRASE));
        notes::ask_evidence(&s, &p.dir, Some(p.ws.path())).await;
        finalize(&p).await;
        assert!(!p.results().contains("percentile bootstrap"), "{}", p.results());
        assert!(export_warnings(&p.dir).is_empty() && notes::unproven(&p.dir).is_empty());
        methods(&p, "The intervals are described elsewhere.");
        finalize(&p).await;
        assert!(p.results().contains("percentile bootstrap"));
    }

    // a general sentence covers a note `for rates` only where the study's own records show one method
    #[tokio::test]
    async fn a_general_statement_removes_a_rates_note_only_with_one_method() {
        use pc_core::draft::skeleton::{Block, Para, Section, Skeleton};
        const HANDOFF: (&str, &str) = ("handoff.md", "# Handoff\nAll 95% confidence intervals used a bootstrap.\n");
        const SECOND: (&str, &str) = ("results.md", "# Results\nSensitivity used Wilson intervals.\n");
        for (records, one) in [(vec![HANDOFF], true), (vec![HANDOFF, SECOND], false)] {
            real_layouts(narrow);
            let (mut card, grid) = card_of("tab:main", &["Method", "Sensitivity", "Specificity"], 3);
            card.notes = words(&["95% bootstrap confidence intervals for rates."]);
            let mut p = paper(vec![(card, grid)]);
            p.journal("");
            for (name, text) in &records {
                let file = ds::save_record_in(&p.draft_dir(), name, text.as_bytes()).unwrap();
                p.sess.records.push(file);
            }
            let para = Para { id: "m1".into(), say: "統計分析".into(), ..Default::default() };
            p.sess.skeleton = Some(Skeleton { sections: vec![Section { id: "s1".into(), title: "Methods".into(), role: "methods".into(), blocks: vec![Block { id: "b1".into(), title: "B".into(), paras: vec![para], ..Default::default() }] }], ..Default::default() });
            p.save();
            let universal = |facts: BTreeMap<String, Vec<pc_core::table_compliance::NoteFact>>| facts.values().flatten().map(|f| f.universal).collect::<Vec<_>>();
            // before the table is placed, as the writer is told
            assert_eq!(universal(notes::facts_for_writing(&shared("{}"), &p.ctx(), &p.sess).await), [one]);
            methods(&p, "Nothing yet.");
            let (_, d) = p.decide("{}", &["tab:main"]).await;
            p.materialize(&d, None).await;
            let full = p.results();
            assert!(full.contains("for rates"), "{full}");
            assert_eq!(universal(notes::facts_for_writing(&shared("{}"), &p.ctx(), &p.sess).await), [one], "and once it is placed");
            methods(&p, "All intervals were 95\\% bootstrap confidence intervals.");
            finalize(&p).await;
            let now = p.results();
            if one {
                assert!(!now.contains("for rates") && now.contains("95\\% CI"), "{now}");
                assert!(notes::unproven(&p.dir).is_empty() && export_warnings(&p.dir).is_empty(), "{:?}", export_warnings(&p.dir));
            } else {
                assert_eq!(now, full);
            }
        }
    }

    // what the text took over can leave a level alone under the table, and then it has room in a heading
    #[tokio::test]
    async fn a_level_left_alone_under_the_table_moves_into_the_headings() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], "Nothing yet.").await;
        assert!(p.results().contains("95\\% CI.") && p.results().contains(STATED), "{}", p.results());
        methods(&p, STATED);
        assert_eq!(finalize(&p).await, Vec::<String>::new());
        let now = p.results();
        assert!(now.contains("Sensitivity (\\%, 95\\% CI)") && !now.contains("95\\% CI.") && !now.contains("bootstrap"), "{now}");
        assert_eq!(p.report()["tables"]["tab:main"]["notes"]["count"], 0, "the level stands once, in the heading");
        assert!(notes::unproven(&p.dir).is_empty() && export_warnings(&p.dir).is_empty(), "{:?}", export_warnings(&p.dir));
        finalize(&p).await;
        assert_eq!(p.results(), now);
    }

    // a heading too wide with it, or fitting only in smaller type, is no reason to lose the shorter notes
    #[tokio::test]
    async fn a_level_that_does_not_fit_a_heading_stays_under_the_shortened_table() {
        fn headed(r: &RenderCandidate) -> bool {
            textable::render(&r.table).contains("95\\% CI)")
        }
        let wide: Size = |r| (if headed(r) { 700.0 } else { 200.0 }, 100.0);
        let smaller: Size = |r| (if headed(r) && r.font_pt > 8.5 { 400.0 } else { 200.0 }, 100.0);
        // across both columns it would fit, but a page-wide table is worse than one note
        let page_wide: Size = |r| (if r.table.env.starts_with("sideways") || headed(r) && r.table.env == "table" { 700.0 } else { 200.0 }, 100.0);
        for (size, class) in [(wide, "article"), (smaller, "article"), (page_wide, "IEEEtran")] {
            real_layouts(size);
            let p = paper(vec![noted_card("tab:main")]);
            p.journal("");
            std::fs::write(p.dir.join("main.tex"), p.main().replace("{article}", &format!("{{{class}}}"))).unwrap();
            methods(&p, "Nothing yet.");
            let (_, d) = p.decide("{}", &["tab:main"]).await;
            p.materialize(&d, None).await;
            methods(&p, STATED);
            assert_eq!(finalize(&p).await, Vec::<String>::new());
            let now = p.results();
            assert!(now.contains("95\\% CI.") && !now.contains("bootstrap") && !now.contains("95\\% CI)") && now.contains("\\fontsize{9pt}") && now.contains("\\begin{table}["), "{now}");
            assert_eq!(p.report()["tables"]["tab:main"]["notes"]["count"], 1, "the level stands once, under the table");
            assert!(notes::unproven(&p.dir).is_empty() && export_warnings(&p.dir).is_empty(), "{:?}", export_warnings(&p.dir));
        }
    }

    const SPOKEN: &str = "Wug dax reading performance and alert burden for two zorp models.";
    const ALERTS: &str = "Alerts per 1,000 wug images.";
    const UNIT_SAID: &str = "and alerts per 1,000 wug images for";
    const LEVEL_SAID: &str = "performance (90\\% CIs for sensitivity and specificity)";

    /// A table whose caption can take both the unit of its alert counts and the level of its intervals.
    fn operating_card(interval: &str, notes: &[&str]) -> (Card, Vec<Vec<String>>) {
        let grid = vec![words(&["Model", "Sensitivity", "Specificity", "Alerts^1"]), words(&["Wug net", "91.0% [88.0%, 93.0%]", "81.0% [78.0%, 83.0%]", "57"]), words(&["Zorp net", "92.0% [89.0%, 94.0%]", "82.0% [79.0%, 84.0%]", "58"])];
        let card = Card { label: "tab:main".into(), kind: "table".into(), caption: SPOKEN.into(), grid: grid.clone(), measure: Measure { interval: interval.into(), ..Default::default() }, notes: words(notes), ..Default::default() };
        (card, grid)
    }

    async fn placed_under(caption_lines: fn(&str) -> Option<usize>, notes: &[&str]) -> (Paper, TableDecision) {
        real_layouts(narrow);
        CAPTION.set(caption_lines);
        let p = paper(vec![operating_card("90% CI", notes)]);
        p.journal("");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        (p, d["tab:main"].clone())
    }

    const CROWDED: [&str; 3] = [ALERTS, "Blick net saw wugs only.", "Zorps were counted twice."];

    // a count per so many and a level stood as two notes more under a table already over the budget
    #[tokio::test]
    async fn a_table_over_the_budget_says_its_unit_and_level_in_the_caption() {
        let (p, d) = placed_under(|c| Some(c.len().div_ceil(60)), &CROWDED).await;
        let latex = p.results();
        assert!(d.status == DecisionStatus::Passed && latex.contains(UNIT_SAID) && latex.contains(LEVEL_SAID) && !latex.contains(ALERTS) && !latex.contains("90\\% CI."), "{latex}");
        assert!(latex.contains("Blick net saw wugs only.") && latex.contains("\\begin{table}["), "{latex}");
        assert_eq!(p.report()["tables"]["tab:main"]["notes"]["count"], 2);
        assert_eq!(CAPTIONS.get(), 1);
        // the card keeps its own words, and the export reads the same table back
        assert_eq!(p.sess.record_card.as_ref().unwrap().cards[0].caption, SPOKEN);
        assert_eq!(check_exported(&p.dir, Some("")).await, Vec::<String>::new());
        assert_eq!(export_warnings(&p.dir), Vec::<String>::new());

        // inside the budget nothing is moved and no caption is counted
        let (p, d) = placed_under(|_| Some(1), &[ALERTS]).await;
        let latex = p.results();
        assert!(d.status == DecisionStatus::Passed && latex.contains(SPOKEN) && latex.contains(ALERTS) && latex.contains("90\\% CI."), "{latex}");
        assert_eq!(CAPTIONS.get(), 0);
    }

    // a caption two lines longer, or one that cannot be counted, is no gain on the note
    #[tokio::test]
    async fn a_caption_that_grows_too_long_keeps_the_note() {
        let (p, _) = placed_under(|c| Some(if c.contains("per 1,000") { 3 } else { 1 }), &CROWDED).await;
        let latex = p.results();
        assert!(latex.contains(LEVEL_SAID) && latex.contains("and alert burden") && latex.contains(ALERTS) && !latex.contains("90\\% CI."), "{latex}");

        let longer: fn(&str) -> Option<usize> = |c| Some(if c.starts_with("Wug dax reading performance and alert burden") { 1 } else { 3 });
        for count in [longer, |_| None] {
            let (p, d) = placed_under(count, &CROWDED).await;
            let latex = p.results();
            assert!(d.status == DecisionStatus::Passed && latex.contains(SPOKEN) && latex.contains(ALERTS) && latex.contains("90\\% CI."), "{latex}");
            let rejected = p.report()["tables"]["tab:main"]["rejected"].to_string();
            assert!(rejected.contains("表註留著"), "{rejected}");
        }
    }

    // what the text took over leaves room to say the rest in the caption, and it comes back with the notes
    #[tokio::test]
    async fn after_the_text_takes_a_note_the_rest_may_move_into_the_caption() {
        const SAID: &str = "90 percent percentile bootstrap with 500 patient resamples.";
        for (count, moved) in [((|_| Some(1)) as fn(&str) -> Option<usize>, true), (|_| None, false)] {
            real_layouts(narrow);
            CAPTION.set(count);
            let p = paper(vec![operating_card(SAID.trim_end_matches('.'), &[ALERTS])]);
            p.journal("");
            methods(&p, "Nothing yet.");
            let (_, d) = p.decide("{}", &["tab:main"]).await;
            p.materialize(&d, None).await;
            let full = p.results();
            assert!(full.contains(SPOKEN) && full.contains(ALERTS) && full.contains(SAID), "{full}");
            let notes = |p: &Paper| p.report()["tables"]["tab:main"]["notes"]["count"].clone();
            let at_first = notes(&p);

            methods(&p, SAID);
            assert_eq!(finalize(&p).await, Vec::<String>::new());
            let now = p.results();
            assert!(!now.contains("bootstrap") && now.contains("\\begin{table}["), "{now}");
            if moved {
                assert!(now.contains(UNIT_SAID) && now.contains(LEVEL_SAID) && !now.contains(ALERTS), "{now}");
                assert_eq!(notes(&p), 0);
            } else {
                // the headings still take what they can
                assert!(now.contains(SPOKEN) && now.contains(ALERTS) && now.contains("Sensitivity (\\%, 90\\% CI)"), "{now}");
            }
            assert!(notes::unproven(&p.dir).is_empty() && export_warnings(&p.dir).is_empty(), "{:?}", export_warnings(&p.dir));
            finalize(&p).await;
            assert_eq!(p.results(), now);
            assert_eq!(check_exported(&p.dir, Some("")).await, Vec::<String>::new());

            methods(&p, "Nothing again.");
            finalize(&p).await;
            assert_eq!((p.results(), notes(&p)), (full, at_first));
        }
    }

    #[tokio::test]
    async fn editing_paragraph_restores_note() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], "Nothing yet.").await;
        let full = p.results();
        methods(&p, STATED);
        finalize(&p).await;
        assert_ne!(p.results(), full);
        methods(&p, "The intervals are described elsewhere.");
        let said = finalize(&p).await;
        assert_eq!(p.results(), full);
        assert!(said.iter().any(|w| w.starts_with("tab:main") && w.contains("放回")), "{said:?}");
        // and the export does the same by itself before it builds
        methods(&p, STATED);
        finalize(&p).await;
        methods(&p, "Changed again.");
        assert!(notes::unproven(&p.dir).iter().any(|w| w.contains("Unverified")));
    }

    #[tokio::test]
    async fn shared_fact_is_written_once() {
        real_layouts(narrow);
        let mut p = paper(vec![noted_card("tab:main"), noted_card("tab:second")]);
        p.journal("");
        use pc_core::draft::skeleton::{Block, Para, Section, Skeleton};
        let para = |id: &str, say: &str, floats: &[&str]| Para { id: id.into(), say: say.into(), floats: words(floats), ..Default::default() };
        let section = |id: &str, role: &str, paras: Vec<Para>| Section { id: id.into(), title: role.into(), role: role.into(), blocks: vec![Block { id: format!("b{id}"), title: "B".into(), paras, ..Default::default() }] };
        p.sess.skeleton = Some(Skeleton { sections: vec![section("s1", "methods", vec![para("m1", "模型架構", &[]), para("m2", "統計分析", &[])]), section("s2", "results", vec![para("r1", "主要比較", &["tab:main", "tab:second"])])], ..Default::default() });
        p.save();
        let s = shared("{}");
        let facts = notes::facts_for_writing(&s, &p.ctx(), &p.sess).await;
        assert_eq!(facts.keys().collect::<Vec<_>>(), ["m2"], "{facts:?}");
        assert_eq!(facts["m2"].iter().map(|f| (f.full_text.as_str(), f.table_labels.len())).collect::<Vec<_>>(), [(STATED, 2)], "one fact of two tables");
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty(), "no model for what the writer is told");
        // no paragraph is about it: the note stays where it is
        p.sess.skeleton.as_mut().unwrap().sections[0].blocks[0].paras.pop();
        assert!(notes::facts_for_writing(&s, &p.ctx(), &p.sess).await.is_empty());
    }

    #[tokio::test]
    async fn existing_author_prose_is_never_rewritten() {
        real_layouts(narrow);
        let prose = format!("Our own words, kept as typed.  {STATED}");
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], &prose).await;
        let before = std::fs::read_to_string(p.dir.join("sections/methods.tex")).unwrap();
        let results = p.results();
        finalize(&p).await;
        assert_eq!(std::fs::read_to_string(p.dir.join("sections/methods.tex")).unwrap(), before);
        let outside = |text: &str| text.split("\\begin{table}").next().unwrap().to_string();
        assert_eq!(outside(&p.results()), outside(&results));
        assert_ne!(p.results(), results);
    }

    #[tokio::test]
    async fn manual_note_edits_are_preserved() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], "Nothing yet.").await;
        let edited = p.results().replace("percentile bootstrap", "percentile bootstrap (our wording)");
        std::fs::write(p.dir.join("sections/results.tex"), &edited).unwrap();
        methods(&p, STATED);
        finalize(&p).await;
        assert_eq!(p.results(), edited);
    }

    #[tokio::test]
    async fn unproven_fact_returns_to_generated_note() {
        real_layouts(narrow);
        let p = placed_with_methods(vec![noted_card("tab:main")], &["tab:main"], STATED).await;
        let full = p.results();
        finalize(&p).await;
        std::fs::remove_file(p.dir.join("sections/methods.tex")).unwrap();
        finalize(&p).await;
        assert_eq!(p.results(), full);
        assert!(p.stored().tables["tab:main"].notes.is_some());
    }

    // ── a model's layout against the program's ───────────

    /// The program's stacked layout with `few` notes against a model's single block with `many`.
    fn judged(few: usize, many: usize) -> bool {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let all = tc::variants(&source);
        let single = all.iter().find(|c| c.blocks.len() == 1).unwrap();
        assert!(single.notes.len() <= few.min(many), "{:?}", single.notes);
        let stacked = Candidate { id: "program".into(), blocks: vec![single.blocks[0].clone(), single.blocks[0].clone()], notes: filled(single, few), ..single.clone() };
        let one = Candidate { id: "model".into(), variant: Variant::Model, notes: filled(single, many), ..single.clone() };
        let (mut renders, mut measured) = (vec![], vec![]);
        for (c, height) in [(&stacked, 500.0), (&one, 300.0)] {
            let (r, mut m) = hand(&source, c, "table", 9.0, 4.0, 300.0);
            m.height_pt = height;
            renders.push(r);
            measured.push(m);
        }
        let decision = |i: usize| TableDecision { chosen: Some(renders[i].id.clone()), ..refused("tab:main", "", DecisionStatus::Passed, String::new(), source.type_policy) };
        let (program, model) = (decision(0), decision(1));
        let base = renders[0].table.clone();
        let w = Work { source, base, candidates: vec![stacked, one], renders, measured, width_pt: 372.0, problems: vec![], setting: String::new(), trace: Trace::default(), rescue: None };
        let wins = model.chosen.clone();
        adopt(&w, program, model).chosen == wins
    }

    /// The variant's own notes, which define its units, filled up with plain remarks to `n` notes.
    fn filled(own: &Candidate, n: usize) -> Vec<pc_core::table_compliance::TableNote> {
        let mut notes = own.notes.clone();
        let first = notes.iter().map(|x| x.id).max().unwrap_or(0) + 1;
        notes.extend((first..first + n.saturating_sub(notes.len())).map(|id| pc_core::table_compliance::TableNote { id, text: format!("Wug remark {id}."), anchors: vec![], entries: vec![] }));
        notes
    }

    /// Whether a model's single block is taken when nothing upright stood; `body_pt` as TeX set it.
    fn rescued(notes: usize, body_pt: f64, entries_lost: bool) -> bool {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let single = tc::variants(&source).into_iter().find(|c| c.blocks.len() == 1).unwrap();
        let mut one = Candidate { id: "model".into(), variant: Variant::Model, notes: filled(&single, notes), ..single.clone() };
        if entries_lost {
            one.blocks[0].pop();
        }
        let (r, mut m) = hand(&source, &one, "table", 9.0, 4.0, 300.0);
        m.body_pt = body_pt;
        let proposed = TableDecision { chosen: Some(r.id.clone()), ..refused("tab:main", "", DecisionStatus::Passed, String::new(), source.type_policy) };
        let standing = refused("tab:main", "", DecisionStatus::Unplaceable, String::new(), source.type_policy);
        let base = r.table.clone();
        let w = Work { source, base, candidates: vec![one], renders: vec![r], measured: vec![m], width_pt: 372.0, problems: vec![], setting: String::new(), trace: Trace::default(), rescue: None };
        adopt(&w, standing, proposed).status == DecisionStatus::Passed
    }

    // a rescue is excused the note budget and nothing else
    #[test]
    fn a_rescue_loosens_only_the_note_budget() {
        assert!(rescued(0, 9.0, false) && rescued(9, 9.0, false), "over the note budget it is still taken");
        assert!(!rescued(0, 4.0, false), "type under the journal's size");
        assert!(!rescued(0, 9.0, true), "a row of the source is gone");
    }

    // one block bought with a wall of notes is no smaller table to a reader
    #[test]
    fn single_block_cannot_buy_nine_notes() {
        assert!(!judged(3, 9));
    }

    #[test]
    fn cleaner_single_block_can_win() {
        assert!(judged(3, 3) && judged(3, 2));
    }

    // the column may stay in a part of its own; a note of five lines may not stand for it
    #[test]
    fn a_threshold_series_over_three_lines_ranks_behind() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let single = tc::variants(&source).into_iter().find(|c| c.blocks.len() == 1).unwrap();
        let entry = pc_core::table_compliance::NoteEntry { source: "x".into(), group: None, row: "Wug".into(), column: "Threshold".into(), value: "0.11".into() };
        let series = pc_core::table_compliance::TableNote { id: 1, text: "Threshold".into(), anchors: vec![], entries: vec![entry] };
        let noted = Candidate { id: "series".into(), notes: vec![series], ..single.clone() };
        let parted = Candidate { id: "parted".into(), blocks: vec![single.blocks[0].clone(), single.blocks[0].clone()], notes: vec![], ..single };
        let ranked = |c: &Candidate, lines: usize| {
            let (r, mut m) = hand(&source, c, "table", 9.0, 4.0, 300.0);
            m.note_lines = Some(lines);
            rank(&source, c, &r, &m, &ComplianceReport::default())
        };
        assert!(ranked(&noted, 3) < ranked(&parted, 0));
        assert!(ranked(&noted, 5) > ranked(&parted, 0));
        let report = |lines| {
            let (_, mut m) = hand(&source, &noted, "table", 9.0, 4.0, 300.0);
            m.note_lines = Some(lines);
            counted(ComplianceReport::default(), &noted, &m)
        };
        assert!(report(3).triggers.is_empty());
        assert!(report(5).triggers.iter().any(|v| v.code == "note_budget_exceeded"), "{:?}", report(5));
    }

    /// TeX stand-in that counts note lines: one for each "Zorp" and for each value "0.11" printed under the table.
    fn lined(_: PathBuf, renders: Vec<RenderCandidate>) -> Later<Result<Vec<MeasuredLayout>, String>> {
        BATCHES.with_borrow_mut(|b| b.push(renders.len()));
        let out = renders.iter().map(|r| {
            let under = r.table.after.join("\n");
            MeasuredLayout { note_lines: Some(under.matches("Zorp").count() + under.matches("0.11").count()), ..measured_of(r, 300.0, 100.0) }
        }).collect();
        Box::pin(async move { Ok(out) })
    }

    /// The warnings of a layout with a threshold note of `series` lines and another note of `remark` lines.
    async fn verdict_of(series: usize, remark: usize) -> Vec<String> {
        real_layouts(narrow);
        STAND_INS.set(STAND_INS.get().map(|t| Tools { measure: lined, ..t }));
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let single = tc::variants(&source).into_iter().find(|c| c.blocks.len() == 1).unwrap();
        let entry = |n: usize| pc_core::table_compliance::NoteEntry { source: format!("x{n}"), group: None, row: format!("Wug {n}"), column: "Threshold".into(), value: "0.11".into() };
        let note = |id, text: String, entries| pc_core::table_compliance::TableNote { id, text, anchors: vec![], entries };
        let c = Candidate { notes: vec![note(1, "Threshold".into(), (0..series).map(entry).collect()), note(2, "Zorp ".repeat(remark), vec![])], ..single };
        let geom = DocGeometry::from_main_tex(&p.main());
        let base = textable::from_grid(&source.grid, "Wug", "tab:main", &crate::find_style("booktabs").unwrap());
        let renders = (tools().render)(&c, &base, &geom, &source.type_policy).unwrap();
        let measured = lined(p.dir.clone(), renders.clone()).await.unwrap();
        // the layout as ranking leaves it: TeX's total held to the four lines
        let report = counted(ComplianceReport::default(), &c, &measured[0]);
        let d = TableDecision { chosen: Some(renders[0].id.clone()), report, ..refused("tab:main", "", DecisionStatus::Passed, String::new(), source.type_policy) };
        let w = Work { source, base, candidates: vec![c], renders, measured, width_pt: 372.0, problems: vec![], setting: String::new(), trace: Trace::default(), rescue: None };
        let mut decided = [(w, d)];
        BATCHES.with_borrow_mut(Vec::clear);
        note_verdicts(&p.dir, &geom, &mut decided).await;
        assert_eq!(BATCHES.with_borrow(Vec::clone), [1], "one more layout: the chosen one with its threshold note alone");
        quality_lines("tab:main", &decided[0].1.report).into_iter().filter(|w| w.contains('行')).collect()
    }

    // the estimate takes the other note for one line and would call these two threshold lines five
    #[tokio::test]
    async fn the_last_word_on_note_lines_counts_the_threshold_note_apart() {
        assert!(verdict_of(2, 3).await.is_empty());
        assert_eq!(verdict_of(2, 5).await, ["tab:main · 表註 5 行"]);
        assert_eq!(verdict_of(4, 3).await, ["tab:main · 閾值表註超過 3 行"]);
    }

    // only the budget sees a long column a model put under the table
    #[tokio::test]
    async fn a_models_long_threshold_note_is_refused() {
        stand_ins(only_two_columns);
        let (card, grid) = card_of("tab:main", &["Method", "Sensitivity", "Threshold"], 12);
        let p = paper(vec![(card, grid)]);
        let source = snap(&p);
        let mut w = Work { source, base: textable::from_grid(&[], "", "tab:main", &crate::find_style("booktabs").unwrap()), candidates: vec![], renders: vec![], measured: vec![], width_pt: 372.0, problems: vec![], setting: String::new(), trace: Trace::default(), rescue: None };
        let moved: TableProposal = serde_json::from_value(proposal(&[2], &[])).unwrap();
        let added = w.add(&p.dir, &DocGeometry::from_main_tex(&p.main()), vec![moved]).await;
        assert!(added.is_empty() && w.trace.rejected.iter().any(|r| r["why"].as_str().is_some_and(|x| x.contains("超過預算"))), "{:?}", w.trace.rejected);
    }

    // an older run's facts have other ids and nothing to compose from
    #[tokio::test]
    async fn facts_kept_from_an_older_run_are_read_again() {
        real_layouts(narrow);
        let mut p = paper(vec![noted_card("tab:main")]);
        p.journal("");
        use pc_core::draft::skeleton::{Block, Para, Section, Skeleton};
        let para = Para { id: "m1".into(), say: "統計分析".into(), ..Default::default() };
        p.sess.skeleton = Some(Skeleton { sections: vec![Section { id: "s1".into(), title: "Methods".into(), role: "methods".into(), blocks: vec![Block { id: "b1".into(), title: "B".into(), paras: vec![para], ..Default::default() }] }], ..Default::default() });
        p.save();
        methods(&p, "Nothing yet.");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        // the store as an older program left it
        let path = store_path(&p.dir);
        let mut kept: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for fact in kept["tables"]["tab:main"]["notes"]["facts"].as_array_mut().unwrap() {
            fact["id"] = json!(1);
            for field in ["subject", "identity", "scope", "unit", "method", "level", "operating_point"] {
                fact.as_object_mut().unwrap().remove(field);
            }
        }
        std::fs::write(&path, kept.to_string()).unwrap();
        let facts = notes::facts_for_writing(&shared("{}"), &p.ctx(), &p.sess).await;
        assert!(facts["m1"].iter().all(|f| f.id != 1 && !f.identity.is_empty()), "{facts:?}");
        methods(&p, STATED);
        finalize(&p).await;
        assert!(!p.results().contains("percentile bootstrap"), "{}", p.results());
    }

    // ── review findings ──────────────────────────────────

    // a mark nobody sees is no mark, and none of them is a model's to repair
    #[tokio::test]
    async fn quality_marks_reach_the_warnings_and_no_model() {
        stand_ins(only_two_columns);
        let (mut card, grid) = main_card();
        card.notes = words(&["The wugs were counted by hand.", "Every dax was seen twice.", "Blickets were set aside first.", "The toma group came later."]);
        let p = paper(vec![(card, grid)]);
        p.journal("");
        let (s, d) = p.decide(&replies(json!({"proposals": [two_columns_each()]}), nothing()), &["tab:main"]).await;
        let said = &d["tab:main"].warnings;
        assert!(said.iter().filter(|w| w.contains("條表註")).count() == 1, "{said:?}");
        let sent = asked(&s, "pc-table-variants");
        assert!(!sent.is_empty());
        for prompt in sent {
            assert!(!prompt.contains("note_budget_exceeded") && !prompt.contains("條表註") && !prompt.contains("journal_requires"), "{prompt}");
        }
    }

    #[tokio::test]
    async fn a_chapter_cards_table_without_a_record_is_reported() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        p.journal("");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        std::fs::remove_file(pc_core::paper::app_dir(&p.dir).join("table-decisions.json")).unwrap();
        p.sess.save_in(&ds::DraftScope::Chapter("ch01".into()).dir(&p.dir)).unwrap();
        std::fs::remove_file(p.draft_dir().join("session.json")).unwrap();
        let said = export_warnings(&p.dir);
        assert!(said.iter().any(|w| w.starts_with("tab:main · Unverified")), "{said:?}");
    }

    #[tokio::test]
    async fn a_hand_note_line_after_the_tabular_is_unverified() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        p.journal("");
        let style = crate::find_style("booktabs").unwrap();
        for hand in ["\\footnotesize Abbreviations: PPV, positive predictive value.", "\\parbox{\\linewidth}{\\footnotesize Wug is a method.}"] {
            let mut table = textable::from_grid(&[words(&["Method", "Score"]), words(&["A", "0.91"])], "Zorp", "tab:hand", &style);
            table.after.push(hand.to_string());
            std::fs::write(p.dir.join("sections/results.tex"), format!("\\section{{Results}}\n{}\n", textable::render(&table))).unwrap();
            let said = check_exported(&p.dir, Some("")).await;
            assert!(said.iter().any(|w| w.starts_with("tab:hand · 成品檢查 Unverified") && w.contains("表註")), "{hand}: {said:?}");
        }
        let mut table = textable::from_grid(&[words(&["Method", "Score"]), words(&["A", "0.91"])], "Zorp", "tab:hand", &style);
        table.after.push("\\vspace{2pt}".into());
        std::fs::write(p.dir.join("sections/results.tex"), format!("\\section{{Results}}\n{}\n", textable::render(&table))).unwrap();
        let said = check_exported(&p.dir, Some("")).await;
        assert!(!said.iter().any(|w| w.contains("表註")), "{said:?}");
    }

    #[test]
    fn a_note_as_large_as_the_body_is_never_preferred() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let noted = |note: f64, colsep: f64| {
            let (mut r, mut m) = hand(&source, &c, "table", 9.0, colsep, 300.0);
            r.table.after = vec!["\\begin{tablenotes}".into(), format!("\\{}", textable::size_command(note)), "\\item Note.".into(), "\\end{tablenotes}".into()];
            (m.body_pt, m.note_pt) = (9.0, Some(note));
            (r, m)
        };
        let d = choose(&source, std::slice::from_ref(&c), vec![noted(9.0, 4.0), noted(8.0, 3.0)]).unwrap();
        assert!(chosen(&d).ends_with("|table|9|3"), "{}", chosen(&d));
    }

    #[test]
    fn counted_note_lines_replace_the_estimate_and_rank_without_rejecting() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        let c = tc::variants(&source).remove(0);
        let twin = Candidate { id: format!("{}-twin", c.id), ..c.clone() };
        let counted = |c: &Candidate, lines: usize| {
            let (r, mut m) = hand(&source, c, "table", 9.0, 4.0, 300.0);
            m.note_lines = Some(lines);
            (r, m)
        };
        let d = choose(&source, &[c.clone(), twin.clone()], vec![counted(&c, 9), counted(&twin, 6)]).unwrap();
        assert!(d.status == DecisionStatus::Passed && chosen(&d).starts_with(&twin.id), "{d:?}");
        assert!(d.report.triggers.iter().any(|v| v.detail == "表註 6 行"), "{:?}", d.report.triggers);
        // an estimate from the characters says nothing once TeX has counted
        let long = Candidate { notes: vec![pc_core::table_compliance::TableNote { id: 1, text: "Wug ".repeat(200), anchors: vec![], entries: vec![] }], ..c.clone() };
        let d = choose(&source, std::slice::from_ref(&long), vec![counted(&long, 3)]).unwrap();
        assert!(!d.report.triggers.iter().any(|v| v.detail.contains("行")), "{:?}", d.report.triggers);
    }

    // a caption left with `>=` and `5-10` reads like a spreadsheet export
    #[tokio::test]
    async fn a_card_caption_prints_its_signs() {
        real_layouts(narrow);
        let (mut card, grid) = main_card();
        card.caption = "Wug scores at doses of 5-10 mg for cases >= 3".into();
        let p = paper(vec![(card, grid)]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let tex = d["tab:main"].latex.clone().unwrap();
        assert!(!tex.contains(">=") && !tex.contains("5-10"), "{tex}");
    }

    #[tokio::test]
    async fn partial_rebuild_preserves_other_decisions() {
        stand_ins(narrow);
        let p = paper(vec![main_card(), card_of("tab:second", &HEADINGS, 2)]);
        let (_, d) = p.decide("{}", &["tab:main", "tab:second"]).await;
        p.materialize(&d, None).await;
        let before = p.stored();
        std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\nTable~\\ref{tab:second} shows it.\n").unwrap();
        let report = p.materialize(&d, Some("tab:second")).await;
        assert_eq!(report.tables_built, ["tab:second"], "{report:?}");
        let after = p.stored();
        assert_eq!(after.tables.len(), 2);
        assert_eq!(after.tables["tab:main"].decision, before.tables["tab:main"].decision);
        assert_eq!(after.tables["tab:main"].rendered_hash, before.tables["tab:main"].rendered_hash);
    }

    #[tokio::test]
    async fn failed_rebuild_invalidates_previous_success() {
        stand_ins(narrow);
        let mut p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        assert!(p.stored().tables["tab:main"].placed && p.stored().tables["tab:main"].rendered_hash.is_some());
        std::fs::write(p.dir.join("sections/results.tex"), "\\section{Results}\nTable~\\ref{tab:main} shows it.\n").unwrap();
        p.grid("tab:main")[1][1] = "99.0% [98.0, 100.0]".into();
        p.save();
        stand_ins(never);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        let kept = &p.stored().tables["tab:main"];
        assert!(!kept.placed && kept.rendered_hash.is_none() && kept.decision.status != DecisionStatus::Passed, "{kept:?}");
    }

    #[tokio::test]
    async fn export_rejects_stale_rendered_hash() {
        stand_ins(narrow);
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        assert_eq!(export_warnings(&p.dir), Vec::<String>::new());
        let store = std::fs::read_to_string(store_path(&p.dir)).unwrap();
        std::fs::write(p.dir.join("sections/results.tex"), p.results().replace("61.0", "99.0")).unwrap();
        let said = export_warnings(&p.dir);
        assert!(said.iter().any(|w| w.starts_with("tab:main · Unverified")), "{said:?}");
        assert_eq!(std::fs::read_to_string(store_path(&p.dir)).unwrap(), store, "export writes nothing");
        std::fs::write(store_path(&p.dir), "{").unwrap();
        assert!(export_warnings(&p.dir).iter().any(|w| w.contains("Unverified")));
        std::fs::remove_file(store_path(&p.dir)).unwrap();
        assert!(export_warnings(&p.dir).iter().any(|w| w.contains("沒有版面紀錄")));
    }

    // ── type sizes follow the journal ────────────────────

    #[tokio::test]
    async fn ieee_class_fallback_warns_without_failing() {
        // the class cannot be measured; only the smaller size fits
        stand_ins(|r| (if r.font_pt > 8.0 { 500.0 } else { 300.0 }, 100.0));
        CLASS_FAILS.set(true);
        let p = paper(vec![main_card()]);
        p.journal("[table_type]\nbody_min_pt = 8.0\nbody_preferred_pt = 9.0\nbody_max_pt = 10.0\nsource = \"synthetic instructions\"\n");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(d.status, DecisionStatus::Passed, "{d:?}");
        assert!(d.warnings.iter().any(|w| w.contains("量不到期刊類別")) && d.warnings.iter().any(|w| w.contains("小於建議")), "{:?}", d.warnings);
        assert_eq!(p.report()["tables"]["tab:main"]["type"]["source"], "synthetic instructions");
        let report = p.materialize(&std::iter::once(("tab:main".to_string(), d.clone())).collect(), None).await;
        assert_eq!(report.tables_built, ["tab:main"], "{report:?}");
    }

    #[tokio::test]
    async fn export_checks_effective_journal_policy() {
        stand_ins(|r| (if r.font_pt > 8.0 { 500.0 } else { 300.0 }, 100.0));
        let p = paper(vec![main_card()]);
        p.journal("[table_type]\nbody_min_pt = 8.0\nbody_max_pt = 10.0\n");
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        p.materialize(&d, None).await;
        assert_eq!(export_warnings(&p.dir), Vec::<String>::new());
        p.journal("[table_type]\nbody_min_pt = 9.0\nbody_max_pt = 10.0\n");
        let said = export_warnings(&p.dir);
        assert!(said.iter().any(|w| w.starts_with("tab:main · Unverified") && w.contains("期刊")), "{said:?}");
    }

    /// A book of one chapter whose confirmed card has the main table, and the chapter's own draft.
    fn book() -> (Paper, ds::DraftScope) {
        let mut p = paper(vec![main_card()]);
        std::fs::create_dir_all(p.dir.join("chapters")).unwrap();
        // a book has chapters and no section files
        std::fs::remove_dir_all(p.dir.join("sections")).unwrap();
        std::fs::write(p.dir.join("main.tex"), "\\documentclass{book}\n\\begin{document}\n\\input{chapters/ch01}\n\\end{document}\n").unwrap();
        std::fs::write(p.dir.join("chapters/ch01.tex"), "\\chapter{One}\\label{chap:ch01}\n").unwrap();
        p.sess.drafts = vec![draft("Results", "Table~\\ref{tab:main} shows it.")];
        let scope = ds::DraftScope::from_chapter(Some("ch01")).unwrap();
        p.sess.save_in(&scope.dir(&p.dir)).unwrap();
        p.journal("");
        (p, scope)
    }

    // A chapter's card table is laid out by the same loop: a stand-in only when no layout stands.
    #[tokio::test]
    async fn a_book_chapters_card_table_is_laid_out_like_a_papers() {
        stand_ins(never);
        let (mut p, scope) = book();
        // another chapter's table, already decided: placing this chapter must not forget it
        let other = "\\chapter{Two}\n\n\\begin{table}\n\\caption{Two}\\label{tab:two}\n\\begin{tabular}{l}x\\end{tabular}\n\\end{table}\n";
        std::fs::write(p.dir.join("chapters/ch02.tex"), other).unwrap();
        std::fs::write(p.dir.join("main.tex"), "\\documentclass{book}\n\\begin{document}\n\\input{chapters/ch01}\n\\input{chapters/ch02}\n\\end{document}\n").unwrap();
        keep(&p.dir, &[(refused("tab:two", "", DecisionStatus::Passed, "kept".into(), default_policy()), true)], None);
        let s = shared("{}");
        s.loaded.write().await.workspace = Some(p.ws.path().to_path_buf());
        let insert = |s: Shared| async move {
            let chapter: crate::draft::ChapterQuery = serde_json::from_value(json!({"chapter": "ch01"})).unwrap();
            let r = crate::draft::insert_drafts(axum::extract::State(s), axum::extract::Path("p1".into()), axum::extract::Query(chapter), None).await;
            let (status, body) = (r.status(), axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap());
            assert!(status.is_success(), "{}", String::from_utf8_lossy(&body));
            serde_json::from_slice::<Value>(&body).unwrap()
        };
        let chapter = |p: &Paper| std::fs::read_to_string(p.dir.join("chapters/ch01.tex")).unwrap();

        // nothing fits: a stand-in, and why
        let shown = insert(s.clone()).await;
        assert!(chapter(&p).contains("Table placeholder") && shown["warnings"].to_string().contains("放不下"), "{shown}\n{}", chapter(&p));
        assert!(!p.stored().tables["tab:main"].placed);

        // it fits now: the measured table takes the stand-in's place, once
        stand_ins(narrow);
        p.grid("tab:main")[1][1] = "99.0% [98.0, 100.0]".into();
        p.sess.save_in(&scope.dir(&p.dir)).unwrap();
        let shown = insert(s).await;
        let tex = chapter(&p);
        assert!(tex.contains("99.0") && !tex.contains("Table placeholder") && tex.matches("\\label{tab:main}").count() == 1, "{shown}\n{tex}");
        let kept = p.stored();
        assert!(kept.tables["tab:main"].placed && kept.tables["tab:main"].rendered_hash.is_some(), "{kept:?}");
        assert!(kept.tables.contains_key("tab:two"), "{kept:?}");
    }

    /// The same loop with 17.2's real layouts and measurement.
    #[tokio::test]
    async fn real_layouts_place_a_four_measure_card_upright() {
        let p = paper(vec![main_card()]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert_eq!(d["tab:main"].status, DecisionStatus::Passed, "{:?}", d["tab:main"]);
        let report = p.materialize(&d, None).await;
        assert_eq!(report.tables_built, ["tab:main"], "{report:?}");
        assert!(!p.results().contains("sidewaystable"));
        // and the finished paper's table is read back and measured again, with evidence for every part
        assert_eq!(check_exported(&p.dir, Some("")).await, Vec::<String>::new());
    }

    const FIVE_MEASURES: [&str; 6] = ["Method", "First wug", "Second wug", "Difference", "Precision", "Recall"];

    #[tokio::test]
    async fn uneven_three_blocks_rescue_width() {
        stand_ins(|r| (if r.table.env != "sidewaystable" && r.table.cols.len() > 3 { 400.0 } else { 300.0 }, 100.0));
        let p = paper(vec![card_of("tab:main", &FIVE_MEASURES, 3)]);
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        let d = &d["tab:main"];
        assert_eq!(d.status, DecisionStatus::Passed, "{:?}", d.warnings);
        // no page was turned on the way
        assert!(measured_renders(d).iter().all(|m| m.3), "{:?}", measured_renders(d));
    }

    #[tokio::test]
    async fn a_table_that_fits_gets_no_rescue_cuts() {
        stand_ins(narrow);
        let p = paper(vec![card_of("tab:main", &FIVE_MEASURES, 3)]);
        let source = snap(&p);
        let more = tc::rescue_variants(&source, &tc::variants(&source));
        let (_, d) = p.decide("{}", &["tab:main"]).await;
        assert!(!more.is_empty() && d["tab:main"].measurements.iter().all(|m| more.iter().all(|c| !m.id.contains(&c.id))));
        assert_eq!(BATCHES.with_borrow(Vec::len), 1);
    }

    /// The chosen layout between a table whose unit stands in a note and its twin with the unit in a heading.
    fn folded_or_noted(size: Size, spoil: bool) -> (String, TableDecision) {
        stand_ins(size);
        let p = paper(vec![main_card()]);
        let source = snap(&p);
        // the twin lacks only the added note, so either version passes the data checks
        let plain = tc::variants(&source).into_iter().find(|c| !c.id.ends_with(tc::FOLDED)).expect("a layout with its unit in a note");
        let mut noted = plain.clone();
        noted.notes.push(pc_core::table_compliance::TableNote { id: 9, text: "Wug values are pooled.".into(), anchors: vec![(0, 0, 1)], entries: vec![] });
        let mut folded = Candidate { id: format!("{}{}", noted.id, tc::FOLDED), ..plain };
        if spoil {
            folded.placements.clear();
        }
        let base = textable::from_grid(&[], "", "tab:main", &crate::find_style("booktabs").unwrap());
        let geom = DocGeometry::from_main_tex(&p.main());
        let renders = [&folded, &noted].iter().flat_map(|c| fake_render(c, &base, &geom, &source.type_policy).unwrap()).collect();
        let mut w = Work { source, base, candidates: vec![folded, noted.clone()], renders, measured: vec![], width_pt: 372.0, problems: vec![], setting: String::new(), trace: Trace::default(), rescue: None };
        loop {
            let ask = w.wanted();
            if ask.is_empty() {
                break;
            }
            for r in ask {
                let (width, height) = size(&r);
                // as TeX reports it: no note, no note size
                let note_pt = (r.candidate_id == noted.id).then_some(7.0);
                w.measured.push(MeasuredLayout { note_pt, ..measured_of(&r, width, height) });
            }
        }
        (noted.id, w.choose().unwrap())
    }

    #[test]
    fn folded_header_falls_back_when_too_wide() {
        let ran = |d: &TableDecision| d.measurements.iter().any(|m| m.id.contains("+head|"));
        // fits: the unit stands in the heading and the note is gone
        let (noted, d) = folded_or_noted(narrow, false);
        assert!(chosen(&d).contains(&format!("{noted}{}|", tc::FOLDED)), "{:?} {:?}", d.chosen, d.warnings);
        // too wide with the unit in the heading: the note stays, and the twin was measured, not guessed
        let (noted, d) = folded_or_noted(|r| (if r.candidate_id.ends_with("+head") { 700.0 } else { 200.0 }, 100.0), false);
        assert!(d.status == DecisionStatus::Passed && chosen(&d).contains(&format!("{noted}|")) && ran(&d), "{:?}", d.chosen);
        // fitting only at a smaller type is not fitting
        let (noted, d) = folded_or_noted(|r| (if r.candidate_id.ends_with("+head") && r.font_pt > 8.5 { 400.0 } else { 200.0 }, 100.0), false);
        assert!(chosen(&d).contains(&format!("{noted}|")), "{:?}", d.chosen);
        // a twin that breaks a rule is never taken
        let (noted, d) = folded_or_noted(narrow, true);
        assert!(chosen(&d).contains(&format!("{noted}|")), "{:?}", d.chosen);
    }

    // the program's own twins, as `variants` lists them: a heading too wide with its unit keeps the note
    #[tokio::test]
    async fn a_table_whose_folded_heading_is_too_wide_keeps_its_note_upright() {
        async fn printed_at(size: Size) -> (TableDecision, String) {
            real_layouts(size);
            let p = paper(vec![main_card()]);
            p.journal("");
            let (_, d) = p.decide("{}", &["tab:main"]).await;
            let d = d["tab:main"].clone();
            let latex = d.latex.clone().unwrap_or_default();
            (d, latex)
        }
        let (d, latex) = printed_at(narrow).await;
        assert!(chosen(&d).contains("+head|") && latex.contains("(\\%)") && !latex.contains("percentages"), "{latex}");
        let (d, latex) = printed_at(|r| (if r.candidate_id.ends_with("+head") { 700.0 } else { 200.0 }, 100.0)).await;
        assert!(d.status == DecisionStatus::Passed && !chosen(&d).contains("+head") && d.measurements.iter().any(|m| m.id.contains("+head|")), "{:?} {:?}", d.chosen, d.warnings);
        assert!(latex.contains("\\begin{table}") && !latex.contains("sideways") && latex.contains("percentages") && !latex.contains("(\\%)"), "{latex}");
    }

    #[test]
    fn compared_values_stay_with_their_difference_when_a_cut_can() {
        let p = paper(vec![card_of("tab:main", &FIVE_MEASURES, 3)]);
        let source = snap(&p);
        let usual = tc::variants(&source);
        let parted = usual.iter().find(|c| c.blocks.len() == 2 && tc::cut_penalty(&source, c).0 > 0).unwrap().clone();
        let whole = tc::rescue_variants(&source, &usual).into_iter().find(|c| c.blocks.len() == 3 && tc::cut_penalty(&source, c).0 == 0).unwrap();
        let made = vec![hand(&source, &parted, "table", 9.0, 4.0, 300.0), hand(&source, &whole, "table", 9.0, 4.0, 300.0)];
        let d = choose(&source, &[parted, whole.clone()], made).unwrap();
        assert!(d.chosen.as_ref().is_some_and(|id| id.contains(&whole.id)), "{:?}", d.chosen);
    }

    #[test]
    fn rank_prefers_note_budget_over_fewer_blocks() {
        let p = paper(vec![card_of("tab:main", &FIVE_MEASURES, 3)]);
        let source = snap(&p);
        let usual = tc::variants(&source);
        let mut one_block = usual.iter().find(|c| c.blocks.len() == 1).unwrap().clone();
        one_block.id = "one-block-over".into();
        one_block.notes = (1..=5)
            .map(|id| tc::TableNote { id, text: format!("Note {id}."), anchors: vec![(0, 0, 0)], entries: vec![] })
            .collect();
        let mut two_blocks = usual.iter().find(|c| c.blocks.len() == 2).unwrap().clone();
        two_blocks.id = "two-blocks-ok".into();
        two_blocks.notes = (1..=3)
            .map(|id| tc::TableNote { id, text: format!("Note {id}."), anchors: vec![(0, 0, 0)], entries: vec![] })
            .collect();
        let mut m1 = hand(&source, &one_block, "table", 9.0, 4.0, 300.0);
        m1.1.note_lines = Some(7);
        let mut m2 = hand(&source, &two_blocks, "table", 9.0, 4.0, 300.0);
        m2.1.note_lines = Some(5);
        let r1 = rank(&source, &one_block, &m1.0, &m1.1, &ComplianceReport::default());
        let r2 = rank(&source, &two_blocks, &m2.0, &m2.1, &ComplianceReport::default());
        assert!(r2 < r1, "2-block within NOTE_BUDGET must beat 1-block with 5 notes & 7 lines: {r2:?} vs {r1:?}");
    }
}
