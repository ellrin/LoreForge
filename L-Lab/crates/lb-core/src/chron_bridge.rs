//! Direct bridge to `commons/crates/lore-chron` without altering its frozen schema.
//!
//! Writes through `Store::lock` using `Origin::App` and `lore-lb://` references so
//! L-Chron captures every experiment milestone and key metric progression whether
//! L-Chron is currently open or not.

use crate::stats::summarize_study;
use crate::types::StudyBundle;
use chrono::Local;
use lore_chron::store::Store as ChronStore;
use lore_chron::types::{Aggregate, Entry, Origin, Point, SeriesDef, SeriesKind, Value};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronSyncReport {
    pub project_id: String,
    pub entry_id: String,
    pub series_updated: Option<String>,
    pub message: String,
}

/// Sync the current state of a study (latest completed experiment & primary metric)
/// into a bound L-Chron project.
pub fn sync_study_to_chron(
    chron_dir: &Path,
    project_id: &str,
    bundle: &StudyBundle,
    note_override: Option<&str>,
) -> Result<ChronSyncReport, String> {
    let store = ChronStore::open(chron_dir).map_err(|e| format!("打不開 L-Chron 資料夾：{e}"))?;
    let _lock = store
        .lock(2000)
        .map_err(|e| format!("L-Chron 正被別的程式寫入，請稍後再試（{e}）"))?;

    // Verify target project exists.
    let _proj = store
        .project(project_id)
        .map_err(|_| format!("找不到 L-Chron 專案 {project_id}"))?;

    let stats = summarize_study(bundle, None);
    let today = Local::now().date_naive();
    let now_time = Local::now().time();

    let latest_done = stats
        .experiments
        .iter()
        .rev()
        .find(|e| e.done_run_count > 0);

    let mut values = BTreeMap::new();
    let mut series_updated = None;

    if let Some(exp_stat) = latest_done {
        if let Some(exp) = bundle.experiments.iter().find(|e| e.id == exp_stat.exp_id) {
            if let Some(primary) = exp_stat.metrics.get(&exp.primary_metric) {
                let mut defs = store.series_defs(project_id).unwrap_or_default();
                let target_name = format!("{} ({})", exp.primary_metric, bundle.study.name);
                let sid = if let Some(existing) =
                    defs.iter().find(|d| d.name == exp.primary_metric || d.name == target_name)
                {
                    existing.id.clone()
                } else {
                    let new_id = lore_chron::ids::new(lore_chron::ids::SERIES);
                    defs.push(SeriesDef {
                        id: new_id.clone(),
                        name: exp.primary_metric.clone(),
                        unit: exp.primary_unit.clone(),
                        kind: SeriesKind::Number,
                        period: lore_chron::types::Period::Day,
                        aggregate: Aggregate::Last,
                        tags: vec!["lab".into(), bundle.study.id.clone()],
                    });
                    store
                        .put_series_defs(project_id, &defs)
                        .map_err(|e| format!("無法建立 L-Chron 數值定義：{e}"))?;
                    new_id
                };

                let point = Point { date: today, value: Value::Number(primary.mean), note: format!("{} {}", exp.id, exp.title) };
                // the same result pressed twice is one point
                if store.points(project_id, &sid, today, today).unwrap_or_default().last() != Some(&point) {
                    store
                        .add_point(project_id, &sid, &point)
                        .map_err(|e| format!("無法寫入 L-Chron 數值：{e}"))?;
                }
                values.insert(sid.clone(), Value::Number(primary.mean));
                series_updated = Some(sid);
            }
        }
    }

    let text = if let Some(custom) = note_override.filter(|s| !s.trim().is_empty()) {
        custom.trim().to_string()
    } else if let Some(done) = latest_done {
        format!(
            "【L-Lab】{} · 完成 {}「{}」（{}）",
            bundle.study.name, done.exp_id, done.title, done.primary_display
        )
    } else {
        format!("【L-Lab】更新研究「{}」實驗計畫", bundle.study.name)
    };

    let mut refs = vec![format!("lore-lb://study/{}", bundle.study.id)];
    if let Some(done) = latest_done {
        refs.push(format!("lore-lb://study/{}/exp/{}", bundle.study.id, done.exp_id));
    }

    // The same result pressed twice is one entry: a double press filled the timeline with copies.
    let same = store.entries(project_id, today, today).unwrap_or_default().into_iter().find(|e| e.text == text && e.refs == refs);
    let entry_id = same.map(|e| e.id).unwrap_or_else(|| lore_chron::ids::new(lore_chron::ids::ENTRY));
    let entry = Entry {
        id: entry_id.clone(),
        date: today,
        time: Some(now_time),
        text,
        tags: vec!["lab".into(), "experiment".into()],
        refs,
        milestone: None,
        values,
        origin: Origin::App,
    };

    store
        .put_entry(project_id, &entry)
        .map_err(|e| format!("無法寫入 L-Chron 紀錄：{e}"))?;

    Ok(ChronSyncReport {
        project_id: project_id.to_string(),
        entry_id,
        series_updated,
        message: "已同步至 L-Chron 時間軸與關鍵指標數列".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::sample_study_bundle;
    use lore_chron::types::Project;

    #[test]
    fn writes_experiment_entry_and_metric_series_to_temp_chron_store() {
        let dir = tempfile::tempdir().unwrap();
        let chron = ChronStore::open(dir.path()).unwrap();
        let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        chron
            .put_project(&Project {
                id: pid.clone(),
                name: "影像分割論文".into(),
                description: String::new(),
                tags: vec!["research".into()],
                created: Local::now().date_naive(),
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();

        let bundle = sample_study_bundle();
        let report = sync_study_to_chron(dir.path(), &pid, &bundle, None).unwrap();
        assert_eq!(report.project_id, pid);
        assert!(report.series_updated.is_some());

        let today = Local::now().date_naive();
        let entries = chron.entries(&pid, today, today).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].origin, Origin::App);
        assert!(entries[0].refs[0].starts_with("lore-lb://study/"));

        // pressed again with nothing new: the same entry
        let again = sync_study_to_chron(dir.path(), &pid, &bundle, None).unwrap();
        assert_eq!(again.entry_id, report.entry_id);
        assert_eq!(chron.entries(&pid, today, today).unwrap().len(), 1);
        assert_eq!(chron.points(&pid, &report.series_updated.unwrap(), today, today).unwrap().len(), 1);
    }
}
