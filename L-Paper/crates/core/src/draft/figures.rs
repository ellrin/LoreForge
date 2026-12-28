//! 圖表規劃: which figures and tables the paper will have, proposed while the question groups
//! are planned (one call, in parallel with it): each with what it supports, the record items it
//! stands on (checked by code), the tool that makes it (流程圖 lore-flow, 繪圖 lore-plot, a
//! table, or the author's own image such as Grad-CAM) and 2–3 ways to draw it. The author keeps,
//! removes, picks a rendering or says their own; after 主張 the code ties each to the claims it
//! backs (none: flagged). The outline and the drafts refer to the kept ones by `\label`/`\ref`;
//! a result still to come stays `\pending`. The counts are checked against the journal's habit
//! (a warning, never a block).

use super::session::Session;
use crate::compose::{json_array, json_object, json_string, Prompt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub const TASK: &str = "pc-draft-figures";
/// The warning of a float the model proposed with nothing in the record behind it (left out,
/// still listed for the author).
pub const NOT_PLANNED: &str = "不排入";
pub const TOOLS: &[&str] = &["flow", "plot", "table", "image"];

/// Cross-venue canonical narrative motives explaining WHY a figure or table exists.
pub const MOTIVES: &[&str] = &[
    "workflow",
    "architecture",
    "cohort",
    "main_value",
    "ablation",
    "comparison",
    "trend",
    "distribution",
    "subgroup",
    "correlation",
    "error_analysis",
    "qualitative",
    "other",
];

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    #[default]
    Proposed,
    Kept,
    Removed,
}

/// Data readiness of a planned float (kept separate from author keep/remove decision).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum FloatReadiness {
    /// Current record already has enough data to materialize this float.
    #[default]
    Ready,
    /// Some data exists, some cells/groups remain pending.
    Partial,
    /// Anticipated from topic/venue/experiments; awaiting data before rendering.
    Awaiting,
    /// Conflicting measurements detected across uploaded records.
    Conflict,
}

impl<'de> Deserialize<'de> for FloatReadiness {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d).unwrap_or_default();
        Ok(match s.trim().to_ascii_lowercase().as_str() {
            "partial" => Self::Partial,
            "awaiting" | "pending" | "missing" => Self::Awaiting,
            "conflict" => Self::Conflict,
            _ => Self::Ready,
        })
    }
}

/// Concrete data requirement for an awaiting or partial planned float.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default)]
pub struct DataNeed {
    /// Target metric or column (e.g. "F1 score", "AUROC").
    pub metric: String,
    /// Grouping or x-axis conditions (e.g. "4 input-size bins", "3 ablation variants").
    pub grouping: String,
    /// Required summary stats (e.g. "mean and SD", "median and IQR", "95% CI").
    pub stats: String,
    /// Whether case-level observations are required (e.g. for boxplot/scatter).
    pub case_level: bool,
    /// Extra concrete instruction in zh-TW for the author.
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct PlannedFloat {
    /// F1, F2 … / T1, T2 … (the code's).
    #[serde(default)]
    pub id: String,
    /// `figure` or `table`.
    pub kind: String,
    /// `fig:…` / `tab:…`: what the drafts `\ref`.
    pub label: String,
    /// What it shows (for the author).
    pub title: String,
    /// The caption to start from (English; describes what is shown, conditions, axes, and error bars — no result numbers).
    #[serde(default)]
    pub caption: String,
    /// What it supports in the paper's argument.
    #[serde(default)]
    pub supports: String,
    /// Canonical narrative motive (`workflow`, `main_value`, `ablation`, `comparison`, `trend`, `distribution`, `subgroup`, …).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub motive: String,
    /// The reader question this float answers (Traditional Chinese).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub question: String,
    /// What the reader reads from this float (`exact_value`, `trend`, `comparison`, `spread`, `subgroup`, `delta`, `tradeoff`, `workflow`, `qualitative`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reading_task: String,
    /// Record items it stands on (E2, R1, T3, H1, P1), only ones that exist.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// `flow`, `plot`, `table` or `image` (the author's own: Grad-CAM, example images).
    #[serde(default)]
    pub tool: String,
    /// 2–3 ways to draw it.
    #[serde(default)]
    pub options: Vec<String>,
    /// The rendering the author picked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<usize>,
    /// 「都不是，我自己說」: the author's own way.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub own: String,
    /// Pending results it waits for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<String>,
    /// Already in the paper (that float's label).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub existing: String,
    #[serde(default)]
    pub status: Status,
    /// Data readiness (independent of author keep/remove status).
    #[serde(default)]
    pub readiness: FloatReadiness,
    /// Concrete data specs needed when `readiness` is `Awaiting` or `Partial`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<DataNeed>,
    /// Labels of companion tables/figures this float complements (shared evidence, distinct visual/statistical view).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub complements: Vec<String>,
    /// Venue habit or Key Value basis justifying this float.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub basis: String,
    /// Explicitly requested or locked by the author (never silently skipped).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub author_requested: bool,
    /// Calculated from the current observations. Never trust model or file input for this.
    #[serde(skip)]
    pub plot_review: Option<String>,
    /// Claims it backs (after 主張).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<String>,
    /// What the code found (no record evidence, no claim).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl PlannedFloat {
    /// Author's keep/remove decision — kept strictly separate from data readiness or `plot_review`,
    /// so awaiting figures remain in the skeleton and are never silently kicked out.
    pub fn kept(&self) -> bool {
        self.status != Status::Removed
    }
    /// Whether current observations are sufficient to render this float right now.
    pub fn renderable(&self) -> bool {
        self.kept() && self.plot_review.is_none() && self.readiness != FloatReadiness::Awaiting
    }
    /// Whether this planned float is a quantitative data plot (as opposed to flow/image/table).
    pub fn is_data_plot(&self) -> bool {
        self.kind == "figure" && self.tool == "plot"
    }
    /// How it will be drawn: the author's words, the chosen option, else the first.
    pub fn rendering(&self) -> &str {
        if !self.own.trim().is_empty() {
            return self.own.trim();
        }
        self.chosen.and_then(|k| self.options.get(k)).or(self.options.first()).map(String::as_str).unwrap_or("")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct FigurePlan {
    pub items: Vec<PlannedFloat>,
    /// The journal's targets `[low, high]` (none: no journal data).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figures: Option<[usize; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tables: Option<[usize; 2]>,
    /// Being proposed in the background.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub running: bool,
    /// The last proposal failed (why).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub failed: String,
    /// The engine and how long the call took (seconds).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
}

impl FigurePlan {
    pub fn kept(&self) -> impl Iterator<Item = &PlannedFloat> {
        self.items.iter().filter(|i| i.kept())
    }

    /// The journal's habit against the plan (warnings, never a block).
    pub fn count_warnings(&self) -> Vec<String> {
        let mut out = vec![];
        for (kind, zh, target) in [("figure", "圖", self.figures), ("table", "表", self.tables)] {
            let Some([lo, hi]) = target else { continue };
            let n = self.kept().filter(|i| i.kind == kind).count();
            if n < lo {
                out.push(format!("{zh} {n} 個，期刊通常 {lo}–{hi} 個：少了"));
            } else if n > hi {
                out.push(format!("{zh} {n} 個，期刊通常 {lo}–{hi} 個：多了"));
            }
        }
        out
    }
}

pub fn schema() -> Value {
    let need = json_object(&[
        ("metric", json_string()),
        ("grouping", json_string()),
        ("stats", json_string()),
        ("case_level", serde_json::json!({ "type": "boolean" })),
        ("note", json_string()),
    ]);
    let it = json_object(&[
        ("kind", json_string()),
        ("label", json_string()),
        ("title", json_string()),
        ("caption", json_string()),
        ("supports", json_string()),
        ("motive", json_string()),
        ("question", json_string()),
        ("reading_task", json_string()),
        ("evidence", json_array(json_string())),
        ("tool", json_string()),
        ("options", json_array(json_string())),
        ("pending", json_array(json_string())),
        ("existing", json_string()),
        ("readiness", serde_json::json!({"type": "string", "enum": ["ready", "partial", "awaiting", "conflict"]})),
        ("needs", json_array(need)),
        ("complements", json_array(json_string())),
        ("basis", json_string()),
    ]);
    json_object(&[("items", json_array(it))])
}

/// One call: the figures and tables from the record, the key value and the journal's habit.
/// `context` = the shared context (record, tables, pending results, what the paper has);
/// `venue` = [`crate::venueprofile::Profile::floats_block`] + venue motive guidance (may be empty).
// Rule 4: without it an analysis and case images nobody had were written up, their placeholders printed.
// Rules 7 and 8: without them image grids cannot be laid out and lab seed wording reaches titles.
pub fn prompt(context: &str, venue: &str, targets: Option<([usize; 2], [usize; 2])>) -> Prompt {
    let aim = match targets {
        Some((f, t)) => format!("Aim for {}–{} figures and {}–{} tables in total, counting those already in the paper, and do not exceed {} total figures or {} total tables across ready and awaiting items.", f[0], f[1], t[0], t[1], f[1], t[1]),
        None => "Propose only what the argument needs.".into(),
    };
    let system = format!(
        "You plan the figures and tables of a research paper from the study's topic, key value, experiment record, \
and the target journal's habits, before the skeleton is laid out. {aim}\n\
Universal planning principles:\n\
1. Plan every table and figure from a concrete question a reader will ask (`question` in 繁體中文) and a canonical `motive` \
(workflow, architecture, cohort, main_value, ablation, comparison, trend, distribution, subgroup, correlation, error_analysis, qualitative, other).\n\
2. Use a table when the reader needs exact point values (main Key Value comparison, cohort characteristics, full ablation table). \
Use a data plot (`tool: \"plot\"`) when the reader needs a trend, a grouped comparison, a spread or distribution, subgroup generalization, uncertainty intervals, or relative delta from a baseline.\n\
3. A data plot MAY share source values (`R...`) with a table when it adds new visual or statistical information (an ordered axis with at least 3 points, case-level spread, intervals or subgroups not in the table, baseline delta, or two-metric trade-off). Name the companion label in `complements` and set `reading_task` (exact_value, trend, comparison, spread, subgroup, delta, tradeoff, workflow, qualitative).\n\
4. Plan only what the record can back. A figure or table of a result the record lists as still to come is kept: `readiness: \"awaiting\"` (or `\"partial\"`), its P ids in `pending`, the exact required columns/stats in `needs`. There is always the main table, even while its results are incomplete. Never propose an analysis, experiment, image set or case example that the record neither has nor lists as still to come, even to reach the counts above. Never invent numbers, rankings, or trend directions.\n\
5. For every item give: `kind` (figure or table), `label` (fig:short-name or tab:short-name, lowercase hyphens), `title` (繁體中文), \
`caption` (concise English describing what is shown, conditions, axes, and error bar definitions — NO result numbers or conclusions, only periods and commas), \
`supports` (繁體中文), `motive`, `question`, `reading_task`, `evidence` (existing E/R/T/H/P ids only), `tool` (flow, plot, table, image), \
`options` (2 or 3 concrete drawing/layout options in 繁體中文), `pending`, `existing` (existing paper label if kept, else \"\"), `readiness` (ready, partial, awaiting), `needs`, `complements`, and `basis` (venue habit or key value reason in 繁體中文).\n\
6. Figure 1 follows the journal's habit when it fits the study. For a workflow, name inputs, transformations and outputs in order, reuse the paper's variable names and explain each branch. For a plot, identify axes, units and the comparison.\n\
7. A qualitative image grid (examples, heatmaps, failure cases) names what its rows are and what its columns are, in the caption or the options.\n\
8. No title, label or caption speaks of random seeds: say independent runs or repeated training, with the mean and the spread across them.\n\
Reply with JSON only."
    );
    let mut user = context.to_string();
    if !venue.trim().is_empty() {
        user += "\n## The journal's figures, tables and narrative motives\n";
        user += venue;
    }
    Prompt { system, user }
}

#[derive(Deserialize)]
struct Reply {
    items: Vec<PlannedFloat>,
}

fn slug(s: &str) -> String {
    let t: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    t.split('-').filter(|x| !x.is_empty()).take(6).collect::<Vec<_>>().join("-")
}

/// The model's list, checked: kinds and tools known, record ids that exist, pending ids that
/// exist, labels with the right prefix and unique (never one of the paper's other labels unless
/// it is that float), ids F1…/T1…, 2–3 options.
pub fn parse(reply: &str, known: &BTreeSet<String>, pending: &[String], paper_labels: &[String]) -> Result<Vec<PlannedFloat>, String> {
    let r: Reply = super::prompts::json_in(reply)?;
    let mut out: Vec<PlannedFloat> = vec![];
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let (mut nf, mut nt) = (0, 0);
    for mut it in r.items {
        it.kind = if it.kind.trim().eq_ignore_ascii_case("table") { "table".into() } else { "figure".into() };
        if it.title.trim().is_empty() {
            continue;
        }
        let prefix = if it.kind == "table" { "tab" } else { "fig" };
        it.existing = it.existing.trim().to_string();
        if !it.existing.is_empty() && !paper_labels.contains(&it.existing) {
            it.existing.clear();
        }
        let base = if !it.existing.is_empty() {
            it.existing.clone()
        } else {
            let name = it.label.split_once(':').map(|(_, n)| n).unwrap_or(&it.label);
            let s = slug(name);
            format!("{prefix}:{}", if s.is_empty() { slug(&it.caption) } else { s })
        };
        let mut label = base.clone();
        let mut k = 2;
        while taken.contains(&label) || (it.existing.is_empty() && paper_labels.contains(&label)) {
            label = format!("{base}-{k}");
            k += 1;
        }
        taken.insert(label.clone());
        it.label = label;
        if it.kind == "table" {
            nt += 1;
            it.id = format!("T{nt}");
        } else {
            nf += 1;
            it.id = format!("F{nf}");
        }
        let tool = it.tool.trim().to_lowercase();
        it.tool = if TOOLS.contains(&tool.as_str()) { tool } else if it.kind == "table" { "table".into() } else { "plot".into() };
        let before = it.evidence.len();
        let mut seen = BTreeSet::new();
        let mut missing = false;
        it.evidence.retain_mut(|e| {
            *e = e.trim().to_owned();
            missing |= !known.contains(e);
            known.contains(e) && seen.insert(e.clone())
        });
        seen.clear();
        it.pending.retain_mut(|p| {
            *p = p.trim().to_owned();
            pending.contains(p) && seen.insert(p.clone())
        });
        for p in it.evidence.iter().filter(|e| pending.contains(e)).cloned().collect::<Vec<_>>() {
            if !it.pending.contains(&p) {
                it.pending.push(p);
            }
        }
        it.motive = it.motive.trim().to_lowercase().replace([' ', '-'], "_");
        if !it.motive.is_empty() && !MOTIVES.contains(&it.motive.as_str()) {
            it.motive = "other".into();
        }
        it.reading_task = it.reading_task.trim().to_lowercase().replace([' ', '-'], "_");
        it.needs.retain(|n| !n.metric.trim().is_empty() || !n.grouping.trim().is_empty() || !n.note.trim().is_empty());
        it.complements.retain(|c| !c.trim().is_empty());
        if it.readiness == FloatReadiness::Ready {
            if it.evidence.is_empty() && !it.needs.is_empty() && it.tool != "flow" && it.existing.is_empty() {
                it.readiness = FloatReadiness::Awaiting;
            } else if !it.pending.is_empty() || !it.needs.is_empty() {
                it.readiness = FloatReadiness::Partial;
            }
        }
        it.options.retain(|o| !o.trim().is_empty());
        it.options.truncate(3);
        it.warnings.clear();
        it.status = Status::Proposed;
        // Without it a float nothing backs is described as done and its placeholder reaches the PDF.
        if it.tool != "flow" && it.existing.is_empty() && it.pending.is_empty() && (it.evidence.is_empty() || it.readiness == FloatReadiness::Awaiting) {
            it.status = Status::Removed;
            let why = if it.evidence.is_empty() && before > 0 { "引用的紀錄項目不存在" } else { "紀錄裡沒有這張的資料" };
            it.warnings.push(format!("{NOT_PLANNED}：{why}。要放的話請先補資料"));
        }
        if missing && !it.evidence.is_empty() {
            it.warnings.push("部分引用的紀錄不存在，請核對這張圖表的資料來源".into());
        }
        it.chosen = None;
        it.own.clear();
        it.claims.clear();
        out.push(it);
    }
    if out.is_empty() {
        return Err("沒有規劃出任何圖表".into());
    }
    Ok(out)
}

/// After 主張: tie each item to the claims it backs, by the record ids they share (a claim's
/// ledger items' evidence and its own evidence text) or its label; none = flagged.
pub fn reconcile(sess: &mut Session) {
    let claims: Vec<(String, BTreeSet<String>, String)> = sess
        .claims
        .iter()
        .map(|c| {
            let mut ids: BTreeSet<String> = sess.items.iter().filter(|i| c.items.contains(&i.id)).flat_map(|i| i.evidence.iter().cloned()).collect();
            ids.extend(c.evidence.split(|ch: char| !ch.is_ascii_alphanumeric()).filter(|w| w.len() >= 2).map(str::to_string));
            (c.id.clone(), ids, c.evidence.clone())
        })
        .collect();
    let Some(plan) = sess.figures.as_mut() else { return };
    for it in plan.items.iter_mut() {
        it.claims = claims.iter().filter(|(_, ids, ev)| it.evidence.iter().any(|e| ids.contains(e)) || ev.split(|ch: char| !ch.is_ascii_alphanumeric() && !"_-:.".contains(ch))
            .any(|word| word.trim_end_matches('.') == it.label)).map(|(id, _, _)| id.clone()).collect();
        it.warnings.retain(|w| !w.starts_with("沒有主張"));
        if it.claims.is_empty() && it.kept() && it.tool != "flow" && !claims.is_empty() {
            it.warnings.push("沒有主張用到這張：刪掉，或在論述裡補上它要支持的點".into());
        }
    }
}

// Without it a result still to come was written up, with its method, as if done.
const NOT_DONE: &str = "never state its result or tell how it was done as if done";

/// The kept items for the outline and the drafts.
pub fn outline_block(sess: &Session) -> String {
    let Some(plan) = &sess.figures else { return String::new() };
    let kept: Vec<&PlannedFloat> = plan.kept().collect();
    if kept.is_empty() {
        return String::new();
    }
    let mut s = "\n## Planned figures and tables (the author's list; refer to each with \\ref{label}, never a typed number)\n".to_string();
    for it in kept {
        s += &format!("- {} [{}] {}: {} — supports: {}; drawn as: {}", it.label, it.kind, it.caption, it.title, it.supports, it.rendering());
        if !it.pending.is_empty() {
            s += &format!("; waits for {}, {NOT_DONE}", it.pending.join(", "));
        }
        s += "\n";
    }
    s
}

/// The planned floats a paragraph presents (by label), for its prompt.
/// Reads both the legacy `sess.figures` plan and the skeleton's kept `inventory` so
/// skeleton-drafted paragraphs always know the exact `\ref{fig:...}` / `\ref{tab:...}` labels.
pub fn paragraph_block(sess: &Session, labels: &[String]) -> String {
    if labels.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    if let Some(plan) = &sess.figures {
        for it in plan.kept().filter(|i| labels.contains(&i.label)) {
            if seen.insert(it.label.clone()) {
                let mut line = format!("- {}: {}", it.label, it.caption);
                if !it.pending.is_empty() {
                    line += &format!(" (its numbers wait for {}: mark them as pending, {NOT_DONE})", it.pending.join(", "));
                }
                lines.push(line);
            }
        }
    }
    if let Some(sk) = sess.skeleton.as_ref().filter(|k| k.exists()) {
        for it in sk.inventory.iter().filter(|i| i.keep && !i.label.is_empty() && labels.contains(&i.label)) {
            if seen.insert(it.label.clone()) {
                lines.push(format!("- {}: {}", it.label, it.title));
            }
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "Figures and tables this paragraph presents (cite every listed label explicitly using Fig.~\\ref{{label}} or Table~\\ref{{label}}; never write bare \"Figure 1\" or \"Table 2\"):\n{}\n",
        lines.join("\n")
    )
}

fn normalize_ascii_punct(s: &str) -> String {
    s.replace('–', "--")
        .replace('—', "---")
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .replace(['\u{2018}', '\u{2019}'], "'")
        .replace('\u{2026}', "...")
        .replace('\u{00A0}', " ")
}

fn clean_english_caption(raw: &str) -> Option<String> {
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

fn resolve_caption(caption: &str, title: &str, label: &str) -> String {
    if let Some(c) = clean_english_caption(caption) {
        return c;
    }
    if let Some(t) = clean_english_caption(title) {
        if t.split_whitespace().count() > 2 {
            return t;
        }
    }
    let from_label = label.split_once(':').map(|(_, n)| n).unwrap_or(label).replace('-', " ");
    clean_english_caption(&from_label).unwrap_or_else(|| "Planned float".into())
}

/// Look up `label` in `sess.figures` (`FigurePlan`) first and return its full English `caption`
/// if non-empty ASCII; otherwise prefer `fallback_title` if ASCII and longer than 2 words, else
/// fall back to the label slug. Never emits raw CJK text into pdflatex captions.
pub fn best_caption(sess: &Session, label: &str, fallback_title: &str) -> String {
    if let Some(it) = sess.figures.as_ref().and_then(|p| p.items.iter().find(|i| i.label == label)) {
        if let Some(c) = clean_english_caption(&it.caption) {
            return c;
        }
        if let Some(t) = clean_english_caption(&it.title) {
            if t.split_whitespace().count() > 2 {
                return t;
            }
        }
    }
    resolve_caption("", fallback_title, label)
}

/// Stand-in floats for the labels the paper does not have yet: the notation check resolves the
/// drafts' `\ref`s, and 放進論文 puts them in until the real figure or table replaces them.
/// English only (the author's options and title may be Chinese: pdflatex would stop on them).
///
/// Tables ALWAYS include a single-column `\begin{tabular}{p{0.92\linewidth}} \hline ... \hline \end{tabular}`
/// below `\caption{...}\label{...}` so classes like `sn-jnl.cls` (which wrap `table` in
/// `threeparttable`) always flush `\caption` and `\label` (never producing `Table ??`) and so the
/// table editor parses them cleanly instead of falling back to raw code.
pub fn placeholder(it: &PlannedFloat) -> String {
    placeholder_with_captions(it, &crate::journal::Captions::default())
}

/// Stand-in float for a planned figure or table, respecting the journal's `[captions]` rule.
// Without applying `[captions]`, a journal that puts table captions below or figure captions above gets inverted stand-ins.
pub fn placeholder_with_captions(it: &PlannedFloat, captions: &crate::journal::Captions) -> String {
    let env = if it.kind == "table" { "table" } else { "figure" };
    let caption = resolve_caption(&it.caption, &it.title, &it.label);
    let raw_id = if it.id.trim().is_empty() { it.label.as_str() } else { it.id.trim() };
    let id = raw_id.replace('_', "\\_");
    let cap = format!("\\caption{{{caption}}}\n\\label{{{}}}", it.label);
    if env == "table" {
        // `\hline`, not booktabs: the paper may not load it, and then the stand-in stops the compile
        let body = format!(
            "\\begin{{tabular}}{{p{{0.92\\linewidth}}}}\n\\hline\n\\textit{{Table placeholder (\\texttt{{{id}}}): awaiting structured data or unblinded results}} \\\\\n\\hline\n\\end{{tabular}}"
        );
        if captions.table.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("below")) {
            format!("\\begin{{table}}[t]\n\\centering\n{body}\n{cap}\n\\end{{table}}")
        } else {
            format!("\\begin{{table}}[t]\n\\centering\n{cap}\n{body}\n\\end{{table}}")
        }
    } else {
        let boxed = format!(
            "\\fbox{{\\parbox{{0.92\\linewidth}}{{\\centering\\vspace{{3em}}\\textit{{Figure placeholder (\\texttt{{{id}}}): awaiting final image or unblinded data}}\\vspace{{3em}}}}}}"
        );
        if captions.figure.as_deref().is_some_and(|p| p.eq_ignore_ascii_case("above")) {
            format!("\\begin{{figure}}[t]\n\\centering\n{cap}\n{boxed}\n\\end{{figure}}")
        } else {
            format!("\\begin{{figure}}[t]\n\\centering\n{boxed}\n{cap}\n\\end{{figure}}")
        }
    }
}

/// A stand-in float in the paper (put there by 放進論文 for a planned figure or table).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StandIn {
    pub label: String,
    /// F1 / T2 (the plan's id).
    pub id: String,
    /// `figure` or `table`.
    pub kind: String,
    pub caption: String,
    /// The section file it is in.
    pub file: String,
}

fn stand_in_of(p: &str) -> Option<(String, String, String, String)> {
    let t = p.trim_start();
    let kind = if t.starts_with("\\begin{figure}") || t.starts_with("\\begin{figure*}") {
        "figure"
    } else if t.starts_with("\\begin{table}") || t.starts_with("\\begin{table*}") {
        "table"
    } else {
        return None;
    };
    let legacy_marker = format!("Planned {kind} ");
    let cap_kind = if kind == "table" { "Table" } else { "Figure" };
    let new_tt_marker = format!("{cap_kind} placeholder (\\texttt{{");
    let new_plain_marker = format!("{cap_kind} placeholder (");
    let id = if let Some(pos) = p.find(&legacy_marker) {
        let at = pos + legacy_marker.len();
        p[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect::<String>()
    } else if let Some(pos) = p.find(&new_tt_marker) {
        let at = pos + new_tt_marker.len();
        p[at..].chars().take_while(|c| *c != '}' && *c != ')').collect::<String>().replace("\\_", "_")
    } else if let Some(pos) = p.find(&new_plain_marker) {
        let at = pos + new_plain_marker.len();
        p[at..].chars().take_while(|c| *c != ')').collect::<String>()
    } else {
        return None;
    };
    let arg = |cmd: &str| -> Option<String> {
        let i = p.find(cmd)? + cmd.len();
        let mut depth = 1usize;
        for (k, c) in p[i..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(p[i..i + k].to_string());
                    }
                }
                _ => {}
            }
        }
        None
    };
    Some((arg("\\label{")?, id, kind.to_string(), arg("\\caption{").unwrap_or_default()))
}

/// The stand-ins in the paper, in reading order.
pub fn stand_ins(paper: &std::path::Path) -> Vec<StandIn> {
    let mut out = vec![];
    for s in crate::open::sections(paper) {
        for p in &s.paragraphs {
            if let Some((label, id, kind, caption)) = stand_in_of(p) {
                out.push(StandIn { label, id, kind, caption, file: s.file.clone() });
            }
        }
    }
    out
}

/// Put `block` (the real figure or table, with the same `\label`) where the stand-in for
/// `label` is: the drafts' `\ref` stays valid. Error when there is no such stand-in.
pub fn replace_stand_in(paper: &std::path::Path, label: &str, block: &str) -> Result<String, String> {
    for mut s in crate::open::sections(paper) {
        let Some(k) = s.paragraphs.iter().position(|p| stand_in_of(p).is_some_and(|(l, ..)| l == label)) else { continue };
        s.paragraphs[k] = block.trim().to_string();
        crate::open::write_section(paper, &s)?;
        return Ok(s.file);
    }
    Err(format!("論文裡沒有 {label} 的預留框"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::session::{Claim, Item};

    fn known() -> BTreeSet<String> {
        ["E1", "E2", "R1", "P1"].iter().map(|s| s.to_string()).collect()
    }

    const REPLY: &str = r#"{"items":[
 {"kind":"figure","label":"fig:Study Workflow!","title":"研究流程","caption":"Study workflow.","supports":"方法","evidence":[],"tool":"flow","options":["由左到右","上下兩段"],"pending":[],"existing":""},
 {"kind":"figure","label":"fig:auc","title":"各發現的 AUROC","caption":"AUROC per finding.","supports":"主結果","evidence":["E2","R1","E9"],"tool":"plot","options":["長條加 CI","ROC 曲線","森林圖","第四種"],"pending":[],"existing":""},
 {"kind":"table","label":"tab:main","title":"主表","caption":"Main comparison.","supports":"主結果","evidence":["R1"],"tool":"table","options":["一張表"],"pending":["P1","P7"],"existing":"tab:main"},
 {"kind":"figure","label":"fig:auc","title":"外部驗證","caption":"External site.","supports":"推廣","evidence":["E7"],"tool":"chart","options":["a","b"],"pending":[],"existing":""},
 {"kind":"figure","label":"x","title":" ","caption":"","supports":"","evidence":[],"tool":"plot","options":[],"pending":[],"existing":""}
]}"#;

    #[test]
    fn the_list_is_checked_by_code() {
        let items = parse(REPLY, &known(), &["P1".into()], &["tab:main".into(), "fig:old".into()]).unwrap();
        assert_eq!(items.iter().map(|i| (i.id.as_str(), i.label.as_str())).collect::<Vec<_>>(), [("F1", "fig:study-workflow"), ("F2", "fig:auc"), ("T1", "tab:main"), ("F3", "fig:auc-2")]);
        assert_eq!(items[1].evidence, ["E2", "R1"], "an id the record does not have is dropped");
        assert_eq!(items[1].options.len(), 3);
        assert!(items[0].warnings.is_empty(), "a workflow diagram needs no record evidence");
        assert_eq!(items[2].pending, ["P1"]);
        assert_eq!(items[2].existing, "tab:main", "the paper's own table is that item");
        assert_eq!((items[3].tool.as_str(), items[3].warnings.len()), ("plot", 1), "unknown tool → plot; no evidence → warned");
        assert!(!items[3].kept() && items[3].warnings[0].starts_with(NOT_PLANNED), "invented: listed, not planned");
        assert!(parse(r#"{"items":[]}"#, &known(), &[], &[]).is_err());
    }

    #[test]
    fn a_pending_table_of_the_authors_stays_and_an_invented_float_goes() {
        let reply = r#"{"items":[
 {"kind":"table","label":"tab:readers","title":"讀者研究","caption":"Reader study.","evidence":[],"tool":"table","pending":["P1"],"readiness":"awaiting"},
 {"kind":"figure","label":"fig:cases","title":"個案影像","caption":"Cases.","evidence":["E1"],"tool":"image","pending":[],"readiness":"awaiting"},
 {"kind":"figure","label":"fig:sweep","title":"敏感度分析","caption":"Sweep.","evidence":[],"tool":"plot","pending":[],"readiness":"ready"},
 {"kind":"table","label":"tab:main","title":"主表","caption":"Main.","evidence":["R1"],"tool":"table","pending":[],"readiness":"partial"}
]}"#;
        let items = parse(reply, &known(), &["P1".into()], &[]).unwrap();
        assert_eq!(items.iter().map(PlannedFloat::kept).collect::<Vec<_>>(), [true, false, false, true]);
        let s = Session { figures: Some(FigurePlan { items, ..Default::default() }), ..Default::default() };
        let o = outline_block(&s);
        assert!(o.contains("tab:readers") && o.contains("waits for P1, never state its result") && !o.contains("fig:cases") && !o.contains("fig:sweep"), "{o}");
        assert!(paragraph_block(&s, &["tab:readers".into()]).contains("as if done"));
    }

    #[test]
    fn evidence_ids_are_canonical_and_labels_match_whole_tokens() {
        let reply = REPLY.replace(r#""E2","R1","E9""#, r#"" E2 ","E2","E9""#);
        let items = parse(&reply, &known(), &[], &[]).unwrap();
        assert_eq!(items[1].evidence, ["E2"]);
        assert!(!items[1].warnings.is_empty());
        let mut s = Session { figures: Some(FigurePlan { items, ..Default::default() }),
            claims: vec![Claim { id: "c".into(), evidence: "see fig:auc-2.".into(), ..Default::default() }], ..Default::default() };
        reconcile(&mut s);
        let p = s.figures.unwrap();
        assert!(p.items[1].claims.is_empty());
        assert_eq!(p.items[3].claims, ["c"]);
    }

    #[test]
    fn counts_claims_and_the_drafts() {
        let mut s = Session::default();
        let items = parse(REPLY, &known(), &["P1".into()], &["tab:main".into()]).unwrap();
        s.figures = Some(FigurePlan { items, figures: Some([4, 7]), tables: Some([2, 4]), ..Default::default() });
        let w = s.figures.as_ref().unwrap().count_warnings();
        assert_eq!(w, ["圖 2 個，期刊通常 4–7 個：少了", "表 1 個，期刊通常 2–4 個：少了"]);
        assert_eq!(s.figures.as_ref().unwrap().kept().count(), 3, "the invented one is left out");
        // after 主張: a claim whose ledger item rests on E2 backs the AUROC figure; the main table's R1 is in a claim's evidence text
        s.items.push(Item { id: "i1".into(), group: "g1".into(), label: "x".into(), evidence: vec!["E2".into()], ..Default::default() });
        s.claims = vec![Claim { id: "c1".into(), zh: "z".into(), items: vec!["i1".into()], evidence: "AUROC 0.81".into(), ..Default::default() }];
        reconcile(&mut s);
        let p = s.figures.as_ref().unwrap();
        assert_eq!(p.items[1].claims, ["c1"]);
        assert!(p.items[2].warnings.iter().any(|w| w.starts_with("沒有主張")), "no claim uses the table");
        assert!(p.items[0].warnings.is_empty(), "a workflow diagram is not flagged");
        // the outline and the drafts reference the kept ones
        let o = outline_block(&s);
        assert!(o.contains("fig:auc [figure]") && o.contains("waits for P1") && !o.contains("外部驗證"));
        let b = paragraph_block(&s, &["fig:auc".into()]);
        assert!(b.contains("Fig.~\\ref{label}") && b.contains("- fig:auc: AUROC per finding."));
        assert!(paragraph_block(&s, &[]).is_empty());
        // a stand-in float carries the planned label (the \ref resolves until the real one replaces it)
        let ph = placeholder(&p.items[1]);
        assert!(ph.starts_with("\\begin{figure}[t]") && ph.contains("\\label{fig:auc}") && ph.contains("\\caption{AUROC per finding.}"), "{ph}");
        assert!(ph.is_ascii(), "never the Chinese options or title (pdflatex): {ph}");
        let added = PlannedFloat { id: "F9".into(), kind: "figure".into(), label: "fig:grad-cam".into(), title: "我自己的 Grad-CAM".into(), own: "四張並排".into(), ..Default::default() };
        let ph = placeholder(&added);
        assert!(ph.is_ascii() && ph.contains("\\caption{grad cam}") && ph.contains("Figure placeholder (\\texttt{F9})"), "{ph}");
        let mut it = p.items[1].clone();
        it.chosen = Some(1);
        assert_eq!(it.rendering(), "ROC 曲線");
        it.own = "我自己畫".into();
        assert_eq!(it.rendering(), "我自己畫");
    }

    // The paper may not load booktabs: a stand-in that needs it stops the whole paper from compiling.
    #[test]
    fn table_placeholder_needs_no_package() {
        let ph = placeholder(&PlannedFloat { id: "T1".into(), kind: "table".into(), label: "tab:main".into(), ..Default::default() });
        for booktabs in ["\\toprule", "\\midrule", "\\bottomrule", "\\botrule"] {
            assert!(!ph.contains(booktabs), "{booktabs} in {ph}");
        }
        assert_eq!(ph.matches("\\hline").count(), 2, "{ph}");
    }

    #[test]
    fn table_placeholder_has_tabular_and_parses_in_textable() {
        let tab = PlannedFloat {
            id: "T1".into(),
            kind: "table".into(),
            label: "tab:main".into(),
            title: "主比較表".into(),
            caption: "Comparison of baseline and proposed models (± SD, 2020–2024).".into(),
            ..Default::default()
        };
        let ph = placeholder(&tab);
        assert!(ph.is_ascii(), "must be pure ASCII for pdflatex: {ph}");
        assert!(ph.contains("\\begin{tabular}{p{0.92\\linewidth}}"), "{ph}");
        assert_eq!(ph.matches("\\hline").count(), 2, "{ph}");
        assert!(!ph.contains("\\fbox"), "table placeholder must never use bare fbox: {ph}");
        assert!(ph.find("\\caption{").unwrap() < ph.find("\\begin{tabular}").unwrap(), "caption above tabular for sn-jnl threeparttable: {ph}");
        assert!(ph.find("\\label{tab:main}").unwrap() < ph.find("\\begin{tabular}").unwrap(), "label above tabular: {ph}");
        let parsed = crate::textable::parse(&ph).expect("table placeholder must parse in textable editor");
        assert_eq!(parsed.label.as_deref(), Some("tab:main"));
        assert!(!parsed.caption_below);
    }

    #[test]
    fn placeholder_respects_venue_captions() {
        let caps = crate::journal::Captions { table: Some("below".into()), figure: Some("above".into()) };
        let tab = PlannedFloat { id: "T1".into(), kind: "table".into(), label: "tab:one".into(), caption: "Summary of synthetic runs.".into(), ..Default::default() };
        let fig = PlannedFloat { id: "F1".into(), kind: "figure".into(), label: "fig:one".into(), caption: "Synthetic pipeline diagram.".into(), ..Default::default() };
        let t_out = placeholder_with_captions(&tab, &caps);
        let f_out = placeholder_with_captions(&fig, &caps);
        assert!(t_out.find("\\end{tabular}").unwrap() < t_out.find("\\caption{").unwrap(), "{t_out}");
        assert!(f_out.find("\\caption{").unwrap() < f_out.find("\\fbox{").unwrap(), "{f_out}");
    }

    #[test]
    fn best_caption_prefers_figure_plan_and_rejects_short_or_cjk_titles() {
        let mut s = Session::default();
        s.figures = Some(FigurePlan {
            items: vec![
                PlannedFloat {
                    id: "F1".into(),
                    kind: "figure".into(),
                    label: "fig:workflow".into(),
                    title: "研究流程圖".into(),
                    caption: "End-to-end study workflow from cohort curation to external validation.".into(),
                    ..Default::default()
                },
                PlannedFloat {
                    id: "F4".into(),
                    kind: "figure".into(),
                    label: "fig:dev-comparison".into(),
                    title: "開發集比較".into(),
                    caption: "Development-set AUROC comparison across five candidate backbones.".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        assert_eq!(
            best_caption(&s, "fig:workflow", "workflow"),
            "End-to-end study workflow from cohort curation to external validation."
        );
        assert_eq!(
            best_caption(&s, "fig:dev-comparison", "dev comparison"),
            "Development-set AUROC comparison across five candidate backbones."
        );
        // Not in FigurePlan: English title > 2 words is kept; terse <= 2-word or CJK title falls back to label
        assert_eq!(
            best_caption(&s, "fig:extra", "Calibration curve across external hospitals"),
            "Calibration curve across external hospitals"
        );
        assert_eq!(best_caption(&s, "fig:test-set", "test"), "test set");
        assert_eq!(best_caption(&s, "fig:test-set", "測試集結果比較分析"), "test set");
    }

    #[test]
    fn stand_in_recognizes_both_legacy_and_new_placeholders() {
        let legacy_fig = "\\begin{figure}[t]\n\\centering\n\\fbox{\\parbox{0.9\\linewidth}{\\centering\\vspace{2em}Planned figure F2\\vspace{2em}}}\n\\caption{Legacy fig.}\n\\label{fig:legacy}\n\\end{figure}";
        let legacy_tab = "\\begin{table}[t]\n\\caption{Legacy tab.}\n\\label{tab:legacy}\n\\centering\n\\fbox{\\parbox{0.9\\linewidth}{\\centering\\vspace{2em}Planned table T3\\vspace{2em}}}\n\\end{table}";
        assert_eq!(stand_in_of(legacy_fig), Some(("fig:legacy".into(), "F2".into(), "figure".into(), "Legacy fig.".into())));
        assert_eq!(stand_in_of(legacy_tab), Some(("tab:legacy".into(), "T3".into(), "table".into(), "Legacy tab.".into())));

        let new_fig = placeholder(&PlannedFloat { id: "F5".into(), kind: "figure".into(), label: "fig:cam".into(), caption: "Grad-CAM examples.".into(), ..Default::default() });
        let new_tab = placeholder(&PlannedFloat { id: "T2".into(), kind: "table".into(), label: "tab:abl".into(), caption: "Ablation study.".into(), ..Default::default() });
        assert_eq!(stand_in_of(&new_fig), Some(("fig:cam".into(), "F5".into(), "figure".into(), "Grad-CAM examples.".into())));
        assert_eq!(stand_in_of(&new_tab), Some(("tab:abl".into(), "T2".into(), "table".into(), "Ablation study.".into())));
    }

    #[test]
    fn a_stand_in_is_found_and_replaced_in_place_with_its_label() {
        let d = std::env::temp_dir().join(format!("pc-standin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sections")).unwrap();
        std::fs::write(d.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
        let it = PlannedFloat { id: "F2".into(), kind: "figure".into(), label: "fig:auc".into(), title: "t".into(), caption: "AUROC per finding.".into(), ..Default::default() };
        let tab = PlannedFloat { id: "T1".into(), kind: "table".into(), label: "tab:main".into(), title: "t".into(), caption: "Main.".into(), ..Default::default() };
        std::fs::write(d.join("sections/results.tex"), format!("\\section{{Results}}\nFig.~\\ref{{fig:auc}} shows it.\n\n{}\n\n{}\n\nAfter.\n", placeholder(&it), placeholder(&tab))).unwrap();
        let si = stand_ins(&d);
        assert_eq!(si.iter().map(|x| (x.label.as_str(), x.id.as_str(), x.kind.as_str(), x.caption.as_str())).collect::<Vec<_>>(), [("fig:auc", "F2", "figure", "AUROC per finding."), ("tab:main", "T1", "table", "Main.")]);
        let block = "\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/auc.pdf}\n\\caption{AUROC per finding.}\n\\label{fig:auc}\n\\end{figure}";
        assert_eq!(replace_stand_in(&d, "fig:auc", block).unwrap(), "results.tex");
        let r = std::fs::read_to_string(d.join("sections/results.tex")).unwrap();
        assert!(r.contains("figures/auc.pdf") && !r.contains("Figure placeholder") && r.matches("\\label{fig:auc}").count() == 1, "{r}");
        assert!(r.find("figures/auc.pdf").unwrap() < r.find("Table placeholder").unwrap() && r.contains("After."), "in place, the rest kept: {r}");
        assert_eq!(stand_ins(&d).len(), 1);
        assert!(replace_stand_in(&d, "fig:auc", block).is_err(), "no stand-in left for it");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_prompt_carries_the_journal_and_the_targets() {
        let p = prompt("CONTEXT", "Figure 1 is usually: study workflow", Some(([4, 7], [2, 4])));
        assert!(p.system.contains("Aim for 4–7 figures and 2–4 tables") && p.user.contains("Figure 1 is usually") && p.user.starts_with("CONTEXT"));
        assert!(p.system.contains("complements") && p.system.contains("variable names") && p.system.contains("awaiting"));
        assert_eq!(schema()["type"], "object");
    }

    #[test]
    fn kept_is_independent_of_plot_review_and_awaiting_items_preserve_needs() {
        let mut f = PlannedFloat {
            id: "F4".into(),
            kind: "figure".into(),
            label: "fig:ablation-delta".into(),
            title: "消融差值圖".into(),
            motive: "ablation".into(),
            reading_task: "delta".into(),
            tool: "plot".into(),
            readiness: FloatReadiness::Awaiting,
            needs: vec![DataNeed {
                metric: "Dice".into(),
                grouping: "4 ablation variants".into(),
                stats: "mean and SD".into(),
                case_level: false,
                note: "各模組移除實驗結果".into(),
            }],
            plot_review: Some("缺少可繪製的實測資料".into()),
            ..Default::default()
        };
        assert!(f.kept(), "author keep decision must not be cancelled by plot_review");
        assert!(!f.renderable(), "awaiting figure with plot_review is not yet renderable");
        f.readiness = FloatReadiness::Ready;
        f.plot_review = None;
        assert!(f.renderable());
        f.status = Status::Removed;
        assert!(!f.kept());
        assert!(!f.renderable());
    }
}
