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
    /// Concrete models, splits, and metrics needed (e.g. "9 models on CGMH Val: AUPRC, Sens., Spec.").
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

#[cfg(test)]
mod tests {
    use super::*;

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
                    needed_spec: "9 models on CGMH Val TR (n=3,423) using locked operating threshold".into(),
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
                    needed_spec: "2x4 grid comparing Zero-shot vs CGMH fine-tuned hemothorax attention".into(),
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
