//! Track-changes-linked experiment & evidence Todo list (sidecar `.papercomposer/todos.json`).
//!
//! Keeps `.tex` source files 100% pure and submission-ready (only clean `999` placeholders
//! and qualitative figure boxes), while anchoring every lab action to one or more exact
//! locations (table labels, figure labels, and prose excerpts) and bridging filled results
//! directly into L-Paper's `review.json` Track Changes (`Change` Accept/Reject diffs).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SCHEMA: &str = "papercomposer.todos/1";
pub const FILE: &str = "todos.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoCategory {
    /// Existing checkpoints/predictions can compute this without retraining (e.g. Table 1 cohort stats, AUPRC/Sens/Spec, DeLong p-values).
    Compute,
    /// Qualitative / visual asset not yet generated (e.g. Grad-CAM error gallery, example radiographs).
    Visual,
    /// Pre-registered unblinding or expert reading awaiting completion (e.g. 2018 locked test, A3 expert review).
    Unblind,
    /// Optional additional run/control that strengthens a specific claim; can be skipped with claim softening.
    OptionalExp,
}

impl TodoCategory {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Compute => "免重訓補算",
            Self::Visual => "補定性圖",
            Self::Unblind => "待解盲／判讀",
            Self::OptionalExp => "選配補強",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    #[default]
    Open,
    /// Author pasted results and L-Paper emitted Track Changes (`review.json`) awaiting Accept/Reject.
    InReview,
    Done,
    Skipped,
}

/// One manuscript location anchored to a Todo item (supports 1-to-many linking).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TodoAnchor {
    pub file: String,
    pub paragraph_index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub figure_label: Option<String>,
    /// Exact short snippet (e.g. `"999"` or a claim clause) for inline editor highlight & jump.
    pub exact: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TodoItem {
    pub id: String,
    pub title: String,
    pub category: TodoCategory,
    pub status: TodoStatus,
    /// Concrete models, splits, and metrics needed (e.g. "4 models on Site A Val: AUPRC, Sens., Spec.").
    pub needed_spec: String,
    /// Which manuscript claim must be softened if this item is skipped (prevents off-topic busywork).
    pub claim_impact: String,
    pub targets: Vec<TodoAnchor>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub submitted_data: String,
    /// IDs of `review.json` Track Changes generated when this item was filled or skipped.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub review_change_ids: Vec<String>,
    pub updated_at: String,
}

impl Default for TodoItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            category: TodoCategory::Compute,
            status: TodoStatus::Open,
            needed_spec: String::new(),
            claim_impact: String::new(),
            targets: vec![],
            submitted_data: String::new(),
            review_change_ids: vec![],
            updated_at: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TodoList {
    pub schema: String,
    pub venue_id: String,
    pub items: Vec<TodoItem>,
}

impl Default for TodoList {
    fn default() -> Self {
        Self {
            schema: SCHEMA.into(),
            venue_id: String::new(),
            items: vec![],
        }
    }
}

pub fn path_for(paper_dir: &Path) -> PathBuf {
    crate::paper::app_dir(paper_dir).join(FILE)
}

pub fn load(paper_dir: &Path) -> TodoList {
    let p = path_for(paper_dir);
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<TodoList>(&s).ok())
        .unwrap_or_default()
}

pub fn save(paper_dir: &Path, list: &TodoList) -> Result<(), String> {
    let p = path_for(paper_dir);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(list).map_err(|e| e.to_string())? + "\n";
    crate::paper::write_atomic(&p, &body).map_err(|e| e.to_string())
}

/// Export actionable lab checklist (`experiment_todo.md`) grouped cleanly by the 4 categories.
pub fn export_markdown(paper_title: &str, list: &TodoList) -> String {
    let mut out = format!("# 實驗補足待辦清單 — {paper_title}\n\n");
    if !list.venue_id.is_empty() {
        out.push_str(&format!("- 目標期刊藍圖：`{}`\n", list.venue_id));
    }
    let open_n = list.items.iter().filter(|i| matches!(i.status, TodoStatus::Open | TodoStatus::InReview)).count();
    let done_n = list.items.iter().filter(|i| i.status == TodoStatus::Done).count();
    out.push_str(&format!("- 待處理：{open_n} 項 ｜ 已完成：{done_n} 項 ｜ 總計：{} 項\n\n", list.items.len()));

    for cat in [
        TodoCategory::Compute,
        TodoCategory::Visual,
        TodoCategory::Unblind,
        TodoCategory::OptionalExp,
    ] {
        let group: Vec<&TodoItem> = list.items.iter().filter(|i| i.category == cat).collect();
        if group.is_empty() {
            continue;
        }
        out.push_str(&format!("## {}\n\n", cat.label_zh()));
        for item in group {
            let box_mark = match item.status {
                TodoStatus::Done => "[x]",
                TodoStatus::Skipped => "[-]",
                TodoStatus::InReview => "[~]",
                TodoStatus::Open => "[ ]",
            };
            out.push_str(&format!("- {box_mark} **{} — {}**\n", item.id, item.title));
            if !item.needed_spec.trim().is_empty() {
                out.push_str(&format!("  - 需補內容：{}\n", item.needed_spec.trim()));
            }
            if !item.claim_impact.trim().is_empty() {
                out.push_str(&format!("  - 若略過影響：{}\n", item.claim_impact.trim()));
            }
            if !item.targets.is_empty() {
                let locs: Vec<String> = item
                    .targets
                    .iter()
                    .map(|a| {
                        a.table_label
                            .as_deref()
                            .or(a.figure_label.as_deref())
                            .map(|l| format!("`{l}` ({})", a.file))
                            .unwrap_or_else(|| format!("{} #{}", a.file, a.paragraph_index + 1))
                    })
                    .collect();
                out.push_str(&format!("  - 對應論文位置：{}\n", locs.join("、")));
            }
        }
        out.push('\n');
    }
    out
}

/// Synchronize awaiting / partial planned floats from a `FigurePlan` into `TodoList`.
/// Deduplicates by anchored `figure_label` / `table_label` so repeated planning runs never duplicate items.
pub fn sync_from_figure_plan(
    list: &mut TodoList,
    plan: &crate::draft::figures::FigurePlan,
    now: &str,
) -> usize {
    use crate::draft::figures::FloatReadiness;
    let mut added = 0usize;
    let mut next_num = list
        .items
        .iter()
        .filter_map(|i| i.id.strip_prefix('T').and_then(|n| n.parse::<usize>().ok()))
        .max()
        .unwrap_or(0);

    for it in plan.kept() {
        let awaiting = it.readiness == FloatReadiness::Awaiting
            || it.readiness == FloatReadiness::Partial
            || !it.needs.is_empty()
            || it.plot_review.is_some();
        if !awaiting || it.label.trim().is_empty() {
            continue;
        }
        let exists = list.items.iter().any(|t| {
            t.targets.iter().any(|a| {
                a.figure_label.as_deref() == Some(it.label.as_str())
                    || a.table_label.as_deref() == Some(it.label.as_str())
            })
        });
        if exists {
            continue;
        }
        next_num += 1;
        let is_table = it.kind == "table";
        let category = if it.tool == "image" {
            TodoCategory::Visual
        } else if !it.pending.is_empty() {
            TodoCategory::Unblind
        } else {
            TodoCategory::Compute
        };
        let needed_spec = if !it.needs.is_empty() {
            it.needs
                .iter()
                .map(|n| {
                    let parts: Vec<String> = [
                        (!n.metric.trim().is_empty()).then(|| format!("指標: {}", n.metric.trim())),
                        (!n.grouping.trim().is_empty()).then(|| format!("分組: {}", n.grouping.trim())),
                        (!n.stats.trim().is_empty()).then(|| format!("統計: {}", n.stats.trim())),
                        n.case_level.then(|| "需個案層級資料".to_string()),
                        (!n.note.trim().is_empty()).then(|| n.note.trim().to_string()),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    parts.join("；")
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" / ")
        } else if let Some(r) = &it.plot_review {
            r.clone()
        } else {
            format!("補齊 {} 所需實測數據", it.label)
        };
        let claim_impact = if !it.question.trim().is_empty() {
            it.question.clone()
        } else if !it.supports.trim().is_empty() {
            it.supports.clone()
        } else {
            format!("支撐 {}", it.title)
        };
        list.items.push(TodoItem {
            id: format!("T{next_num}"),
            title: format!("補齊{}：{}", if is_table { "表格" } else { "圖表" }, it.title),
            category,
            status: TodoStatus::Open,
            needed_spec,
            claim_impact,
            targets: vec![TodoAnchor {
                file: String::new(),
                paragraph_index: 0,
                table_label: is_table.then(|| it.label.clone()),
                figure_label: (!is_table).then(|| it.label.clone()),
                exact: it.label.clone(),
            }],
            submitted_data: String::new(),
            review_change_ids: vec![],
            updated_at: now.to_string(),
        });
        added += 1;
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_from_figure_plan_creates_and_deduplicates_awaiting_float_todos() {
        use crate::draft::figures::{DataNeed, FigurePlan, FloatReadiness, PlannedFloat};
        let plan = FigurePlan {
            items: vec![
                PlannedFloat {
                    id: "F1".into(),
                    kind: "figure".into(),
                    label: "fig:ablation-delta".into(),
                    title: "消融差值圖".into(),
                    question: "移除各模組後的降幅比較".into(),
                    tool: "plot".into(),
                    readiness: FloatReadiness::Awaiting,
                    needs: vec![DataNeed {
                        metric: "Dice".into(),
                        grouping: "4 variants".into(),
                        stats: "mean and SD".into(),
                        case_level: false,
                        note: String::new(),
                    }],
                    ..Default::default()
                },
                PlannedFloat {
                    id: "T1".into(),
                    kind: "table".into(),
                    label: "tab:main".into(),
                    title: "主結果表".into(),
                    tool: "table".into(),
                    readiness: FloatReadiness::Ready,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut list = TodoList::default();
        assert_eq!(sync_from_figure_plan(&mut list, &plan, "2026-12-22T00:00:00Z"), 1);
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].targets[0].figure_label.as_deref(), Some("fig:ablation-delta"));
        assert!(list.items[0].needed_spec.contains("Dice") && list.items[0].needed_spec.contains("mean and SD"));
        // Calling again must not duplicate
        assert_eq!(sync_from_figure_plan(&mut list, &plan, "2026-12-22T00:00:00Z"), 0);
        assert_eq!(list.items.len(), 1);
    }

    #[test]
    fn round_trips_todos_and_exports_grouped_markdown() {
        let dir = std::env::temp_dir().join(format!("pc-todos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let list = TodoList {
            schema: SCHEMA.into(),
            venue_id: "jiim".into(),
            items: vec![
                TodoItem {
                    id: "T1".into(),
                    title: "補算開發驗證集多指標 (AUPRC, Sens., Spec., F1)".into(),
                    category: TodoCategory::Compute,
                    status: TodoStatus::Open,
                    needed_spec: "4 models on Site A Val TR (n=1,000) using locked operating threshold".into(),
                    claim_impact: "若略過，Table 2 僅呈現 AUROC 排名，缺乏臨床敏感度／特異度平衡證據".into(),
                    targets: vec![TodoAnchor {
                        file: "sections/04-result.tex".into(),
                        paragraph_index: 3,
                        table_label: Some("tab:co-primary".into()),
                        figure_label: None,
                        exact: "999".into(),
                    }],
                    ..Default::default()
                },
                TodoItem {
                    id: "T2".into(),
                    title: "產出 Grad-CAM 錯誤案例對照圖".into(),
                    category: TodoCategory::Visual,
                    status: TodoStatus::Open,
                    needed_spec: "2x4 grid comparing zero-shot vs fine-tuned attention maps".into(),
                    claim_impact: "若略過，shortcut overfitting 僅有分數相關性證據、缺乏空間視覺佐證".into(),
                    ..Default::default()
                },
            ],
        };
        save(&dir, &list).unwrap();
        let loaded = load(&dir);
        assert_eq!(loaded, list);
        let md = export_markdown("Trauma CXR Study", &loaded);
        assert!(md.contains("## 免重訓補算"));
        assert!(md.contains("## 補定性圖"));
        assert!(md.contains("`tab:co-primary`"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
