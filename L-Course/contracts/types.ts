// L-Course 凍結前後端契約（單一真相：由後端 crs-core::schema 同步維護）
// 前端（Astra 6.3）唯讀引用；如需新增欄位請登記於 CONTRACT_REQUEST.md

export type DistrictStatus = "unlocked" | "locked" | "unbuilt";
export type DomainArchetype =
  | "systems-engineering"
  | "medical-imaging"
  | "empirical-science"
  | "design-craft"
  | "language-acquisition"
  | "formal-foundations";

export type GameTimePhase = "morning" | "afternoon" | "dusk" | "night";
export type FocusMode = "deep" | "standard" | "minimal";
export type QuestKind =
  | "main"
  | "side"
  | "daily"
  | "weekly_boss"
  | "alert_bounty"
  | "meta_hidden";

export type BuildingPrefab =
  | "control-tower"
  | "compute-rack"
  | "gateway-bridge"
  | "research-lab"
  | "code-foundry"
  | "gallery-hall"
  | "theater-dome"
  | "neon-arcade";

export type BuildingPowerState = "dim" | "lit" | "alert";

export interface WorldManifest {
  schema: "lore.course.world/1";
  hub: {
    id: string;
    title: string;
    buildings: string[];
  };
  districts: DistrictEntry[];
}

export interface DistrictEntry {
  id: string;
  title: string;
  archetypes: DomainArchetype[];
  status: DistrictStatus;
  sectorAngleDeg: number;
  ringTier: number;
  chronProjectId?: string;
  brainDomain?: string;
  subzones?: string[];
  packSource: "builtin" | "private" | "legacy-kuberay";
  unlockGate: {
    minDistrictIds: string[];
    minMasteredTerms: number;
  };
  teaserZh: string;
}

export interface CompiledBuilding {
  id: string;
  stageId: string;
  title: string;
  prefab: BuildingPrefab;
  x: number;
  z: number;
  isSide: boolean;
  powerState: BuildingPowerState;
  prerequisites: string[];
  alertTerms: string[];
}

export interface CompiledDistrict {
  districtId: string;
  title: string;
  subtitle: string;
  archetypes: DomainArchetype[];
  buildings: CompiledBuilding[];
  fiberLinks: Array<{ fromBuildingId: string; toBuildingId: string; lit: boolean }>;
  termCount: number;
  stageCount: number;
}

export interface LeamMetrics {
  msiLogMedianStability: number; // >= 0
  msiMeanRetrievability: number; // [0, 1]
  cgcRelationalPrecision: number; // [0, 1]
  cgcCoverage: number; // [0, 1]
  cgcCrossLinks: number; // integer >= 0
  fgmsBestScore: number; // integer [0, 20]
  triPkn: number; // [0, 1]
  triEloNear: number; // [400, 3000]
  triEloFar: number; // [400, 3000]
  afpeBarePassRate: number; // [0, 1]
  afpeParetoPercentile: number; // [0, 100]
  masteryGatePassed: boolean;
  weakestDimension: "MSI" | "CGC" | "FGMS" | "TRI" | "AFPE";
}

export interface FsrsCardState {
  d: number; // [1, 10]
  s: number; // > 0 (days)
  lastReview: string; // RFC 3339
  reps: number;
  lapses: number;
}

export interface MentalModelSlot {
  id: string;
  state: "internalizing" | "internalized";
  trialsCompleted: number;
  trialsRequired: number;
}

export interface PlayerState {
  schema: "lore.course.player/1";
  memberId: string;
  revision: number;
  safeHarborMode: boolean;
  xp: number;
  computeCredits: number;
  clock: {
    gamePhase: GameTimePhase;
    actionsInPhase: number;
    streakDays: number;
    shieldsLeft: number;
  };
  focusDice: {
    mode: FocusMode;
    highSlotsLeft: number;
    lowSlotsLeft: number;
  };
  equipped: {
    mentalModelSlots: MentalModelSlot[];
    cyberwareIds: string[];
    blueprints: string[];
  };
  districtProgress: Record<
    string,
    {
      completedStages: string[];
      completedQuizzes: string[];
      wrongQuizzes: string[];
      litBuildings: string[];
    }
  >;
  leamByDistrict: Record<string, LeamMetrics>;
  fsrsSidecar: Record<string, FsrsCardState>;
  bonusWordsPool: string[];
  unlockedManualPages: string[];
  /** What was really learned, per course: every number the app shows is counted from here. */
  learning: Record<string, CourseLearning>;
  nextStep?: NextStep;
}

export interface NextStep { districtId: string; courseTitle: string; label: string }
export interface Tally { right: number; total: number }

export interface ConceptQuestion { kind: string; question: string; answer: string }
export interface ConceptCard {
  term: string;
  summary: string;
  questions: ConceptQuestion[];
  source: string;
  buildingId: string;
}
/** `cardId`: its L-Brain card. L-Brain alone decides when it is asked again. */
export interface ConceptRecord extends ConceptCard {
  learnedOn: string;
  cardId: string | null;
  sent: boolean;
  asked: number;
  firstCheckOn: string | null;
  supersededBy: string | null;
}

export interface CourseLearning {
  completedLectures: string[];
  confirmedReports: string[];
  links: string[];
  linkTries: Tally;
  concepts: ConceptRecord[];
  /** Best telling to Echo per lesson: key points covered of all. */
  teachBacks: Record<string, Tally>;
  predictions: Record<string, number>;
  diagnosis: Tally;
  reviews: Record<string, Tally>;
  exportedToPaper: string | null;
}

export interface DeckSummary {
  schema: "lore.course.summary/1";
  updatedAt: string;
  memberId: string;
  focusMode: FocusMode;
  highSlotsLeft: number;
  lowSlotsLeft: number;
  alertCount: number;
  alertBuildings: Array<{ districtId: string; buildingId: string; title: string; deepLink: string }>;
  weeklyClockFilled: number;
  weeklyClockTotal: number;
  streakDays: number;
  nextStep?: NextStep;
  /** At most one new paper waiting on a street. */
  frontierTitle?: string;
  frontierLink?: string;
}

export type GameCommand =
  | { type: "COMPLETE_LECTURE"; districtId: string; lectureId: string; title: string }
  | { type: "CONFIRM_REPORT"; districtId: string; npcId: string }
  | { type: "LEARN_CONCEPTS"; districtId: string; concepts: ConceptCard[] }
  | { type: "TRY_LINK"; districtId: string; linkId: string; right: boolean }
  | { type: "RECORD_PREDICTION"; districtId: string; predictionId: string; closeness: number }
  | { type: "RECORD_TEACH_BACK"; districtId: string; topicId: string; covered: number; total: number }
  | { type: "RECORD_DIAGNOSIS"; districtId: string; stageId: string; right: number; total: number }
  | { type: "RECORD_REVIEW"; districtId: string; term: string; kind: string; remembered: boolean }
  | { type: "SET_NEXT_STEP"; step: NextStep | null }
  | { type: "SET_FOCUS_MODE"; mode: FocusMode }
  | { type: "TOGGLE_SAFE_HARBOR"; enabled: boolean }
  | { type: "ADVANCE_PHASE"; phase?: GameTimePhase }
  | { type: "TOGGLE_CYBERWARE"; cyberwareId: string; equip: boolean }
  | { type: "EQUIP_MENTAL_MODEL"; modelId: string; trialsRequired: number }
  | { type: "RECORD_MENTAL_TRIAL"; modelId: string }
  | { type: "COMPLETE_STAGE"; districtId: string; stageId: string; buildingId?: string; baseCredits: number; usedBonusWords: string[]; bareHand: boolean }
  | { type: "ANSWER_QUIZ"; districtId: string; quizId: string; correct: boolean; termIds: string[]; upstreamTerms: string[] }
  | { type: "RESOLVE_ALERT_BOUNTY"; districtId: string; termId: string; kbNodeId?: string; remembered: boolean }
  | { type: "SUBMIT_TRIPLE_LOCK"; pairs: Array<{ from: string; rel: string; to: string }>; expected: Array<{ from: string; rel: string; to: string }> }
  | { type: "UNLOCK_MANUAL_PAGE"; pageId: string };

export interface CommandResult {
  ok: boolean;
  error?: string;
  state: PlayerState;
  events: Array<{ kind: string; payload: Record<string, unknown> }>;
}

export type DialogueOutcome =
  | "CORRECT"
  | "PARTIAL_MISCONCEPTION"
  | "WRONG_AXIOM"
  | "ASK_EXAMPLE"
  | "ROUTE_SIDE_QUEST";

export interface VerifiedCitation {
  chunkId: number;
  label: string;
  paperSha256: string;
  page: number;
  readerUrl: string;
}

export interface ScholarReply {
  npcId: string;
  outcome: DialogueOutcome;
  replyText: string;
  emotion: "idle" | "listening" | "thinking" | "speaking" | "happy" | "unsure" | "surprised" | "waiting" | "searching" | "noting";
  usedLocalLlm: boolean;
  fallbackStatic: boolean;
  fixedMaterialCardId?: string;
  fixedRewardItemId?: string;
  nextQuestAction?: string;
  bonusMultiplier: 1.0 | 1.2;
  matchedBonusWords: string[];
  citations: VerifiedCitation[];
  voiceHint?: { voice: string; rate: number; pitch: number };
}

export interface ExecResult {
  presetId: string;
  exitCode: number;
  stdout: string;
  stderr: string;
  timedOut: boolean;
  durationMs: number;
}

export type LayoutPreset = "linear-avenue" | "central-plaza" | "branching-campus";
export type PieceCategory = "road-terrain" | "building-shell" | "indoor-fixture" | "ambient-prop";

export interface ModularPieceSpec {
  id: string;
  category: PieceCategory;
  walkable: boolean;
  blocksMovement: boolean;
  textureAsset: string;
  defaultHeight: number;
  labelZh: string;
}

export interface PlacedPiece {
  x: number;
  y: number;
  z: number;
  rot: 0 | 90 | 180 | 270;
  pieceId: string;
  tint?: string;
  label?: string;
  buildingId?: string;
  termId?: string;
  role?: string;
}

export interface FixtureAnchor {
  id: string;
  pieceId: string;
  role: string;
  title: string;
  summaryZh: string;
  cell: [number, number];
  standCell: [number, number];
  termId?: string;
}

export interface BuildingInteriorAnchor {
  buildingId: string;
  stageId: string;
  title: string;
  prefab: BuildingPrefab;
  powerState: BuildingPowerState;
  doorCell: [number, number];
  approachCell: [number, number];
  interiorCenter: [number, number];
  boundsMin: [number, number];
  boundsMax: [number, number];
  fixtures: FixtureAnchor[];
}

export interface BlueprintValidationReport {
  passed: boolean;
  totalPieces: number;
  reachableBuildings: number;
  totalBuildings: number;
  reachableFixtures: number;
  totalFixtures: number;
  unknownPieces: string[];
  overlapCells: Array<[number, number, number]>;
  invalidRotations: number;
  outOfBoundsPieces: number;
  blockedDoors: string[];
  unreachableTargets: string[];
}

export interface DistrictBlueprint {
  schema: "lore.course.blueprint/1";
  districtId: string;
  title: string;
  layoutPreset: LayoutPreset;
  gridWidth: number;
  gridDepth: number;
  cellSizeM: number;
  spawnCell: [number, number];
  spawnYawDeg: number;
  skyAsset: string;
  accentColor: string;
  pieces: PlacedPiece[];
  buildings: BuildingInteriorAnchor[];
  validation: BlueprintValidationReport;
}

export type ScopeRing = "ring0-core-spine" | "ring1-near-subzone" | "ring2-far-portal";

export type PedagogyAct =
  | "act1-pain-and-vocab"
  | "act2-guided-micro-lab"
  | "act3-build-from-scratch"
  | "act4-break-and-debug"
  | "act5-tradeoffs-and-frontier";

export interface SeedReviewPaper {
  paperId: string;
  title: string;
  authors: string[];
  year: number;
  citations: number;
  keyConcepts: string[];
  painPoints: string[];
}

export interface ManualBridgePage {
  bridgeId: string;
  topicZh: string;
  whyNeededNow: string;
  onePageEssence: string[];
  targetFutureDistrictId: string;
}

export interface SyllabusStage {
  id: string;
  title: string;
  ring: ScopeRing;
  act: PedagogyAct;
  prefab: BuildingPrefab;
  prerequisites: string[];
  concepts: string[];
  painHook: string;
  observableCheck: string;
  manualBridgeIds: string[];
}

export interface CourseSyllabus {
  schema: "lore.course.syllabus/1";
  districtId: string;
  title: string;
  archetypes: DomainArchetype[];
  seedPapers: SeedReviewPaper[];
  stages: SyllabusStage[];
  farBridges: ManualBridgePage[];
}

export interface SyllabusGateResult {
  gate: string;
  passed: boolean;
  detail: string;
}

export interface SyllabusValidationReport {
  passed: boolean;
  gates: SyllabusGateResult[];
  ring0Count: number;
  ring1Count: number;
  ring2BridgeCount: number;
}
