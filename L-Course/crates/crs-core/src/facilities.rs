//! Shared campus facilities, course coverage, and data center missions.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FacilityStatus {
    Active,
    Planned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NpcRole {
    Master,
    Senior,
    Junior,
    Peer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacilityNpc {
    pub id: String,
    pub name: String,
    pub title: String,
    pub role: NpcRole,
    /// Course IDs for which this resident can provide instruction.
    pub disciplines: Vec<String>,
    pub default_bay_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampusFacility {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub template_id: String,
    pub tags: Vec<String>,
    pub status: FacilityStatus,
    pub phase: u8,
    pub grid_width: u32,
    pub grid_depth: u32,
    pub resident_npcs: Vec<FacilityNpc>,
}

/// Canonical facility tag normalizer shared between backend Rust and frontend TypeScript.
pub fn normalize_facility_tag(raw: &str) -> &str {
    match raw.trim() {
        "compute" => "compute-cluster",
        "gpu-cluster" => "gpu-training",
        "latex" => "latex-math",
        "theory" => "theory-seminar",
        "math" | "algorithm" => "algorithm-board",
        "robotics" => "robotics-brain",
        "actuators" => "robotics-motor",
        "mechanics" => "robotics-joint",
        "materials" => "materials-mechanics",
        "fluid" => "fluid-mechanics",
        "language" => "language-immersion",
        "roleplay" => "dialogue-street",
        "child-dev" | "cognitive" => "child-dev-cognition",
        "psychology" => "psychology-individual",
        "social" => "psychology-social",
        "debate" => "cyberpunk-ethics",
        "review" => "review-desk",
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacilityMatchRequest {
    pub course_id: String,
    pub course_title: String,
    pub required_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReusedFacilityHit {
    pub facility_id: String,
    pub facility_title: String,
    pub matched_tags: Vec<String>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NpcGapNotice {
    pub facility_id: String,
    pub facility_title: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacilityMatchReport {
    pub course_id: String,
    pub reused_facilities: Vec<ReusedFacilityHit>,
    pub missing_tags: Vec<String>,
    pub npc_gaps: Vec<NpcGapNotice>,
    pub requires_new_building: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataCenterMissionEntry {
    pub stage_id: String,
    pub pack_id: String,
    pub bay_id: String,
    pub order: u32,
    pub is_side: bool,
    pub title: String,
    pub chapter_ref: String,
    pub summary: String,
    pub reward_xp: u32,
    pub prerequisites: Vec<String>,
    pub concepts: Vec<String>,
    pub master_id: String,
    pub master_name: String,
}

const K8S: &str = "k8s-campaign";
const KUBERAY: &str = "kuberay-campaign";
const KELSEY: (&str, &str) = ("master-kelsey", "Kelsey Hightower");
const BRENDAN: (&str, &str) = ("master-brendan", "Brendan Burns");
const ION: (&str, &str) = ("master-ion", "Ion Stoica");
const TEDRAKE: (&str, &str) = ("master-tedrake", "Russ Tedrake");

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|&value| value.to_owned()).collect()
}

fn npc(
    (id, name): (&str, &str),
    title: &str,
    role: NpcRole,
    disciplines: &[&str],
    default_bay_id: Option<&str>,
) -> FacilityNpc {
    FacilityNpc {
        id: id.into(),
        name: name.into(),
        title: title.into(),
        role,
        disciplines: strings(disciplines),
        default_bay_id: default_bay_id.map(str::to_owned),
    }
}

pub fn default_campus_facilities() -> Vec<CampusFacility> {
    use FacilityStatus::{Active, Planned};
    use NpcRole::{Junior, Master, Senior};

    vec![
        CampusFacility {
            id: "home-base".into(),
            title: "主角的家".into(),
            summary: "整理實戰手冊、切換職業服裝、檢視思維閣與 L-Chron 學習排程。".into(),
            template_id: "home-base".into(),
            tags: strings(&["home", "wardrobe", "review-desk", "progress-hub"]),
            status: Active,
            phase: 1,
            grid_width: 10,
            grid_depth: 8,
            resident_npcs: vec![],
        },
        CampusFacility {
            id: "supercompute-datacenter".into(),
            title: "超級運算機房".into(),
            summary: "挑高明亮大型運算中心，容納 K8s、KubeRay、LLM 與 RL 訓練叢集子單元，多名工程師與領域大師常駐。".into(),
            template_id: "compute-lab".into(),
            tags: strings(&["compute-cluster", "k8s", "kuberay", "gpu-training", "llm-infra", "rl-training"]),
            status: Active,
            phase: 1,
            grid_width: 20,
            grid_depth: 16,
            resident_npcs: vec![
                npc(KELSEY, "Kubernetes 控制平面與宣告架構大師", Master, &[K8S], Some("bay-a-control")),
                npc(BRENDAN, "容器調度、自癒與分散式架構大師", Master, &[K8S], Some("bay-b-pods")),
                npc(ION, "KubeRay 與分散式 AI 算力架構大師", Master, &[KUBERAY, "ai-cluster-infra"], Some("bay-e-kuberay")),
                npc(("senior-kai", "阿凱"), "資深維運工程師", Senior, &[K8S], Some("bay-d-network")),
                npc(("junior-an", "小安"), "菜鳥工程師（故障任務觸發）", Junior, &[K8S, KUBERAY], Some("bay-a-control")),
            ],
        },
        CampusFacility {
            id: "digital-lecture-hall".into(),
            title: "數位講堂".into(),
            summary: "互動式巨型投影白板教室，支援 LaTeX 數學逐步推導與 Input → 元件 → Output 資料流故障實驗。".into(),
            template_id: "lecture-hall".into(),
            tags: strings(&["algorithm-board", "latex-math", "flow-diagram", "theory-seminar", "control-theory"]),
            status: Active,
            phase: 1,
            grid_width: 16,
            grid_depth: 12,
            resident_npcs: vec![
                npc(("master-karpathy", "Andrej Karpathy"), "深度學習與大型語言模型主講人", Master, &["llm-architecture", "llm-systems"], None),
                npc(TEDRAKE, "控制理論與動力學數學教授", Master, &["robotics-control"], None),
            ],
        },
        CampusFacility {
            id: "robotics-foundry".into(),
            title: "機器人全端工廠".into(),
            summary: "涵蓋大腦中控（RL/JAX/世界模型/模糊控制）、心臟馬達能量物理、關節承重結構與材料/流體力學場地。".into(),
            template_id: "engineering-lab".into(),
            tags: strings(&["robotics-brain", "robotics-motor", "robotics-joint", "robotics-locomotion", "materials-mechanics", "fluid-mechanics", "fuzzy-control"]),
            status: Active,
            phase: 2,
            grid_width: 24,
            grid_depth: 18,
            resident_npcs: vec![
                npc(TEDRAKE, "控制與剛體動力學大師", Master, &["robotics-control"], None),
                npc(("master-hutter", "Marco Hutter"), "足式機器人與 Sim-to-Real 大師", Master, &["robotics-control"], None),
            ],
        },
        CampusFacility {
            id: "language-quarter".into(),
            title: "語言情境街區".into(),
            summary: "日語教室桌椅＋車站、咖啡廳、研究室開放式對話街道，透過真實情境習得日文。".into(),
            template_id: "immersion-street".into(),
            tags: strings(&["language-immersion", "japanese", "dialogue-street"]),
            status: Planned,
            phase: 3,
            grid_width: 20,
            grid_depth: 20,
            resident_npcs: vec![
                npc(("master-sato", "佐藤先生"), "日語語用與情境指導教師", Master, &["japanese-immersion"], None),
            ],
        },
        CampusFacility {
            id: "mind-dev-lab".into(),
            title: "心智發展與心理實驗室".into(),
            summary: "兒童發展六大面向（粗大／精細動作、語言表達／理解、認知、情緒）觀察室與個體／社會心理學實驗室。".into(),
            template_id: "observation-lab".into(),
            tags: strings(&["child-dev-motor", "child-dev-language", "child-dev-cognition", "child-dev-emotion", "psychology-individual", "psychology-social"]),
            status: Planned,
            phase: 3,
            grid_width: 18,
            grid_depth: 14,
            resident_npcs: vec![
                npc(("master-piaget", "Jean Piaget"), "兒童認知發展階段大師", Master, &["child-development"], None),
                npc(("master-vygotsky", "Lev Vygotsky"), "語言發展與鷹架學習理論大師", Master, &["child-development", "psychology-core"], None),
                npc(("master-kahneman", "Daniel Kahneman"), "認知心理學與決策研究大師", Master, &["psychology-core"], None),
            ],
        },
        CampusFacility {
            id: "philosophy-salon".into(),
            title: "後人類哲學沙龍".into(),
            summary: "存在主義、後人類主義與賽博格倫理圓桌辯論廳，原生串聯 L-Council 多角度論證。".into(),
            template_id: "seminar-salon".into(),
            tags: strings(&["philosophy", "posthumanism", "existentialism", "cyberpunk-ethics"]),
            status: Planned,
            phase: 3,
            grid_width: 16,
            grid_depth: 14,
            resident_npcs: vec![
                npc(("master-sartre", "Jean-Paul Sartre"), "存在主義哲學家", Master, &["posthuman-philosophy"], None),
                npc(("master-haraway", "Donna Haraway"), "後人類與賽博格理論學者", Master, &["posthuman-philosophy"], None),
            ],
        },
    ]
}

/// Planned facilities also cover their tags. Staffing is assessed separately for each course.
pub fn match_facilities_for_tags(
    req: &FacilityMatchRequest,
    facilities: &[CampusFacility],
) -> FacilityMatchReport {
    let mut covered = HashSet::<&str>::new();
    let mut reused_facilities = Vec::new();
    let mut npc_gaps = Vec::new();

    for facility in facilities {
        let facility_canon: HashSet<&str> = facility
            .tags
            .iter()
            .map(|t| normalize_facility_tag(t))
            .collect();
        let matched_tags: Vec<_> = req
            .required_tags
            .iter()
            .filter(|tag| facility_canon.contains(normalize_facility_tag(tag)))
            .cloned()
            .collect();
        if matched_tags.is_empty() {
            continue;
        }

        covered.extend(facility_canon);
        reused_facilities.push(ReusedFacilityHit {
            facility_id: facility.id.clone(),
            facility_title: facility.title.clone(),
            matched_tags,
            active: facility.status == FacilityStatus::Active,
        });

        if facility.id != "home-base"
            && !facility
                .resident_npcs
                .iter()
                .any(|npc| npc.disciplines.contains(&req.course_id))
        {
            npc_gaps.push(NpcGapNotice {
                facility_id: facility.id.clone(),
                facility_title: facility.title.clone(),
                reason: format!(
                    "建議在「{}」為「{}」指派專長相符的 NPC。",
                    facility.title, req.course_title
                ),
            });
        }
    }

    let missing_tags: Vec<_> = req
        .required_tags
        .iter()
        .filter(|tag| !covered.contains(normalize_facility_tag(tag)))
        .cloned()
        .collect();
    FacilityMatchReport {
        course_id: req.course_id.clone(),
        reused_facilities,
        requires_new_building: !missing_tags.is_empty(),
        missing_tags,
        npc_gaps,
    }
}

// Read just the mission fields. Dialogue and quiz payloads can vary between packs.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MissionStage {
    id: String,
    order: u32,
    #[serde(default)]
    is_side: bool,
    title: String,
    #[serde(default)]
    chapter_ref: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    reward_xp: u32,
    #[serde(default)]
    prerequisites: Vec<String>,
    #[serde(default)]
    exit_competencies: Vec<MissionCompetency>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MissionCompetency {
    #[serde(default)]
    requires_terms: Vec<String>,
}

impl MissionStage {
    fn into_entry(self, pack_id: &str) -> Option<DataCenterMissionEntry> {
        // Docker side missions share order numbers with the first two main missions.
        let (bay_id, (master_id, master_name)) = match (pack_id, self.is_side, self.order) {
            (KUBERAY, _, _) => ("bay-e-kuberay", ION),
            (K8S, true, _) | (K8S, _, 4..=5) => ("bay-b-pods", BRENDAN),
            (K8S, _, 1..=3) => ("bay-a-control", KELSEY),
            (K8S, _, 6..=9) => ("bay-c-deploy", BRENDAN),
            (K8S, _, 10..=12) => ("bay-d-network", KELSEY),
            _ => return None,
        };

        let mut concepts = Vec::new();
        for term in self
            .exit_competencies
            .into_iter()
            .flat_map(|c| c.requires_terms)
        {
            if !concepts.contains(&term) {
                concepts.push(term);
            }
        }

        Some(DataCenterMissionEntry {
            stage_id: self.id,
            pack_id: pack_id.into(),
            bay_id: bay_id.into(),
            order: self.order,
            is_side: self.is_side,
            title: self.title,
            chapter_ref: self.chapter_ref,
            summary: self.summary,
            reward_xp: self.reward_xp,
            prerequisites: self.prerequisites,
            concepts,
            master_id: master_id.into(),
            master_name: master_name.into(),
        })
    }
}

/// Load each campaign independently, skipping unreadable, malformed, or unmapped stages.
pub fn load_datacenter_missions_from_packs(packs_dir: &Path) -> Vec<DataCenterMissionEntry> {
    let mut missions = Vec::new();
    for pack_id in [K8S, KUBERAY] {
        let Ok(files) = fs::read_dir(packs_dir.join(pack_id).join("stages")) else {
            continue;
        };
        let start = missions.len();
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "json")
                && let Ok(bytes) = fs::read(path)
                && let Ok(stage) = serde_json::from_slice::<MissionStage>(&bytes)
                && let Some(entry) = stage.into_entry(pack_id)
            {
                missions.push(entry);
            }
        }
        missions[start..].sort_by(|a, b| (a.order, &a.stage_id).cmp(&(b.order, &b.stage_id)));
    }
    missions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robotics_reuses_three_facilities_in_registry_order() {
        let req = FacilityMatchRequest {
            course_id: "robotics-control".into(),
            course_title: "機器人控制".into(),
            required_tags: strings(&[
                "robotics-motor",
                "rl-training",
                "control-theory",
                "robotics-brain",
            ]),
        };
        let report = match_facilities_for_tags(&req, &default_campus_facilities());
        let ids: Vec<_> = report
            .reused_facilities
            .iter()
            .map(|hit| hit.facility_id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                "supercompute-datacenter",
                "digital-lecture-hall",
                "robotics-foundry"
            ]
        );
        assert!(report.reused_facilities.iter().all(|hit| hit.active));
        assert_eq!(
            report.reused_facilities[2].matched_tags,
            ["robotics-motor", "robotics-brain"]
        );
        assert!(report.missing_tags.is_empty());
        assert!(!report.requires_new_building);
    }

    #[test]
    fn staffing_is_course_specific_and_independent_of_building_coverage() {
        let facilities = default_campus_facilities();
        let mut req = FacilityMatchRequest {
            course_id: "llm-systems".into(),
            course_title: "大型語言模型系統".into(),
            required_tags: strings(&["home", "llm-infra", "gpu-training", "algorithm-board"]),
        };
        let report = match_facilities_for_tags(&req, &facilities);
        assert!(!report.requires_new_building);
        assert_eq!(report.npc_gaps.len(), 1);
        let gap = &report.npc_gaps[0];
        assert_eq!(gap.facility_id, "supercompute-datacenter");
        assert!(gap.reason.contains(&req.course_title));
        assert!(gap.reason.contains(&gap.facility_title));

        req.required_tags.push("quantum-optics".into());
        let expanded = match_facilities_for_tags(&req, &facilities);
        assert_eq!(expanded.missing_tags, ["quantum-optics"]);
        assert!(expanded.requires_new_building);
        assert_eq!(expanded.npc_gaps, report.npc_gaps);
    }

    #[test]
    fn canonical_tag_aliases_match_between_frontend_and_backend() {
        let req = FacilityMatchRequest {
            course_id: "llm-copy-01".into(),
            course_title: "LLM 複製實例".into(),
            required_tags: strings(&["compute", "gpu-cluster", "latex", "theory", "actuators"]),
        };
        let report = match_facilities_for_tags(&req, &default_campus_facilities());
        assert!(!report.requires_new_building);
        assert!(report.missing_tags.is_empty());
        assert_eq!(report.reused_facilities.len(), 3);
    }

    #[test]
    fn planned_facilities_cover_tags_and_can_need_a_specialist() {
        let req = FacilityMatchRequest {
            course_id: "new-course".into(),
            course_title: "新課程".into(),
            required_tags: strings(&["cyberpunk-ethics", "child-dev-language"]),
        };
        let report = match_facilities_for_tags(&req, &default_campus_facilities());
        assert_eq!(report.reused_facilities.len(), 2);
        assert!(report.reused_facilities.iter().all(|hit| !hit.active));
        assert_eq!(report.npc_gaps.len(), 2);
        assert!(!report.requires_new_building);
    }

    #[test]
    fn real_missions_are_sorted_and_assigned_to_all_five_bays() {
        let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let missions = load_datacenter_missions_from_packs(&packs);
        assert_eq!(missions.len(), 24);
        let (k8s, kuberay) = missions.split_at(14);
        assert!(k8s.iter().all(|m| m.pack_id == K8S));
        assert_eq!(kuberay.len(), 10);
        assert!(kuberay.iter().all(|m| m.pack_id == KUBERAY));
        for pack in [k8s, kuberay] {
            assert!(pack.is_sorted_by(|a, b| (a.order, &a.stage_id) < (b.order, &b.stage_id)));
        }

        let mut counts = std::collections::BTreeMap::new();
        for m in &missions {
            *counts
                .entry((
                    m.bay_id.as_str(),
                    m.master_id.as_str(),
                    m.master_name.as_str(),
                ))
                .or_insert(0) += 1;
            assert!(!m.concepts.is_empty());
            assert_eq!(
                m.concepts.iter().collect::<HashSet<_>>().len(),
                m.concepts.len()
            );
        }
        assert_eq!(
            counts,
            std::collections::BTreeMap::from([
                (("bay-a-control", "master-kelsey", "Kelsey Hightower"), 3),
                (("bay-b-pods", "master-brendan", "Brendan Burns"), 4),
                (("bay-c-deploy", "master-brendan", "Brendan Burns"), 4),
                (("bay-d-network", "master-kelsey", "Kelsey Hightower"), 3),
                (("bay-e-kuberay", "master-ion", "Ion Stoica"), 10),
            ])
        );
        let side = &k8s[1];
        assert!(side.is_side);
        assert_eq!(side.stage_id, "k8s-side-docker-isolation");
        assert_eq!(side.bay_id, "bay-b-pods");
        assert_eq!(
            side.concepts,
            [
                "docker",
                "virtual-machine",
                "linux-namespaces",
                "linux-cgroups",
                "container-vs-vm",
                "port-mapping-flag",
                "volume-mount-flag"
            ]
        );
        assert_eq!(
            kuberay[1].prerequisites,
            [
                "def_kuberay_operator",
                "def_crd",
                "lemma_operator_extensibility"
            ]
        );
    }

    #[test]
    fn incomplete_install_skips_missing_packs_and_bad_files() {
        let packs = tempfile::tempdir().unwrap();
        let stages = packs.path().join(KUBERAY).join("stages");
        fs::create_dir_all(&stages).unwrap();
        let stage = r#"{"id":"one","order":1,"title":"First"}"#;
        fs::write(stages.join("one.json"), stage).unwrap();
        fs::write(stages.join("backup.txt"), stage).unwrap();
        fs::write(stages.join("broken.json"), "{").unwrap();
        let missions = load_datacenter_missions_from_packs(packs.path());
        assert_eq!(missions.len(), 1);
        assert_eq!(missions[0].stage_id, "one");
        assert_eq!(missions[0].bay_id, "bay-e-kuberay");
    }
}
