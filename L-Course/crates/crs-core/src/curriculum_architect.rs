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
                authors: vec!["Jemin Hwangbo".into(), "Marco Hutter".into()],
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
}
