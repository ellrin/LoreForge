//! Frozen schemas matching `L-Course/contracts/types.ts` and LoreForge's
//! existing frozen contracts (`kb-core`, `lore-chron`, `lore-know`, `lore-characters`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DistrictStatus {
    Unlocked,
    Locked,
    Unbuilt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DomainArchetype {
    SystemsEngineering,
    MedicalImaging,
    EmpiricalScience,
    DesignCraft,
    LanguageAcquisition,
    FormalFoundations,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameTimePhase {
    #[default]
    Morning,
    Afternoon,
    Dusk,
    Night,
}

impl GameTimePhase {
    pub fn next(self) -> Self {
        match self {
            Self::Morning => Self::Afternoon,
            Self::Afternoon => Self::Dusk,
            Self::Dusk => Self::Night,
            Self::Night => Self::Morning,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FocusMode {
    Deep,
    #[default]
    Standard,
    Minimal,
}

impl FocusMode {
    pub fn default_slots(self) -> (u8, u8) {
        match self {
            Self::Deep => (2, 2),
            Self::Standard => (1, 2),
            Self::Minimal => (0, 2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuildingPrefab {
    ControlTower,
    ComputeRack,
    GatewayBridge,
    ResearchLab,
    CodeFoundry,
    GalleryHall,
    TheaterDome,
    NeonArcade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildingPowerState {
    Dim,
    Lit,
    Alert,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HubDef {
    pub id: String,
    pub title: String,
    pub buildings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockGate {
    #[serde(default)]
    pub min_district_ids: Vec<String>,
    #[serde(default)]
    pub min_mastered_terms: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistrictEntry {
    pub id: String,
    pub title: String,
    pub archetypes: Vec<DomainArchetype>,
    pub status: DistrictStatus,
    pub sector_angle_deg: f64,
    pub ring_tier: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chron_project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brain_domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subzones: Option<Vec<String>>,
    pub pack_source: String,
    #[serde(default)]
    pub unlock_gate: UnlockGate,
    pub teaser_zh: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldManifest {
    pub schema: String,
    pub hub: HubDef,
    pub districts: Vec<DistrictEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledBuilding {
    pub id: String,
    pub stage_id: String,
    pub title: String,
    pub prefab: BuildingPrefab,
    pub x: f64,
    pub z: f64,
    pub is_side: bool,
    pub power_state: BuildingPowerState,
    pub prerequisites: Vec<String>,
    pub alert_terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FiberLink {
    pub from_building_id: String,
    pub to_building_id: String,
    pub lit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledDistrict {
    pub district_id: String,
    pub title: String,
    pub subtitle: String,
    pub archetypes: Vec<DomainArchetype>,
    pub buildings: Vec<CompiledBuilding>,
    pub fiber_links: Vec<FiberLink>,
    pub term_count: usize,
    pub stage_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeamDimension {
    MSI,
    CGC,
    FGMS,
    TRI,
    AFPE,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeamMetrics {
    pub msi_log_median_stability: f64,
    pub msi_mean_retrievability: f64,
    pub cgc_relational_precision: f64,
    pub cgc_coverage: f64,
    pub cgc_cross_links: u32,
    pub fgms_best_score: u8,
    pub tri_pkn: f64,
    pub tri_elo_near: f64,
    pub tri_elo_far: f64,
    pub afpe_bare_pass_rate: f64,
    pub afpe_pareto_percentile: f64,
    pub mastery_gate_passed: bool,
    pub weakest_dimension: LeamDimension,
}

impl LeamMetrics {
    /// Hard numerical domain invariants (not just "no crash", must be physically valid).
    pub fn validate_invariants(&self) -> Result<(), String> {
        let check_unit = |name: &str, v: f64| -> Result<(), String> {
            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                return Err(format!("{name} 超出合法範圍 [0, 1]: {v}"));
            }
            Ok(())
        };
        if !self.msi_log_median_stability.is_finite() || self.msi_log_median_stability < 0.0 {
            return Err(format!("msiLogMedianStability 不可為負或非有限值: {}", self.msi_log_median_stability));
        }
        check_unit("msiMeanRetrievability", self.msi_mean_retrievability)?;
        check_unit("cgcRelationalPrecision", self.cgc_relational_precision)?;
        check_unit("cgcCoverage", self.cgc_coverage)?;
        if self.fgms_best_score > 20 {
            return Err(format!("fgmsBestScore 超出 [0, 20]: {}", self.fgms_best_score));
        }
        check_unit("triPkn", self.tri_pkn)?;
        for (name, elo) in [("triEloNear", self.tri_elo_near), ("triEloFar", self.tri_elo_far)] {
            if !elo.is_finite() || !(400.0..=3000.0).contains(&elo) {
                return Err(format!("{name} 超出 [400, 3000]: {elo}"));
            }
        }
        check_unit("afpeBarePassRate", self.afpe_bare_pass_rate)?;
        if !self.afpe_pareto_percentile.is_finite() || !(0.0..=100.0).contains(&self.afpe_pareto_percentile) {
            return Err(format!("afpeParetoPercentile 超出 [0, 100]: {}", self.afpe_pareto_percentile));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsrsCardState {
    pub d: f64,
    pub s: f64,
    pub last_review: String,
    #[serde(default)]
    pub reps: u32,
    #[serde(default)]
    pub lapses: u32,
}

impl FsrsCardState {
    pub fn validate_invariants(&self) -> Result<(), String> {
        if !self.d.is_finite() || !(1.0..=10.0).contains(&self.d) {
            return Err(format!("FSRS difficulty D 必須落在 [1, 10]: {}", self.d));
        }
        if !self.s.is_finite() || self.s <= 0.0 {
            return Err(format!("FSRS stability S 必須 > 0: {}", self.s));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MentalModelState {
    Internalizing,
    Internalized,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MentalModelSlot {
    pub id: String,
    pub state: MentalModelState,
    pub trials_completed: u32,
    pub trials_required: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockState {
    pub game_phase: GameTimePhase,
    pub actions_in_phase: u32,
    pub streak_days: u32,
    pub shields_left: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusDiceState {
    pub mode: FocusMode,
    pub high_slots_left: u8,
    pub low_slots_left: u8,
}

impl Default for FocusDiceState {
    fn default() -> Self {
        Self { mode: FocusMode::Standard, high_slots_left: 1, low_slots_left: 2 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquippedState {
    #[serde(default)]
    pub mental_model_slots: Vec<MentalModelSlot>,
    #[serde(default)]
    pub cyberware_ids: Vec<String>,
    #[serde(default)]
    pub blueprints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistrictProgress {
    #[serde(default)]
    pub completed_stages: Vec<String>,
    #[serde(default)]
    pub completed_quizzes: Vec<String>,
    #[serde(default)]
    pub wrong_quizzes: Vec<String>,
    #[serde(default)]
    pub lit_buildings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub schema: String,
    pub member_id: String,
    pub revision: u64,
    #[serde(default)]
    pub safe_harbor_mode: bool,
    #[serde(default)]
    pub xp: u64,
    #[serde(default)]
    pub compute_credits: u64,
    #[serde(default)]
    pub clock: ClockState,
    #[serde(default)]
    pub focus_dice: FocusDiceState,
    #[serde(default)]
    pub equipped: EquippedState,
    #[serde(default)]
    pub district_progress: BTreeMap<String, DistrictProgress>,
    #[serde(default)]
    pub leam_by_district: BTreeMap<String, LeamMetrics>,
    #[serde(default)]
    pub fsrs_sidecar: BTreeMap<String, FsrsCardState>,
    #[serde(default)]
    pub bonus_words_pool: Vec<String>,
    #[serde(default)]
    pub unlocked_manual_pages: Vec<String>,
    /// What was really learned, per course.
    #[serde(default)]
    pub learning: BTreeMap<String, crate::learning::CourseLearning>,
    /// The one next step, as the app resolved it (L-Deck shows it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<NextStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextStep {
    pub district_id: String,
    pub course_title: String,
    pub label: String,
}

impl PlayerState {
    pub fn starter(member_id: &str) -> Self {
        Self {
            schema: "lore.course.player/1".into(),
            member_id: member_id.to_string(),
            revision: 1,
            safe_harbor_mode: false,
            xp: 0,
            compute_credits: 100,
            clock: ClockState { game_phase: GameTimePhase::Morning, actions_in_phase: 0, streak_days: 0, shields_left: 2 },
            focus_dice: FocusDiceState::default(),
            equipped: EquippedState { mental_model_slots: vec![], cyberware_ids: vec!["cw-step-projector".into()], blueprints: vec![] },
            district_progress: BTreeMap::new(),
            leam_by_district: BTreeMap::new(),
            fsrs_sidecar: BTreeMap::new(),
            bonus_words_pool: Vec::new(),
            unlocked_manual_pages: Vec::new(),
            learning: BTreeMap::new(),
            next_step: None,
        }
    }

    pub fn validate_invariants(&self) -> Result<(), String> {
        if self.revision == 0 {
            return Err("revision 必須 >= 1".into());
        }
        if self.member_id.trim().is_empty() || self.member_id.contains('/') || self.member_id.contains("..") {
            return Err("memberId 格式不合法".into());
        }
        for (k, m) in &self.leam_by_district {
            m.validate_invariants().map_err(|e| format!("district {k}: {e}"))?;
        }
        for (k, c) in &self.fsrs_sidecar {
            c.validate_invariants().map_err(|e| format!("fsrs {k}: {e}"))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertBuildingSummary {
    pub district_id: String,
    pub building_id: String,
    pub title: String,
    pub deep_link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckSummary {
    pub schema: String,
    pub updated_at: String,
    pub member_id: String,
    pub focus_mode: FocusMode,
    pub high_slots_left: u8,
    pub low_slots_left: u8,
    pub alert_count: usize,
    pub alert_buildings: Vec<AlertBuildingSummary>,
    pub weekly_clock_filled: u8,
    pub weekly_clock_total: u8,
    pub streak_days: u32,
    /// 今天這一步: opens the app right there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<NextStep>,
    /// At most one new paper waiting on a street.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontier_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontier_link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TripleLockPair {
    pub from: String,
    pub rel: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GameCommand {
    CompleteLecture {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "lectureId")]
        lecture_id: String,
        #[serde(default)]
        title: String,
    },
    ConfirmReport {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "npcId")]
        npc_id: String,
    },
    /// Concepts a finished lesson or stage taught.
    LearnConcepts {
        #[serde(rename = "districtId")]
        district_id: String,
        concepts: Vec<crate::learning::ConceptCard>,
    },
    /// One link of the learner's own concept map, tried from memory.
    TryLink {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "linkId")]
        link_id: String,
        right: bool,
    },
    RecordPrediction {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "predictionId")]
        prediction_id: String,
        /// 0–100: how close the prediction was.
        closeness: u32,
    },
    RecordTeachBack {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "topicId")]
        topic_id: String,
        covered: u32,
        total: u32,
    },
    RecordDiagnosis {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "stageId")]
        stage_id: String,
        /// First-try choices: right ones of all.
        right: u32,
        total: u32,
    },
    RecordReview {
        #[serde(rename = "districtId")]
        district_id: String,
        term: String,
        kind: String,
        remembered: bool,
    },
    SetNextStep {
        step: Option<NextStep>,
    },
    SetFocusMode { mode: FocusMode },
    ToggleSafeHarbor { enabled: bool },
    AdvancePhase { phase: Option<GameTimePhase> },
    ToggleCyberware {
        #[serde(rename = "cyberwareId")]
        cyberware_id: String,
        equip: bool,
    },
    EquipMentalModel {
        #[serde(rename = "modelId")]
        model_id: String,
        #[serde(rename = "trialsRequired")]
        trials_required: u32,
    },
    RecordMentalTrial {
        #[serde(rename = "modelId")]
        model_id: String,
    },
    CompleteStage {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "stageId")]
        stage_id: String,
        #[serde(rename = "buildingId")]
        building_id: Option<String>,
        #[serde(rename = "baseCredits")]
        base_credits: u64,
        #[serde(rename = "usedBonusWords", default)]
        used_bonus_words: Vec<String>,
        #[serde(rename = "bareHand", default)]
        bare_hand: bool,
    },
    AnswerQuiz {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "quizId")]
        quiz_id: String,
        correct: bool,
        #[serde(rename = "termIds", default)]
        term_ids: Vec<String>,
        #[serde(rename = "upstreamTerms", default)]
        upstream_terms: Vec<String>,
    },
    ResolveAlertBounty {
        #[serde(rename = "districtId")]
        district_id: String,
        #[serde(rename = "termId")]
        term_id: String,
        #[serde(rename = "kbNodeId")]
        kb_node_id: Option<String>,
        remembered: bool,
    },
    SubmitTripleLock {
        pairs: Vec<TripleLockPair>,
        expected: Vec<TripleLockPair>,
    },
    UnlockManualPage {
        #[serde(rename = "pageId")]
        page_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DomainEvent {
    pub kind: String,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub state: PlayerState,
    pub events: Vec<DomainEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DialogueOutcome {
    Correct,
    PartialMisconception,
    WrongAxiom,
    AskExample,
    RouteSideQuest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedCitation {
    pub chunk_id: i64,
    pub label: String,
    pub paper_sha256: String,
    pub page: u32,
    pub reader_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceHint {
    pub voice: String,
    pub rate: f64,
    pub pitch: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScholarReply {
    pub npc_id: String,
    pub outcome: DialogueOutcome,
    pub reply_text: String,
    pub emotion: String,
    pub used_local_llm: bool,
    pub fallback_static: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed_material_card_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed_reward_item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_quest_action: Option<String>,
    pub bonus_multiplier: f64,
    pub matched_bonus_words: Vec<String>,
    pub citations: Vec<VerifiedCitation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_hint: Option<VoiceHint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecResult {
    pub preset_id: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub duration_ms: u64,
}

// ============================================================================
// M0 Frozen Campus v3 & Pedagogy v2 Contracts
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuildingMassing {
    Slab,
    Tower,
    Courtyard,
    Workshop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildingFacing {
    North,
    South,
    East,
    West,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CampusCollege {
    Shared,
    Eecs,
    Engineering,
    Science,
    BioMedAgri,
    SocialScience,
    Humanities,
    Interdisciplinary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClassroomTemplateId {
    HomeBase,
    LectureHall,
    ComputeLab,
    EngineeringLab,
    ObservationLab,
    SeminarSalon,
    ImmersionStreet,
    GenericSeminar,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildingVisualDiff {
    pub color_temp_k: u32,
    pub accent_hex: String,
    pub window_view: String,
    pub wall_chart: String,
    pub centerpiece_prop: String,
    pub npc_role_label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampusBuildingSpec {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_alias: Option<String>,
    pub code: String,
    pub title: String,
    pub short_title: String,
    pub college: CampusCollege,
    pub grid_col: u8,
    pub grid_row: u8,
    pub world_center: [f32; 2],
    pub footprint: [f32; 2],
    pub height: f32,
    pub floors: u8,
    pub massing: BuildingMassing,
    pub facing: BuildingFacing,
    pub door_world: [f32; 2],
    pub road_approach_world: [f32; 2],
    pub road_edge_id: String,
    pub template_id: ClassroomTemplateId,
    pub tags: Vec<String>,
    pub visual_diff: BuildingVisualDiff,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadNode {
    pub id: String,
    pub ix: u8,
    pub iz: u8,
    pub x: f32,
    pub z: f32,
    pub is_perimeter: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoadOrientation {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadEdge {
    pub id: String,
    pub from_node_id: String,
    pub to_node_id: String,
    pub orientation: RoadOrientation,
    pub length_m: f32,
    pub building_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadGraph {
    pub schema: String,
    pub cols: u8,
    pub rows: u8,
    pub block_spacing_m: f32,
    pub nodes: Vec<RoadNode>,
    pub edges: Vec<RoadEdge>,
    #[serde(default)]
    pub active_course_edge_ids: Vec<String>,
    #[serde(default)]
    pub next_step_edge_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CampusMap {
    pub schema: String,
    pub cols: u8,
    pub rows: u8,
    pub block_spacing_m: f32,
    pub playable_bounds_min: [f32; 2],
    pub playable_bounds_max: [f32; 2],
    pub spawn_world: [f32; 2],
    pub buildings: Vec<CampusBuildingSpec>,
    pub road_graph: RoadGraph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CourseMode {
    Spiral,
    Textbook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PedagogyPrimitive {
    Select,
    Drag,
    Fill,
    Tune,
    Speak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PedagogyMoveId {
    KeywordDecode,
    VariableIntro,
    StepwiseDerivation,
    FadedWorkedExample,
    LivingEquationTune,
    SpotlightReading,
    PredictBeforeReveal,
    MisconceptionBugHunt,
    CausalSystemPuzzle,
    ControlledAbExperiment,
    ArchitectureTradeoffDebate,
    FaultTriageTriad,
    EvolutionTimeline,
    FeynmanTeachback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LessonStatus {
    Planned,
    Generating,
    Ready,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeywordNode {
    pub id: String,
    pub term: String,
    pub summary_zh: String,
    pub section_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionNode {
    pub id: String,
    pub chapter_id: String,
    pub title: String,
    pub summary_zh: String,
    pub keyword_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterNode {
    pub id: String,
    pub course_id: String,
    pub order: u32,
    pub title: String,
    pub section_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseNode {
    pub id: String,
    pub program_id: String,
    pub title: String,
    pub mode: CourseMode,
    #[serde(default)]
    pub prereq_course_ids: Vec<String>,
    pub chapter_ids: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonV2 {
    pub id: String,
    pub course_id: String,
    pub title: String,
    pub mode: CourseMode,
    pub move_primary: PedagogyMoveId,
    pub move_fallback: PedagogyMoveId,
    pub section_ids: Vec<String>,
    pub keyword_ids: Vec<String>,
    #[serde(default)]
    pub prereqs: Vec<String>,
    pub facility_id: String,
    pub status: LessonStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramNode {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub courses: Vec<CourseNode>,
    pub chapters: Vec<ChapterNode>,
    pub sections: Vec<SectionNode>,
    pub keywords: Vec<KeywordNode>,
    pub lessons: Vec<LessonV2>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CourseSourceKind {
    Reader,
    Speech,
    Paper,
    Url,
    Note,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseSourceRef {
    pub kind: CourseSourceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseRequest {
    pub topic: String,
    pub goal: String,
    #[serde(default)]
    pub sources: Vec<CourseSourceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_mode: Option<CourseMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_facility_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EchoSceneContext {
    pub scene: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseStepSpec {
    pub id: String,
    pub label: String,
    pub facility: String,
    pub building_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lecture_topic_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub professor_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bay_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npc_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stage_ids: Vec<String>,
    pub action_kind: String,
    pub target_id: String,
    pub cta_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoursePlanResponse {
    pub course_id: String,
    pub building_route_ids: Vec<String>,
    pub steps: Vec<CourseStepSpec>,
}

pub const BRAIN_WRITEBACK_KEY_PREFIX: &str = "lorecourse:brain:";
pub const CHRON_WRITEBACK_KEY_PREFIX: &str = "lorecourse:chron:";

/// Deterministic L-Brain idempotency key: `Program + Concept`.
pub fn format_brain_writeback_key(program_id: &str, concept: &str) -> String {
    format!(
        "{BRAIN_WRITEBACK_KEY_PREFIX}{}::{}",
        program_id.trim().to_lowercase(),
        concept.trim().to_lowercase()
    )
}

/// Deterministic L-Chron idempotency key: `Program + Date (YYYY-MM-DD)`.
pub fn format_chron_writeback_key(program_id: &str, date_iso: &str) -> String {
    let day: String = date_iso.trim().chars().take(10).collect();
    format!(
        "{CHRON_WRITEBACK_KEY_PREFIX}{}::{day}",
        program_id.trim().to_lowercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writeback_keys_are_deterministic_and_idempotent() {
        assert_eq!(
            format_brain_writeback_key("Physical-AI", "  PID Damping "),
            "lorecourse:brain:physical-ai::pid damping"
        );
        assert_eq!(
            format_chron_writeback_key("KubeRay", "2026-12-30T08:15:00Z"),
            "lorecourse:chron:kuberay::2026-12-30"
        );
    }

    #[test]
    fn lesson_v2_and_echo_context_roundtrip_camel_case() {
        let lesson = LessonV2 {
            id: "l-01".into(),
            course_id: "kuberay".into(),
            title: "RayCluster 控制迴圈".into(),
            mode: CourseMode::Spiral,
            move_primary: PedagogyMoveId::CausalSystemPuzzle,
            move_fallback: PedagogyMoveId::StepwiseDerivation,
            section_ids: vec!["sec-1".into()],
            keyword_ids: vec!["kw-crd".into()],
            prereqs: vec![],
            facility_id: "dept-csie".into(),
            status: LessonStatus::Ready,
        };
        let v = serde_json::to_value(&lesson).unwrap();
        assert_eq!(v["movePrimary"], "causal-system-puzzle");
        assert_eq!(v["facilityId"], "dept-csie");
        let back: LessonV2 = serde_json::from_value(v).unwrap();
        assert_eq!(back, lesson);

        let ctx = EchoSceneContext {
            scene: "lecture".into(),
            facility: Some("digital-lecture-hall".into()),
            course: Some("k8s-campaign".into()),
            lesson: Some("doc-k8s-01".into()),
            step: Some("k-lec".into()),
            objective: Some("精讀控制平面".into()),
            board: Some("kube-apiserver".into()),
            error: None,
        };
        let cv = serde_json::to_value(&ctx).unwrap();
        assert_eq!(cv["scene"], "lecture");
        assert!(cv.get("error").is_none());
    }

    #[test]
    fn leam_rejects_nan_and_out_of_range() {
        let mut m = LeamMetrics {
            msi_log_median_stability: 3.5,
            msi_mean_retrievability: 0.9,
            cgc_relational_precision: 0.9,
            cgc_coverage: 0.8,
            cgc_cross_links: 3,
            fgms_best_score: 16,
            tri_pkn: 0.95,
            tri_elo_near: 1500.0,
            tri_elo_far: 1450.0,
            afpe_bare_pass_rate: 0.85,
            afpe_pareto_percentile: 70.0,
            mastery_gate_passed: true,
            weakest_dimension: LeamDimension::CGC,
        };
        assert!(m.validate_invariants().is_ok());

        m.msi_mean_retrievability = 1.2;
        assert!(m.validate_invariants().is_err());
        m.msi_mean_retrievability = f64::NAN;
        assert!(m.validate_invariants().is_err());
        m.msi_mean_retrievability = 0.8;
        m.fgms_best_score = 21;
        assert!(m.validate_invariants().is_err());
    }

    #[test]
    fn fsrs_rejects_non_positive_stability() {
        let bad = FsrsCardState { d: 5.0, s: 0.0, last_review: "2026-12-20T00:00:00Z".into(), reps: 1, lapses: 0 };
        assert!(bad.validate_invariants().is_err());
        let bad_d = FsrsCardState { d: 11.0, s: 5.0, last_review: "2026-12-20T00:00:00Z".into(), reps: 1, lapses: 0 };
        assert!(bad_d.validate_invariants().is_err());
    }
}
