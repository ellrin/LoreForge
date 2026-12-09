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

/// Loaded blueprint bundle for one venue (`<workspace>/venues/<venue_id>/`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VenueBlueprintPack {
    pub venue_id: String,
    pub blueprints: Vec<PaperBlueprint>,
    pub patterns: PresentationPatterns,
    pub table_stats: Option<TableCorpusStats>,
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
    VenueBlueprintPack {
        venue_id: venue_id.to_string(),
        blueprints,
        patterns,
        table_stats,
    }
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
        };
        let top = match_top(&pack, "trauma chest radiograph CXR classification AUROC external validation", 1);
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].paper_id, "cxr-cls");
        let block = prompt_block(&pack, "chest radiograph classification AUROC");
        assert!(block.contains("cxr-cls"));
        assert!(block.contains("AUROC, Sensitivity, Specificity, F1"));
    }
}
