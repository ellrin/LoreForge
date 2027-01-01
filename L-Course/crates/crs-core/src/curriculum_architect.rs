//! Curriculum Architect & 5-Act Pedagogical Engine (`curriculum_architect.rs`).
//!
//! Solves sprawling, cross-domain learning (e.g., Robotics Control pulling in RL
//! and Mechanics of Materials, or Kubernetes spanning concepts -> build -> debug):
//!
//! 1. **3-Ring Scope Model** (`ScopeRing`):
//!    - `Ring0CoreSpine`: The non-negotiable backbone of the target domain.
//!    - `Ring1NearSubzone`: High-synergy adjacent techniques modeled as side branches.
//!    - `Ring2FarPortal`: Deep foundational prerequisites (e.g., Mechanics of Materials)
//!      that NEVER block Act 1–3 progress; instead they attach a 1-page Just-in-Time
//!      `ManualBridgePage` + a `CrossDistrictPortal` seed for future deep dives.
//!
//! 2. **5-Act Pedagogical Ladder** (`PedagogyAct`):
//!    - `Act1PainAndVocab`     (痛點與詞彙初識)
//!    - `Act2GuidedMicroLab`   (引導微實驗)
//!    - `Act3BuildFromScratch` (從零組裝)
//!    - `Act4BreakAndDebug`    (故障排查與調度)
//!    - `Act5TradeoffsAndFrontier` (架構權衡與論文前沿)
//!
//! 3. **Deterministic 5-Gate Pedagogy Validator** (`validate_syllabus`):
//!    - Gate P1: Must begin on `Ring0CoreSpine` with `Act1PainAndVocab`.
//!    - Gate P2: Zero Day-1 Debugging — every `Act4BreakAndDebug` stage must be
//!      transitively preceded by at least one `Act1PainAndVocab` AND either
//!      `Act2GuidedMicroLab` or `Act3BuildFromScratch`.
//!    - Gate P3: Acyclic prerequisite DAG with zero missing stage references.
//!    - Gate P4: Anti-Rabbit-Hole — `Ring2FarPortal` topics cannot be hard
//!      prerequisites of `Ring0` Act 1–3 stages unless wrapped as a `ManualBridgePage`.
//!    - Gate P5: Every stage defines ≥ 1 vocabulary concept and ≥ 1 concrete observable check.
//!
//! 4. **Review-Paper Ingestion → L-Council Debate Brief** (`build_council_syllabus_brief`)
//! 5. **Syllabus → Modular 200-Block Blueprint Compiler** (`compile_syllabus_to_blueprint`)

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::facilities::{
    CampusFacility, FacilityMatchRequest, FacilityStatus, default_campus_facilities,
    default_campus_map, match_facilities_for_tags,
};
use crate::modular_world::{
    BlueprintValidationReport, DistrictBlueprint, LayoutPreset, compile_district_blueprint,
    validate_blueprint,
};
use crate::schema::{
    BuildingPowerState, BuildingPrefab, CompiledBuilding, CompiledDistrict, DomainArchetype,
    FiberLink,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScopeRing {
    /// Core spine of the domain (must be mastered sequentially across Acts 1–5).
    Ring0CoreSpine,
    /// Near adjacent sub-domain (branching side buildings, e.g., RL/Sim-to-Real for Robotics).
    Ring1NearSubzone,
    /// Far foundational subject (never blocks Act 1–3; served as a 1-page manual bridge + portal).
    Ring2FarPortal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PedagogyAct {
    Act1PainAndVocab,
    Act2GuidedMicroLab,
    Act3BuildFromScratch,
    Act4BreakAndDebug,
    Act5TradeoffsAndFrontier,
}

impl PedagogyAct {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Act1PainAndVocab => "第一幕・痛點與詞彙",
            Self::Act2GuidedMicroLab => "第二幕・引導微實驗",
            Self::Act3BuildFromScratch => "第三幕・從零組裝",
            Self::Act4BreakAndDebug => "第四幕・排錯與調度",
            Self::Act5TradeoffsAndFrontier => "第五幕・權衡與前沿",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedReviewPaper {
    pub paper_id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: u16,
    pub citations: u32,
    pub key_concepts: Vec<String>,
    pub pain_points: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualBridgePage {
    pub bridge_id: String,
    pub topic_zh: String,
    pub why_needed_now: String,
    pub one_page_essence: Vec<String>,
    pub target_future_district_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyllabusStage {
    pub id: String,
    pub title: String,
    pub ring: ScopeRing,
    pub act: PedagogyAct,
    pub prefab: BuildingPrefab,
    pub prerequisites: Vec<String>,
    pub concepts: Vec<String>,
    pub pain_hook: String,
    pub observable_check: String,
    pub manual_bridge_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseSyllabus {
    pub schema: String,
    pub district_id: String,
    pub title: String,
    pub archetypes: Vec<DomainArchetype>,
    pub seed_papers: Vec<SeedReviewPaper>,
    pub stages: Vec<SyllabusStage>,
    pub far_bridges: Vec<ManualBridgePage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyllabusGateResult {
    pub gate: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyllabusValidationReport {
    pub passed: bool,
    pub gates: Vec<SyllabusGateResult>,
    pub ring0_count: usize,
    pub ring1_count: usize,
    pub ring2_bridge_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CouncilPersonaPrompt {
    pub role_id: String,
    pub display_name: String,
    pub mandate: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CouncilDebateBrief {
    pub topic: String,
    pub district_id: String,
    pub seed_papers: Vec<SeedReviewPaper>,
    pub personas: Vec<CouncilPersonaPrompt>,
    pub required_output_contract: String,
    pub anti_rabbit_hole_rules: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledSyllabusPackage {
    pub syllabus: CourseSyllabus,
    pub pedagogy_report: SyllabusValidationReport,
    pub layout_preset: LayoutPreset,
    pub district: CompiledDistrict,
    pub blueprint: DistrictBlueprint,
    pub spatial_report: BlueprintValidationReport,
    pub council_brief: CouncilDebateBrief,
}

/// Deterministic 5-gate pedagogy validator.
pub fn validate_syllabus(syllabus: &CourseSyllabus) -> SyllabusValidationReport {
    let mut gates = Vec::new();

    let stage_map: BTreeMap<&str, &SyllabusStage> =
        syllabus.stages.iter().map(|s| (s.id.as_str(), s)).collect();
    let bridge_ids: BTreeSet<&str> =
        syllabus.far_bridges.iter().map(|b| b.bridge_id.as_str()).collect();

    // Gate P1: Entry stage exists on Ring0CoreSpine with Act1PainAndVocab & zero prerequisites.
    let has_valid_entry = syllabus.stages.iter().any(|s| {
        s.ring == ScopeRing::Ring0CoreSpine
            && s.act == PedagogyAct::Act1PainAndVocab
            && s.prerequisites.is_empty()
    });
    gates.push(SyllabusGateResult {
        gate: "P1-entry-vocab-spine".into(),
        passed: has_valid_entry,
        detail: if has_valid_entry {
            "主幹首關正確從「第一幕・痛點與詞彙」起跑，無前置阻塞".into()
        } else {
            "缺少無前置條件的 Ring0「第一幕・痛點與詞彙」入口關卡".into()
        },
    });

    // Gate P3: Acyclic prerequisite DAG & all referenced prereqs exist.
    let mut missing_prereqs = Vec::new();
    for s in &syllabus.stages {
        for p in &s.prerequisites {
            if !stage_map.contains_key(p.as_str()) {
                missing_prereqs.push(format!("{} -> {}", s.id, p));
            }
        }
    }
    let mut in_deg: BTreeMap<&str, usize> = BTreeMap::new();
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for s in &syllabus.stages {
        in_deg.entry(s.id.as_str()).or_insert(0);
        for p in &s.prerequisites {
            if stage_map.contains_key(p.as_str()) {
                adj.entry(p.as_str()).or_default().push(s.id.as_str());
                *in_deg.entry(s.id.as_str()).or_insert(0) += 1;
            }
        }
    }
    let mut q: VecDeque<&str> = in_deg
        .iter()
        .filter(|&(_, &deg)| deg == 0)
        .map(|(&id, _)| id)
        .collect();
    let mut visited = 0usize;
    while let Some(u) = q.pop_front() {
        visited += 1;
        if let Some(nexts) = adj.get(u) {
            for &v in nexts {
                if let Some(d) = in_deg.get_mut(v) {
                    *d -= 1;
                    if *d == 0 {
                        q.push_back(v);
                    }
                }
            }
        }
    }
    let acyclic = visited == syllabus.stages.len() && missing_prereqs.is_empty();
    gates.push(SyllabusGateResult {
        gate: "P3-acyclic-dag".into(),
        passed: acyclic,
        detail: if acyclic {
            format!("全部 {} 關前置依賴形成無環 DAG", syllabus.stages.len())
        } else if !missing_prereqs.is_empty() {
            format!("存在未定義前置關卡：{}", missing_prereqs.join(", "))
        } else {
            "前置依賴存在循環（Cycle）".into()
        },
    });

    // Helper: transitive ancestors of a stage.
    let ancestors_of = |start: &str| -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![start];
        while let Some(cur) = stack.pop() {
            if let Some(stage) = stage_map.get(cur) {
                for p in &stage.prerequisites {
                    if seen.insert(p.as_str()) {
                        stack.push(p.as_str());
                    }
                }
            }
        }
        seen
    };

    // Gate P2: No-Early-Debugging Gate.
    // Every Act4BreakAndDebug stage must transitively depend on Act1PainAndVocab
    // AND (Act2GuidedMicroLab or Act3BuildFromScratch).
    let mut early_debug_violations = Vec::new();
    for s in &syllabus.stages {
        if s.act == PedagogyAct::Act4BreakAndDebug {
            let anc = ancestors_of(s.id.as_str());
            let has_act1 = anc
                .iter()
                .filter_map(|id| stage_map.get(id))
                .any(|a| a.act == PedagogyAct::Act1PainAndVocab);
            let has_build_or_lab = anc.iter().filter_map(|id| stage_map.get(id)).any(|a| {
                matches!(
                    a.act,
                    PedagogyAct::Act2GuidedMicroLab | PedagogyAct::Act3BuildFromScratch
                )
            });
            if !(has_act1 && has_build_or_lab) {
                early_debug_violations.push(s.id.clone());
            }
        }
    }
    gates.push(SyllabusGateResult {
        gate: "P2-no-day1-debugging".into(),
        passed: early_debug_violations.is_empty(),
        detail: if early_debug_violations.is_empty() {
            "所有排錯關卡皆在「詞彙初識 + 實作建構」之後解鎖".into()
        } else {
            format!(
                "偵測到跳級排錯（缺少前置詞彙或實作）：{}",
                early_debug_violations.join(", ")
            )
        },
    });

    // Gate P4: Anti-Rabbit-Hole Gate.
    // Ring2FarPortal cannot be a hard stage prerequisite of Ring0 Act 1–3 stages;
    // any referenced manual_bridge_ids must exist in far_bridges.
    let mut rabbit_hole_violations = Vec::new();
    for s in &syllabus.stages {
        if s.ring == ScopeRing::Ring0CoreSpine
            && matches!(
                s.act,
                PedagogyAct::Act1PainAndVocab
                    | PedagogyAct::Act2GuidedMicroLab
                    | PedagogyAct::Act3BuildFromScratch
            )
        {
            for p in &s.prerequisites {
                if let Some(ps) = stage_map.get(p.as_str())
                    && ps.ring == ScopeRing::Ring2FarPortal
                {
                    rabbit_hole_violations.push(format!("{} 被遠基礎 {} 阻塞", s.id, p));
                }
            }
        }
        for bid in &s.manual_bridge_ids {
            if !bridge_ids.contains(bid.as_str()) {
                rabbit_hole_violations.push(format!("{} 引用不存在的手冊橋接頁 {}", s.id, bid));
            }
        }
    }
    gates.push(SyllabusGateResult {
        gate: "P4-anti-rabbit-hole-ring2".into(),
        passed: rabbit_hole_violations.is_empty(),
        detail: if rabbit_hole_violations.is_empty() {
            format!(
                "遠基礎主題全數封裝為 {} 張一頁手冊橋接卡，未阻塞主幹入門",
                syllabus.far_bridges.len()
            )
        } else {
            format!("遠基礎阻塞違規：{}", rabbit_hole_violations.join("；"))
        },
    });

    // Gate P5: Every stage has >= 1 concept & non-empty observable check.
    let mut empty_stages = Vec::new();
    for s in &syllabus.stages {
        if s.concepts.is_empty() || s.observable_check.trim().is_empty() {
            empty_stages.push(s.id.clone());
        }
    }
    gates.push(SyllabusGateResult {
        gate: "P5-observable-outcomes".into(),
        passed: empty_stages.is_empty(),
        detail: if empty_stages.is_empty() {
            "所有關卡皆具明確詞彙概念與可觀測檢核條件".into()
        } else {
            format!("缺少概念詞彙或可觀測檢核：{}", empty_stages.join(", "))
        },
    });

    let passed = gates.iter().all(|g| g.passed);
    let ring0_count = syllabus
        .stages
        .iter()
        .filter(|s| s.ring == ScopeRing::Ring0CoreSpine)
        .count();
    let ring1_count = syllabus
        .stages
        .iter()
        .filter(|s| s.ring == ScopeRing::Ring1NearSubzone)
        .count();

    SyllabusValidationReport {
        passed,
        gates,
        ring0_count,
        ring1_count,
        ring2_bridge_count: syllabus.far_bridges.len(),
    }
}

/// Build an L-Council roundtable debate brief from seed review papers so L-Council
/// can co-design a balanced 3-Ring, 5-Act curriculum without rabbit-hole sprawl.
pub fn build_council_syllabus_brief(
    district_id: &str,
    topic: &str,
    seed_papers: Vec<SeedReviewPaper>,
) -> CouncilDebateBrief {
    CouncilDebateBrief {
        topic: format!("規劃 L-Course 新特區教案：{topic}"),
        district_id: district_id.to_string(),
        seed_papers,
        personas: vec![
            CouncilPersonaPrompt {
                role_id: "domain-architect".into(),
                display_name: "領域架構師".into(),
                mandate: "從綜述論文提煉 Ring 0 核心主幹（6–8 關），將鄰近技術歸類為 Ring 1 支線特區，並把遠距離先修學科（如材料力學、測度論）壓縮成 1 頁 Just-in-Time 手冊橋接卡，絕不阻塞入門。".into(),
            },
            CouncilPersonaPrompt {
                role_id: "pedagogy-designer".into(),
                display_name: "五幕教學設計師".into(),
                mandate: "強制遵守五幕階梯（痛點與詞彙 → 引導微實驗 → 從零組裝 → 故障排查與調度 → 架構權衡與論文辯論），嚴禁第一天就讓初學者排錯，每關必須有可觀測檢核與高頻迷思陷阱。".into(),
            },
            CouncilPersonaPrompt {
                role_id: "academy-level-designer".into(),
                display_name: "學院關卡設計師".into(),
                mandate: "將每一關對映至 200 種固定模組積木（零新建模、零新底圖），決定直線大道／中央廣場／分岔校區格局、建築原件類型與室內教具配置。".into(),
            },
        ],
        required_output_contract: "CourseSyllabus (schema: lore.course.syllabus/1)".into(),
        anti_rabbit_hole_rules: vec![
            "Ring 0 主幹嚴格控制在 5–10 關，每關 15–25 分鐘可完成".into(),
            "任何 Act 4 排錯關卡必須在 Act 1 詞彙與 Act 2/3 建構之後".into(),
            "遠距離先修領域一律降為 1 頁手冊橋接頁 + 跨區傳送門種子".into(),
            "建築與道具只允許引用 piece_catalog() 白名單積木".into(),
        ],
    }
}

/// Compile a validated `CourseSyllabus` into both a `CompiledDistrict` and a
/// 4-gate-verified Minecraft-style `DistrictBlueprint` (zero custom modeling!).
pub fn compile_syllabus_to_blueprint(
    syllabus: &CourseSyllabus,
    layout_override: Option<LayoutPreset>,
    lit_buildings: &BTreeSet<String>,
) -> CompiledSyllabusPackage {
    let pedagogy_report = validate_syllabus(syllabus);
    let has_ring1 = syllabus
        .stages
        .iter()
        .any(|s| s.ring == ScopeRing::Ring1NearSubzone);
    let layout_preset = layout_override.unwrap_or(if has_ring1 {
        LayoutPreset::BranchingCampus
    } else {
        LayoutPreset::LinearAvenue
    });

    // Only Ring 0 & Ring 1 materialize as physical buildings in this district;
    // Ring 2 lives inside the Field Manual as Just-in-Time bridge pages + future district portals.
    let playable_stages: Vec<&SyllabusStage> = syllabus
        .stages
        .iter()
        .filter(|s| s.ring != ScopeRing::Ring2FarPortal)
        .collect();

    let mut buildings = Vec::new();
    let mut stage_to_bldg: BTreeMap<String, String> = BTreeMap::new();
    for (idx, st) in playable_stages.iter().enumerate() {
        let bldg_id = format!("bldg-{}-{:02}", syllabus.district_id, idx + 1);
        stage_to_bldg.insert(st.id.clone(), bldg_id);
    }

    for (idx, st) in playable_stages.iter().enumerate() {
        let bldg_id = stage_to_bldg[&st.id].clone();
        let is_side = st.ring == ScopeRing::Ring1NearSubzone;
        let power_state = if lit_buildings.contains(&bldg_id) {
            BuildingPowerState::Lit
        } else {
            BuildingPowerState::Dim
        };
        let prereq_bldgs = st
            .prerequisites
            .iter()
            .filter_map(|p| stage_to_bldg.get(p).cloned())
            .collect();
        buildings.push(CompiledBuilding {
            id: bldg_id,
            stage_id: st.id.clone(),
            title: st.title.clone(),
            prefab: st.prefab,
            x: (idx as f64) * 16.0,
            z: if is_side { 12.0 } else { 0.0 },
            is_side,
            power_state,
            prerequisites: prereq_bldgs,
            alert_terms: Vec::new(),
        });
    }

    let mut fiber_links = Vec::new();
    for b in &buildings {
        for pre in &b.prerequisites {
            let lit = lit_buildings.contains(pre);
            fiber_links.push(FiberLink {
                from_building_id: pre.clone(),
                to_building_id: b.id.clone(),
                lit,
            });
        }
    }

    let total_terms: usize = syllabus.stages.iter().map(|s| s.concepts.len()).sum();
    let stage_count = buildings.len();
    let district = CompiledDistrict {
        district_id: syllabus.district_id.clone(),
        title: syllabus.title.clone(),
        subtitle: format!(
            "主幹 {} 關 · 近支線 {} 關 · 遠基礎手冊橋接 {} 頁",
            pedagogy_report.ring0_count,
            pedagogy_report.ring1_count,
            pedagogy_report.ring2_bridge_count
        ),
        archetypes: syllabus.archetypes.clone(),
        buildings,
        fiber_links,
        term_count: total_terms,
        stage_count,
    };

    let blueprint = compile_district_blueprint(&district, layout_preset);
    let spatial_report = validate_blueprint(&blueprint);
    let council_brief = build_council_syllabus_brief(
        &syllabus.district_id,
        &syllabus.title,
        syllabus.seed_papers.clone(),
    );

    CompiledSyllabusPackage {
        syllabus: syllabus.clone(),
        pedagogy_report,
        layout_preset,
        district,
        blueprint,
        spatial_report,
        council_brief,
    }
}

/// Real cross-domain showcase syllabus requested by the user:
/// "Robotics Control" (`robotics-control`) — demonstrates how a sprawling field
/// pulling in Reinforcement Learning (Ring 1) and Mechanics of Materials (Ring 2)
/// stays structured, playable, and beginner-safe across all 5 pedagogical acts.
pub fn sample_robotics_control_syllabus() -> CourseSyllabus {
    CourseSyllabus {
        schema: "lore.course.syllabus/1".into(),
        district_id: "robotics-control".into(),
        title: "機器人控制特區".into(),
        archetypes: vec![
            DomainArchetype::SystemsEngineering,
            DomainArchetype::FormalFoundations,
        ],
        seed_papers: vec![
            SeedReviewPaper {
                paper_id: "siciliano-robotics-handbook".into(),
                title: "Springer Handbook of Robotics: Kinematics, Dynamics & Control".into(),
                authors: vec!["Bruno Siciliano".into(), "Oussama Khatib".into()],
                year: 2016,
                citations: 14800,
                key_concepts: vec![
                    "Forward Kinematics".into(),
                    "Jacobian".into(),
                    "Inverse Dynamics".into(),
                    "Impedance Control".into(),
                ],
                pain_points: vec!["連桿奇異點失控".into(), "剛體與柔性關節震盪".into()],
            },
            SeedReviewPaper {
                paper_id: "hwangbo-legged-rl-2019".into(),
                title: "Learning Agile and Dynamic Motor Skills for Legged Robots".into(),
                authors: vec!["Jemin Hwangbo".into(), "步態教授".into()],
                year: 2019,
                citations: 2150,
                key_concepts: vec![
                    "Sim-to-Real".into(),
                    "Domain Randomization".into(),
                    "Actuator Network".into(),
                ],
                pain_points: vec!["模擬跑得很好，實體機器人一落地就摔倒".into()],
            },
        ],
        stages: vec![
            SyllabusStage {
                id: "rob-01-kinematics-vocab".into(),
                title: "關節與自由度站".into(),
                ring: ScopeRing::Ring0CoreSpine,
                act: PedagogyAct::Act1PainAndVocab,
                prefab: BuildingPrefab::ControlTower,
                prerequisites: vec![],
                concepts: vec![
                    "DoF 自由度".into(),
                    "正運動學 Forward Kinematics".into(),
                    "末端執行器 End-Effector".into(),
                ],
                pain_hook: "只給機械臂目標座標，為何三個馬達同時亂轉卻抓不到物體？".into(),
                observable_check: "點讀機械臂關節並正確配對座標系轉換順序".into(),
                manual_bridge_ids: vec!["bridge-linear-algebra-se3".into()],
            },
            SyllabusStage {
                id: "rob-02-pid-microlab".into(),
                title: "回饋阻尼實驗室".into(),
                ring: ScopeRing::Ring0CoreSpine,
                act: PedagogyAct::Act2GuidedMicroLab,
                prefab: BuildingPrefab::ResearchLab,
                prerequisites: vec!["rob-01-kinematics-vocab".into()],
                concepts: vec!["PID 閉迴路控制".into(), "超調量 Overshoot".into(), "穩態誤差".into()],
                pain_hook: "調大馬達增益後手臂開始劇烈來回震盪".into(),
                observable_check: "將階躍響應超調壓低至 5% 內且 0.8 秒收斂".into(),
                manual_bridge_ids: vec![],
            },
            SyllabusStage {
                id: "rob-03-dynamics-build".into(),
                title: "動力學組裝工坊".into(),
                ring: ScopeRing::Ring0CoreSpine,
                act: PedagogyAct::Act3BuildFromScratch,
                prefab: BuildingPrefab::CodeFoundry,
                prerequisites: vec!["rob-02-pid-microlab".into()],
                concepts: vec![
                    "重力補償 Gravity Compensation".into(),
                    "科氏力 Coriolis".into(),
                    "阻抗控制 Impedance Control".into(),
                ],
                pain_hook: "機械臂負重不同時，同一組 PID 參數完全失效".into(),
                observable_check: "從零組裝前饋力矩＋PD 回饋控制器並通過 2kg 負重測試".into(),
                manual_bridge_ids: vec!["bridge-mechanics-of-materials".into()],
            },
            SyllabusStage {
                id: "rob-04-mpc-debug".into(),
                title: "軌跡排錯調度台".into(),
                ring: ScopeRing::Ring0CoreSpine,
                act: PedagogyAct::Act4BreakAndDebug,
                prefab: BuildingPrefab::ComputeRack,
                prerequisites: vec!["rob-03-dynamics-build".into()],
                concepts: vec![
                    "MPC 模型預測控制".into(),
                    "關節力矩上限約束".into(),
                    "奇異點 Singularity".into(),
                ],
                pain_hook: "雙足機器人跨步時因求解超時與力矩飽和突然失衡".into(),
                observable_check: "排查控制迴路延遲並補齊摩擦錐與力矩不等式約束".into(),
                manual_bridge_ids: vec!["bridge-mechanics-of-materials".into()],
            },
            SyllabusStage {
                id: "rob-05-wbc-frontier".into(),
                title: "全身控制辯論廳".into(),
                ring: ScopeRing::Ring0CoreSpine,
                act: PedagogyAct::Act5TradeoffsAndFrontier,
                prefab: BuildingPrefab::TheaterDome,
                prerequisites: vec!["rob-04-mpc-debug".into()],
                concepts: vec!["全身控制 WBC".into(), "最佳化與學習混合架構".into()],
                pain_hook: "模型控制精準但脆、端到端學習泛化卻難保證安全，該怎麼選？".into(),
                observable_check: "與論文學者 NPC 完成 3 回合實證權衡答辯並引用實測指標".into(),
                manual_bridge_ids: vec![],
            },
            SyllabusStage {
                id: "rob-side-rl-sim2real".into(),
                title: "強化學習模擬艙".into(),
                ring: ScopeRing::Ring1NearSubzone,
                act: PedagogyAct::Act3BuildFromScratch,
                prefab: BuildingPrefab::GatewayBridge,
                prerequisites: vec!["rob-02-pid-microlab".into()],
                concepts: vec![
                    "強化學習 Policy".into(),
                    "Sim-to-Real Gap".into(),
                    "域隨機化 Domain Randomization".into(),
                ],
                pain_hook: "模擬環境學出神級步態，部署到真機卻三秒摔機".into(),
                observable_check: "為品質／摩擦／延遲加入域隨機化並驗證真機遷移穩定度".into(),
                manual_bridge_ids: vec![],
            },
        ],
        far_bridges: vec![
            ManualBridgePage {
                bridge_id: "bridge-mechanics-of-materials".into(),
                topic_zh: "材料力學速查（為何連桿會彎曲與疲勞）".into(),
                why_needed_now: "負重控制與高速加減速會讓連桿產生彈性形變，影響末端精度與共振頻率。".into(),
                one_page_essence: vec![
                    "楊氏模數 E 決定材料剛度：剛度不足會把控制迴路變成彈簧震盪器".into(),
                    "截面慣性矩 I 決定抗彎能力：中空管比實心圓棒更輕且抗彎效率更高".into(),
                    "應力集中常出現在關節螺栓與圓角處，突發衝擊力矩比靜載更致命".into(),
                ],
                target_future_district_id: "mechanics-of-materials".into(),
            },
            ManualBridgePage {
                bridge_id: "bridge-linear-algebra-se3".into(),
                topic_zh: "三維剛體變換速查（旋轉矩陣與 SE(3)）".into(),
                why_needed_now: "描述每個關節相對於基座的姿態與位置，避免歐拉角萬向節鎖死。".into(),
                one_page_essence: vec![
                    "齊次變換矩陣 4×4 同時封裝旋轉 R 與平移 p，串聯相乘即得正運動學".into(),
                    "雅可比矩陣 J 將關節角速度映射為末端線速度，行列式趨近 0 即奇異點".into(),
                ],
                target_future_district_id: "linear-algebra-geometry".into(),
            },
        ],
    }
}

// ═══════════════════════════════════════════════════════════════════════════
// M3-A: Dual-Layer Curriculum Architecture (Program → Course → Chapter →
// Section → Keyword) + Independent Scheduling Layer (LessonV2) + 14 Moves /
// 5 Primitives + Phase 1 Hierarchical Skeleton & Coverage Patcher.
// ═══════════════════════════════════════════════════════════════════════════

pub const PROGRAM_SCHEMA: &str = "lore.course.program/2";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CourseTrackMode {
    Spiral,
    Textbook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LessonMode {
    Concept,
    Reading,
    Lab,
    Build,
    Debug,
    Debate,
    Review,
}

impl LessonMode {
    pub fn is_taught(self) -> bool {
        matches!(self, Self::Concept | Self::Reading)
    }

    pub fn is_hands_on(self) -> bool {
        matches!(self, Self::Lab | Self::Build)
    }

    pub fn default_tags(self) -> &'static [&'static str] {
        match self {
            Self::Concept | Self::Reading => &["theory-seminar", "algorithm-board"],
            Self::Lab | Self::Build | Self::Debug => &["compute-cluster", "robotics-brain"],
            Self::Debate => &["cyberpunk-ethics", "theory-seminar"],
            Self::Review => &["review-desk", "theory-seminar"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InteractionPrimitive {
    Select,
    Drag,
    Fill,
    Tune,
    Speak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MoveCategory {
    Explore,
    Read,
    Practice,
    Express,
}

/// All 14 constructive teaching moves powered by the 5 shared interaction primitives.
/// Serialized strings strictly match frozen M0 `schema::PedagogyMoveId`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TeachingMoveId {
    #[serde(rename = "keyword-decode")]
    KeywordDecode,
    #[serde(rename = "variable-intro", alias = "meet-variables")]
    MeetVariables,
    #[serde(rename = "stepwise-derivation", alias = "step-derivation")]
    StepDerivation,
    #[serde(rename = "faded-worked-example", alias = "faded-example")]
    FadedExample,
    #[serde(rename = "living-equation-tune", alias = "living-formula")]
    LivingFormula,
    #[serde(rename = "spotlight-reading")]
    SpotlightReading,
    #[serde(rename = "predict-before-reveal", alias = "predict-then-see")]
    PredictThenSee,
    #[serde(rename = "misconception-bug-hunt", alias = "misconception-hunt")]
    MisconceptionHunt,
    #[serde(rename = "causal-system-puzzle", alias = "causal-puzzle")]
    CausalPuzzle,
    #[serde(rename = "controlled-ab-experiment", alias = "controlled-experiment")]
    ControlledExperiment,
    #[serde(rename = "architecture-tradeoff-debate", alias = "architecture-debate")]
    ArchitectureDebate,
    #[serde(rename = "fault-triage-triad", alias = "troubleshoot-trilogy")]
    TroubleshootTrilogy,
    #[serde(rename = "evolution-timeline")]
    EvolutionTimeline,
    #[serde(rename = "feynman-teachback")]
    FeynmanTeachback,
}

impl TeachingMoveId {
    pub const ALL: [TeachingMoveId; 14] = [
        Self::KeywordDecode,
        Self::MeetVariables,
        Self::StepDerivation,
        Self::FadedExample,
        Self::LivingFormula,
        Self::SpotlightReading,
        Self::PredictThenSee,
        Self::MisconceptionHunt,
        Self::CausalPuzzle,
        Self::ControlledExperiment,
        Self::ArchitectureDebate,
        Self::TroubleshootTrilogy,
        Self::EvolutionTimeline,
        Self::FeynmanTeachback,
    ];

    pub fn primitive(self) -> InteractionPrimitive {
        match self {
            Self::KeywordDecode
            | Self::MeetVariables
            | Self::SpotlightReading
            | Self::PredictThenSee
            | Self::MisconceptionHunt => InteractionPrimitive::Select,
            Self::CausalPuzzle | Self::TroubleshootTrilogy | Self::EvolutionTimeline => {
                InteractionPrimitive::Drag
            }
            Self::StepDerivation | Self::FadedExample => InteractionPrimitive::Fill,
            Self::LivingFormula | Self::ControlledExperiment => InteractionPrimitive::Tune,
            Self::ArchitectureDebate | Self::FeynmanTeachback => InteractionPrimitive::Speak,
        }
    }

    pub fn category(self) -> MoveCategory {
        match self {
            Self::KeywordDecode
            | Self::MeetVariables
            | Self::PredictThenSee
            | Self::EvolutionTimeline => MoveCategory::Explore,
            Self::SpotlightReading | Self::StepDerivation | Self::MisconceptionHunt => {
                MoveCategory::Read
            }
            Self::FadedExample
            | Self::LivingFormula
            | Self::CausalPuzzle
            | Self::ControlledExperiment
            | Self::TroubleshootTrilogy => MoveCategory::Practice,
            Self::ArchitectureDebate | Self::FeynmanTeachback => MoveCategory::Express,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::KeywordDecode => "關鍵詞解碼",
            Self::MeetVariables => "認識變數",
            Self::StepDerivation => "逐步理論推導",
            Self::FadedExample => "漸隱範例填空",
            Self::LivingFormula => "活公式調參",
            Self::SpotlightReading => "聚光跟著閱讀",
            Self::PredictThenSee => "先猜再看",
            Self::MisconceptionHunt => "迷思捉錯",
            Self::CausalPuzzle => "系統因果拼圖",
            Self::ControlledExperiment => "控制變因對照實驗",
            Self::ArchitectureDebate => "架構權衡辯論",
            Self::TroubleshootTrilogy => "故障排查三部曲",
            Self::EvolutionTimeline => "演化時間線",
            Self::FeynmanTeachback => "費曼回授",
        }
    }

    pub fn default_fallback(self) -> Self {
        match self {
            Self::KeywordDecode => Self::SpotlightReading,
            Self::MeetVariables => Self::LivingFormula,
            Self::StepDerivation => Self::FadedExample,
            Self::FadedExample => Self::CausalPuzzle,
            Self::LivingFormula => Self::ControlledExperiment,
            Self::SpotlightReading => Self::KeywordDecode,
            Self::PredictThenSee => Self::MisconceptionHunt,
            Self::MisconceptionHunt => Self::PredictThenSee,
            Self::CausalPuzzle => Self::FadedExample,
            Self::ControlledExperiment => Self::LivingFormula,
            Self::ArchitectureDebate => Self::FeynmanTeachback,
            Self::TroubleshootTrilogy => Self::CausalPuzzle,
            Self::EvolutionTimeline => Self::SpotlightReading,
            Self::FeynmanTeachback => Self::MisconceptionHunt,
        }
    }

    pub fn to_contract(self) -> crate::schema::PedagogyMoveId {
        use crate::schema::PedagogyMoveId as M;
        match self {
            Self::KeywordDecode => M::KeywordDecode,
            Self::MeetVariables => M::VariableIntro,
            Self::StepDerivation => M::StepwiseDerivation,
            Self::FadedExample => M::FadedWorkedExample,
            Self::LivingFormula => M::LivingEquationTune,
            Self::SpotlightReading => M::SpotlightReading,
            Self::PredictThenSee => M::PredictBeforeReveal,
            Self::MisconceptionHunt => M::MisconceptionBugHunt,
            Self::CausalPuzzle => M::CausalSystemPuzzle,
            Self::ControlledExperiment => M::ControlledAbExperiment,
            Self::ArchitectureDebate => M::ArchitectureTradeoffDebate,
            Self::TroubleshootTrilogy => M::FaultTriageTriad,
            Self::EvolutionTimeline => M::EvolutionTimeline,
            Self::FeynmanTeachback => M::FeynmanTeachback,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LessonGenStatus {
    Skeleton,
    Queued,
    Generating,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeywordNode {
    pub id: String,
    pub term: String,
    pub summary: String,
    #[serde(default = "default_true")]
    pub essential: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionNode {
    pub id: String,
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub keyword_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterNode {
    pub id: String,
    pub title: String,
    pub goal: String,
    #[serde(default)]
    pub sections: Vec<SectionNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatMoveSlot {
    pub primary: TeachingMoveId,
    pub fallback: TeachingMoveId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonV2 {
    pub id: String,
    pub title: String,
    pub mode: LessonMode,
    pub move_primary: TeachingMoveId,
    pub move_fallback: TeachingMoveId,
    #[serde(default)]
    pub section_ids: Vec<String>,
    #[serde(default)]
    pub keyword_ids: Vec<String>,
    #[serde(default)]
    pub prereqs: Vec<String>,
    pub facility_id: String,
    pub status: LessonGenStatus,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub beat_moves: Vec<BeatMoveSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseNode {
    pub id: String,
    pub title: String,
    pub mode: CourseTrackMode,
    #[serde(default)]
    pub domain_tags: Vec<String>,
    #[serde(default)]
    pub prereq_course_ids: Vec<String>,
    #[serde(default)]
    pub bridge_pages: Vec<ManualBridgePage>,
    #[serde(default)]
    pub keywords: Vec<KeywordNode>,
    #[serde(default)]
    pub chapters: Vec<ChapterNode>,
    #[serde(default)]
    pub lessons: Vec<LessonV2>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Program {
    pub schema: String,
    pub id: String,
    pub version: u32,
    pub title: String,
    pub domain: String,
    pub goal: String,
    #[serde(default)]
    pub is_large_domain: bool,
    #[serde(default)]
    pub courses: Vec<CourseNode>,
}

impl Program {
    /// Project this rich curriculum program into the frozen M0 flat contract `schema::ProgramNode`.
    pub fn to_contract_node(&self) -> crate::schema::ProgramNode {
        let mut courses = Vec::new();
        let mut chapters = Vec::new();
        let mut sections = Vec::new();
        let mut keywords = Vec::new();
        let mut lessons = Vec::new();

        for c in &self.courses {
            let mode = match c.mode {
                CourseTrackMode::Spiral => crate::schema::CourseMode::Spiral,
                CourseTrackMode::Textbook => crate::schema::CourseMode::Textbook,
            };
            courses.push(crate::schema::CourseNode {
                id: c.id.clone(),
                program_id: self.id.clone(),
                title: c.title.clone(),
                mode,
                prereq_course_ids: c.prereq_course_ids.clone(),
                chapter_ids: c.chapters.iter().map(|ch| ch.id.clone()).collect(),
                tags: c.domain_tags.clone(),
            });
            for (ch_idx, ch) in c.chapters.iter().enumerate() {
                chapters.push(crate::schema::ChapterNode {
                    id: ch.id.clone(),
                    course_id: c.id.clone(),
                    order: (ch_idx + 1) as u32,
                    title: ch.title.clone(),
                    section_ids: ch.sections.iter().map(|s| s.id.clone()).collect(),
                });
                for sec in &ch.sections {
                    sections.push(crate::schema::SectionNode {
                        id: sec.id.clone(),
                        chapter_id: ch.id.clone(),
                        title: sec.title.clone(),
                        summary_zh: sec.summary.clone(),
                        keyword_ids: sec.keyword_ids.clone(),
                    });
                }
            }
            for kw in &c.keywords {
                let sec_id = c
                    .chapters
                    .iter()
                    .flat_map(|ch| ch.sections.iter())
                    .find(|s| s.keyword_ids.contains(&kw.id))
                    .map(|s| s.id.clone())
                    .unwrap_or_default();
                keywords.push(crate::schema::KeywordNode {
                    id: kw.id.clone(),
                    term: kw.term.clone(),
                    summary_zh: kw.summary.clone(),
                    section_id: sec_id,
                });
            }
            for l in &c.lessons {
                lessons.push(crate::schema::LessonV2 {
                    id: l.id.clone(),
                    course_id: c.id.clone(),
                    title: l.title.clone(),
                    mode,
                    move_primary: l.move_primary.to_contract(),
                    move_fallback: l.move_fallback.to_contract(),
                    section_ids: l.section_ids.clone(),
                    keyword_ids: l.keyword_ids.clone(),
                    prereqs: l.prereqs.clone(),
                    facility_id: l.facility_id.clone(),
                    status: match l.status {
                        LessonGenStatus::Skeleton | LessonGenStatus::Queued => {
                            crate::schema::LessonStatus::Planned
                        }
                        LessonGenStatus::Generating => crate::schema::LessonStatus::Generating,
                        LessonGenStatus::Ready => crate::schema::LessonStatus::Ready,
                        LessonGenStatus::Failed => crate::schema::LessonStatus::Failed,
                    },
                });
            }
        }

        crate::schema::ProgramNode {
            id: self.id.clone(),
            title: self.title.clone(),
            goal: self.goal.clone(),
            courses,
            chapters,
            sections,
            keywords,
            lessons,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CourseSourceKind {
    LReader,
    Oral,
    Paper,
    Pdf,
    Topic,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseSourceInput {
    pub kind: CourseSourceKind,
    pub label: String,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub excerpt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseRequest {
    pub topic: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default)]
    pub track_mode: Option<CourseTrackMode>,
    #[serde(default)]
    pub sources: Vec<CourseSourceInput>,
    #[serde(default)]
    pub is_large_domain: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageReport {
    pub total_sections: usize,
    pub covered_sections: usize,
    pub total_keywords: usize,
    pub covered_keywords: usize,
    pub patched_lessons: Vec<String>,
    pub missing_sections: Vec<String>,
    pub missing_keywords: Vec<String>,
    pub full_coverage: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramValidationReport {
    pub passed: bool,
    pub gates: Vec<SyllabusGateResult>,
    pub course_count: usize,
    pub lesson_count: usize,
    pub coverage: CoverageReport,
}

/// Compile a constructive 5–7 beat sequence for one lesson obeying all M3 rhythm rules:
/// - 5..=7 beats, >= 4 distinct moves
/// - Adjacent beats NEVER use the same primary move
/// - Every window of 3 beats contains >= 1 Practice move
/// - SpotlightReading appears <= 2 times
/// - Every beat has a distinct fallback move
pub fn compile_lesson_beat_rhythm(
    mode: LessonMode,
    primary: TeachingMoveId,
    fallback: TeachingMoveId,
    target_beats: usize,
) -> Vec<BeatMoveSlot> {
    let n = target_beats.clamp(5, 7);
    let template: &[TeachingMoveId] = match mode {
        LessonMode::Concept => &[
            TeachingMoveId::KeywordDecode,
            TeachingMoveId::PredictThenSee,
            TeachingMoveId::FadedExample,
            TeachingMoveId::MeetVariables,
            TeachingMoveId::CausalPuzzle,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::FeynmanTeachback,
        ],
        LessonMode::Reading => &[
            TeachingMoveId::EvolutionTimeline,
            TeachingMoveId::SpotlightReading,
            TeachingMoveId::CausalPuzzle,
            TeachingMoveId::SpotlightReading,
            TeachingMoveId::FadedExample,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::FeynmanTeachback,
        ],
        LessonMode::Lab => &[
            TeachingMoveId::PredictThenSee,
            TeachingMoveId::LivingFormula,
            TeachingMoveId::StepDerivation,
            TeachingMoveId::ControlledExperiment,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::FadedExample,
            TeachingMoveId::FeynmanTeachback,
        ],
        LessonMode::Build => &[
            TeachingMoveId::KeywordDecode,
            TeachingMoveId::StepDerivation,
            TeachingMoveId::FadedExample,
            TeachingMoveId::CausalPuzzle,
            TeachingMoveId::ControlledExperiment,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::FeynmanTeachback,
        ],
        LessonMode::Debug => &[
            TeachingMoveId::PredictThenSee,
            TeachingMoveId::TroubleshootTrilogy,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::CausalPuzzle,
            TeachingMoveId::ControlledExperiment,
            TeachingMoveId::FeynmanTeachback,
            TeachingMoveId::StepDerivation,
        ],
        LessonMode::Debate => &[
            TeachingMoveId::EvolutionTimeline,
            TeachingMoveId::SpotlightReading,
            TeachingMoveId::CausalPuzzle,
            TeachingMoveId::ArchitectureDebate,
            TeachingMoveId::ControlledExperiment,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::FeynmanTeachback,
        ],
        LessonMode::Review => &[
            TeachingMoveId::KeywordDecode,
            TeachingMoveId::MisconceptionHunt,
            TeachingMoveId::CausalPuzzle,
            TeachingMoveId::FadedExample,
            TeachingMoveId::FeynmanTeachback,
            TeachingMoveId::PredictThenSee,
            TeachingMoveId::ControlledExperiment,
        ],
    };

    let mut chosen: Vec<TeachingMoveId> = template.iter().copied().take(n).collect();
    if chosen[0] != primary {
        if let Some(pos) = chosen.iter().position(|&m| m == primary) {
            chosen.swap(0, pos);
        } else {
            chosen[0] = primary;
        }
    }

    // Repair any adjacent duplicates or missing practice-per-3-beats deterministically.
    for i in 1..chosen.len() {
        if chosen[i] == chosen[i - 1] {
            chosen[i] = chosen[i].default_fallback();
        }
    }
    let practice_cycle = [
        TeachingMoveId::FadedExample,
        TeachingMoveId::CausalPuzzle,
        TeachingMoveId::LivingFormula,
        TeachingMoveId::ControlledExperiment,
        TeachingMoveId::TroubleshootTrilogy,
    ];
    let mut p_idx = 0usize;
    for w in 0..=chosen.len().saturating_sub(3) {
        if !chosen[w..w + 3].iter().any(|m| m.category() == MoveCategory::Practice) {
            let mut candidate = practice_cycle[p_idx % practice_cycle.len()];
            p_idx += 1;
            let idx = w + 2;
            if idx > 0 && chosen[idx - 1] == candidate {
                candidate = practice_cycle[p_idx % practice_cycle.len()];
                p_idx += 1;
            }
            chosen[idx] = candidate;
        }
    }
    // Cap SpotlightReading at <= 2
    let mut spotlights = 0usize;
    for i in 0..chosen.len() {
        if chosen[i] == TeachingMoveId::SpotlightReading {
            spotlights += 1;
            if spotlights > 2 {
                chosen[i] = TeachingMoveId::KeywordDecode;
            }
        }
    }
    // Final adjacent-duplicate guard
    for i in 1..chosen.len() {
        if chosen[i] == chosen[i - 1] {
            let alt = chosen[i].default_fallback();
            chosen[i] = if i + 1 < chosen.len() && chosen[i + 1] == alt {
                alt.default_fallback()
            } else {
                alt
            };
        }
    }

    chosen
        .into_iter()
        .enumerate()
        .map(|(i, m)| {
            let fb = if i == 0 && fallback != m {
                fallback
            } else {
                m.default_fallback()
            };
            BeatMoveSlot {
                primary: m,
                fallback: if fb == m { m.default_fallback() } else { fb },
            }
        })
        .collect()
}

/// Assign each lesson's `facility_id` via `match_facilities_for_tags`, honoring the full 24-building
/// NTU campus map and enforcing at most 2 consecutive lessons in the same facility for cross-college round-trips.
pub fn assign_facilities_for_lessons(
    course_id: &str,
    course_title: &str,
    domain_tags: &[String],
    lessons: &mut [LessonV2],
    facilities: &[CampusFacility],
) {
    let mut expanded: Vec<CampusFacility> = if facilities.is_empty() {
        default_campus_facilities()
    } else {
        facilities.to_vec()
    };
    // Augment with the 24-building NTU CampusMap so college halls (dept-csie, dept-math, dept-ee,
    // dept-me, central-library, etc.) participate in real cross-college routing!
    for b in default_campus_map().buildings {
        if !expanded.iter().any(|f| f.id == b.id) {
            let mut tags = b.tags;
            tags.push(b.id.clone());
            expanded.push(CampusFacility {
                id: b.id,
                title: b.title,
                summary: b.visual_diff.npc_role_label,
                template_id: format!("{:?}", b.template_id).to_lowercase(),
                tags,
                status: FacilityStatus::Active,
                phase: 1,
                grid_width: b.footprint[0].round().max(4.0) as u32,
                grid_depth: b.footprint[1].round().max(4.0) as u32,
                resident_npcs: vec![],
            });
        }
    }
    let facilities = expanded;
    let non_home: Vec<&CampusFacility> = facilities
        .iter()
        .filter(|f| f.id != "home-base")
        .collect();
    let fallback_pair = [
        non_home
            .iter()
            .find(|f| f.id == "digital-lecture-hall")
            .or_else(|| non_home.first())
            .map(|f| f.id.clone())
            .unwrap_or_else(|| "digital-lecture-hall".into()),
        non_home
            .iter()
            .find(|f| f.id == "supercompute-datacenter")
            .or_else(|| non_home.get(1))
            .map(|f| f.id.clone())
            .unwrap_or_else(|| "supercompute-datacenter".into()),
    ];

    let mut prev1: Option<String> = None;
    let mut prev2: Option<String> = None;

    for lesson in lessons.iter_mut() {
        let mut required_tags: Vec<String> = lesson
            .mode
            .default_tags()
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for t in &lesson.tags {
            if !required_tags.contains(t) {
                required_tags.push(t.clone());
            }
        }
        for t in domain_tags {
            if !required_tags.contains(t) {
                required_tags.push(t.clone());
            }
        }

        let report = match_facilities_for_tags(
            &FacilityMatchRequest {
                course_id: course_id.to_string(),
                course_title: course_title.to_string(),
                required_tags,
            },
            &facilities,
        );

        // Rank matching facilities: explicit lesson facility/college tag affinity first,
        // then mode affinity, then active status & match count.
        let mut candidates: Vec<(i32, String)> = report
            .reused_facilities
            .iter()
            .filter(|h| h.facility_id != "home-base")
            .map(|h| {
                let mut score = (h.matched_tags.len() as i32) * 10;
                if lesson.tags.iter().any(|t| t == &h.facility_id) {
                    score += 80;
                } else if h.matched_tags.iter().any(|t| lesson.tags.contains(t)) {
                    score += 25;
                }
                if h.active {
                    score += 5;
                }
                let is_theory = matches!(lesson.mode, LessonMode::Concept | LessonMode::Reading);
                let is_lab = matches!(lesson.mode, LessonMode::Lab | LessonMode::Build | LessonMode::Debug);
                if is_theory && (h.facility_id == "digital-lecture-hall" || h.facility_id == "dept-math" || h.facility_id == "central-library") {
                    score += 18;
                }
                if is_lab && (h.facility_id == "supercompute-datacenter" || h.facility_id == "dept-csie" || h.facility_id == "robotics-foundry" || h.facility_id == "dept-ee") {
                    score += 18;
                }
                if lesson.mode == LessonMode::Debate && (h.facility_id == "philosophy-salon" || h.facility_id == "dept-phil" || h.facility_id == "central-library") {
                    score += 15;
                }
                (score, h.facility_id.clone())
            })
            .collect();
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let streak_blocked = prev1.as_ref().is_some_and(|p1| prev2.as_ref() == Some(p1));
        let blocked_id = if streak_blocked { prev1.as_deref() } else { None };

        let picked = candidates
            .iter()
            .map(|(_, id)| id.as_str())
            .find(|&id| Some(id) != blocked_id)
            .or_else(|| {
                fallback_pair
                    .iter()
                    .map(String::as_str)
                    .find(|&id| Some(id) != blocked_id)
            })
            .or_else(|| candidates.first().map(|(_, id)| id.as_str()))
            .unwrap_or("digital-lecture-hall")
            .to_string();

        lesson.facility_id = picked.clone();
        prev2 = prev1;
        prev1 = Some(picked);
    }
}

/// Programmatic Phase 1 coverage checker + automatic gap patcher.
/// Any section or essential keyword omitted from `course.lessons` gets patched into a
/// new lesson (or attached cleanly) so coverage reaches 100%, then facilities & beats are normalized.
pub fn verify_and_patch_coverage(
    program: &mut Program,
    facilities: &[CampusFacility],
) -> CoverageReport {
    let mut total_sections = 0usize;
    let mut total_keywords = 0usize;
    let mut patched_lessons = Vec::new();

    for course in &mut program.courses {
        let all_sections: Vec<&SectionNode> = course
            .chapters
            .iter()
            .flat_map(|ch| ch.sections.iter())
            .collect();
        let all_essential_kw: Vec<&KeywordNode> = course
            .keywords
            .iter()
            .filter(|k| k.essential)
            .collect();

        total_sections += all_sections.len();
        total_keywords += all_essential_kw.len();

        let mut cov_sec: BTreeSet<String> = course
            .lessons
            .iter()
            .flat_map(|l| l.section_ids.iter().cloned())
            .collect();
        let mut cov_kw: BTreeSet<String> = course
            .lessons
            .iter()
            .flat_map(|l| l.keyword_ids.iter().cloned())
            .collect();

        let uncov_secs: Vec<(String, String, Vec<String>)> = all_sections
            .iter()
            .filter(|s| !cov_sec.contains(&s.id))
            .map(|s| (s.id.clone(), s.title.clone(), s.keyword_ids.clone()))
            .collect();

        // Patch uncovered sections in chunks of <= 2 sections per bridging lesson.
        for (chunk_idx, chunk) in uncov_secs.chunks(2).enumerate() {
            let lid = format!("{}-patch-s{:02}", course.id, chunk_idx + 1);
            let sec_ids: Vec<String> = chunk.iter().map(|(id, _, _)| id.clone()).collect();
            let kw_ids: Vec<String> = chunk
                .iter()
                .flat_map(|(_, _, ks)| ks.iter().cloned())
                .collect();
            let prereqs: Vec<String> = course.lessons.last().map(|l| vec![l.id.clone()]).unwrap_or_default();
            let mode = match course.lessons.last().map(|l| l.mode) {
                Some(LessonMode::Concept) => LessonMode::Lab,
                _ => LessonMode::Concept,
            };
            let (mp, mf) = if mode == LessonMode::Lab {
                (TeachingMoveId::FadedExample, TeachingMoveId::LivingFormula)
            } else {
                (TeachingMoveId::KeywordDecode, TeachingMoveId::SpotlightReading)
            };
            for s in &sec_ids {
                cov_sec.insert(s.clone());
            }
            for k in &kw_ids {
                cov_kw.insert(k.clone());
            }
            course.lessons.push(LessonV2 {
                id: lid.clone(),
                title: format!("補齊章節：{}", chunk[0].1),
                mode,
                move_primary: mp,
                move_fallback: mf,
                section_ids: sec_ids,
                keyword_ids: kw_ids,
                prereqs,
                facility_id: String::new(),
                status: LessonGenStatus::Skeleton,
                tags: course.domain_tags.clone(),
                beat_moves: compile_lesson_beat_rhythm(mode, mp, mf, 5),
            });
            patched_lessons.push(lid);
        }

        // Patch any remaining essential keywords not covered by any lesson.
        let uncov_kws: Vec<String> = all_essential_kw
            .iter()
            .filter(|k| !cov_kw.contains(&k.id))
            .map(|k| k.id.clone())
            .collect();
        if !uncov_kws.is_empty() {
            let lid = format!("{}-patch-kw", course.id);
            let prereqs: Vec<String> = course.lessons.last().map(|l| vec![l.id.clone()]).unwrap_or_default();
            let mode = LessonMode::Review;
            let mp = TeachingMoveId::KeywordDecode;
            let mf = TeachingMoveId::FeynmanTeachback;
            course.lessons.push(LessonV2 {
                id: lid.clone(),
                title: "核心詞彙補齊與統整".into(),
                mode,
                move_primary: mp,
                move_fallback: mf,
                section_ids: vec![],
                keyword_ids: uncov_kws,
                prereqs,
                facility_id: String::new(),
                status: LessonGenStatus::Skeleton,
                tags: course.domain_tags.clone(),
                beat_moves: compile_lesson_beat_rhythm(mode, mp, mf, 5),
            });
            patched_lessons.push(lid);
        }

        // Ensure every lesson has valid constructive beat moves and alternating facility_id.
        for lesson in &mut course.lessons {
            if lesson.beat_moves.len() < 5 {
                lesson.beat_moves = compile_lesson_beat_rhythm(
                    lesson.mode,
                    lesson.move_primary,
                    lesson.move_fallback,
                    5,
                );
            }
        }
        assign_facilities_for_lessons(
            &course.id,
            &course.title,
            &course.domain_tags,
            &mut course.lessons,
            facilities,
        );
    }

    // Recompute final coverage metrics.
    let mut covered_sections = 0usize;
    let mut covered_keywords = 0usize;
    let mut missing_sections = Vec::new();
    let mut missing_keywords = Vec::new();

    for course in &program.courses {
        let cov_sec: BTreeSet<&str> = course
            .lessons
            .iter()
            .flat_map(|l| l.section_ids.iter().map(String::as_str))
            .collect();
        let cov_kw: BTreeSet<&str> = course
            .lessons
            .iter()
            .flat_map(|l| l.keyword_ids.iter().map(String::as_str))
            .collect();
        for ch in &course.chapters {
            for sec in &ch.sections {
                if cov_sec.contains(sec.id.as_str()) {
                    covered_sections += 1;
                } else {
                    missing_sections.push(sec.id.clone());
                }
            }
        }
        for kw in course.keywords.iter().filter(|k| k.essential) {
            if cov_kw.contains(kw.id.as_str()) {
                covered_keywords += 1;
            } else {
                missing_keywords.push(kw.id.clone());
            }
        }
    }

    CoverageReport {
        total_sections,
        covered_sections,
        total_keywords,
        covered_keywords,
        patched_lessons,
        full_coverage: missing_sections.is_empty() && missing_keywords.is_empty(),
        missing_sections,
        missing_keywords,
    }
}

/// Deterministic M3 Program validator covering spiral gates, P4 large-domain vs application-course
/// rules, facility alternation (<= 2 consecutive), coverage, and 14-move beat rhythm.
pub fn validate_program(program: &Program) -> ProgramValidationReport {
    let mut gates = Vec::new();

    // 1. Course-level DAG & Lesson-level DAG
    let course_ids: BTreeSet<&str> = program.courses.iter().map(|c| c.id.as_str()).collect();
    let mut dag_errors = Vec::new();

    let mut c_indeg: BTreeMap<&str, usize> = BTreeMap::new();
    let mut c_adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for c in &program.courses {
        c_indeg.entry(c.id.as_str()).or_insert(0);
        for p in &c.prereq_course_ids {
            if !course_ids.contains(p.as_str()) {
                // External prerequisite course reference is allowed if prefixed with `ext:` or another program;
                // within the same program missing ids are flagged only if not marked external.
                if !p.starts_with("ext:") {
                    dag_errors.push(format!("子課程 {} 引用不存在的先修子課程 {}", c.id, p));
                }
            } else {
                c_adj.entry(p.as_str()).or_default().push(c.id.as_str());
                *c_indeg.entry(c.id.as_str()).or_insert(0) += 1;
            }
        }
    }
    let mut cq: VecDeque<&str> = c_indeg
        .iter()
        .filter(|&(_, &d)| d == 0)
        .map(|(&k, _)| k)
        .collect();
    let mut c_vis = 0usize;
    while let Some(u) = cq.pop_front() {
        c_vis += 1;
        if let Some(ns) = c_adj.get(u) {
            for &v in ns {
                if let Some(d) = c_indeg.get_mut(v) {
                    *d -= 1;
                    if *d == 0 {
                        cq.push_back(v);
                    }
                }
            }
        }
    }
    if c_vis != program.courses.len() {
        dag_errors.push("子課程先修依賴存在循環".into());
    }

    let mut debug_errors = Vec::new();
    let mut mode_streak_errors = Vec::new();
    let mut facility_streak_errors = Vec::new();
    let mut rhythm_errors = Vec::new();
    let mut total_lessons = 0usize;

    for course in &program.courses {
        total_lessons += course.lessons.len();
        let lmap: BTreeMap<&str, &LessonV2> = course.lessons.iter().map(|l| (l.id.as_str(), l)).collect();
        let mut l_indeg: BTreeMap<&str, usize> = BTreeMap::new();
        let mut l_adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for l in &course.lessons {
            l_indeg.entry(l.id.as_str()).or_insert(0);
            for p in &l.prereqs {
                if !lmap.contains_key(p.as_str()) {
                    dag_errors.push(format!("課程 {} 的課次 {} 引用不存在前置 {}", course.id, l.id, p));
                } else {
                    l_adj.entry(p.as_str()).or_default().push(l.id.as_str());
                    *l_indeg.entry(l.id.as_str()).or_insert(0) += 1;
                }
            }
        }
        let mut lq: VecDeque<&str> = l_indeg
            .iter()
            .filter(|&(_, &d)| d == 0)
            .map(|(&k, _)| k)
            .collect();
        let mut l_vis = 0usize;
        while let Some(u) = lq.pop_front() {
            l_vis += 1;
            if let Some(ns) = l_adj.get(u) {
                for &v in ns {
                    if let Some(d) = l_indeg.get_mut(v) {
                        *d -= 1;
                        if *d == 0 {
                            lq.push_back(v);
                        }
                    }
                }
            }
        }
        if l_vis != course.lessons.len() {
            dag_errors.push(format!("課程 {} 內部課次存在依賴循環", course.id));
        }

        // Ancestors helper for spiral Debug gate
        let ancestors = |start: &str| -> BTreeSet<&str> {
            let mut seen = BTreeSet::new();
            let mut stack = vec![start];
            while let Some(cur) = stack.pop() {
                if let Some(l) = lmap.get(cur) {
                    for p in &l.prereqs {
                        if seen.insert(p.as_str()) {
                            stack.push(p.as_str());
                        }
                    }
                }
            }
            seen
        };

        for (idx, l) in course.lessons.iter().enumerate() {
            if l.mode == LessonMode::Debug {
                let anc = ancestors(&l.id);
                let has_taught = anc
                    .iter()
                    .filter_map(|id| lmap.get(id))
                    .any(|a| a.mode.is_taught())
                    || course.lessons[..idx].iter().any(|a| a.mode.is_taught());
                let has_hands_on = anc
                    .iter()
                    .filter_map(|id| lmap.get(id))
                    .any(|a| a.mode.is_hands_on())
                    || course.lessons[..idx].iter().any(|a| a.mode.is_hands_on());
                if !(has_taught && has_hands_on) {
                    debug_errors.push(format!("{}:{}", course.id, l.id));
                }
            }

            // Rhythm check on beat_moves
            if !(5..=7).contains(&l.beat_moves.len()) {
                rhythm_errors.push(format!("{} 段數 {} 不在 5–7", l.id, l.beat_moves.len()));
            } else {
                let distinct: BTreeSet<TeachingMoveId> =
                    l.beat_moves.iter().map(|b| b.primary).collect();
                if distinct.len() < 4 {
                    rhythm_errors.push(format!("{} 僅 {} 種招式（需 ≥ 4）", l.id, distinct.len()));
                }
                if l.beat_moves.windows(2).any(|w| w[0].primary == w[1].primary) {
                    rhythm_errors.push(format!("{} 出現相鄰重複招式", l.id));
                }
                if l.beat_moves
                    .windows(3)
                    .any(|w| !w.iter().any(|b| b.primary.category() == MoveCategory::Practice))
                {
                    rhythm_errors.push(format!("{} 連續 3 段缺少動手招式", l.id));
                }
                if l.beat_moves
                    .iter()
                    .filter(|b| b.primary == TeachingMoveId::SpotlightReading)
                    .count()
                    > 2
                {
                    rhythm_errors.push(format!("{} 聚光閱讀超過 2 段", l.id));
                }
            }
        }

        // Same mode streak <= 2
        for w in course.lessons.windows(3) {
            if w[0].mode == w[1].mode && w[1].mode == w[2].mode {
                mode_streak_errors.push(format!("{} 連上 3 課同 mode {:?}", course.id, w[0].mode));
            }
        }

        // Same facility streak <= 2
        for w in course.lessons.windows(3) {
            if !w[0].facility_id.is_empty()
                && w[0].facility_id == w[1].facility_id
                && w[1].facility_id == w[2].facility_id
            {
                facility_streak_errors.push(format!(
                    "{} 在 {} 連上超過 2 課",
                    course.id, w[0].facility_id
                ));
            }
        }
    }

    gates.push(SyllabusGateResult {
        gate: "V2-DAG".into(),
        passed: dag_errors.is_empty(),
        detail: if dag_errors.is_empty() {
            format!("{} 門子課程與 {} 堂課皆形成無環 DAG", program.courses.len(), total_lessons)
        } else {
            dag_errors.join("；")
        },
    });
    gates.push(SyllabusGateResult {
        gate: "V2-SPIRAL-DEBUG".into(),
        passed: debug_errors.is_empty(),
        detail: if debug_errors.is_empty() {
            "所有排錯課前皆已完成講解與動手實作（支援螺旋多輪）".into()
        } else {
            format!("排錯前置不足：{}", debug_errors.join(", "))
        },
    });
    gates.push(SyllabusGateResult {
        gate: "V2-MODE-STREAK".into(),
        passed: mode_streak_errors.is_empty(),
        detail: if mode_streak_errors.is_empty() {
            "同 mode 連續課次皆 ≤ 2 課".into()
        } else {
            mode_streak_errors.join("；")
        },
    });
    gates.push(SyllabusGateResult {
        gate: "V2-FACILITY-STREAK".into(),
        passed: facility_streak_errors.is_empty(),
        detail: if facility_streak_errors.is_empty() {
            "派館同館連續課次皆 ≤ 2 課（達成跨館往返）".into()
        } else {
            facility_streak_errors.join("；")
        },
    });

    // Gate V2-P4-PREREQ
    let p4_ok = if program.is_large_domain {
        program.courses.len() >= 2 && program.courses.iter().any(|c| !c.prereq_course_ids.is_empty())
    } else {
        true
    };
    gates.push(SyllabusGateResult {
        gate: "V2-P4-PREREQ".into(),
        passed: p4_ok,
        detail: if program.is_large_domain {
            if p4_ok {
                "大領域已拆分真實先修子課程 DAG".into()
            } else {
                "大領域 Program 應至少包含 2 門具先修關係的子課程".into()
            }
        } else {
            "應用課以一頁橋接承接遠基礎，未阻塞主幹".into()
        },
    });

    // Coverage check (non-mutating inspection)
    let mut total_sections = 0usize;
    let mut covered_sections = 0usize;
    let mut total_keywords = 0usize;
    let mut covered_keywords = 0usize;
    let mut missing_sections = Vec::new();
    let mut missing_keywords = Vec::new();
    for course in &program.courses {
        let cov_sec: BTreeSet<&str> = course
            .lessons
            .iter()
            .flat_map(|l| l.section_ids.iter().map(String::as_str))
            .collect();
        let cov_kw: BTreeSet<&str> = course
            .lessons
            .iter()
            .flat_map(|l| l.keyword_ids.iter().map(String::as_str))
            .collect();
        for ch in &course.chapters {
            for sec in &ch.sections {
                total_sections += 1;
                if cov_sec.contains(sec.id.as_str()) {
                    covered_sections += 1;
                } else {
                    missing_sections.push(sec.id.clone());
                }
            }
        }
        for kw in course.keywords.iter().filter(|k| k.essential) {
            total_keywords += 1;
            if cov_kw.contains(kw.id.as_str()) {
                covered_keywords += 1;
            } else {
                missing_keywords.push(kw.id.clone());
            }
        }
    }
    let coverage = CoverageReport {
        total_sections,
        covered_sections,
        total_keywords,
        covered_keywords,
        patched_lessons: vec![],
        full_coverage: missing_sections.is_empty() && missing_keywords.is_empty(),
        missing_sections,
        missing_keywords,
    };
    gates.push(SyllabusGateResult {
        gate: "V2-COVERAGE".into(),
        passed: coverage.full_coverage,
        detail: if coverage.full_coverage {
            format!(
                "章節 {}/{} 與關鍵詞 {}/{} 覆蓋率 100%",
                coverage.covered_sections,
                coverage.total_sections,
                coverage.covered_keywords,
                coverage.total_keywords
            )
        } else {
            format!(
                "尚有未覆蓋章節 {:?} 或關鍵詞 {:?}",
                coverage.missing_sections, coverage.missing_keywords
            )
        },
    });
    gates.push(SyllabusGateResult {
        gate: "V2-RHYTHM".into(),
        passed: rhythm_errors.is_empty(),
        detail: if rhythm_errors.is_empty() {
            "全課次皆符合 14 招建構式節奏（5–7 段、≥4 招、不連重複、每 3 段必動手）".into()
        } else {
            rhythm_errors.join("；")
        },
    });

    let passed = gates.iter().all(|g| g.passed);
    ProgramValidationReport {
        passed,
        gates,
        course_count: program.courses.len(),
        lesson_count: total_lessons,
        coverage,
    }
}

// ── M4 Real-World Structural Verification Builders ───────────────────────────

fn kw(id: &str, term: &str, summary: &str) -> KeywordNode {
    KeywordNode {
        id: id.into(),
        term: term.into(),
        summary: summary.into(),
        essential: true,
    }
}

fn sec(id: &str, title: &str, summary: &str, kws: &[&str]) -> SectionNode {
    SectionNode {
        id: id.into(),
        title: title.into(),
        summary: summary.into(),
        keyword_ids: kws.iter().map(|s| (*s).into()).collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn lesson_v2(
    id: &str,
    title: &str,
    mode: LessonMode,
    primary: TeachingMoveId,
    fallback: TeachingMoveId,
    secs: &[&str],
    kws: &[&str],
    prereqs: &[&str],
    tags: &[&str],
) -> LessonV2 {
    LessonV2 {
        id: id.into(),
        title: title.into(),
        mode,
        move_primary: primary,
        move_fallback: fallback,
        section_ids: secs.iter().map(|s| (*s).into()).collect(),
        keyword_ids: kws.iter().map(|s| (*s).into()).collect(),
        prereqs: prereqs.iter().map(|s| (*s).into()).collect(),
        facility_id: String::new(),
        status: LessonGenStatus::Skeleton,
        tags: tags.iter().map(|s| (*s).into()).collect(),
        beat_moves: compile_lesson_beat_rhythm(mode, primary, fallback, 6),
    }
}

/// M4-1: KubeRay full L-Course v2 6-chapter Spiral Program (12 lessons, all 14 constructivist moves,
/// cross-college NTU route across dept-math / dept-csie / supercompute-datacenter / digital-lecture-hall / dept-ee,
/// and 1-page Kubernetes prerequisite bridge connecting cleanly to `k8s-campaign`).
pub fn build_kuberay_spiral_program(facilities: &[CampusFacility]) -> Program {
    let mut prog = Program {
        schema: PROGRAM_SCHEMA.into(),
        id: "prog-kuberay".into(),
        version: 2,
        title: "KubeRay 分散式 AI 算力實戰".into(),
        domain: "kuberay".into(),
        goal: "從 Ray Task/Actor 運算模型、KubeRay Operator/RayCluster、RayJob 與 RayServe 到 GPU Autoscaling、拓撲感知與生產級排錯全棧掌握".into(),
        is_large_domain: false,
        courses: vec![CourseNode {
            id: "kuberay-spiral".into(),
            title: "KubeRay 螺旋實戰課（六章完整版）".into(),
            mode: CourseTrackMode::Spiral,
            domain_tags: vec!["kuberay".into(), "compute-cluster".into(), "gpu-training".into(), "theory-seminar".into()],
            prereq_course_ids: vec![],
            bridge_pages: vec![ManualBridgePage {
                bridge_id: "bridge-k8s-crd-basics".into(),
                topic_zh: "Kubernetes Pod / Service / Headless / CRD 一頁速查".into(),
                why_needed_now: "KubeRay 透過 Operator 監看 RayCluster/RayJob/RayService CRD，並動態建立與調和 Head Service、Worker Pod 與 GPU Resource Limits。".into(),
                one_page_essence: vec![
                    "Pod 是最小排程單位且 IP 會隨重建漂移；Ray Head 透過固定 ClusterIP/Headless Service 讓所有 Worker 穩定連接 GCS（6379）".into(),
                    "CRD 定義宣告式規格，KubeRay Operator Reconcile 迴圈持續比對期望 Worker 數量與實際 Pod 落差".into(),
                    "nvidia.com/gpu Resource Limits 與 emptyDir(Memory) /dev/shm 掛載決定分散式訓練能否成功排程且不觸發 Plasma OOM".into(),
                ],
                target_future_district_id: "k8s-campaign".into(),
            }],
            keywords: vec![
                kw("kr-kw-task-actor", "Ray Task & Actor", "無狀態非同步遠端函式與有狀態分散式服務物件模型"),
                kw("kr-kw-object-store", "Plasma Object Store", "基於 /dev/shm 共享記憶體的零拷貝物件儲存層"),
                kw("kr-kw-operator", "KubeRay Operator", "監看 Ray CRD 並調和 Head/Worker Pod 與 Service 的 K8s 控制器"),
                kw("kr-kw-head", "Head Node & GCS", "維護全域叢集狀態、Actor 表與任務元資料的中控節點"),
                kw("kr-kw-raycluster", "RayCluster CRD", "宣告式定義 headGroupSpec 與多組 workerGroupSpecs 的資源規格"),
                kw("kr-kw-job", "RayJob & Submitter", "自動建立臨時叢集、提交訓練腳本並依 TTL 回收昂貴 GPU"),
                kw("kr-kw-serve", "RayServe & RayService", "支援模型組合 Deployment Graph 與零停機藍綠切換的線上推論"),
                kw("kr-kw-autoscaler", "Ray Autoscaler", "依待排程資源需求動態伸縮 Worker Group 並回寫 K8s replicas"),
                kw("kr-kw-topology", "GPU Topology & Gang Scheduling", "對齊 NVLink/IB 拓撲並以 Volcano/Yunikorn 防止分散訓練死鎖"),
                kw("kr-kw-oom", "Object Store OOM (/dev/shm)", "共享記憶體配額不足導致 Plasma 溢位與 Worker 被 OOMKill"),
                kw("kr-kw-gcs-ha", "GCS Fault Tolerance & Head Failover", "以外部 Redis 持久化 GCS 狀態避免 Head 重啟拖垮全叢集"),
                kw("kr-kw-tradeoff", "RayService vs K8s Deployment", "高密度多模型共置、動態批次與冷啟動權衡決策框架"),
            ],
            chapters: vec![
                ChapterNode {
                    id: "kr-ch1".into(),
                    title: "第 1 章：Ray 核心運算模型與零拷貝物件儲存".into(),
                    goal: "理解 Task/Actor 抽象與 Plasma 共享記憶體如何支撐分散式 AI 運算".into(),
                    sections: vec![
                        sec("kr-s1", "為何需要 KubeRay Operator 與 Ray 運算模型", "單機 Python 與靜態 YAML 無法承載動態分散式 Task/Actor 拓撲", &["kr-kw-task-actor", "kr-kw-operator"]),
                        sec("kr-s2", "Plasma Object Store 與 /dev/shm 零拷貝原理", "同節點 Worker 透過共享記憶體零序列化交換大型 Tensor", &["kr-kw-object-store"]),
                    ],
                },
                ChapterNode {
                    id: "kr-ch2".into(),
                    title: "第 2 章：KubeRay Operator、RayCluster CRD 與 K8s 橋接".into(),
                    goal: "掌握 Head/Worker 拓撲、Headless Service 連線與首輪實作排錯".into(),
                    sections: vec![
                        sec("kr-s3", "RayCluster CRD 規格與 Head/GCS 網路橋接", "拆解 headGroupSpec、workerGroupSpecs 與 6379/8265 埠分工", &["kr-kw-head", "kr-kw-raycluster"]),
                        sec("kr-s4", "首輪實戰排錯：GCS 斷線與 /dev/shm OOM", "用排查三部曲定位 Worker 連不上 Head 與 Plasma 共享記憶體爆掉", &["kr-kw-oom"]),
                    ],
                },
                ChapterNode {
                    id: "kr-ch3".into(),
                    title: "第 3 章：RayJob 批次訓練管線與自動回收".into(),
                    goal: "解決訓練結束後 GPU 閒置浪費，建立可重跑的批次生命週期".into(),
                    sections: vec![
                        sec("kr-s5", "RayJob Submitter 機制與 shutdownAfterJobFinishes", "管理臨時叢集建立、腳本提交、重試上限與 TTL 回收", &["kr-kw-job"]),
                    ],
                },
                ChapterNode {
                    id: "kr-ch4".into(),
                    title: "第 4 章：RayServe 與 RayService 線上推論架構".into(),
                    goal: "建構多模型 Deployment Graph 並實現零停機藍綠流量切換".into(),
                    sections: vec![
                        sec("kr-s6", "RayServe 請求路由與 RayService 零停機升級", "比較 pending/active 叢集雙軌驗證與無縫切換 Serve 流量", &["kr-kw-serve"]),
                    ],
                },
                ChapterNode {
                    id: "kr-ch5".into(),
                    title: "第 5 章：GPU Autoscaling、拓撲感知與 Gang Scheduling".into(),
                    goal: "調校彈性伸縮參數與多機 NVLink/RDMA 親和性，避免碎片化死鎖".into(),
                    sections: vec![
                        sec("kr-s7", "Autoscaler 控制迴圈與冷卻參數調參", "理解 upscalingMode、idleTimeoutSeconds 與擴縮震盪邊界", &["kr-kw-autoscaler"]),
                        sec("kr-s8", "GPU 拓撲親和與 Gang Scheduling 對照實驗", "驗證全有或全無排程如何消除多機訓練互卡死鎖", &["kr-kw-topology"]),
                    ],
                },
                ChapterNode {
                    id: "kr-ch6".into(),
                    title: "第 6 章：生產級高可用、Head Failover 與架構權衡".into(),
                    goal: "排查 Head 單點故障並完成 RayService vs 原生 K8s 架構辯論".into(),
                    sections: vec![
                        sec("kr-s9", "GCS Fault Tolerance 與 Head Failover 排錯", "設定外部 Redis HA 並驗證 Head Pod 重建時執行中任務存活", &["kr-kw-gcs-ha"]),
                        sec("kr-s10", "分散式推論架構權衡辯論與費曼統整", "綜合比較 RayService、vLLM Deployment 與異質 GPU 池取捨", &["kr-kw-tradeoff"]),
                    ],
                },
            ],
            lessons: vec![
                lesson_v2("kr-l1", "為何需要 KubeRay Operator 與 Ray 運算模型", LessonMode::Concept, TeachingMoveId::KeywordDecode, TeachingMoveId::EvolutionTimeline, &["kr-s1"], &["kr-kw-task-actor", "kr-kw-operator"], &[], &["dept-math", "theory-seminar"]),
                lesson_v2("kr-l2", "Plasma Object Store 與 /dev/shm 變數推導", LessonMode::Lab, TeachingMoveId::MeetVariables, TeachingMoveId::StepDerivation, &["kr-s2"], &["kr-kw-object-store"], &["kr-l1"], &["dept-csie", "kuberay"]),
                lesson_v2("kr-l3", "組裝首座 RayCluster CRD 與 Head/GCS 橋接", LessonMode::Build, TeachingMoveId::FadedExample, TeachingMoveId::CausalPuzzle, &["kr-s3"], &["kr-kw-head", "kr-kw-raycluster"], &["kr-l2"], &["supercompute-datacenter", "kuberay"]),
                lesson_v2("kr-l4", "首輪排錯：GCS 斷線與 /dev/shm Plasma OOM", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::MisconceptionHunt, &["kr-s4"], &["kr-kw-oom"], &["kr-l3"], &["supercompute-datacenter", "compute-cluster"]),
                // Spiral Round 2: RayJob & RayService
                lesson_v2("kr-l5", "RayJob 批次生命週期與演進脈絡", LessonMode::Reading, TeachingMoveId::EvolutionTimeline, TeachingMoveId::SpotlightReading, &["kr-s5"], &["kr-kw-job"], &["kr-l4"], &["digital-lecture-hall", "theory-seminar"]),
                lesson_v2("kr-l6", "實作 RayJob 自動提交與閒置 GPU 回收", LessonMode::Build, TeachingMoveId::CausalPuzzle, TeachingMoveId::FadedExample, &["kr-s5"], &["kr-kw-job"], &["kr-l5"], &["dept-csie", "kuberay"]),
                lesson_v2("kr-l7", "RayServe 聚光精讀與零停機藍綠切換預測", LessonMode::Reading, TeachingMoveId::SpotlightReading, TeachingMoveId::PredictThenSee, &["kr-s6"], &["kr-kw-serve"], &["kr-l6"], &["digital-lecture-hall", "theory-seminar"]),
                lesson_v2("kr-l8", "組裝 RayService 推論管線並抓出升級迷思", LessonMode::Lab, TeachingMoveId::MisconceptionHunt, TeachingMoveId::FadedExample, &["kr-s6"], &["kr-kw-serve"], &["kr-l7"], &["supercompute-datacenter", "gpu-training"]),
                // Spiral Round 3: GPU Autoscaling, Topology & Production HA
                lesson_v2("kr-l9", "GPU Autoscaler 擴縮曲線活公式調參", LessonMode::Lab, TeachingMoveId::LivingFormula, TeachingMoveId::StepDerivation, &["kr-s7"], &["kr-kw-autoscaler"], &["kr-l8"], &["dept-math", "algorithm-board"]),
                lesson_v2("kr-l10", "GPU 拓撲親和與 Gang Scheduling 對照實驗", LessonMode::Build, TeachingMoveId::ControlledExperiment, TeachingMoveId::PredictThenSee, &["kr-s8"], &["kr-kw-topology"], &["kr-l9"], &["dept-ee", "supercompute-datacenter"]),
                lesson_v2("kr-l11", "生產故障排查：Head Failover 與 GCS HA", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::CausalPuzzle, &["kr-s9"], &["kr-kw-gcs-ha"], &["kr-l10"], &["dept-csie", "compute-cluster"]),
                lesson_v2("kr-l12", "分散式推論架構權衡辯論與費曼總回授", LessonMode::Debate, TeachingMoveId::ArchitectureDebate, TeachingMoveId::FeynmanTeachback, &["kr-s10"], &["kr-kw-tradeoff"], &["kr-l11"], &["central-library", "theory-seminar"]),
            ],
        }],
    };
    verify_and_patch_coverage(&mut prog, facilities);
    prog
}

/// Alias matching the sprint brief naming for the 10-chapter Kubernetes foundational program.
pub fn build_kubernetes_foundational_program(facilities: &[CampusFacility]) -> Program {
    build_kubernetes_prereq_program(facilities)
}

/// M4-2: Full 10-Chapter Kubernetes L-Course v2 Program aligned 1-to-1 with `textbook-k8s-complete.md`
/// and seamlessly bridging upstream into KubeRay Operator (`prog-kuberay`).
pub fn build_kubernetes_prereq_program(facilities: &[CampusFacility]) -> Program {
    let mut prog = Program {
        schema: PROGRAM_SCHEMA.into(),
        id: "prog-kubernetes".into(),
        version: 2,
        title: "Kubernetes 容器調度與生產實戰（十章完整版）".into(),
        domain: "kubernetes".into(),
        goal: "從 Linux 容器底層、Pod 與控制平面、Workload、網路與儲存、RBAC 安全、排程與 HPA、Helm/CRD/Operator 到生產除錯三部曲完整掌握，直接銜接 KubeRay".into(),
        is_large_domain: false,
        courses: vec![CourseNode {
            id: "k8s-core".into(),
            title: "Kubernetes 完整十章螺旋課".into(),
            mode: CourseTrackMode::Spiral,
            domain_tags: vec!["k8s".into(), "compute-cluster".into(), "theory-seminar".into()],
            prereq_course_ids: vec![],
            bridge_pages: vec![ManualBridgePage {
                bridge_id: "bridge-linux-namespaces".into(),
                topic_zh: "Linux Namespace、cgroups v2 與 OverlayFS 一頁速查".into(),
                why_needed_now: "容器本質是受核心隔離與限流的 Linux 行程；理解底層隔離才能看懂 Pod 共享網路、CPU Throttling 與 OOMKill。".into(),
                one_page_essence: vec![
                    "PID/NET/IPC/MNT/UTS Namespace 決定行程看得到的世界，Pause 容器替整個 Pod 撐起共享網路命名空間".into(),
                    "cgroups v2 強制 CPU 配額（觸發 CFS Throttling）與記憶體上限（超過即由核心 OOMKiller 終止，Exit Code 137）".into(),
                    "OverlayFS 採唯讀鏡像層（lowerdir）＋可寫容器層（upperdir）實現秒級啟動與寫時複製（CoW）".into(),
                ],
                target_future_district_id: "linux-kernel".into(),
            }],
            keywords: vec![
                kw("k8s-kw-container-iso", "Namespace / cgroups / OverlayFS", "容器行程視角隔離、資源限流與分層檔案系統基礎"),
                kw("k8s-kw-pod-reconcile", "Pod & Watch/Reconcile 迴圈", "共享網路/IPC 的原子排程單位與期望狀態持續收斂機制"),
                kw("k8s-kw-apiserver-etcd", "kube-apiserver & etcd Raft MVCC", "控制平面唯一認證授權入口與分散式強一致真相庫"),
                kw("k8s-kw-scheduler-kubelet", "kube-scheduler & kubelet (CRI/CNI/CSI)", "Filter/Score 排程決策與節點代理執行容器標準介面"),
                kw("k8s-kw-workloads", "Deployment / StatefulSet / DaemonSet / Job", "無狀態滾動更新、有狀態穩定網路識別與常駐/批次控制器"),
                kw("k8s-kw-networking", "CNI / Service / CoreDNS / Gateway API / NetworkPolicy", "扁平 Pod 網路、iptables/IPVS 負載平衡、內部 DNS 與微隔離"),
                kw("k8s-kw-storage", "PV / PVC / StorageClass & CSI", "宣告式持久卷綁定、動態配置與 StatefulSet VolumeClaimTemplates"),
                kw("k8s-kw-security", "ConfigMap / Secret / RBAC / PSS / Admission Webhook", "組態解耦、最小權限角色綁定與準入控制防線"),
                kw("k8s-kw-scheduling-hpa", "Requests/Limits / QoS / Affinity / Taints / PDB / HPA", "資源保證與節點親和調度、中斷預算與彈性水平伸縮"),
                kw("k8s-kw-crd-operator", "Helm / Kustomize / CRD & Operator Pattern", "套件模板與自訂資源控制器擴充，直接銜接 KubeRay Operator"),
                kw("k8s-kw-debug-trilogy", "Events / Describe / Logs / Ephemeral Debug", "系統化排查 CrashLoopBackOff、Pending、OOMKilled 與無 Endpoints"),
            ],
            chapters: vec![
                ChapterNode {
                    id: "k8s-ch01".into(),
                    title: "第 1 章：容器底層與編排本質".into(),
                    goal: "理解 Linux Namespace、cgroups v2、OverlayFS 與多機編排動機".into(),
                    sections: vec![sec("k8s-s01", "Linux 核心隔離與單機 Docker 瓶頸", "拆解 Namespace/cgroups/OverlayFS/OCI 與大規模失效痛點", &["k8s-kw-container-iso"])],
                },
                ChapterNode {
                    id: "k8s-ch02".into(),
                    title: "第 2 章：Pod 原子模型與宣告式 API".into(),
                    goal: "掌握 Pause 容器共享機制、YAML 四大欄位與 Watch/Reconcile 迴圈".into(),
                    sections: vec![sec("k8s-s02", "Pod 共享網路與期望狀態調和迴圈", "從 YAML 宣告式規格推導 kubectl apply 冪等收斂", &["k8s-kw-pod-reconcile"])],
                },
                ChapterNode {
                    id: "k8s-ch03".into(),
                    title: "第 3 章：Control Plane 與節點架構深度剖析".into(),
                    goal: "完整掌握 apiserver、etcd Raft MVCC、scheduler、kubelet 與 CRI/CNI/CSI".into(),
                    sections: vec![
                        sec("k8s-s03a", "kube-apiserver 認證授權準入與 etcd Raft", "為何所有讀寫必經唯一入口並依 MVCC 樂觀鎖防衝突", &["k8s-kw-apiserver-etcd"]),
                        sec("k8s-s03b", "kube-scheduler Filter/Score 與 kubelet 介面", "追蹤指令從終端機到 CRI/CNI/CSI 啟動容器的完整鏈路", &["k8s-kw-scheduler-kubelet"]),
                    ],
                },
                ChapterNode {
                    id: "k8s-ch04".into(),
                    title: "第 4 章：Workload 控制器家族".into(),
                    goal: "依業務狀態特性精準選用 Deployment、StatefulSet、DaemonSet 與 Job".into(),
                    sections: vec![sec("k8s-s04", "無狀態滾動更新 vs 有狀態有序部署", "對照 ReplicaSet、Deployment Rollback 與 StatefulSet 穩定主機名", &["k8s-kw-workloads"])],
                },
                ChapterNode {
                    id: "k8s-ch05".into(),
                    title: "第 5 章：網路模型與服務發現".into(),
                    goal: "貫通 CNI、Service、kube-proxy iptables/IPVS、CoreDNS、Gateway API 與 NetworkPolicy".into(),
                    sections: vec![sec("k8s-s05", "扁平網路、Service Endpoints 與零信任防火牆", "追蹤流量經 CoreDNS、ClusterIP/Headless 與 NetworkPolicy 的封包路徑", &["k8s-kw-networking"])],
                },
                ChapterNode {
                    id: "k8s-ch06".into(),
                    title: "第 6 章：儲存與有狀態系統".into(),
                    goal: "掌握 PV/PVC/StorageClass 動態配置、CSI 與資料持久化陷阱".into(),
                    sections: vec![sec("k8s-s06", "PV/PVC 宣告綁定與 VolumeClaimTemplates", "避開 ReclaimPolicy 誤刪與跨可用區掛載失敗陷阱", &["k8s-kw-storage"])],
                },
                ChapterNode {
                    id: "k8s-ch07".into(),
                    title: "第 7 章：組態、機密與安全治理".into(),
                    goal: "落實 ConfigMap/Secret 注入、RBAC 最小權限、PSS 與 Admission Webhooks".into(),
                    sections: vec![sec("k8s-s07", "RBAC 權限模型與 Pod Security Standards", "用 ServiceAccount + RoleBinding 與 Webhook 守住叢集安全邊界", &["k8s-kw-security"])],
                },
                ChapterNode {
                    id: "k8s-ch08".into(),
                    title: "第 8 章：排程策略、資源隔離與自動伸縮".into(),
                    goal: "精通 Requests/Limits、QoS、Affinity/Taints、PDB 與 HPA/VPA 伸縮公式".into(),
                    sections: vec![sec("k8s-s08", "QoS 分級、節點親和與 HPA 自動擴容調參", "辨別 CPU Throttling vs OOMKill 並驗證 HPA 目標副本公式", &["k8s-kw-scheduling-hpa"])],
                },
                ChapterNode {
                    id: "k8s-ch09".into(),
                    title: "第 9 章：套件管理與擴充生態（銜接 KubeRay）".into(),
                    goal: "比較 Helm 與 Kustomize，並深入 CRD 與 Operator Reconcile 實戰".into(),
                    sections: vec![sec("k8s-s09", "Helm/Kustomize 與 CRD Operator 擴充模式", "從自訂資源 Schema 到 Reconcile 迴圈，直接銜接 KubeRay Operator", &["k8s-kw-crd-operator"])],
                },
                ChapterNode {
                    id: "k8s-ch10".into(),
                    title: "第 10 章：可觀測性與真實生產除錯三部曲".into(),
                    goal: "建立從 Events、Describe、Logs 到 Ephemeral Container 的系統化排錯心法".into(),
                    sections: vec![sec("k8s-s10", "生產故障排查三部曲與全棧回授", "系統化定位 CrashLoopBackOff、Pending、OOMKilled、DNS 與無 Endpoints", &["k8s-kw-debug-trilogy"])],
                },
            ],
            lessons: vec![
                lesson_v2("k8s-l1", "容器底層隔離與多機編排痛點", LessonMode::Concept, TeachingMoveId::EvolutionTimeline, TeachingMoveId::KeywordDecode, &["k8s-s01"], &["k8s-kw-container-iso"], &[], &["digital-lecture-hall", "theory-seminar"]),
                lesson_v2("k8s-l2", "Pod 原子模型與宣告式 YAML 實作", LessonMode::Build, TeachingMoveId::FadedExample, TeachingMoveId::CausalPuzzle, &["k8s-s02"], &["k8s-kw-pod-reconcile"], &["k8s-l1"], &["dept-csie", "k8s"]),
                lesson_v2("k8s-l3", "Control Plane 總入口、etcd Raft 與排程鏈路", LessonMode::Concept, TeachingMoveId::StepDerivation, TeachingMoveId::PredictThenSee, &["k8s-s03a", "k8s-s03b"], &["k8s-kw-apiserver-etcd", "k8s-kw-scheduler-kubelet"], &["k8s-l2"], &["dept-math", "algorithm-board"]),
                lesson_v2("k8s-l4", "首輪排錯：節點失聯與控制平面指令流", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::MisconceptionHunt, &["k8s-s03b"], &["k8s-kw-scheduler-kubelet"], &["k8s-l3"], &["supercompute-datacenter", "compute-cluster"]),
                // Spiral Round 2: Workloads, Networking & Storage
                lesson_v2("k8s-l5", "Workload 控制器家族選型與滾動回滾", LessonMode::Reading, TeachingMoveId::SpotlightReading, TeachingMoveId::KeywordDecode, &["k8s-s04"], &["k8s-kw-workloads"], &["k8s-l4"], &["digital-lecture-hall", "theory-seminar"]),
                lesson_v2("k8s-l6", "服務發現拼圖：CNI、Service、CoreDNS 與 NetworkPolicy", LessonMode::Lab, TeachingMoveId::CausalPuzzle, TeachingMoveId::PredictThenSee, &["k8s-s05"], &["k8s-kw-networking"], &["k8s-l5"], &["dept-ee", "k8s"]),
                lesson_v2("k8s-l7", "PV/PVC 動態儲存與有狀態系統組裝", LessonMode::Build, TeachingMoveId::FadedExample, TeachingMoveId::MisconceptionHunt, &["k8s-s06"], &["k8s-kw-storage"], &["k8s-l6"], &["supercompute-datacenter", "k8s"]),
                // Spiral Round 3: Security, Scheduling/HPA, CRD/Operator & Production Debug
                lesson_v2("k8s-l8", "RBAC 最小權限、Secret 與 Admission 防線捉錯", LessonMode::Reading, TeachingMoveId::MisconceptionHunt, TeachingMoveId::SpotlightReading, &["k8s-s07"], &["k8s-kw-security"], &["k8s-l7"], &["central-library", "theory-seminar"]),
                lesson_v2("k8s-l9", "QoS 分級、Affinity 變數與 HPA 活公式調參", LessonMode::Lab, TeachingMoveId::LivingFormula, TeachingMoveId::MeetVariables, &["k8s-s08"], &["k8s-kw-scheduling-hpa"], &["k8s-l8"], &["dept-math", "algorithm-board"]),
                lesson_v2("k8s-l10", "CPU Throttling vs OOMKill 控制變因對照實驗", LessonMode::Build, TeachingMoveId::ControlledExperiment, TeachingMoveId::LivingFormula, &["k8s-s08"], &["k8s-kw-scheduling-hpa"], &["k8s-l9"], &["dept-csie", "compute-cluster"]),
                lesson_v2("k8s-l11", "Helm/Kustomize 權衡辯論與 CRD Operator 橋接 KubeRay", LessonMode::Debate, TeachingMoveId::ArchitectureDebate, TeachingMoveId::SpotlightReading, &["k8s-s09"], &["k8s-kw-crd-operator"], &["k8s-l10"], &["digital-lecture-hall", "theory-seminar"]),
                lesson_v2("k8s-l12", "生產除錯三部曲總實戰與費曼回授", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::FeynmanTeachback, &["k8s-s10"], &["k8s-kw-debug-trilogy"], &["k8s-l11"], &["supercompute-datacenter", "compute-cluster"]),
            ],
        }],
    };
    verify_and_patch_coverage(&mut prog, facilities);
    prog
}

/// M4-3: Physical AI large-domain Program with multi-subcourse DAG (200-page-scale hierarchical depth).
pub fn build_physical_ai_program(facilities: &[CampusFacility]) -> Program {
    let mut prog = Program {
        schema: PROGRAM_SCHEMA.into(),
        id: "prog-physical-ai".into(),
        version: 1,
        title: "Physical AI 具身智慧完整學程".into(),
        domain: "physical-ai".into(),
        goal: "從剛體動力學與控制、多模態 VLA 感知、Sim-to-Real 強化學習一路整合到人形機器人全身控制".into(),
        is_large_domain: true,
        courses: vec![
            CourseNode {
                id: "pai-c1-kinematics-control".into(),
                title: "子課一：基礎力學、運動學與閉迴路控制".into(),
                mode: CourseTrackMode::Textbook,
                domain_tags: vec!["control-theory".into(), "robotics-joint".into(), "theory-seminar".into()],
                prereq_course_ids: vec![],
                bridge_pages: vec![ManualBridgePage {
                    bridge_id: "bridge-pai-mechanics".into(),
                    topic_zh: "基礎剛體力學與材料剛度一頁速查".into(),
                    why_needed_now: "負重加減速與接觸衝擊決定關節力矩上限與連桿彈性變形邊界。".into(),
                    one_page_essence: vec![
                        "牛頓-歐拉方程連結關節力矩、轉動慣量、科氏力與重力項".into(),
                        "楊氏模數 E 與截面慣性矩 I 決定連桿剛度與共振頻率".into(),
                        "靜摩擦錐限制接觸切向力，超過即造成足端打滑".into(),
                    ],
                    target_future_district_id: "dept-me".into(),
                }],
                keywords: vec![
                    kw("pai-kw-se3", "SE(3) 與正運動學", "4x4 齊次變換矩陣串聯連桿姿態"),
                    kw("pai-kw-pid", "PID 與重力前饋", "閉迴路誤差修正搭配前饋力矩"),
                    kw("pai-kw-mpc", "MPC 接觸約束", "在摩擦錐與力矩上限內滾動最佳化"),
                ],
                chapters: vec![ChapterNode {
                    id: "pai-c1-ch1".into(),
                    title: "基礎力學、剛體運動與回饋控制".into(),
                    goal: "建立物理世界運動控制的數學與實作基礎".into(),
                    sections: vec![
                        sec("pai-c1-s1", "連桿座標系與雅可比矩陣", "避免奇異點失控", &["pai-kw-se3"]),
                        sec("pai-c1-s2", "PID 阻尼調參與負重前饋", "壓低超調並消除靜態下垂", &["pai-kw-pid"]),
                        sec("pai-c1-s3", "MPC 軌跡排查與力矩飽和", "解決求解超時與接觸打滑", &["pai-kw-mpc"]),
                    ],
                }],
                lessons: vec![
                    lesson_v2("pai-c1-l1", "SE(3) 與正運動學推導", LessonMode::Concept, TeachingMoveId::StepDerivation, TeachingMoveId::MeetVariables, &["pai-c1-s1"], &["pai-kw-se3"], &[], &["theory-seminar", "control-theory"]),
                    lesson_v2("pai-c1-l2", "PID 阻尼活公式調參實驗", LessonMode::Lab, TeachingMoveId::LivingFormula, TeachingMoveId::ControlledExperiment, &["pai-c1-s2"], &["pai-kw-pid"], &["pai-c1-l1"], &["robotics-joint", "robotics-motor"]),
                    lesson_v2("pai-c1-l3", "MPC 力矩飽和與奇異點排錯", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::CausalPuzzle, &["pai-c1-s3"], &["pai-kw-mpc"], &["pai-c1-l2"], &["robotics-joint"]),
                ],
            },
            CourseNode {
                id: "pai-c2-rl-sim2real".into(),
                title: "子課二：強化學習與 Sim-to-Real 遷移".into(),
                mode: CourseTrackMode::Spiral,
                domain_tags: vec!["rl-training".into(), "robotics-brain".into(), "compute-cluster".into()],
                prereq_course_ids: vec!["pai-c1-kinematics-control".into()],
                bridge_pages: vec![],
                keywords: vec![
                    kw("pai-kw-ppo", "PPO 與獎勵塑形", "避免稀疏獎勵停滯與獎勵駭客行為"),
                    kw("pai-kw-dr", "Domain Randomization", "隨機化摩擦、質量與延遲以跨越模擬真機落差"),
                    kw("pai-kw-actnet", "Actuator Network", "以神經網路逼近真實馬達非線性延遲"),
                ],
                chapters: vec![ChapterNode {
                    id: "pai-c2-ch1".into(),
                    title: "大規模並行模擬與真機部署".into(),
                    goal: "在 GPU 叢集訓練步態策略並穩定遷移到實體機器人".into(),
                    sections: vec![
                        sec("pai-c2-s1", "馬達建模與獎勵設計", "抑制跌倒與不自然高頻抖動", &["pai-kw-ppo", "pai-kw-actnet"]),
                        sec("pai-c2-s2", "域隨機化對照實驗與排錯", "驗證摩擦與延遲擾動下的存活率", &["pai-kw-dr"]),
                    ],
                }],
                lessons: vec![
                    lesson_v2("pai-c2-l1", "獎勵塑形與馬達網路原理", LessonMode::Reading, TeachingMoveId::SpotlightReading, TeachingMoveId::KeywordDecode, &["pai-c2-s1"], &["pai-kw-ppo", "pai-kw-actnet"], &[], &["theory-seminar"]),
                    lesson_v2("pai-c2-l2", "控制變因：域隨機化強度對照", LessonMode::Lab, TeachingMoveId::ControlledExperiment, TeachingMoveId::LivingFormula, &["pai-c2-s2"], &["pai-kw-dr"], &["pai-c2-l1"], &["rl-training", "compute-cluster"]),
                    lesson_v2("pai-c2-l3", "真機落地打滑排錯三部曲", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::MisconceptionHunt, &["pai-c2-s2"], &["pai-kw-dr"], &["pai-c2-l2"], &["robotics-brain"]),
                ],
            },
            CourseNode {
                id: "pai-c3-vla-world-models".into(),
                title: "子課三：視覺語言動作模型（VLA）與世界模型".into(),
                mode: CourseTrackMode::Spiral,
                domain_tags: vec!["llm-infra".into(), "robotics-brain".into(), "theory-seminar".into()],
                prereq_course_ids: vec!["pai-c1-kinematics-control".into()],
                bridge_pages: vec![],
                keywords: vec![
                    kw("pai-kw-diffpol", "Diffusion Policy", "以去噪擴散產生多峰連續動作序列"),
                    kw("pai-kw-vla", "VLA Tokenization", "將視覺、指令與動作統一於多模態序列"),
                    kw("pai-kw-wm", "Latent World Model", "在潛在表徵空間預測物理後果以支援規劃"),
                ],
                chapters: vec![ChapterNode {
                    id: "pai-c3-ch1".into(),
                    title: "動作生成與具身世界模型".into(),
                    goal: "掌握 Diffusion Policy、VLA 與世界模型的演進與權衡".into(),
                    sections: vec![
                        sec("pai-c3-s1", "從行為克隆到 Diffusion Policy", "解決多模態動作平均造成的碰撞", &["pai-kw-diffpol"]),
                        sec("pai-c3-s2", "VLA 與潛在世界模型架構", "端到端泛化與推論延遲的取捨", &["pai-kw-vla", "pai-kw-wm"]),
                    ],
                }],
                lessons: vec![
                    lesson_v2("pai-c3-l1", "動作生成演進時間線", LessonMode::Reading, TeachingMoveId::EvolutionTimeline, TeachingMoveId::SpotlightReading, &["pai-c3-s1"], &["pai-kw-diffpol"], &[], &["theory-seminar"]),
                    lesson_v2("pai-c3-l2", "組裝 VLA 與世界模型資料流", LessonMode::Build, TeachingMoveId::CausalPuzzle, TeachingMoveId::FadedExample, &["pai-c3-s2"], &["pai-kw-vla", "pai-kw-wm"], &["pai-c3-l1"], &["llm-infra", "compute-cluster"]),
                    lesson_v2("pai-c3-l3", "端到端 VLA vs 分層控制辯論", LessonMode::Debate, TeachingMoveId::ArchitectureDebate, TeachingMoveId::FeynmanTeachback, &["pai-c3-s2"], &["pai-kw-vla", "pai-kw-wm"], &["pai-c3-l2"], &["theory-seminar"]),
                ],
            },
            CourseNode {
                id: "pai-c4-wbc-capstone".into(),
                title: "子課四：全身控制與具身系統整合".into(),
                mode: CourseTrackMode::Spiral,
                domain_tags: vec!["robotics-locomotion".into(), "robotics-brain".into(), "compute-cluster".into()],
                prereq_course_ids: vec!["pai-c2-rl-sim2real".into(), "pai-c3-vla-world-models".into()],
                bridge_pages: vec![],
                keywords: vec![
                    kw("pai-kw-wbc", "Whole-Body Control", "高層語意規劃與低層高頻動力學安全層協同"),
                    kw("pai-kw-safety", "Control Barrier Function", "在神經策略外層加上數學安全護欄"),
                ],
                chapters: vec![ChapterNode {
                    id: "pai-c4-ch1".into(),
                    title: "跨層整合與安全保證".into(),
                    goal: "整合低層高頻控制與高層 VLA 規劃並驗證安全護欄".into(),
                    sections: vec![
                        sec("pai-c4-s1", "雙頻率全身控制與 CBF 護欄", "高層 10Hz VLA 驅動低層 1kHz WBC", &["pai-kw-wbc", "pai-kw-safety"]),
                    ],
                }],
                lessons: vec![
                    lesson_v2("pai-c4-l1", "雙頻率全身控制架構解碼", LessonMode::Concept, TeachingMoveId::KeywordDecode, TeachingMoveId::MeetVariables, &["pai-c4-s1"], &["pai-kw-wbc"], &[], &["theory-seminar"]),
                    lesson_v2("pai-c4-l2", "組裝 CBF 安全護欄實驗", LessonMode::Build, TeachingMoveId::FadedExample, TeachingMoveId::ControlledExperiment, &["pai-c4-s1"], &["pai-kw-safety"], &["pai-c4-l1"], &["robotics-locomotion"]),
                    lesson_v2("pai-c4-l3", "全身整合故障排查與回授", LessonMode::Debug, TeachingMoveId::TroubleshootTrilogy, TeachingMoveId::FeynmanTeachback, &["pai-c4-s1"], &["pai-kw-wbc", "pai-kw-safety"], &["pai-c4-l2"], &["robotics-brain", "compute-cluster"]),
                ],
            },
        ],
    };
    verify_and_patch_coverage(&mut prog, facilities);
    prog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn robotics_control_syllabus_passes_all_five_pedagogy_gates_and_four_spatial_gates() {
        let syllabus = sample_robotics_control_syllabus();
        let pkg = compile_syllabus_to_blueprint(&syllabus, None, &BTreeSet::new());

        assert!(
            pkg.pedagogy_report.passed,
            "Robotics syllabus failed pedagogy gates: {:?}",
            pkg.pedagogy_report.gates
        );
        assert_eq!(pkg.pedagogy_report.ring0_count, 5);
        assert_eq!(pkg.pedagogy_report.ring1_count, 1);
        assert_eq!(pkg.pedagogy_report.ring2_bridge_count, 2);
        assert_eq!(pkg.layout_preset, LayoutPreset::BranchingCampus);
        assert!(
            pkg.spatial_report.passed,
            "Compiled robotics blueprint failed spatial gates: {:?}",
            pkg.spatial_report
        );
        assert_eq!(pkg.district.buildings.len(), 6);
        assert_eq!(pkg.council_brief.personas.len(), 3);
    }

    #[test]
    fn rejects_day1_debugging_without_vocab_and_build_prerequisites() {
        let bad = CourseSyllabus {
            schema: "lore.course.syllabus/1".into(),
            district_id: "bad-k8s".into(),
            title: "跳級排錯示範".into(),
            archetypes: vec![DomainArchetype::SystemsEngineering],
            seed_papers: vec![],
            stages: vec![SyllabusStage {
                id: "jump-to-debug".into(),
                title: "第一天直接修炸掉的叢集".into(),
                ring: ScopeRing::Ring0CoreSpine,
                act: PedagogyAct::Act4BreakAndDebug,
                prefab: BuildingPrefab::ComputeRack,
                prerequisites: vec![],
                concepts: vec!["CrashLoopBackOff".into()],
                pain_hook: "線上掛了直接修".into(),
                observable_check: "修好".into(),
                manual_bridge_ids: vec![],
            }],
            far_bridges: vec![],
        };
        let report = validate_syllabus(&bad);
        assert!(!report.passed);
        let p1 = report.gates.iter().find(|g| g.gate == "P1-entry-vocab-spine").unwrap();
        let p2 = report.gates.iter().find(|g| g.gate == "P2-no-day1-debugging").unwrap();
        assert!(!p1.passed);
        assert!(!p2.passed);
    }

    #[test]
    fn rejects_far_foundation_rabbit_hole_blocking_ring0_intro() {
        let mut s = sample_robotics_control_syllabus();
        s.stages.push(SyllabusStage {
            id: "far-materials-full".into(),
            title: "半年材料力學推導".into(),
            ring: ScopeRing::Ring2FarPortal,
            act: PedagogyAct::Act1PainAndVocab,
            prefab: BuildingPrefab::GalleryHall,
            prerequisites: vec![],
            concepts: vec!["應力張量".into()],
            pain_hook: "先學完半年材料力學再碰機器人".into(),
            observable_check: "手算梁彎曲方程".into(),
            manual_bridge_ids: vec![],
        });
        s.stages[1].prerequisites.push("far-materials-full".into());

        let report = validate_syllabus(&s);
        assert!(!report.passed);
        let p4 = report.gates.iter().find(|g| g.gate == "P4-anti-rabbit-hole-ring2").unwrap();
        assert!(!p4.passed);
    }

    #[test]
    fn all_14_moves_map_cleanly_to_5_primitives_and_rhythm_rules_hold() {
        let mut primitives = BTreeSet::new();
        for m in TeachingMoveId::ALL {
            primitives.insert(format!("{:?}", m.primitive()));
            assert_ne!(m.default_fallback(), m, "fallback must differ from primary for {m:?}");
            assert!(!m.label_zh().is_empty());
        }
        assert_eq!(primitives.len(), 5, "all 5 shared primitives must be used across the 14 moves");

        for mode in [
            LessonMode::Concept,
            LessonMode::Reading,
            LessonMode::Lab,
            LessonMode::Build,
            LessonMode::Debug,
            LessonMode::Debate,
            LessonMode::Review,
        ] {
            let beats = compile_lesson_beat_rhythm(mode, TeachingMoveId::KeywordDecode, TeachingMoveId::SpotlightReading, 6);
            assert_eq!(beats.len(), 6);
            assert!(beats.windows(2).all(|w| w[0].primary != w[1].primary));
            assert!(beats.windows(3).all(|w| w.iter().any(|b| b.primary.category() == MoveCategory::Practice)));
            let distinct: BTreeSet<_> = beats.iter().map(|b| b.primary).collect();
            assert!(distinct.len() >= 4, "mode {mode:?} had only {} distinct moves", distinct.len());
        }
    }

    #[test]
    fn m4_kuberay_k8s_and_physical_ai_programs_pass_all_v2_gates() {
        let facilities = default_campus_facilities();

        let kr = build_kuberay_spiral_program(&facilities);
        let kr_report = validate_program(&kr);
        assert!(kr_report.passed, "KubeRay failed: {:?}", kr_report.gates);
        assert_eq!(kr.courses[0].bridge_pages.len(), 1);
        assert!(kr_report.coverage.full_coverage);
        assert_eq!(kr.courses[0].chapters.len(), 6, "KubeRay v2 must have 6 full chapters");
        assert_eq!(kr.courses[0].lessons.len(), 12, "KubeRay v2 must have 12 spiral lessons");
        let kr_halls: BTreeSet<&str> = kr.courses[0].lessons.iter().map(|l| l.facility_id.as_str()).collect();
        assert!(kr_halls.len() >= 4, "KubeRay must span >= 4 distinct NTU campus buildings, got {kr_halls:?}");
        let kr_moves: BTreeSet<TeachingMoveId> = kr.courses[0]
            .lessons
            .iter()
            .flat_map(|l| [l.move_primary, l.move_fallback].into_iter().chain(l.beat_moves.iter().map(|b| b.primary)))
            .collect();
        assert_eq!(kr_moves.len(), 14, "KubeRay v2 must cover all 14 constructivist teaching moves");

        let k8s = build_kubernetes_foundational_program(&facilities);
        let k8s_report = validate_program(&k8s);
        assert!(k8s_report.passed, "Kubernetes failed: {:?}", k8s_report.gates);
        assert_eq!(k8s.courses[0].chapters.len(), 10, "Kubernetes v2 must cover all 10 textbook chapters");
        assert_eq!(k8s.courses[0].lessons.len(), 12, "Kubernetes v2 must have 12 spiral lessons");
        let k8s_halls: BTreeSet<&str> = k8s.courses[0].lessons.iter().map(|l| l.facility_id.as_str()).collect();
        assert!(k8s_halls.len() >= 4, "Kubernetes must span >= 4 distinct NTU campus buildings, got {k8s_halls:?}");
        let k8s_moves: BTreeSet<TeachingMoveId> = k8s.courses[0]
            .lessons
            .iter()
            .flat_map(|l| [l.move_primary, l.move_fallback].into_iter().chain(l.beat_moves.iter().map(|b| b.primary)))
            .collect();
        assert_eq!(k8s_moves.len(), 14, "Kubernetes v2 must cover all 14 constructivist teaching moves");

        let pai = build_physical_ai_program(&facilities);
        let pai_report = validate_program(&pai);
        assert!(pai_report.passed, "Physical AI failed: {:?}", pai_report.gates);
        assert_eq!(pai.courses.len(), 4);
        assert!(pai.courses[3].prereq_course_ids.contains(&"pai-c2-rl-sim2real".into()));
        assert!(pai.courses[3].prereq_course_ids.contains(&"pai-c3-vla-world-models".into()));
    }

    #[test]
    fn coverage_patcher_fills_missing_sections_and_keywords_to_100_percent() {
        let facilities = default_campus_facilities();
        let mut prog = build_kuberay_spiral_program(&facilities);
        // Drop the last lesson to simulate an LLM omitting sections/keywords
        prog.courses[0].lessons.pop();
        prog.courses[0].lessons.pop();
        let before = validate_program(&prog);
        assert!(!before.coverage.full_coverage);

        let patched = verify_and_patch_coverage(&mut prog, &facilities);
        assert!(patched.full_coverage);
        assert!(!patched.patched_lessons.is_empty());
        let after = validate_program(&prog);
        assert!(after.passed, "Patched program failed gates: {:?}", after.gates);
    }

    #[test]
    fn spiral_validator_rejects_early_debug_and_long_streaks() {
        let facilities = default_campus_facilities();
        let mut prog = build_kuberay_spiral_program(&facilities);
        // Put a Debug lesson first with zero prereqs
        prog.courses[0].lessons[0].mode = LessonMode::Debug;
        let r = validate_program(&prog);
        assert!(!r.passed);
        assert!(!r.gates.iter().find(|g| g.gate == "V2-SPIRAL-DEBUG").unwrap().passed);

        // Force 3 consecutive Concept lessons in same facility
        let mut prog2 = build_kuberay_spiral_program(&facilities);
        for i in 0..3 {
            prog2.courses[0].lessons[i].mode = LessonMode::Concept;
            prog2.courses[0].lessons[i].facility_id = "digital-lecture-hall".into();
        }
        let r2 = validate_program(&prog2);
        assert!(!r2.gates.iter().find(|g| g.gate == "V2-MODE-STREAK").unwrap().passed);
        assert!(!r2.gates.iter().find(|g| g.gate == "V2-FACILITY-STREAK").unwrap().passed);
    }
}
