//! L-Course core engine (`crs-core`): pure logic, frozen schemas, deterministic 12-gate DAG
//! validation, KubeRay legacy pack adapter, LEAM five-axis evaluation, constrained-branch NPC
//! dialogue, embedded bilingual hybrid RAG, one-click knowledge evolution Pending Inbox,
//! whitelisted local CLI execution and LoreForge Tier-1 cross-app bridges.

pub mod bridge;
pub mod curriculum_architect;
pub mod dag;
pub mod dialogue;
pub mod engine;
pub mod evolution;
pub mod exec_whitelist;
pub mod facilities;
pub mod leam;
pub mod frontier;
pub mod learning;
pub mod lesson;
pub mod legacy;
pub mod modular_world;
pub mod schema;
pub mod scholar_rag;
pub mod storage;

pub use bridge::{
    ChronScheduleItem, ChronStudyPlanRequest, ChronStudyPlanStage, ChronStudyPlanSummary,
    PaperBookHandoff, build_paper_book_payload, create_chron_study_plan, due_brain_cards_to_alerts,
    open_kb_space, record_brain_recall, record_chron_learning_entry,
};
pub use curriculum_architect::{
    CompiledSyllabusPackage, CouncilDebateBrief, CouncilPersonaPrompt, CourseSyllabus,
    ManualBridgePage, PedagogyAct, ScopeRing, SeedReviewPaper, SyllabusGateResult, SyllabusStage,
    SyllabusValidationReport, build_council_syllabus_brief, compile_syllabus_to_blueprint,
    sample_robotics_control_syllabus, validate_syllabus,
};
pub use dag::{GlossaryTerm, StageFile, ValidationReport, bfs_upstream_terms, validate_curriculum};
pub use dialogue::{BranchAction, DebateRubric, DialogueNodeSpec, LocalPolisher, LoreLocalPolisher, RetrievedChunk, StaticOnlyPolisher, apply_debate_round, classify_outcome, evaluate_npc_turn, verify_and_rewrite_citations};
pub use engine::apply_command;
pub use evolution::{DistrictSnapshot, EvolutionInbox, EvolutionKind, EvolutionPatch, InboxStatus};
pub use exec_whitelist::{ExecError, run_whitelisted};
pub use facilities::{
    CampusFacility, DataCenterMissionEntry, FacilityMatchReport, FacilityMatchRequest, FacilityNpc,
    FacilityStatus, NpcGapNotice, NpcRole, ReusedFacilityHit, default_campus_facilities,
    load_datacenter_missions_from_packs, match_facilities_for_tags,
};
pub use leam::{LeamInput, effective_review_xp, evaluate_leam, fsrs_retrievability, review_fsrs, score_concept_map, update_bkt, update_skill_elo};
pub use legacy::{compile_pack_to_district, load_legacy_pack, migrate_legacy_save, validate_legacy_pack_dir};
pub use modular_world::{
    BlueprintValidationReport, BuildingInteriorAnchor, DistrictBlueprint, FixtureAnchor,
    LayoutPreset, ModularPieceSpec, PieceCategory, PlacedPiece, compile_district_blueprint,
    lookup_piece, piece_catalog, validate_blueprint,
};
pub use schema::*;
pub use scholar_rag::{NewPaperChunk, ScholarRagDb, cosine_i8, quantize_l2_i8};
pub use storage::{CourseStore, LogRotator, StorageError};
