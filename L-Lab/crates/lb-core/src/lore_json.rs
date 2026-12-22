//! Strict `.lore.json` exporter & validator aligned 100% with
//! `L-Paper/crates/server/src/record_import.rs` and `pc_core::draft::prompts::record_schema`.

use crate::stats::{fmt_fixed, summarize_values};
use crate::types::{RunStatus, StudyBundle};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreExperiment {
    pub id: String,
    pub title: String,
    pub change: String,
    pub metrics: String,
    pub result: String,
    pub purpose: String,
    pub purpose_sure: bool,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreTimelineStep {
    pub step: usize,
    pub what: String,
    pub observed: String,
    pub changed: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreThought {
    pub text: String,
    pub about: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreTable {
    pub caption: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub note: String,
    pub from: Vec<String>,
}

/// Exact JSON payload consumed by L-Paper (`*.lore.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreRecord {
    pub summary: String,
    pub experiments: Vec<LoreExperiment>,
    pub timeline: Vec<LoreTimelineStep>,
    pub thoughts: Vec<LoreThought>,
    pub tables: Vec<LoreTable>,
    pub conflicts: Vec<String>,
}

/// Optional sidecar provenance linking L-Paper `E#` IDs back to `lore-lb://`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceLink {
    pub lore_exp_id: String,
    pub study_id: String,
    pub source_exp_id: String,
    pub deep_link: String,
    pub git_shas: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoreExportBundle {
    pub filename: String,
    pub record: LoreRecord,
    pub provenance: Vec<ProvenanceLink>,
    pub pending_count: usize,
}

/// Export a `StudyBundle` into a strictly validated L-Paper `.lore.json` record.
pub fn export_study(bundle: &StudyBundle) -> Result<LoreExportBundle, String> {
    if bundle.experiments.is_empty() {
        return Err("至少需要一個實驗才能匯出 .lore.json".into());
    }
    let summary = if !bundle.study.summary.trim().is_empty() {
        bundle.study.summary.trim().to_string()
    } else {
        format!("研究「{}」的結構化實驗紀錄。", bundle.study.name.trim())
    };

    // Map original exp IDs -> strictly sequential E1, E2, ...
    let mut id_map: BTreeMap<String, String> = BTreeMap::new();
    let mut experiments = Vec::with_capacity(bundle.experiments.len());
    let mut provenance = Vec::with_capacity(bundle.experiments.len());
    let mut pending_count = 0usize;

    for (idx, exp) in bundle.experiments.iter().enumerate() {
        let new_id = format!("E{}", idx + 1);
        id_map.insert(exp.id.clone(), new_id.clone());

        let done_vals: Vec<f64> = exp
            .runs
            .iter()
            .filter(|r| r.status == RunStatus::Done)
            .filter_map(|r| r.final_metrics.get(&exp.primary_metric).copied())
            .collect();

        let result = if let Some(manual) = exp.manual_result.as_deref().filter(|s| !s.trim().is_empty()) {
            manual.trim().to_string()
        } else if let Some(sum) = summarize_values(&exp.primary_metric, &done_vals, exp.decimals) {
            if exp.primary_unit.is_empty() {
                sum.formatted_mean_sd
            } else if exp.primary_unit == "%" {
                format!("{}%", sum.formatted_mean_sd)
            } else {
                format!("{} {}", sum.formatted_mean_sd, exp.primary_unit)
            }
        } else {
            pending_count += 1;
            "?".to_string()
        };

        let metrics = if exp.primary_unit.is_empty() {
            exp.primary_metric.clone()
        } else {
            format!("{} ({})", exp.primary_metric, exp.primary_unit)
        };

        let git_shas: Vec<String> = exp
            .runs
            .iter()
            .map(|r| r.git_sha.clone())
            .filter(|s| !s.is_empty())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();

        provenance.push(ProvenanceLink {
            lore_exp_id: new_id.clone(),
            study_id: bundle.study.id.clone(),
            source_exp_id: exp.id.clone(),
            deep_link: format!("lore-lb://study/{}/exp/{}", bundle.study.id, exp.id),
            git_shas,
        });

        experiments.push(LoreExperiment {
            id: new_id,
            title: exp.title.trim().to_string(),
            change: if exp.change.trim().is_empty() {
                "基準".into()
            } else {
                exp.change.trim().to_string()
            },
            metrics: if metrics.trim().is_empty() {
                "主要指標".into()
            } else {
                metrics
            },
            result,
            purpose: if exp.purpose.trim().is_empty() {
                "驗證此實驗組效果".into()
            } else {
                exp.purpose.trim().to_string()
            },
            purpose_sure: exp.purpose_sure,
            mode: exp.mode.clone(),
        });
    }

    // Timeline: strictly sequential step 1..=N
    let mut timeline = Vec::new();
    let mut valid_t_ids = BTreeSet::new();
    for (idx, step) in bundle.timeline.iter().enumerate() {
        if step.what.trim().is_empty() {
            continue;
        }
        let n = idx + 1;
        valid_t_ids.insert(format!("T{n}"));
        timeline.push(LoreTimelineStep {
            step: n,
            what: step.what.trim().to_string(),
            observed: step.observed.trim().to_string(),
            changed: step.changed.trim().to_string(),
        });
    }

    // Thoughts: map about refs and filter invalid targets
    let valid_e_ids: BTreeSet<String> = experiments.iter().map(|e| e.id.clone()).collect();
    let mut thoughts = Vec::new();
    for th in &bundle.thoughts {
        if th.text.trim().is_empty() {
            continue;
        }
        let mut about = Vec::new();
        for a in &th.about {
            if let Some(mapped) = id_map.get(a) {
                about.push(mapped.clone());
            } else if valid_e_ids.contains(a) || valid_t_ids.contains(a) {
                about.push(a.clone());
            }
        }
        thoughts.push(LoreThought {
            text: th.text.trim().to_string(),
            about,
        });
    }

    // Tables: deterministic computation from StudyBundle TableSpecs
    let mut tables = Vec::new();
    let mut used_captions = BTreeSet::new();
    for spec in &bundle.tables {
        if spec.caption.trim().is_empty() || spec.metric_columns.is_empty() {
            continue;
        }
        let mut caption = spec.caption.trim().to_string();
        if !used_captions.insert(caption.clone()) {
            caption = format!("{caption} ({})", tables.len() + 1);
            used_captions.insert(caption.clone());
        }

        let mut columns = vec!["Experiment".to_string(), "Change".to_string()];
        for col in &spec.metric_columns {
            if col.unit.is_empty() {
                columns.push(col.header.clone());
            } else {
                columns.push(format!("{} ({})", col.header, col.unit));
            }
        }

        let mut rows = Vec::new();
        let mut from = Vec::new();
        for orig_id in &spec.exp_ids {
            let Some(exp) = bundle.experiments.iter().find(|e| &e.id == orig_id) else {
                continue;
            };
            let Some(lore_id) = id_map.get(orig_id) else {
                continue;
            };
            from.push(lore_id.clone());
            let mut row = vec![
                format!("{lore_id}: {}", exp.title.trim()),
                if exp.change.trim().is_empty() {
                    "Baseline".into()
                } else {
                    exp.change.trim().to_string()
                },
            ];
            let done_runs: Vec<_> = exp
                .runs
                .iter()
                .filter(|r| r.status == RunStatus::Done)
                .collect();
            for col in &spec.metric_columns {
                let vals: Vec<f64> = done_runs
                    .iter()
                    .filter_map(|r| r.final_metrics.get(&col.metric_key).copied())
                    .collect();
                let cell = if let Some(sum) = summarize_values(&col.metric_key, &vals, col.decimals)
                {
                    if col.show_sd {
                        sum.formatted_mean_sd
                    } else {
                        fmt_fixed(sum.mean, col.decimals)
                    }
                } else if matches!(exp.status, RunStatus::Planned | RunStatus::Running)
                    && done_runs.is_empty()
                {
                    "?".to_string()
                } else {
                    "—".to_string()
                };
                row.push(cell);
            }
            rows.push(row);
        }

        if !rows.is_empty() && !from.is_empty() {
            tables.push(LoreTable {
                caption,
                columns,
                rows,
                note: spec.note.trim().to_string(),
                from,
            });
        }
    }

    let record = LoreRecord {
        summary,
        experiments,
        timeline,
        thoughts,
        tables,
        conflicts: vec![],
    };
    validate_lore_record(&record)?;

    let safe_slug: String = bundle
        .study
        .id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    Ok(LoreExportBundle {
        filename: format!("{safe_slug}.lore.json"),
        record,
        provenance,
        pending_count,
    })
}

/// Mirror EVERY strict check in `L-Paper/crates/server/src/record_import.rs`.
pub fn validate_lore_record(rec: &LoreRecord) -> Result<(), String> {
    if rec.experiments.is_empty() || rec.summary.trim().is_empty() {
        return Err("請提供摘要和至少一個實驗".into());
    }
    let mut ids = BTreeSet::new();
    for (i, e) in rec.experiments.iter().enumerate() {
        if e.id != format!("E{}", i + 1)
            || e.title.trim().is_empty()
            || e.result.trim().is_empty()
        {
            return Err("實驗須從 E1 依序編號並填寫標題與結果，待補請填 ?".into());
        }
        ids.insert(e.id.clone());
    }
    let mut captions = BTreeSet::new();
    for t in &rec.tables {
        if t.caption.trim().is_empty()
            || !captions.insert(t.caption.trim())
            || t.columns.is_empty()
            || t.rows.is_empty()
            || t.rows.iter().any(|r| r.len() != t.columns.len())
            || t.from.is_empty()
            || t.from.iter().any(|id| !ids.contains(id))
        {
            return Err("請檢查表格標題、欄數與來源實驗編號".into());
        }
    }
    for (i, step) in rec.timeline.iter().enumerate() {
        if step.step != i + 1 || step.what.trim().is_empty() {
            return Err("時間線請從第 1 步依序填寫".into());
        }
        ids.insert(format!("T{}", step.step));
    }
    if rec
        .thoughts
        .iter()
        .any(|h| h.text.trim().is_empty() || h.about.iter().any(|id| !ids.contains(id)))
    {
        return Err("請檢查想法與對應的實驗或時間線編號".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::sample_study_bundle;

    #[test]
    fn exported_sample_passes_strict_l_paper_validation() {
        let bundle = sample_study_bundle();
        let exported = export_study(&bundle).expect("valid export");
        assert!(exported.filename.ends_with(".lore.json"));
        assert_eq!(exported.record.experiments[0].id, "E1");
        assert_eq!(exported.record.experiments[1].id, "E2");
        assert_eq!(exported.record.experiments[2].id, "E3");
        // E3 is still planned -> strict '?'
        assert_eq!(exported.record.experiments[2].result, "?");
        assert_eq!(exported.pending_count, 1);
        assert!(!exported.record.tables.is_empty());
        assert_eq!(exported.record.tables[0].rows[2].last().unwrap(), "?");
        validate_lore_record(&exported.record).unwrap();
    }
}
