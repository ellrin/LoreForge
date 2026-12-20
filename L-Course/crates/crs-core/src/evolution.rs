//! One-Click Knowledge Evolution Pipeline & Pending Inbox with Atomic Merge + Undo (`M09`).
//! Mirrors `lore-know::inbox` lifecycle (`waiting -> working -> ready -> merged | rolled_back`):
//! no automated LLM/crawler output enters the player's learning world without passing all
//! deterministic DAG gates AND explicit human approval, with full snapshot rollback.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::dag::{GlossaryTerm, StageFile, ValidationReport, validate_curriculum};
use crate::storage::{StorageError, safe_join, write_atomic};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EvolutionKind {
    Deprecation,
    FrontierExtension,
    NewSubzone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxStatus {
    Waiting,
    Working,
    Ready,
    Merged,
    RolledBack,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvolutionPatch {
    pub id: String,
    pub district_id: String,
    pub kind: EvolutionKind,
    pub title: String,
    pub source_uri: String,
    pub new_terms: Vec<GlossaryTerm>,
    pub new_stages: Vec<StageFile>,
    #[serde(default)]
    pub supersedes_term_ids: Vec<String>,
    pub status: InboxStatus,
    pub validation: ValidationReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistrictSnapshot {
    pub terms: Vec<GlossaryTerm>,
    pub stages: Vec<StageFile>,
}

pub struct EvolutionInbox {
    root: PathBuf,
}

impl EvolutionInbox {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn patch_path(&self, id: &str) -> Result<PathBuf, StorageError> {
        safe_join(&self.root, &format!("inbox/{id}.json"))
    }

    fn undo_path(&self, id: &str) -> Result<PathBuf, StorageError> {
        safe_join(&self.root, &format!("patches/{id}.undo.json"))
    }

    /// Validates an incoming draft patch against existing district terms & stages (12 deterministic gates)
    /// and stages it in `inbox/<id>.json`. Rejected patches are still saved with issues (never silently dropped).
    pub fn stage_patch(
        &self,
        mut patch: EvolutionPatch,
        existing_terms: &[GlossaryTerm],
        existing_stages: &[StageFile],
    ) -> Result<EvolutionPatch, StorageError> {
        let mut combined_terms = existing_terms.to_vec();
        combined_terms.extend(patch.new_terms.clone());
        let mut combined_stages = existing_stages.to_vec();
        combined_stages.extend(patch.new_stages.clone());

        let report = validate_curriculum(&combined_terms, &combined_stages, &[], None);
        patch.status = if report.passed { InboxStatus::Ready } else { InboxStatus::Rejected };
        patch.validation = report;

        let path = self.patch_path(&patch.id)?;
        let bytes = serde_json::to_vec_pretty(&patch)?;
        write_atomic(&path, &bytes)?;
        Ok(patch)
    }

    pub fn list(&self) -> Result<Vec<EvolutionPatch>, StorageError> {
        let dir = safe_join(&self.root, "inbox")?;
        if !dir.exists() {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("json")
                && let Ok(raw) = fs::read_to_string(&p)
                && let Ok(patch) = serde_json::from_str::<EvolutionPatch>(&raw)
            {
                out.push(patch);
            }
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    /// Atomically merges an approved `Ready` patch into `district_state_path` and persists
    /// an exact pre-merge snapshot for one-click Undo rollback.
    pub fn approve_and_merge(&self, patch_id: &str, district_state_path: &Path) -> Result<DistrictSnapshot, StorageError> {
        let p_path = self.patch_path(patch_id)?;
        let mut patch: EvolutionPatch = serde_json::from_str(&fs::read_to_string(&p_path)?)?;
        if patch.status != InboxStatus::Ready || !patch.validation.passed {
            return Err(StorageError::Invariant("僅允許合併通過 12 道門禁且狀態為 ready 的演進包".into()));
        }

        let pre_snapshot: DistrictSnapshot = if district_state_path.exists() {
            serde_json::from_str(&fs::read_to_string(district_state_path)?)?
        } else {
            DistrictSnapshot { terms: vec![], stages: vec![] }
        };

        // Persist exact Undo snapshot first
        let u_path = self.undo_path(patch_id)?;
        write_atomic(&u_path, &serde_json::to_vec_pretty(&pre_snapshot)?)?;

        // Build merged snapshot
        let mut merged = pre_snapshot;
        for t in &patch.new_terms {
            if !merged.terms.iter().any(|e| e.id == t.id) {
                merged.terms.push(t.clone());
            }
        }
        for s in &patch.new_stages {
            if !merged.stages.iter().any(|e| e.id == s.id) {
                merged.stages.push(s.clone());
            }
        }

        write_atomic(district_state_path, &serde_json::to_vec_pretty(&merged)?)?;
        patch.status = InboxStatus::Merged;
        write_atomic(&p_path, &serde_json::to_vec_pretty(&patch)?)?;
        Ok(merged)
    }

    /// One-click Undo: restores the exact pre-merge `DistrictSnapshot` bit-for-bit.
    pub fn undo_merge(&self, patch_id: &str, district_state_path: &Path) -> Result<DistrictSnapshot, StorageError> {
        let u_path = self.undo_path(patch_id)?;
        let pre: DistrictSnapshot = serde_json::from_str(&fs::read_to_string(&u_path)?)?;
        write_atomic(district_state_path, &serde_json::to_vec_pretty(&pre)?)?;

        let p_path = self.patch_path(patch_id)?;
        if p_path.exists() {
            let mut patch: EvolutionPatch = serde_json::from_str(&fs::read_to_string(&p_path)?)?;
            patch.status = InboxStatus::RolledBack;
            write_atomic(&p_path, &serde_json::to_vec_pretty(&patch)?)?;
        }
        Ok(pre)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dag::{StageTurn, TermKind};
    use tempfile::TempDir;

    #[test]
    fn stage_approve_and_exact_undo_roundtrip() {
        let dir = TempDir::new().unwrap();
        let inbox = EvolutionInbox::new(dir.path());
        let state_file = dir.path().join("district_state.json");

        let base_terms = vec![GlossaryTerm {
            id: "raycluster".into(),
            title: "RayCluster".into(),
            kind: TermKind::Axiom,
            surface_forms: vec!["RayCluster".into()],
            depends_on_terms: vec![],
            derived_from: vec![],
            introduced_in_stage: None,
            introduced_in_turn: None,
            plain_definition: "Ray 分散式叢集".into(),
        }];
        let base_snapshot = DistrictSnapshot { terms: base_terms.clone(), stages: vec![] };
        write_atomic(&state_file, &serde_json::to_vec_pretty(&base_snapshot).unwrap()).unwrap();

        let patch = EvolutionPatch {
            id: "patch_01".into(),
            district_id: "kuberay-campaign".into(),
            kind: EvolutionKind::FrontierExtension,
            title: "RayService 增量更新支線".into(),
            source_uri: "https://arxiv.org/abs/2601.00001".into(),
            new_terms: vec![GlossaryTerm {
                id: "incremental-upgrade".into(),
                title: "Incremental Upgrade".into(),
                kind: TermKind::Lemma,
                surface_forms: vec!["Incremental Upgrade".into()],
                depends_on_terms: vec!["raycluster".into()],
                derived_from: vec!["raycluster".into()],
                introduced_in_stage: Some("side-inc-01".into()),
                introduced_in_turn: Some(serde_json::json!("d1")),
                plain_definition: "逐批流量切換升級".into(),
            }],
            new_stages: vec![StageFile {
                id: "side-inc-01".into(),
                title: "增量零停機切換".into(),
                order: 99,
                is_side: true,
                prerequisites: vec!["raycluster".into()],
                dialogue: vec![StageTurn {
                    speaker: "mentor".into(),
                    text: "了解增量升級如何降低雙倍算力成本。".into(),
                    introduces: vec!["incremental-upgrade".into()],
                    monitor_code: None,
                    socratic: None,
                }],
                available_cards: vec![],
                quizzes: vec![],
                exit_competencies: vec![],
                diagram: None,
            }],
            supersedes_term_ids: vec![],
            status: InboxStatus::Waiting,
            validation: ValidationReport { passed: false, gates_checked: 0, issues: vec![] },
        };

        let staged = inbox.stage_patch(patch, &base_terms, &[]).unwrap();
        assert_eq!(staged.status, InboxStatus::Ready);
        assert!(staged.validation.passed);

        let merged = inbox.approve_and_merge("patch_01", &state_file).unwrap();
        assert_eq!(merged.terms.len(), 2);
        assert_eq!(merged.stages.len(), 1);

        let undone = inbox.undo_merge("patch_01", &state_file).unwrap();
        assert_eq!(undone, base_snapshot);
    }
}
