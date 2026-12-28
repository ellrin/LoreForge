//! Extensible multi-venue narrative & presentation blueprint library.
//!
//! Each target venue (`jiim`, `cvpr`, `miccai`, `radiology`, `ieee-tmi`, …)
//! owns an isolated directory under `<workspace>/venues/<venue_id>/`:
//! - `blueprints/<paper_id>.json`: reusable narrative flow, table/figure roles,
//!   real metrics (never full article text), and terminology conventions.
//! - `granite_tables/<paper_id>.json`: structured OTSL table grids extracted
//!   locally via Granite Docling V2.
//! - `presentation_patterns.json` & `table_corpus_stats.json`: deterministic
//!   aggregates recomputed whenever new example PDFs are ingested.
//!
//! Because every venue is isolated by folder and deduplicated by `paper_id`,
//! authors can incrementally add 20 new PDFs months later or bootstrap a new
//! venue (e.g. `cvpr`) without overwriting or mixing prior knowledge.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BlueprintCounts {
    pub tables: usize,
    pub figures: usize,
    pub equations: usize,
    pub approx_words: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IntroPattern {
    pub opening_move: String,
    pub beats: Vec<String>,
    pub uses_quantified_clinical_hook: bool,
    pub lists_contributions_explicitly: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct NarrativeStep {
    pub step: usize,
    pub subsection: String,
    pub role: String,
    pub embeds: Vec<String>,
    pub narrative_logic: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TableCatalogItem {
    #[serde(deserialize_with = "de_string_or_int", default)]
    pub number: String,
    pub role: String,
    pub ncols: usize,
    pub metrics: Vec<String>,
    pub has_ci: bool,
    pub has_pvalue: bool,
    pub has_bold_best: bool,
    pub comparisons: String,
    pub footnote_style: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FigureCatalogItem {
    #[serde(deserialize_with = "de_string_or_int", default)]
    pub number: String,
    pub chart_type: String,
    pub multi_panel: bool,
    #[serde(deserialize_with = "de_opt_usize", default)]
    pub panel_count: Option<usize>,
    pub what_it_shows: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TerminologyConventions {
    pub model_group_naming: String,
    pub notable_academic_phrases: Vec<String>,
}

/// Reusable narrative & presentation blueprint for one published article in a venue.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PaperBlueprint {
    pub paper_id: String,
    pub title: String,
    pub modality: String,
    pub task_type: String,
    pub counts: BlueprintCounts,
    pub intro_pattern: IntroPattern,
    pub methods_narrative_flow: Vec<NarrativeStep>,
    pub results_narrative_flow: Vec<NarrativeStep>,
    pub tables_catalog: Vec<TableCatalogItem>,
    pub figures_catalog: Vec<FigureCatalogItem>,
    pub discussion_narrative_flow: Vec<String>,
    pub terminology_conventions: TerminologyConventions,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Quantiles {
    pub min: usize,
    pub median: usize,
    pub p90: usize,
    pub p95: usize,
    pub max: usize,
}

/// Empirical table geometry aggregated from Granite Docling V2 extracted tables.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TableCorpusStats {
    pub total_tables_parsed: usize,
    pub papers_covered: usize,
    pub ncols: Quantiles,
    pub nrows: Quantiles,
    pub header_chars: Quantiles,
    pub cell_chars: Quantiles,
    pub pct_tables_with_ge_4_cols: f64,
    pub pct_tables_with_ge_6_cols: f64,
}

/// Aggregated cross-paper presentation patterns for a venue.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PresentationPatterns {
    pub venue: String,
    pub papers_analyzed: usize,
    pub avg_tables: f64,
    pub avg_figures: f64,
    pub multi_panel_fig_ratio: f64,
    pub papers_with_cohort_table: usize,
    pub papers_with_ci_tables: usize,
    pub papers_with_pvalue_tables: usize,
    pub avg_metrics_per_benchmark_table: f64,
}

/// Empirical P25–P75 range per float category across a venue's blueprints.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FloatCategoryBounds {
    pub total_figures: [usize; 2],
    pub data_plots: [usize; 2],
    pub flow_diagrams: [usize; 2],
    pub qualitative_images: [usize; 2],
    pub tables: [usize; 2],
}

/// Cross-paper narrative motive incidence with `eligible_count` denominator and Bayesian smoothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct MotiveStat {
    pub motive: String,
    pub support_count: usize,
    pub eligible_count: usize,
    /// Cross-venue prior rate `p0` used for Bayesian smoothing `(k + 5*p0) / (eligible + 5)`.
    pub prior_rate: f64,
    pub smoothed_rate: f64,
    pub low_sample: bool,
    pub common_presentations: Vec<String>,
}

/// Venue-level float motives & P25–P75 targets (`venues/<venue_id>/float_motives.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FloatMotivesSummary {
    pub venue: String,
    pub papers_analyzed: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub blueprint_hash: String,
    pub bounds: FloatCategoryBounds,
    /// Share of papers with at least one results narrative step embedding both a table and a figure.
    pub paired_fig_table_ratio: f64,
    pub motives: Vec<MotiveStat>,
}

/// Loaded blueprint bundle for one venue (`<workspace>/venues/<venue_id>/`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VenueBlueprintPack {
    pub venue_id: String,
    pub blueprints: Vec<PaperBlueprint>,
    pub patterns: PresentationPatterns,
    pub table_stats: Option<TableCorpusStats>,
    #[serde(default)]
    pub float_motives: FloatMotivesSummary,
}

fn de_string_or_int<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    Ok(match v {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

fn de_opt_usize<'de, D>(deserializer: D) -> Result<Option<usize>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v = serde_json::Value::deserialize(deserializer)?;
    Ok(match v {
        serde_json::Value::Number(n) => n.as_u64().map(|x| x as usize),
        serde_json::Value::String(s) => s.trim().parse::<usize>().ok(),
        _ => None,
    })
}

pub fn venue_dir(workspace: &Path, venue_id: &str) -> PathBuf {
    workspace.join(crate::venueprofile::DIR).join(venue_id)
}

pub fn blueprints_dir(workspace: &Path, venue_id: &str) -> PathBuf {
    venue_dir(workspace, venue_id).join("blueprints")
}

pub fn granite_tables_dir(workspace: &Path, venue_id: &str) -> PathBuf {
    venue_dir(workspace, venue_id).join("granite_tables")
}

/// Load all blueprints + aggregates for a venue (never fails if a venue has no blueprints yet).
pub fn load(workspace: &Path, venue_id: &str) -> VenueBlueprintPack {
    let vdir = venue_dir(workspace, venue_id);
    let bdir = vdir.join("blueprints");
    let mut blueprints = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&bdir) {
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(bp) = serde_json::from_str::<PaperBlueprint>(&raw) {
                    blueprints.push(bp);
                }
            }
        }
    }
    let patterns = std::fs::read_to_string(vdir.join("presentation_patterns.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<PresentationPatterns>(&s).ok())
        .unwrap_or_else(|| recompute_patterns(venue_id, &blueprints));
    let table_stats = std::fs::read_to_string(vdir.join("table_corpus_stats.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<TableCorpusStats>(&s).ok());
    let expected_hash = blueprints_fingerprint(&blueprints);
    let float_motives = std::fs::read_to_string(vdir.join("float_motives.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<FloatMotivesSummary>(&s).ok())
        .filter(|m| m.papers_analyzed == blueprints.len() && m.blueprint_hash == expected_hash && !m.motives.is_empty())
        .unwrap_or_else(|| recompute_float_motives(venue_id, &blueprints));
    VenueBlueprintPack {
        venue_id: venue_id.to_string(),
        blueprints,
        patterns,
        table_stats,
        float_motives,
    }
}

fn blueprints_fingerprint(blueprints: &[PaperBlueprint]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for bp in blueprints {
        for b in bp.paper_id.as_bytes().iter().chain(bp.title.as_bytes()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        for f in &bp.figures_catalog {
            for b in f.chart_type.as_bytes().iter().chain(f.what_it_shows.as_bytes()) {
                h ^= *b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
        for t in &bp.tables_catalog {
            for b in t.role.as_bytes().iter().chain(t.comparisons.as_bytes()) {
                h ^= *b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    format!("{h:016x}")
}

fn percentile_range(vals: &[usize]) -> [usize; 2] {
    if vals.is_empty() {
        return [0, 0];
    }
    let mut s = vals.to_vec();
    s.sort_unstable();
    let n = s.len();
    if n == 2 {
        return [s[0], s[1]];
    }
    let idx25 = (((n - 1) as f64) * 0.25).round() as usize;
    let idx75 = (((n - 1) as f64) * 0.75).round() as usize;
    let p25 = s[idx25.min(n - 1)];
    let p75 = s[idx75.min(n - 1)];
    [p25, p75.max(p25)]
}

fn has_word(haystack: &str, needle: &str) -> bool {
    if needle.contains(' ') || needle.contains('-') {
        return haystack.contains(needle);
    }
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == needle)
}

fn has_any_word(haystack: &str, words: &[&str]) -> bool {
    words.iter().any(|w| has_word(haystack, w))
}

fn classify_figure_category(f: &FigureCatalogItem) -> &'static str {
    let ct = f.chart_type.to_ascii_lowercase();
    let low = format!("{ct} {}", f.what_it_shows.to_ascii_lowercase());
    let plot_words = [
        "bar", "bars", "line", "lines", "curve", "curves", "roc", "pr", "precision-recall",
        "kaplan", "boxplot", "violin", "scatter", "histogram", "confusion", "pca", "forest",
        "ablation", "trajectory", "chart", "plot", "heatmap", "distribution", "ci", "error bar",
        "box plot", "line plot", "bar chart",
    ];
    let flow_words = [
        "workflow", "pipeline", "architecture", "schematic", "flowchart", "consort",
        "diagram", "framework", "preparation", "overview",
    ];
    // Prioritize explicit chart_type plot cues BEFORE generic diagram/module words
    if has_any_word(&ct, &plot_words) {
        return "plot";
    }
    if has_any_word(&ct, &flow_words) {
        return "flow";
    }
    if has_any_word(&low, &plot_words) {
        "plot"
    } else if has_any_word(&low, &flow_words) {
        "flow"
    } else {
        "image"
    }
}

fn classify_figure_motive(f: &FigureCatalogItem) -> &'static str {
    let low = format!("{} {}", f.chart_type, f.what_it_shows).to_ascii_lowercase();
    if has_any_word(&low, &["ablation", "component", "module removal"]) {
        "ablation"
    } else if has_any_word(&low, &["workflow", "pipeline", "consort", "flowchart", "study design", "selection"]) {
        "workflow"
    } else if has_any_word(&low, &["architecture", "schematic", "framework", "diagram"]) {
        "architecture"
    } else if has_any_word(&low, &["subgroup", "stratified", "external", "site", "cross-domain", "demographic"]) {
        "subgroup"
    } else if has_any_word(&low, &["line", "curve", "curves", "roc", "kaplan", "training", "learning", "temporal", "sensitivity", "epoch", "sweep"]) {
        "trend"
    } else if has_any_word(&low, &["boxplot", "box plot", "violin", "histogram", "distribution", "spread"]) {
        "distribution"
    } else if has_any_word(&low, &["scatter", "pca", "trade-off", "tradeoff", "correlation", "pareto"]) {
        "correlation"
    } else if has_any_word(&low, &["confusion", "failure", "error", "misclassification"]) {
        "error_analysis"
    } else if has_any_word(&low, &["bar", "bars", "comparison", "benchmark", "grouped", "chart", "forest"]) {
        "comparison"
    } else {
        "qualitative"
    }
}

fn classify_table_motive(t: &TableCatalogItem) -> &'static str {
    let low = format!("{} {}", t.role, t.comparisons).to_ascii_lowercase();
    if ["cohort", "demo", "baseline", "split", "partition", "dataset", "characteristic"]
        .iter()
        .any(|k| low.contains(k))
    {
        "cohort"
    } else if ["ablation", "factorial", "component", "sensitivity", "hyperparameter"]
        .iter()
        .any(|k| low.contains(k))
    {
        "ablation"
    } else if ["external", "subgroup", "stratif", "zero-shot", "generalization"]
        .iter()
        .any(|k| low.contains(k))
    {
        "subgroup"
    } else if ["error", "failure", "edge case"]
        .iter()
        .any(|k| low.contains(k))
    {
        "error_analysis"
    } else {
        "main_value"
    }
}

fn default_prior_rate(motive: &str) -> f64 {
    match motive {
        "workflow" | "main_value" => 0.80,
        "architecture" | "comparison" | "qualitative" => 0.65,
        "cohort" | "ablation" | "trend" => 0.55,
        "subgroup" | "error_analysis" => 0.45,
        "distribution" | "correlation" => 0.35,
        _ => 0.30,
    }
}

/// Deterministically extract cross-paper float motives, `eligible_count` denominators,
/// Bayesian-smoothed incidence `(k + 5*p0) / (eligible + 5)`, and per-category P25–P75 bounds.
pub fn recompute_float_motives(venue_id: &str, blueprints: &[PaperBlueprint]) -> FloatMotivesSummary {
    let n = blueprints.len();
    if n == 0 {
        return FloatMotivesSummary {
            venue: venue_id.to_string(),
            ..Default::default()
        };
    }
    let mut tot_figs = Vec::with_capacity(n);
    let mut data_plots = Vec::with_capacity(n);
    let mut flow_diags = Vec::with_capacity(n);
    let mut qual_imgs = Vec::with_capacity(n);
    let mut tot_tabs = Vec::with_capacity(n);
    let mut paired_papers = 0usize;

    let mut support: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut eligible: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut presentations: BTreeMap<&'static str, BTreeMap<String, usize>> = BTreeMap::new();

    for bp in blueprints {
        tot_figs.push(bp.figures_catalog.len());
        tot_tabs.push(bp.tables_catalog.len());
        let (mut dp, mut fl, mut qi) = (0usize, 0usize, 0usize);
        let mut seen_motives: BTreeSet<&'static str> = BTreeSet::new();

        for f in &bp.figures_catalog {
            match classify_figure_category(f) {
                "flow" => fl += 1,
                "plot" => dp += 1,
                _ => qi += 1,
            }
            let m = classify_figure_motive(f);
            seen_motives.insert(m);
            let ct = f.chart_type.trim();
            if !ct.is_empty() {
                *presentations.entry(m).or_default().entry(ct.to_string()).or_insert(0) += 1;
            }
        }
        data_plots.push(dp);
        flow_diags.push(fl);
        qual_imgs.push(qi);

        for t in &bp.tables_catalog {
            let m = classify_table_motive(t);
            seen_motives.insert(m);
            let role = t.role.trim();
            if !role.is_empty() {
                *presentations.entry(m).or_default().entry(format!("table:{role}")).or_insert(0) += 1;
            }
        }

        // Determine whether this blueprint actually ran design-specific analyses (`eligible_count`)
        let corpus_blob = format!(
            "{} {} {} {}",
            bp.title,
            bp.task_type,
            bp.results_narrative_flow.iter().map(|s| format!("{} {}", s.subsection, s.role)).collect::<Vec<_>>().join(" "),
            bp.tables_catalog.iter().map(|t| format!("{} {}", t.role, t.comparisons)).collect::<Vec<_>>().join(" "),
        )
        .to_ascii_lowercase();
        let has_ablation = seen_motives.contains("ablation") || corpus_blob.contains("ablation") || corpus_blob.contains("component");
        let has_subgroup = seen_motives.contains("subgroup") || corpus_blob.contains("external") || corpus_blob.contains("subgroup") || corpus_blob.contains("stratif");
        let has_error = seen_motives.contains("error_analysis") || corpus_blob.contains("error") || corpus_blob.contains("failure") || corpus_blob.contains("confusion");

        for &m in &[
            "workflow", "architecture", "cohort", "main_value", "ablation", "comparison",
            "trend", "distribution", "subgroup", "correlation", "error_analysis", "qualitative",
        ] {
            let is_elig = match m {
                "ablation" => has_ablation,
                "subgroup" => has_subgroup,
                "error_analysis" => has_error,
                _ => true,
            };
            if is_elig {
                *eligible.entry(m).or_insert(0) += 1;
            }
            if seen_motives.contains(m) {
                *support.entry(m).or_insert(0) += 1;
            }
        }

        let has_paired_step = bp.results_narrative_flow.iter().any(|step| {
            let has_tab = step.embeds.iter().any(|e| e.to_ascii_lowercase().starts_with("tab"));
            let has_fig = step.embeds.iter().any(|e| e.to_ascii_lowercase().starts_with("fig"));
            has_tab && has_fig
        });
        if has_paired_step {
            paired_papers += 1;
        }
    }

    let mut motives = Vec::new();
    for &m in &[
        "workflow", "architecture", "cohort", "main_value", "ablation", "comparison",
        "trend", "distribution", "subgroup", "correlation", "error_analysis", "qualitative",
    ] {
        let k = *support.get(m).unwrap_or(&0);
        let elig = *eligible.get(m).unwrap_or(&0);
        let p0 = default_prior_rate(m);
        let smoothed = if elig == 0 {
            p0
        } else {
            ((k as f64 + 5.0 * p0) / (elig as f64 + 5.0) * 100.0).round() / 100.0
        };
        let mut pres: Vec<(String, usize)> = presentations.remove(m).unwrap_or_default().into_iter().collect();
        pres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let common_presentations = pres.into_iter().take(3).map(|(name, _)| name).collect();
        motives.push(MotiveStat {
            motive: m.to_string(),
            support_count: k,
            eligible_count: elig,
            prior_rate: p0,
            smoothed_rate: smoothed,
            low_sample: elig < 3,
            common_presentations,
        });
    }
    motives.sort_by(|a, b| b.smoothed_rate.partial_cmp(&a.smoothed_rate).unwrap_or(std::cmp::Ordering::Equal));

    FloatMotivesSummary {
        venue: venue_id.to_string(),
        papers_analyzed: n,
        blueprint_hash: blueprints_fingerprint(blueprints),
        bounds: FloatCategoryBounds {
            total_figures: percentile_range(&tot_figs),
            data_plots: percentile_range(&data_plots),
            flow_diagrams: percentile_range(&flow_diags),
            qualitative_images: percentile_range(&qual_imgs),
            tables: percentile_range(&tot_tabs),
        },
        paired_fig_table_ratio: (paired_papers as f64 / n as f64 * 100.0).round() / 100.0,
        motives,
    }
}

/// Compact prompt guidance summarizing this venue's P25–P75 category ranges and smoothed motive rates.
pub fn motives_prompt_block(pack: &VenueBlueprintPack) -> String {
    let fm = &pack.float_motives;
    if fm.papers_analyzed == 0 || fm.motives.is_empty() {
        return String::new();
    }
    let b = &fm.bounds;
    let mut out = format!(
        "\n### Venue Float Composition & Narrative Motives (`{}`, n = {}, P25–P75 ranges)\n\
- Figures P25–P75: {}–{} total (data plots: {}–{}, flow/architecture: {}–{}, qualitative images: {}–{}); Tables P25–P75: {}–{}.\n\
- {:.0}% of exemplars pair a table and a complementary figure within the same Results narrative step.\n\
- Top narrative motives (Bayesian-smoothed over eligible studies):\n",
        fm.venue,
        fm.papers_analyzed,
        b.total_figures[0], b.total_figures[1],
        b.data_plots[0], b.data_plots[1],
        b.flow_diagrams[0], b.flow_diagrams[1],
        b.qualitative_images[0], b.qualitative_images[1],
        b.tables[0], b.tables[1],
        fm.paired_fig_table_ratio * 100.0,
    );
    for m in fm.motives.iter().filter(|m| m.support_count > 0).take(8) {
        let pres = if m.common_presentations.is_empty() {
            String::new()
        } else {
            format!(" | common: {}", m.common_presentations.join(", "))
        };
        out.push_str(&format!(
            "  - `{}`: {:.0}% ({}/{} eligible){} \n",
            m.motive,
            m.smoothed_rate * 100.0,
            m.support_count,
            m.eligible_count,
            pres
        ));
    }
    out
}

/// Recompute `presentation_patterns.json` deterministically from all blueprints in a venue.
pub fn recompute_patterns(venue_id: &str, blueprints: &[PaperBlueprint]) -> PresentationPatterns {
    let n = blueprints.len();
    if n == 0 {
        return PresentationPatterns {
            venue: venue_id.to_string(),
            ..Default::default()
        };
    }
    let mut total_t = 0usize;
    let mut total_f = 0usize;
    let mut multi_f = 0usize;
    let mut cohort_p = 0usize;
    let mut ci_p = 0usize;
    let mut pval_p = 0usize;
    let mut bench_metrics_sum = 0usize;
    let mut bench_tables = 0usize;
    for bp in blueprints {
        total_t += bp.tables_catalog.len();
        total_f += bp.figures_catalog.len();
        multi_f += bp.figures_catalog.iter().filter(|f| f.multi_panel).count();
        if bp.tables_catalog.iter().any(|t| {
            let r = t.role.to_ascii_lowercase();
            r.contains("cohort") || r.contains("demo") || r.contains("baseline") || r.contains("split")
        }) {
            cohort_p += 1;
        }
        if bp.tables_catalog.iter().any(|t| t.has_ci) {
            ci_p += 1;
        }
        if bp.tables_catalog.iter().any(|t| t.has_pvalue) {
            pval_p += 1;
        }
        for t in &bp.tables_catalog {
            let r = t.role.to_ascii_lowercase();
            if (r.contains("main") || r.contains("bench") || r.contains("comp") || r.contains("external"))
                && !t.metrics.is_empty()
            {
                bench_metrics_sum += t.metrics.len();
                bench_tables += 1;
            }
        }
    }
    PresentationPatterns {
        venue: venue_id.to_string(),
        papers_analyzed: n,
        avg_tables: (total_t as f64 / n as f64 * 10.0).round() / 10.0,
        avg_figures: (total_f as f64 / n as f64 * 10.0).round() / 10.0,
        multi_panel_fig_ratio: if total_f > 0 {
            (multi_f as f64 / total_f as f64 * 100.0).round() / 100.0
        } else {
            0.0
        },
        papers_with_cohort_table: cohort_p,
        papers_with_ci_tables: ci_p,
        papers_with_pvalue_tables: pval_p,
        avg_metrics_per_benchmark_table: if bench_tables > 0 {
            (bench_metrics_sum as f64 / bench_tables as f64 * 10.0).round() / 10.0
        } else {
            0.0
        },
    }
}

/// Save one blueprint incrementally (never touches other papers) and refresh `presentation_patterns.json`.
pub fn upsert_blueprint(workspace: &Path, venue_id: &str, bp: &PaperBlueprint) -> Result<PresentationPatterns, String> {
    let bdir = blueprints_dir(workspace, venue_id);
    std::fs::create_dir_all(&bdir).map_err(|e| e.to_string())?;
    let safe_id: String = bp
        .paper_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
        .collect();
    let path = bdir.join(format!("{safe_id}.json"));
    let body = serde_json::to_string_pretty(bp).map_err(|e| e.to_string())? + "\n";
    crate::paper::write_atomic(&path, &body).map_err(|e| e.to_string())?;

    let pack = load(workspace, venue_id);
    let patterns = recompute_patterns(venue_id, &pack.blueprints);
    let pat_path = venue_dir(workspace, venue_id).join("presentation_patterns.json");
    let pat_body = serde_json::to_string_pretty(&patterns).map_err(|e| e.to_string())? + "\n";
    crate::paper::write_atomic(&pat_path, &pat_body).map_err(|e| e.to_string())?;
    let motives = recompute_float_motives(venue_id, &pack.blueprints);
    let mot_path = venue_dir(workspace, venue_id).join("float_motives.json");
    let mot_body = serde_json::to_string_pretty(&motives).map_err(|e| e.to_string())? + "\n";
    let _ = crate::paper::write_atomic(&mot_path, &mot_body);
    Ok(patterns)
}

fn tokenize(s: &str) -> BTreeSet<String> {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(|w| match w {
            "cxr" | "cxrs" | "radiograph" | "radiographs" | "xray" => "radiograph".to_string(),
            "classification" | "classifier" | "diagnostic" | "screening" | "triage" => "classification".to_string(),
            "segmentation" | "delineation" => "segmentation".to_string(),
            "detection" | "localization" => "detection".to_string(),
            "external" | "validation" | "generalization" => "external".to_string(),
            "foundation" | "pretraining" | "pretrained" | "transfer" => "pretraining".to_string(),
            other => other.to_string(),
        })
        .collect()
}

/// Task-aware retrieval: select the Top-`k` blueprints from the venue whose modality, task type,
/// and experimental design best match the author's current study (`query_text`).
pub fn match_top<'a>(pack: &'a VenueBlueprintPack, query_text: &str, k: usize) -> Vec<&'a PaperBlueprint> {
    if pack.blueprints.is_empty() || k == 0 {
        return vec![];
    }
    let q = tokenize(query_text);
    let mut scored: Vec<(usize, &'a PaperBlueprint)> = pack
        .blueprints
        .iter()
        .map(|bp| {
            let mod_toks = tokenize(&bp.modality);
            let task_toks = tokenize(&bp.task_type);
            let title_toks = tokenize(&bp.title);
            let metric_toks: BTreeSet<String> = bp
                .tables_catalog
                .iter()
                .flat_map(|t| t.metrics.iter().flat_map(|m| tokenize(m)))
                .collect();
            let score = q.intersection(&mod_toks).count() * 4
                + q.intersection(&task_toks).count() * 3
                + q.intersection(&metric_toks).count() * 2
                + q.intersection(&title_toks).count();
            (score, bp)
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.paper_id.cmp(&b.1.paper_id)));
    scored.into_iter().take(k).map(|(_, bp)| bp).collect()
}

/// Render a compact, high-signal prompt block from the venue's empirical corpus stats and Top-3
/// task-matched blueprints (for skeleton planning, figure/table design, and todo gap analysis).
pub fn prompt_block(pack: &VenueBlueprintPack, query_text: &str) -> String {
    if pack.blueprints.is_empty() {
        return String::new();
    }
    let p = &pack.patterns;
    let mut out = format!(
        "\n## Target Venue Presentation Blueprints (`{}`, n = {} published exemplars)\n\
- Empirical venue norms: avg {:.1} tables & {:.1} figures ({:.0}% multi-panel); benchmark tables average {:.1} metrics; {}/{} papers include a Cohort/Dataset Characteristics table; {}/{} report 95% CIs; {}/{} report p-values.\n",
        pack.venue_id,
        p.papers_analyzed,
        p.avg_tables,
        p.avg_figures,
        p.multi_panel_fig_ratio * 100.0,
        p.avg_metrics_per_benchmark_table,
        p.papers_with_cohort_table,
        p.papers_analyzed,
        p.papers_with_ci_tables,
        p.papers_analyzed,
        p.papers_with_pvalue_tables,
        p.papers_analyzed,
    );
    if let Some(ts) = &pack.table_stats {
        out.push_str(&format!(
            "- Empirical table geometry ({} Granite-parsed tables): median {} cols (p90={}), median {} rows (max={}), header chars p90={}, cell chars p90={}. Keep headers concise (define operating thresholds once in Methods, NEVER write verbose \"Sensitivity @ Spec 0.90\" inside table headers).\n",
            ts.total_tables_parsed,
            ts.ncols.median,
            ts.ncols.p90,
            ts.nrows.median,
            ts.nrows.max,
            ts.header_chars.p90,
            ts.cell_chars.p90,
        ));
    }
    out.push_str(&motives_prompt_block(pack));

    let top = match_top(pack, query_text, 3);
    if !top.is_empty() {
        out.push_str("\n### Closest Task-Matched Exemplar Blueprints (follow their narrative & presentation rigor, never copy text):\n");
        for bp in top {
            out.push_str(&format!(
                "- **{}** ({} | {}; {} tables, {} figs):\n",
                bp.paper_id, bp.modality, bp.task_type, bp.tables_catalog.len(), bp.figures_catalog.len()
            ));
            if !bp.intro_pattern.opening_move.is_empty() {
                out.push_str(&format!("  - Intro opening: {}\n", bp.intro_pattern.opening_move));
            }
            let methods_seq: Vec<String> = bp
                .methods_narrative_flow
                .iter()
                .take(6)
                .map(|s| {
                    if s.embeds.is_empty() {
                        s.role.clone()
                    } else {
                        format!("{} [{}]", s.role, s.embeds.join(", "))
                    }
                })
                .collect();
            if !methods_seq.is_empty() {
                out.push_str(&format!("  - Methods flow: {}\n", methods_seq.join(" -> ")));
            }
            let results_seq: Vec<String> = bp
                .results_narrative_flow
                .iter()
                .take(6)
                .map(|s| {
                    if s.embeds.is_empty() {
                        s.role.clone()
                    } else {
                        format!("{} [{}]", s.role, s.embeds.join(", "))
                    }
                })
                .collect();
            if !results_seq.is_empty() {
                out.push_str(&format!("  - Results flow: {}\n", results_seq.join(" -> ")));
            }
            let mut tbl_summaries = Vec::new();
            for t in bp.tables_catalog.iter().take(5) {
                if !t.metrics.is_empty() {
                    let m_str = t.metrics.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
                    tbl_summaries.push(format!("{} ({}): [{}]", t.number, t.role, m_str));
                }
            }
            if !tbl_summaries.is_empty() {
                out.push_str(&format!("  - Real table metrics: {}\n", tbl_summaries.join(" | ")));
            }
            let fig_types: Vec<String> = bp
                .figures_catalog
                .iter()
                .take(6)
                .map(|f| {
                    if f.multi_panel {
                        format!("{} ({}p)", f.chart_type, f.panel_count.unwrap_or(2))
                    } else {
                        f.chart_type.clone()
                    }
                })
                .collect();
            if !fig_types.is_empty() {
                out.push_str(&format!("  - Figures: {}\n", fig_types.join(", ")));
            }
            if !bp.terminology_conventions.model_group_naming.is_empty() {
                out.push_str(&format!(
                    "  - Naming style: {}\n",
                    bp.terminology_conventions.model_group_naming
                ));
            }
        }
    }
    out
}

/// Summary of all venues that currently hold blueprint packs under `<workspace>/venues/`.
pub fn list_venue_summaries(workspace: &Path) -> BTreeMap<String, PresentationPatterns> {
    let mut out = BTreeMap::new();
    let root = workspace.join(crate::venueprofile::DIR);
    if let Ok(entries) = std::fs::read_dir(&root) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                let id = e.file_name().to_string_lossy().to_string();
                let pack = load(workspace, &id);
                if !pack.blueprints.is_empty() {
                    out.insert(id, pack.patterns);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_cxr_classification_blueprints_over_segmentation_and_denoising() {
        let pack = VenueBlueprintPack {
            venue_id: "jiim".into(),
            blueprints: vec![
                PaperBlueprint {
                    paper_id: "seg-ct".into(),
                    modality: "Head-and-neck CTA".into(),
                    task_type: "3D vascular segmentation".into(),
                    tables_catalog: vec![TableCatalogItem {
                        number: "Table 1".into(),
                        role: "main_comparison".into(),
                        metrics: vec!["Dice".into(), "HD95".into()],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                PaperBlueprint {
                    paper_id: "cxr-cls".into(),
                    modality: "Chest X-ray (CXR)".into(),
                    task_type: "Diagnostic classification with external validation".into(),
                    tables_catalog: vec![TableCatalogItem {
                        number: "Table 2".into(),
                        role: "main_comparison".into(),
                        metrics: vec!["AUROC".into(), "Sensitivity".into(), "Specificity".into(), "F1".into()],
                        has_ci: true,
                        has_pvalue: true,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            patterns: PresentationPatterns {
                venue: "jiim".into(),
                papers_analyzed: 2,
                ..Default::default()
            },
            table_stats: None,
            float_motives: FloatMotivesSummary::default(),
        };
        let top = match_top(&pack, "trauma chest radiograph CXR classification AUROC external validation", 1);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].paper_id, "cxr-cls");
        let block = prompt_block(&pack, "chest radiograph classification AUROC");
        assert!(block.contains("cxr-cls"));
        assert!(block.contains("AUROC, Sensitivity, Specificity, F1"));
    }

    #[test]
    fn float_motives_uses_eligible_count_bayesian_smoothing_and_category_p25_p75() {
        let bps = vec![
            PaperBlueprint {
                paper_id: "p1".into(),
                task_type: "classification with external validation".into(),
                figures_catalog: vec![
                    FigureCatalogItem { number: "1".into(), chart_type: "workflow_pipeline".into(), what_it_shows: "study pipeline".into(), ..Default::default() },
                    FigureCatalogItem { number: "2".into(), chart_type: "grouped_bar_chart_with_ci".into(), what_it_shows: "external site comparison".into(), ..Default::default() },
                    FigureCatalogItem { number: "3".into(), chart_type: "ROC curve comparison".into(), what_it_shows: "AUC trend".into(), ..Default::default() },
                ],
                tables_catalog: vec![
                    TableCatalogItem { number: "1".into(), role: "main_comparison".into(), ..Default::default() },
                ],
                results_narrative_flow: vec![
                    NarrativeStep { step: 1, subsection: "External".into(), role: "external_validation".into(), embeds: vec!["Table 1".into(), "Fig 2".into()], narrative_logic: "pair".into() },
                ],
                ..Default::default()
            },
            PaperBlueprint {
                paper_id: "p2".into(),
                task_type: "segmentation".into(),
                figures_catalog: vec![
                    FigureCatalogItem { number: "1".into(), chart_type: "architecture_diagram".into(), what_it_shows: "network".into(), ..Default::default() },
                    FigureCatalogItem { number: "2".into(), chart_type: "qualitative_examples".into(), what_it_shows: "visual overlay".into(), ..Default::default() },
                ],
                tables_catalog: vec![
                    TableCatalogItem { number: "1".into(), role: "main_comparison".into(), ..Default::default() },
                    TableCatalogItem { number: "2".into(), role: "ablation".into(), ..Default::default() },
                ],
                ..Default::default()
            },
        ];
        let fm = recompute_float_motives("test-venue", &bps);
        assert_eq!(fm.papers_analyzed, 2);
        assert_eq!(fm.bounds.total_figures, [2, 3]);
        assert_eq!(fm.bounds.data_plots, [0, 2]);
        assert_eq!(fm.bounds.tables, [1, 2]);
        assert!((fm.paired_fig_table_ratio - 0.5).abs() < 1e-6);
        // Only 1 paper had external/subgroup design: eligible_count must be 1, not 2
        let sub = fm.motives.iter().find(|m| m.motive == "subgroup").unwrap();
        assert_eq!((sub.support_count, sub.eligible_count), (1, 1));
        assert!(sub.smoothed_rate > 0.5, "smoothed rate (1 + 5*0.45)/6 ≈ 0.54: {}", sub.smoothed_rate);
    }
}
