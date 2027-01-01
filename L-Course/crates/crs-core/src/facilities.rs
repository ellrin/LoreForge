//! Shared campus facilities, course coverage, and data center missions.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::schema::{
    BuildingFacing, BuildingMassing, BuildingVisualDiff, CampusBuildingSpec, CampusCollege,
    CampusMap, ClassroomTemplateId, CoursePlanResponse, CourseStepSpec, RoadEdge, RoadGraph,
    RoadNode, RoadOrientation,
};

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
const TOWER: (&str, &str) = ("master-tower", "塔台教授");
const CAPSULE: (&str, &str) = ("master-capsule", "艙位教授");
const FLUX: (&str, &str) = ("master-flux", "流光教授");
const ORBIT: (&str, &str) = ("master-orbit", "軌跡教授");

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
                npc(TOWER, "Kubernetes 控制平面與宣告架構大師", Master, &[K8S], Some("bay-a-control")),
                npc(CAPSULE, "容器調度、自癒與分散式架構大師", Master, &[K8S], Some("bay-b-pods")),
                npc(FLUX, "KubeRay 與分散式 AI 算力架構大師", Master, &[KUBERAY, "ai-cluster-infra"], Some("bay-e-kuberay")),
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
                npc(("master-gradient", "梯度教授"), "深度學習與大型語言模型主講人", Master, &["llm-architecture", "llm-systems"], None),
                npc(ORBIT, "控制理論與動力學數學教授", Master, &["robotics-control"], None),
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
                npc(ORBIT, "控制與剛體動力學大師", Master, &["robotics-control"], None),
                npc(("master-gait", "步態教授"), "足式機器人與 Sim-to-Real 大師", Master, &["robotics-control"], None),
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
                npc(("master-blocks", "積木教授"), "兒童認知發展階段大師", Master, &["child-development"], None),
                npc(("master-scaffold", "鷹架教授"), "語言發展與鷹架學習理論大師", Master, &["child-development", "psychology-core"], None),
                npc(("master-bias", "直覺教授"), "認知心理學與決策研究大師", Master, &["psychology-core"], None),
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
                npc(("master-choice", "抉擇教授"), "存在主義哲學家", Master, &["posthuman-philosophy"], None),
                npc(("master-cyborg", "義體教授"), "後人類與賽博格理論學者", Master, &["posthuman-philosophy"], None),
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
            (KUBERAY, _, _) => ("bay-e-kuberay", FLUX),
            (K8S, true, _) | (K8S, _, 4..=5) => ("bay-b-pods", CAPSULE),
            (K8S, _, 1..=3) => ("bay-a-control", TOWER),
            (K8S, _, 6..=9) => ("bay-c-deploy", CAPSULE),
            (K8S, _, 10..=12) => ("bay-d-network", TOWER),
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

/// Legacy facility ID compatibility mapping (preserves old 7-hall IDs without breaking saves).
pub fn canonical_facility_id(raw: &str) -> &str {
    match raw.trim() {
        "language-quarter" => "dept-lang",
        "mind-dev-lab" => "dept-psy",
        "philosophy-salon" => "dept-phil",
        "datacenter" => "supercompute-datacenter",
        "lecture" => "digital-lecture-hall",
        "robotics" => "robotics-foundry",
        "homebase" => "home-base",
        other => other,
    }
}

pub const CAMPUS_GRID_COLS: u8 = 6;
pub const CAMPUS_GRID_ROWS: u8 = 4;
pub const CAMPUS_BLOCK_SPACING_M: f32 = 28.0;

/// Build the frozen 7x5 intersection / 58-segment RoadGraph bounding the 6x4 campus grid.
pub fn default_campus_road_graph(buildings: &[CampusBuildingSpec]) -> RoadGraph {
    let cols = CAMPUS_GRID_COLS;
    let rows = CAMPUS_GRID_ROWS;
    let spacing = CAMPUS_BLOCK_SPACING_M;
    let mut nodes = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
    for iz in 0..=rows {
        for ix in 0..=cols {
            let x = (ix as f32 - cols as f32 / 2.0) * spacing;
            let z = (iz as f32 - rows as f32 / 2.0) * spacing;
            nodes.push(RoadNode {
                id: format!("n-{ix}-{iz}"),
                ix,
                iz,
                x,
                z,
                is_perimeter: ix == 0 || ix == cols || iz == 0 || iz == rows,
            });
        }
    }

    let mut edge_buildings: HashMap<String, Vec<String>> = HashMap::new();
    for b in buildings {
        edge_buildings
            .entry(b.road_edge_id.clone())
            .or_default()
            .push(b.id.clone());
    }

    let mut edges = Vec::with_capacity(58);
    // 5 rows * 6 cols = 30 horizontal edges
    for iz in 0..=rows {
        for ix in 0..cols {
            let id = format!("e-h-{ix}-{iz}");
            edges.push(RoadEdge {
                building_ids: edge_buildings.remove(&id).unwrap_or_default(),
                id,
                from_node_id: format!("n-{ix}-{iz}"),
                to_node_id: format!("n-{}-{iz}", ix + 1),
                orientation: RoadOrientation::Horizontal,
                length_m: spacing,
            });
        }
    }
    // 7 cols * 4 rows = 28 vertical edges
    for ix in 0..=cols {
        for iz in 0..rows {
            let id = format!("e-v-{ix}-{iz}");
            edges.push(RoadEdge {
                building_ids: edge_buildings.remove(&id).unwrap_or_default(),
                id,
                from_node_id: format!("n-{ix}-{iz}"),
                to_node_id: format!("n-{ix}-{}", iz + 1),
                orientation: RoadOrientation::Vertical,
                length_m: spacing,
            });
        }
    }

    RoadGraph {
        schema: "lore.course.road-graph/1".into(),
        cols,
        rows,
        block_spacing_m: spacing,
        nodes,
        edges,
        active_course_edge_ids: Vec::new(),
        next_step_edge_ids: Vec::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn building(
    id: &str,
    legacy_alias: Option<&str>,
    code: &str,
    title: &str,
    short_title: &str,
    college: CampusCollege,
    grid_col: u8,
    grid_row: u8,
    footprint: [f32; 2],
    height: f32,
    floors: u8,
    massing: BuildingMassing,
    template_id: ClassroomTemplateId,
    tags: &[&str],
    visual_diff: BuildingVisualDiff,
) -> CampusBuildingSpec {
    let cx = (grid_col as f32 - 2.5) * CAMPUS_BLOCK_SPACING_M;
    let cz = (grid_row as f32 - 1.5) * CAMPUS_BLOCK_SPACING_M;
    let road_z = ((grid_row + 1) as f32 - 2.0) * CAMPUS_BLOCK_SPACING_M;
    let door_world = [cx, cz + footprint[1] / 2.0 + 0.1];
    let road_approach_world = [cx, road_z];
    let road_edge_id = format!("e-h-{grid_col}-{}", grid_row + 1);
    CampusBuildingSpec {
        id: id.into(),
        legacy_alias: legacy_alias.map(str::to_owned),
        code: code.into(),
        title: title.into(),
        short_title: short_title.into(),
        college,
        grid_col,
        grid_row,
        world_center: [cx, cz],
        footprint,
        height,
        floors,
        massing,
        facing: BuildingFacing::South,
        door_world,
        road_approach_world,
        road_edge_id,
        template_id,
        tags: strings(tags),
        visual_diff,
    }
}

fn diff(
    color_temp_k: u32,
    accent_hex: &str,
    window_view: &str,
    wall_chart: &str,
    centerpiece_prop: &str,
    npc_role_label: &str,
) -> BuildingVisualDiff {
    BuildingVisualDiff {
        color_temp_k,
        accent_hex: accent_hex.into(),
        window_view: window_view.into(),
        wall_chart: wall_chart.into(),
        centerpiece_prop: centerpiece_prop.into(),
        npc_role_label: npc_role_label.into(),
    }
}

/// Frozen 24-building NTU-mapped 6x4 checkerboard CampusMap (28m block spacing, 58 road segments).
pub fn default_campus_map() -> CampusMap {
    use BuildingMassing::{Courtyard, Slab, Tower, Workshop};
    use CampusCollege::{
        BioMedAgri, Eecs, Engineering, Humanities, Interdisciplinary, Science, Shared,
        SocialScience,
    };
    use ClassroomTemplateId::{
        ComputeLab, EngineeringLab, GenericSeminar, HomeBase, ImmersionStreet, LectureHall,
        ObservationLab, SeminarSalon,
    };

    let buildings = vec![
        // Row 0 (z = -42): North Academic Ridge — Engineering & Natural Sciences
        building("dept-ce", None, "CE", "土木館", "土木館", Engineering, 0, 0, [7.4, 5.6], 5.2, 2, Workshop, EngineeringLab,
            &["civil-engineering", "structural-mechanics", "geotechnical"],
            diff(4600, "#D97706", "bridge-truss-yard", "truss-stress-diagram", "suspension-bridge-rig", "結構工程教授與實驗助教")),
        building("dept-me", None, "ME", "機械館", "機械館", Engineering, 1, 0, [7.6, 5.8], 5.4, 2, Workshop, EngineeringLab,
            &["mechanical-engineering", "thermodynamics", "cad-cam"],
            diff(3800, "#F59E0B", "foundry-courtyard", "gear-kinematics-cutaway", "articulated-robot-arm", "機械設計教授與實作學生")),
        building("dept-che", None, "ChE", "化工館", "化工館", Engineering, 2, 0, [7.2, 5.6], 6.4, 3, Slab, ObservationLab,
            &["chemical-engineering", "process-control", "transport-phenomena"],
            diff(5200, "#14B8A6", "piping-terrace", "distillation-flowsheet", "glass-reactor-column", "製程工程教授與化驗員")),
        building("dept-mse", None, "MSE", "材料館", "材料館", Engineering, 3, 0, [7.2, 5.6], 6.2, 3, Slab, ObservationLab,
            &["materials-science", "metallurgy", "crystallography"],
            diff(5400, "#06B6D4", "clean-plaza", "phase-diagram-wall", "crystal-lattice-model", "材料科學教授與微結構分析師")),
        building("dept-phys", None, "PHY", "物理館", "物理館", Science, 4, 0, [7.0, 5.8], 7.4, 3, Tower, ObservationLab,
            &["physics", "earth-science", "quantum-mechanics", "electromagnetism"],
            diff(5600, "#60A5FA", "observatory-sky", "maxwell-feynman-wall", "optical-interferometer", "理論與實驗物理教授")),
        building("dept-chem", None, "CHM", "化學館", "化學館", Science, 5, 0, [7.2, 5.6], 6.4, 3, Slab, ObservationLab,
            &["chemistry", "organic-synthesis", "spectroscopy"],
            diff(5800, "#2DD4BF", "botanical-east", "periodic-orbital-chart", "molecular-hood-bench", "化學教授與光譜研究員")),

        // Row 1 (z = -14): Core Spine & EECS — directly north of central boulevard z = 0
        building("dept-math", None, "MTH", "數學館", "數學館", Science, 0, 1, [7.4, 5.6], 6.2, 3, Courtyard, LectureHall,
            &["pure-math", "linear-algebra", "probability", "calculus"],
            diff(5000, "#818CF8", "bamboo-courtyard", "riemann-surface-formulas", "minimal-surface-sculpture", "數學教授與研討研究生")),
        building("dept-photonics-semi", None, "OE", "光電與半導體館", "光電半導體", Eecs, 1, 1, [7.2, 5.8], 7.6, 3, Tower, ComputeLab,
            &["photonics", "semiconductor", "ic-design", "wafer-physics"],
            diff(6200, "#38BDF8", "cleanroom-atrium", "wafer-lithography-map", "silicon-wafer-probe", "半導體製程教授與晶片設計生")),
        building("supercompute-datacenter", None, "01", "超級運算機房", "運算機房", Shared, 2, 1, [7.8, 5.8], 5.2, 2, Workshop, ComputeLab,
            &["compute-cluster", "k8s", "kuberay", "gpu-training", "llm-infra", "rl-training"],
            diff(6500, "#58D9F5", "cooling-louvers", "cluster-topology-wall", "dual-rack-gpu-spine", "塔台教授、流光教授與維運工程師")),
        building("digital-lecture-hall", None, "02", "綜合講堂", "綜合講堂", Shared, 3, 1, [8.0, 5.8], 5.6, 2, Courtyard, LectureHall,
            &["algorithm-board", "latex-math", "flow-diagram", "theory-seminar", "control-theory"],
            diff(4200, "#A6C9FF", "palm-boulevard", "chalkboard-derivation-wall", "tiered-lecture-podium", "梯度教授、軌跡教授與聽課學生")),
        building("robotics-foundry", None, "03", "Physical AI 館", "Physical AI", Interdisciplinary, 4, 1, [7.8, 5.8], 5.4, 2, Workshop, EngineeringLab,
            &["robotics-brain", "robotics-motor", "robotics-joint", "robotics-locomotion", "materials-mechanics", "fluid-mechanics", "fuzzy-control"],
            diff(3900, "#EDAE5D", "gantry-skyline", "sim2real-kinematics-wall", "quadruped-test-gantry", "軌跡教授、步態教授與機電工程師")),
        building("dept-csie", None, "CSIE", "資工館", "資工館", Eecs, 5, 1, [7.4, 5.8], 8.2, 4, Tower, ComputeLab,
            &["csie", "distributed-systems", "systems-programming", "k8s", "kuberay", "ai-systems"],
            diff(6400, "#A3FF12", "glass-skybridge", "distributed-dag-topology", "dual-terminal-cluster-wall", "系統架構教授與資工專題生")),

        // Row 2 (z = +14): Central Commons, EECS & Bio-Med-Agri
        building("dept-ee", None, "EE", "電機館", "電機館", Eecs, 0, 2, [7.4, 5.6], 6.8, 3, Slab, EngineeringLab,
            &["electrical-engineering", "signal-processing", "embedded-systems", "control-systems"],
            diff(5600, "#0EA5E9", "antenna-terrace", "bode-circuit-schematic", "oscilloscope-power-bench", "電機控制教授與電路實驗生")),
        building("home-base", None, "04", "宿舍", "宿舍", Shared, 1, 2, [6.8, 5.2], 4.2, 2, Courtyard, HomeBase,
            &["home", "wardrobe", "review-desk", "progress-hub"],
            diff(3200, "#F3CC84", "warm-campus-lawn", "study-pinboard-map", "oak-desk-and-bookshelf", "Echo 學伴與宿舍書房")),
        building("central-library", None, "LIB", "總圖書館", "總圖書館", Shared, 2, 2, [8.2, 6.0], 6.8, 3, Courtyard, GenericSeminar,
            &["library", "research-archive", "literature-review", "knowledge-hub"],
            diff(4000, "#EAB308", "royal-palm-axis", "knowledge-index-wall", "atrium-reading-rotunda", "館員與跨領域閱覽學者")),
        building("dept-psy", Some("mind-dev-lab"), "PSY", "心理與兒童發展館", "心理兒發館", Science, 3, 2, [7.2, 5.6], 5.0, 2, Courtyard, ObservationLab,
            &["child-dev-motor", "child-dev-language", "child-dev-cognition", "child-dev-emotion", "psychology-individual", "psychology-social"],
            diff(4100, "#34D399", "sunlit-garden", "developmental-stages-chart", "oneway-observation-mirror", "積木教授、鷹架教授與直覺教授")),
        building("dept-ls", None, "LS", "生命科學館", "生命科學館", BioMedAgri, 4, 2, [7.2, 5.6], 6.4, 3, Slab, ObservationLab,
            &["life-science", "molecular-biology", "genetics", "neuroscience"],
            diff(5200, "#22C55E", "greenhouse-court", "dna-pathway-diagram", "fluorescence-microscope-bay", "分生教授與生科實驗生")),
        building("dept-med", None, "MED", "醫學與公衛館", "醫學公衛館", BioMedAgri, 5, 2, [7.4, 5.8], 8.0, 4, Tower, ObservationLab,
            &["medicine", "public-health", "medical-imaging", "biostatistics"],
            diff(5900, "#38BDF8", "clinical-courtyard", "anatomical-imaging-wall", "dicom-lightbox-console", "醫學影像教授與公衛研究員")),

        // Row 3 (z = +42): South Humanities, Social Sciences & Agri Plaza
        building("dept-lang", Some("language-quarter"), "LNG", "語言文學館", "語言文學館", Humanities, 0, 3, [7.4, 5.6], 5.0, 2, Courtyard, ImmersionStreet,
            &["language-immersion", "japanese", "dialogue-street", "linguistics"],
            diff(3500, "#F472B6", "arcade-lantern-lane", "syntax-pragmatics-board", "immersion-cafe-counter", "佐藤先生與語言交換夥伴")),
        building("dept-phil", Some("philosophy-salon"), "PHL", "哲學館", "哲學館", Humanities, 1, 3, [7.2, 5.6], 5.0, 2, Courtyard, SeminarSalon,
            &["philosophy", "posthumanism", "existentialism", "cyberpunk-ethics"],
            diff(3300, "#C084FC", "cypress-cloister", "dialectic-argument-map", "roundtable-debate-dais", "抉擇教授、義體教授與思辨學者")),
        building("dept-law", None, "LAW", "法律館", "法律館", SocialScience, 2, 3, [7.4, 5.6], 6.4, 3, Slab, GenericSeminar,
            &["law", "constitutional-law", "ai-governance", "case-analysis"],
            diff(4400, "#94A3B8", "colonnade-plaza", "precedent-tree-chart", "moot-court-bench", "法學教授與案例研討生")),
        building("dept-mgmt", None, "MGT", "管理館", "管理館", SocialScience, 3, 3, [7.4, 5.8], 7.4, 3, Tower, GenericSeminar,
            &["management", "strategy", "operations", "finance"],
            diff(4800, "#F59E0B", "glass-campus-south", "strategy-matrix-board", "case-amphitheater-table", "策略管理教授與企管個案組")),
        building("dept-econ", None, "ECN", "經濟與社會館", "經濟社會館", SocialScience, 4, 3, [7.2, 5.6], 6.2, 3, Slab, SeminarSalon,
            &["economics", "sociology", "game-theory", "public-policy"],
            diff(4300, "#FB7185", "south-promenade", "equilibrium-curves-wall", "policy-roundtable-ring", "經濟學教授與社會研究員")),
        building("dept-agri", None, "AGR", "生機與農學館", "生機農學館", BioMedAgri, 5, 3, [7.4, 5.6], 5.0, 2, Workshop, ObservationLab,
            &["agriculture", "bio-mechatronics", "ecology", "smart-farming"],
            diff(4500, "#84CC16", "experimental-farm", "ecosystem-sensor-chart", "hydroponic-sensor-rig", "生機教授與智慧農業研究生")),
    ];

    let road_graph = default_campus_road_graph(&buildings);
    CampusMap {
        schema: "lore.course.campus-map/1".into(),
        cols: CAMPUS_GRID_COLS,
        rows: CAMPUS_GRID_ROWS,
        block_spacing_m: CAMPUS_BLOCK_SPACING_M,
        playable_bounds_min: [-93.0, -67.0],
        playable_bounds_max: [93.0, 67.0],
        spawn_world: [0.0, 0.0],
        buildings,
        road_graph,
    }
}

/// Assign a campus facility to each lesson while guaranteeing no more than `max_consecutive` (default 2)
/// consecutive lessons stay in the same building so learners travel between theory, lab, and department halls.
pub fn assign_facilities_with_max_streak(
    lesson_tags: &[Vec<String>],
    facilities: &[CampusFacility],
    max_consecutive: usize,
) -> Vec<String> {
    let limit = max_consecutive.max(1);
    let mut assigned: Vec<String> = Vec::with_capacity(lesson_tags.len());
    for (idx, tags) in lesson_tags.iter().enumerate() {
        let req = FacilityMatchRequest {
            course_id: format!("lesson-{idx}"),
            course_title: format!("Lesson {idx}"),
            required_tags: tags.clone(),
        };
        let report = match_facilities_for_tags(&req, facilities);
        let mut candidates: Vec<String> = report
            .reused_facilities
            .into_iter()
            .filter(|h| h.facility_id != "home-base")
            .map(|h| canonical_facility_id(&h.facility_id).to_owned())
            .collect();
        if candidates.is_empty() {
            candidates.push("digital-lecture-hall".into());
        }
        // Always include a contrasting fallback hall so streak-breaking always has an alternate destination.
        for fallback in ["digital-lecture-hall", "supercompute-datacenter", "central-library"] {
            if !candidates.iter().any(|c| c == fallback) {
                candidates.push(fallback.into());
            }
        }

        let blocked = if assigned.len() >= limit {
            let last = &assigned[assigned.len() - 1];
            let streak = assigned.iter().rev().take_while(|id| *id == last).count();
            if streak >= limit { Some(last.as_str()) } else { None }
        } else {
            None
        };

        let chosen = candidates
            .into_iter()
            .find(|c| blocked != Some(c.as_str()))
            .unwrap_or_else(|| "central-library".into());
        assigned.push(chosen);
    }
    assigned
}

/// Backend-owned canonical progression steps per course (replaces frontend hardcoded step tables).
pub fn default_course_plan_steps(course_id: &str) -> CoursePlanResponse {
    let key = course_id.trim().to_lowercase();
    let step = |id: &str,
                label: &str,
                facility: &str,
                building_id: &str,
                lecture_topic_id: Option<&str>,
                professor_id: Option<&str>,
                bay_id: Option<&str>,
                npc_id: Option<&str>,
                npc_name: Option<&str>,
                stage_ids: &[&str],
                action_kind: &str,
                target_id: &str,
                cta_label: &str| CourseStepSpec {
        id: id.into(),
        label: label.into(),
        facility: facility.into(),
        building_id: building_id.into(),
        lecture_topic_id: lecture_topic_id.map(str::to_owned),
        professor_id: professor_id.map(str::to_owned),
        bay_id: bay_id.map(str::to_owned),
        npc_id: npc_id.map(str::to_owned),
        npc_name: npc_name.map(str::to_owned),
        stage_ids: strings(stage_ids),
        action_kind: action_kind.into(),
        target_id: target_id.into(),
        cta_label: cta_label.into(),
    };

    let (route, steps) = if key.starts_with("k8s-campaign") {
        (
            strings(&["digital-lecture-hall", "supercompute-datacenter", "dept-csie"]),
            vec![
                step("k-lec", "綜合講堂 · 向塔台教授精讀控制平面架構", "lecture", "digital-lecture-hall",
                    Some("doc-k8s-01"), Some("tower"), None, None, None, &[],
                    "lecture", "doc-k8s-01", "前往綜合講堂聽課"),
                step("k-a", "A 區 · 排查控制平面叢集（01–03 關）", "datacenter", "supercompute-datacenter",
                    None, None, Some("bay-a-control"), Some("junior-an"), Some("小安 · 菜鳥工程師"),
                    &["k8s-01-why-k8s-architecture", "k8s-02-yaml-declarative-apply", "k8s-03-kubectl-debug-triangle"],
                    "datacenter-bay", "bay-a-control", "前往 A 區機櫃"),
                step("k-b", "B 區 · 診斷 Pod 隔離與 OOMKilled", "datacenter", "supercompute-datacenter",
                    None, None, Some("bay-b-pods"), Some("master-capsule"), Some("艙位教授"),
                    &["k8s-04-pod-anatomy", "k8s-05-pod-resources-oom"],
                    "datacenter-bay", "bay-b-pods", "前往 B 區機櫃"),
                step("k-c", "C 區 · 演練自癒擴縮與滾動升級", "datacenter", "dept-csie",
                    None, None, Some("bay-c-deploy"), Some("master-capsule"), Some("艙位教授"),
                    &["k8s-07-replicaset-healing-scale", "k8s-08-deployment-rolling-update"],
                    "datacenter-bay", "bay-c-deploy", "前往 C 區機櫃"),
                step("k-d", "D 區 · 打通 Service 與 CoreDNS 路由", "datacenter", "supercompute-datacenter",
                    None, None, Some("bay-d-network"), Some("senior-kai"), Some("阿凱 · 資深維運工程師"),
                    &["k8s-10-service-clusterip-endpoints", "k8s-12-coredns-microservices"],
                    "datacenter-bay", "bay-d-network", "前往 D 區機櫃"),
            ],
        )
    } else if key.starts_with("kuberay-campaign") || key.contains("kuberay") {
        (
            strings(&["dept-csie", "supercompute-datacenter", "dept-math", "digital-lecture-hall"]),
            vec![
                step("kr-lec", "資工館 · 向流光教授精讀 CRD 與 Operator 控制迴圈", "lecture", "dept-csie",
                    Some("doc-kr-01"), Some("flux"), None, None, None, &[],
                    "lecture", "doc-kr-01", "前往資工館聽課"),
                step("kr-e", "E 區 · 排查 RayCluster 五大標準埠與 GPU 節點", "datacenter", "supercompute-datacenter",
                    None, None, Some("bay-e-kuberay"), Some("master-flux"), Some("流光教授"),
                    &["ray-01-operator-cluster"],
                    "datacenter-bay", "bay-e-kuberay", "前往 E 區算力區"),
            ],
        )
    } else if key.starts_with("robotics-control") || key.contains("physical-ai") {
        (
            strings(&["dept-me", "robotics-foundry", "dept-math", "digital-lecture-hall"]),
            vec![
                step("r-lec", "機械館 · 向軌跡教授學習關節 PID 與微分阻尼", "lecture", "dept-me",
                    Some("math-robotics-pid"), Some("orbit"), None, None, None, &[],
                    "lecture", "math-robotics-pid", "前往機械館上課"),
                step("r-b1", "1 號工位 · 調校大腦中控與 JAX 平行強化學習", "robotics", "robotics-foundry",
                    None, None, Some("bay-r1-brain"), Some("rob-intern-lin"), Some("林澄 · 機構實習生"),
                    &["rob-01-brain-rl-jax", "rob-02-brain-fuzzy-pid"],
                    "robotics-bay", "bay-r1-brain", "前往 1 號工位"),
                step("r-b2", "2 號工位 · 排查心臟馬達焦耳熱與能量預算", "robotics", "dept-me",
                    None, None, Some("bay-r2-heart"), Some("rob-master-orbit"), Some("軌跡教授"),
                    &["rob-03-heart-motor-energy"],
                    "robotics-bay", "bay-r2-heart", "前往 2 號工位"),
                step("r-b3", "3 號工位 · 校準行星減速關節承重與背隙", "robotics", "robotics-foundry",
                    None, None, Some("bay-r3-joints"), Some("rob-senior-hao"), Some("浩宇 · 資深機電工程師"),
                    &["rob-04-joints-gear-load"],
                    "robotics-bay", "bay-r3-joints", "前往 3 號工位"),
                step("r-b4", "4 號工位 · 驗證材料抗彎與四足步態動力學", "robotics", "robotics-foundry",
                    None, None, Some("bay-r4-locomotion"), Some("rob-master-gait"), Some("步態教授"),
                    &["rob-05-locomotion-materials-fluid"],
                    "robotics-bay", "bay-r4-locomotion", "前往 4 號工位"),
            ],
        )
    } else if key.starts_with("llm-architecture") || key.starts_with("ai-cluster") {
        (
            strings(&["digital-lecture-hall", "dept-csie", "supercompute-datacenter"]),
            vec![
                step("llm-lec", "綜合講堂 · 向梯度教授推導 Attention 與縮放點積", "lecture", "digital-lecture-hall",
                    Some("math-transformer-attention"), Some("gradient"), None, None, None, &[],
                    "lecture", "math-transformer-attention", "前往綜合講堂上課"),
                step("llm-gpu", "E 區 · 超級運算機房 GPU 訓練與分散推論實測", "datacenter", "supercompute-datacenter",
                    None, None, Some("bay-e-kuberay"), Some("master-flux"), Some("流光教授"),
                    &["ray-01-operator-cluster"],
                    "datacenter-bay", "bay-e-kuberay", "前往 E 區算力區"),
            ],
        )
    } else if key.starts_with("child-development") || key.starts_with("psychology-core") {
        (strings(&["dept-psy", "digital-lecture-hall"]), vec![])
    } else if key.starts_with("japanese-immersion") {
        (strings(&["dept-lang", "central-library"]), vec![])
    } else if key.starts_with("posthuman-philosophy") {
        (strings(&["dept-phil", "central-library"]), vec![])
    } else {
        (strings(&["central-library", "digital-lecture-hall"]), vec![])
    };

    CoursePlanResponse {
        course_id: course_id.into(),
        building_route_ids: route,
        steps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campus_map_has_24_buildings_6x4_grid_and_58_road_edges() {
        let map = default_campus_map();
        assert_eq!(map.cols, 6);
        assert_eq!(map.rows, 4);
        assert_eq!(map.block_spacing_m, 28.0);
        assert_eq!(map.buildings.len(), 24);
        assert_eq!(map.road_graph.nodes.len(), 35);
        assert_eq!(map.road_graph.edges.len(), 58);

        let unique_ids: HashSet<_> = map.buildings.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(unique_ids.len(), 24);
        let unique_cells: HashSet<_> = map
            .buildings
            .iter()
            .map(|b| (b.grid_col, b.grid_row))
            .collect();
        assert_eq!(unique_cells.len(), 24);

        let edge_ids: HashSet<_> = map.road_graph.edges.iter().map(|e| e.id.as_str()).collect();
        for b in &map.buildings {
            assert!(edge_ids.contains(b.road_edge_id.as_str()), "missing road edge for {}", b.id);
            assert!(b.footprint[0] <= 8.4 && b.footprint[1] <= 7.6);
        }
    }

    #[test]
    fn facility_assignment_enforces_max_two_consecutive_lessons() {
        let facilities = default_campus_facilities();
        let tags = vec![
            strings(&["k8s"]),
            strings(&["k8s"]),
            strings(&["k8s"]),
            strings(&["k8s"]),
            strings(&["k8s"]),
        ];
        let assigned = assign_facilities_with_max_streak(&tags, &facilities, 2);
        assert_eq!(assigned.len(), 5);
        for w in assigned.windows(3) {
            assert!(!(w[0] == w[1] && w[1] == w[2]), "3 consecutive lessons in {}: {:?}", w[0], assigned);
        }
    }

    #[test]
    fn canonical_facility_id_preserves_legacy_aliases() {
        assert_eq!(canonical_facility_id("language-quarter"), "dept-lang");
        assert_eq!(canonical_facility_id("mind-dev-lab"), "dept-psy");
        assert_eq!(canonical_facility_id("philosophy-salon"), "dept-phil");
        assert_eq!(canonical_facility_id("dept-csie"), "dept-csie");
    }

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
    fn example_missions_are_sorted_and_have_a_bay_and_a_master() {
        let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
        let missions = load_datacenter_missions_from_packs(&packs);
        assert_eq!(missions.iter().map(|m| m.order).collect::<Vec<_>>(), [1, 2, 3]);
        for m in &missions {
            assert_eq!((m.pack_id.as_str(), m.bay_id.as_str(), m.master_id.as_str()), (K8S, "bay-a-control", "master-tower"));
            assert!(!m.concepts.is_empty());
            assert_eq!(m.concepts.iter().collect::<HashSet<_>>().len(), m.concepts.len());
        }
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
