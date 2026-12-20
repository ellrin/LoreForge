//! Tier-1 Cross-App Bridges (`M08`) — Direct frozen-contract integration with
//! `lore-chron`, `kb-core` (L-Brain), `lore-know`, `L-Paper` (book handoff), and `L-Reader`.
//!
//! Strict Frozen-Contract Rules:
//! - `lore-chron`: never modify `types.rs` / `Progress` enum; always take `Store::lock(2000)` and
//!   write standard `Entry { origin: Origin::App, refs: ["lore-crs://..."] }`.
//! - `kb-core`: never alter its `Intervals` state machine; map due/stale cards into alert bounties
//!   and write recalls with `via: Some("lorecourse")`, linking via `Node.external`.
//! - `L-Paper`: bidirectional handoff payload targeting `POST /api/book/setup` without merging apps.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use kb_core::{KnowledgeBase, KbOptions, Outcome, State as KbState};
use lore_chron::ids;
use lore_chron::store::Store as ChronStore;
use lore_chron::types::{Entry as ChronEntry, Origin as ChronOrigin, Project as ChronProject, Value as ChronValue};

use crate::schema::AlertBuildingSummary;

/// Ensures an L-Chron project exists for a learning district and appends one `Origin::App` entry
/// under `Store::lock(2000)`. Works even when L-Chron desktop app is closed!
pub fn record_chron_learning_entry(
    chron_root: &Path,
    project_id: &str,
    project_name: &str,
    district_id: &str,
    stage_id: &str,
    summary_text: &str,
    minutes_spent: Option<f64>,
) -> Result<String, String> {
    let store = ChronStore::open(chron_root).map_err(|e| format!("開啟 L-Chron 失敗: {e}"))?;
    let _lock = store.lock(2000).map_err(|e| format!("L-Chron 寫入鎖逾時: {e}"))?;

    let today: NaiveDate = Local::now().date_naive();
    if store.project(project_id).is_err() {
        let proj = ChronProject {
            id: project_id.to_string(),
            name: project_name.to_string(),
            description: format!("由 L-Course 數位學院自動串接（特區：{district_id}）"),
            tags: vec!["l-course".into(), format!("domain:{district_id}")],
            created: today,
            archived: false,
            order: 0,
            anchors: vec![],
            layout: None,
            starter: None,
            intake: None,
        };
        store.put_project(&proj).map_err(|e| format!("建立 L-Chron 專案失敗: {e}"))?;
    }

    let eid = ids::new(ids::ENTRY);
    let mut values = BTreeMap::new();
    if let Some(mins) = minutes_spent
        && mins.is_finite()
        && mins > 0.0
    {
        values.insert("s_course_minutes".into(), ChronValue::Number(mins));
    }
    let entry = ChronEntry {
        id: eid.clone(),
        date: today,
        time: Some(Local::now().time()),
        text: summary_text.to_string(),
        tags: vec!["l-course".into(), format!("district:{district_id}")],
        refs: vec![format!("lore-crs://district/{district_id}/stage/{stage_id}")],
        milestone: None,
        values,
        origin: ChronOrigin::App,
    };
    store.put_entry(project_id, &entry).map_err(|e| format!("寫入 L-Chron 紀錄失敗: {e}"))?;
    Ok(eid)
}

/// Reads due or stale cards from a mounted `KnowledgeBase` and turns them into
/// L-Course Alert Bounty buildings (zero writes, read-only scan).
pub fn due_brain_cards_to_alerts(kb: &KnowledgeBase, default_district: &str, limit: u32) -> Result<Vec<AlertBuildingSummary>, String> {
    let due = kb.due(limit).map_err(|e| format!("讀取 L-Brain 到期卡片失敗: {e}"))?;
    let mut alerts = Vec::with_capacity(due.len());
    for card in due {
        let district = card.domains.first().cloned().unwrap_or_else(|| default_district.to_string());
        alerts.push(AlertBuildingSummary {
            district_id: district.clone(),
            building_id: format!("bldg-kb-{}", card.id),
            title: format!("記憶警報：{}", card.title),
            deep_link: format!("lore-crs://district/{district}/alert/{}", card.id),
        });
    }
    Ok(alerts)
}

/// Records a completed Alert Bounty back into `kb-core` using standard `Outcome` (`via: "lorecourse"`).
/// Respects L-Brain's native `Intervals` state machine without mutating internal schedules directly.
pub fn record_brain_recall(kb: &mut KnowledgeBase, node_id: &str, remembered: bool) -> Result<(KbState, u32), String> {
    let outcome = if remembered { Outcome::Remembered } else { Outcome::Forgot };
    let res = kb
        .recall(node_id, outcome, Some("lorecourse"))
        .map_err(|e| format!("回寫 L-Brain 複習失敗: {e}"))?;
    Ok((res.progress.state, res.progress.streak))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperBookHandoff {
    pub title: String,
    pub district_id: String,
    pub keywords: Vec<String>,
    pub reader_paper_shas: Vec<String>,
    pub manual_markdown_outline: String,
}

/// Builds a `L-Paper` `/api/book/setup` compatible JSON payload for one-click Field Manual -> Book export.
pub fn build_paper_book_payload(handoff: &PaperBookHandoff) -> Value {
    let sources: Vec<Value> = handoff
        .reader_paper_shas
        .iter()
        .map(|sha| json!({ "kind": "lr", "sha": sha }))
        .collect();
    json!({
        "title": handoff.title,
        "kind": "book",
        "origin": "lorecourse",
        "districtId": handoff.district_id,
        "sources": sources,
        "keywords": handoff.keywords,
        "notesOutline": handoff.manual_markdown_outline,
        "makeCards": true
    })
}

/// Helper to open an isolated personal `KnowledgeBase` directory (used by server & tests).
pub fn open_kb_space(kb_dir: &Path, member: &str) -> Result<KnowledgeBase, String> {
    let mut spaces = kb_core::lore_store::Spaces::new();
    spaces.mount(kb_dir).map_err(|e| format!("掛載 Space 失敗: {e}"))?;
    KnowledgeBase::open(spaces, member, KbOptions::default()).map_err(|e| format!("開啟 KnowledgeBase 失敗: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kb_core::{NodeFields, node::External};
    use tempfile::TempDir;

    #[test]
    fn tier1_chron_bridge_writes_valid_frozen_entry_without_running_lchron() {
        let dir = TempDir::new().unwrap();
        let pid = ids::new(ids::PROJECT);
        let eid = record_chron_learning_entry(
            dir.path(),
            &pid,
            "K8s 數位學院專訓",
            "k8s-campaign",
            "k8s-07",
            "完成 ReplicaSet 自癒關卡",
            Some(25.0),
        )
        .unwrap();
        assert!(ids::valid(&eid));

        let store = ChronStore::open(dir.path()).unwrap();
        let loaded = store.entry(&pid, &eid).unwrap();
        assert_eq!(loaded.origin, ChronOrigin::App);
        assert_eq!(loaded.refs, vec!["lore-crs://district/k8s-campaign/stage/k8s-07"]);
    }

    #[test]
    fn tier1_kb_bridge_binds_external_key_and_recalls_via_lorecourse() {
        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("space.toml"),
            "id = \"personal\"\nname = \"Personal\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n",
        )
        .unwrap();
        let mut kb = open_kb_space(dir.path(), "ellrin").unwrap();
        let node = kb
            .create(
                "personal",
                NodeFields {
                    kind: Some("concept".into()),
                    title: Some("Endpoints".into()),
                    domains: Some(vec!["kubernetes".into()]),
                    external: Some(vec![External { app: "lorecourse".into(), key: "k8s-campaign|endpoints".into() }]),
                    ..Default::default()
                },
                Some("lorecourse"),
            )
            .unwrap();
        let (state, _streak) = record_brain_recall(&mut kb, &node.id, true).unwrap();
        assert_eq!(state, KbState::Learning);
        let progress = kb.progress(&node.id).unwrap().unwrap();
        assert!(progress.log.iter().any(|e| e.via.as_deref() == Some("lorecourse")));
    }
}
