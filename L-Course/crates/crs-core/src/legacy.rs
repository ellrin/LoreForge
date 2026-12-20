//! LegacyPackToDistrictAdapter & Legacy Save Migrator.
//! Compiles existing KubeRay v2/v3 packs (`k8s-campaign`, `kuberay-campaign`, `_template`)
//! into walkable 3D Cyber Academy districts with zero modifications to original pack JSONs.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::dag::{GlossaryTerm, StageCardRef, StageFile, ValidationReport, infer_archetypes, validate_curriculum};
use crate::schema::{
    BuildingPowerState, BuildingPrefab, CompiledBuilding, CompiledDistrict, DistrictProgress,
    FiberLink, PlayerState,
};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyPackManifest {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub glossary_file: Option<String>,
    #[serde(default)]
    pub cards_file: Option<String>,
    #[serde(default)]
    pub stages: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LoadedLegacyPack {
    pub manifest: LegacyPackManifest,
    pub glossary: Vec<GlossaryTerm>,
    pub cards: Vec<StageCardRef>,
    pub stages: Vec<StageFile>,
}

fn parse_glossary_flexible(raw: &str) -> Result<Vec<GlossaryTerm>, String> {
    let v: Value = serde_json::from_str(raw).map_err(|e| format!("glossary JSON 解析失敗: {e}"))?;
    let arr = if let Some(a) = v.as_array() {
        a.clone()
    } else if let Some(a) = v.get("terms").and_then(Value::as_array) {
        a.clone()
    } else {
        return Ok(vec![]);
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Ok(t) = serde_json::from_value::<GlossaryTerm>(item) {
            out.push(t);
        }
    }
    Ok(out)
}

fn parse_cards_flexible(raw: &str) -> Vec<StageCardRef> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else { return vec![] };
    let arr = v
        .as_array()
        .cloned()
        .or_else(|| v.get("cards").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    arr.into_iter()
        .filter_map(|item| serde_json::from_value::<StageCardRef>(item).ok())
        .collect()
}

/// Loads a KubeRay v2/v3 pack directory from `packs/<pack_id>/`.
pub fn load_legacy_pack(pack_dir: &Path) -> Result<LoadedLegacyPack, String> {
    let manifest_raw = fs::read_to_string(pack_dir.join("pack.json"))
        .map_err(|e| format!("讀不到 pack.json: {e}"))?;
    let manifest: LegacyPackManifest =
        serde_json::from_str(&manifest_raw).map_err(|e| format!("pack.json 解析失敗: {e}"))?;

    let glossary = match &manifest.glossary_file {
        Some(f) => {
            let p = pack_dir.join(f);
            if p.exists() {
                parse_glossary_flexible(&fs::read_to_string(p).map_err(|e| e.to_string())?)?
            } else {
                vec![]
            }
        }
        None => vec![],
    };

    let cards = match &manifest.cards_file {
        Some(f) => {
            let p = pack_dir.join(f);
            fs::read_to_string(p).map(|s| parse_cards_flexible(&s)).unwrap_or_default()
        }
        None => vec![],
    };

    let mut stages = Vec::new();
    for (idx, rel) in manifest.stages.iter().enumerate() {
        let p = pack_dir.join(rel);
        if !p.exists() {
            continue;
        }
        let raw = fs::read_to_string(&p).map_err(|e| format!("讀不到 {rel}: {e}"))?;
        let mut sf: StageFile = serde_json::from_str(&raw).map_err(|e| format!("{rel} 解析失敗: {e}"))?;
        if sf.order == 0 {
            sf.order = idx + 1;
        }
        if rel.contains("side-") {
            sf.is_side = true;
        }
        stages.push(sf);
    }

    Ok(LoadedLegacyPack { manifest, glossary, cards, stages })
}

fn pick_prefab(stage: &StageFile) -> BuildingPrefab {
    let t = format!("{} {}", stage.id, stage.title).to_ascii_lowercase();
    if t.contains("service") || t.contains("dns") || t.contains("port") || t.contains("network") {
        BuildingPrefab::GatewayBridge
    } else if t.contains("pr") || t.contains("code") || t.contains("test") || t.contains("bug") || t.contains("yaml") {
        BuildingPrefab::CodeFoundry
    } else if t.contains("pod") || t.contains("docker") || t.contains("replica") || t.contains("resource") {
        BuildingPrefab::ComputeRack
    } else if t.contains("operator") || t.contains("architecture") || t.contains("control") {
        BuildingPrefab::ControlTower
    } else {
        BuildingPrefab::ResearchLab
    }
}

/// Deterministic zero-overlap 3D district compiler: guarantees >= 14m spacing between buildings.
pub fn compile_pack_to_district(
    pack: &LoadedLegacyPack,
    lit_buildings: &BTreeSet<String>,
    alert_terms: &BTreeSet<String>,
) -> CompiledDistrict {
    let mut buildings = Vec::with_capacity(pack.stages.len());
    let mut main_idx: usize = 0;
    let mut side_idx: usize = 0;

    for stage in &pack.stages {
        let (x, z) = if stage.is_side {
            let x = (side_idx as f64) * 18.0 + 12.0;
            let z = -22.0;
            side_idx += 1;
            (x, z)
        } else {
            // Two-row staggered boulevard: guaranteed spacing >= 16m
            let col = (main_idx / 2) as f64;
            let row = if main_idx % 2 == 0 { -9.0 } else { 9.0 };
            main_idx += 1;
            (col * 18.0, row)
        };

        let bldg_id = format!("bldg-{}", stage.id);
        let stage_alerts: Vec<String> = stage
            .quizzes
            .iter()
            .flat_map(|q| q.tests_concepts.iter())
            .filter(|c| alert_terms.contains(c.as_str()))
            .cloned()
            .collect();

        let power_state = if !stage_alerts.is_empty() {
            BuildingPowerState::Alert
        } else if lit_buildings.contains(&bldg_id) {
            BuildingPowerState::Lit
        } else {
            BuildingPowerState::Dim
        };

        buildings.push(CompiledBuilding {
            id: bldg_id,
            stage_id: stage.id.clone(),
            title: if stage.title.is_empty() { stage.id.clone() } else { stage.title.clone() },
            prefab: pick_prefab(stage),
            x,
            z,
            is_side: stage.is_side,
            power_state,
            prerequisites: stage.prerequisites.clone(),
            alert_terms: stage_alerts,
        });
    }

    // Connect sequential main-line buildings with fiber links
    let mut fiber_links = Vec::new();
    let main_bldgs: Vec<&CompiledBuilding> = buildings.iter().filter(|b| !b.is_side).collect();
    for pair in main_bldgs.windows(2) {
        fiber_links.push(FiberLink {
            from_building_id: pair[0].id.clone(),
            to_building_id: pair[1].id.clone(),
            lit: pair[0].power_state == BuildingPowerState::Lit,
        });
    }

    CompiledDistrict {
        district_id: pack.manifest.id.clone(),
        title: pack.manifest.title.clone(),
        subtitle: pack.manifest.subtitle.clone(),
        archetypes: infer_archetypes(&pack.manifest.id),
        term_count: pack.glossary.len(),
        stage_count: pack.stages.len(),
        buildings,
        fiber_links,
    }
}

pub fn validate_legacy_pack_dir(pack_dir: &Path) -> Result<(CompiledDistrict, ValidationReport), String> {
    let pack = load_legacy_pack(pack_dir)?;
    let district = compile_pack_to_district(&pack, &BTreeSet::new(), &BTreeSet::new());
    let report = validate_curriculum(&pack.glossary, &pack.stages, &pack.cards, Some(&district));
    Ok((district, report))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacySaveFile {
    #[serde(default)]
    xp: u64,
    #[serde(default)]
    completed_stages: Vec<String>,
    #[serde(default)]
    completed_quizzes: Vec<String>,
    #[serde(default)]
    wrong_quizzes: Vec<String>,
}

/// Lossless migration from `learn-studio/.saves/<packId>.json` into L-Course `PlayerState`.
/// Safely ignores unknown v1 fields (`combo`, `completedEvents`, etc.).
pub fn migrate_legacy_save(state: &mut PlayerState, pack_id: &str, raw_json: &str) -> Result<(), String> {
    let legacy: LegacySaveFile = serde_json::from_str(raw_json).map_err(|e| format!("舊存檔解析失敗: {e}"))?;
    state.xp = state.xp.saturating_add(legacy.xp);
    let dp: &mut DistrictProgress = state.district_progress.entry(pack_id.to_string()).or_default();
    for st in legacy.completed_stages {
        if !dp.completed_stages.contains(&st) {
            dp.completed_stages.push(st.clone());
        }
        let bid = format!("bldg-{st}");
        if !dp.lit_buildings.contains(&bid) {
            dp.lit_buildings.push(bid);
        }
    }
    for q in legacy.completed_quizzes {
        if !dp.completed_quizzes.contains(&q) {
            dp.completed_quizzes.push(q);
        }
    }
    for w in legacy.wrong_quizzes {
        if !dp.wrong_quizzes.contains(&w) {
            dp.wrong_quizzes.push(w);
        }
    }
    state.revision = state.revision.saturating_add(1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_legacy_save_safely_ignoring_v1_fields() {
        let mut s = PlayerState::starter("ellrin");
        let raw = r#"{
            "xp": 450,
            "combo": 9,
            "completedEvents": ["evt-1"],
            "completedStages": ["k8s-01", "k8s-02"],
            "completedQuizzes": ["q1"],
            "wrongQuizzes": ["q2"]
        }"#;
        migrate_legacy_save(&mut s, "k8s-campaign", raw).unwrap();
        assert_eq!(s.xp, 450);
        let dp = &s.district_progress["k8s-campaign"];
        assert_eq!(dp.completed_stages.len(), 2);
        assert_eq!(dp.lit_buildings, vec!["bldg-k8s-01", "bldg-k8s-02"]);
        assert_eq!(dp.wrong_quizzes, vec!["q2"]);
    }
}
