import {
  CharacterStudioPanel,
  loadSavedAppearance,
  saveAppearance,
  type CharacterAppearance,
} from "./character";
import type { SceneProximityTarget } from "./CampusAtmosphere";
import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import type { DistrictBlueprint, EchoSceneContext, FixtureAnchor, LayoutPreset } from "../../../contracts/types";
import { EchoInlineAsk, useEchoFocusContext } from "./EchoInlineAsk";
import {
  CreateCourseModal,
  DeleteDistrictModal,
  EchoCompanionModal,
  HomeView,
  WorldMapView,
  type MapCameraState,
} from "./AcademyViews";
import { computeFrontierHexes, ensureDistrictCoords, type HexCoord } from "./academyMapLayout";
import {
  COURSE_TEMPLATES,
  DEFAULT_DISTRICTS,
  fetchDistrictBlueprint,
  type DistrictOption,
} from "./blueprintData";
import { LookModal } from "./LookModal";
import { moodOf, PLAIN, setLook, type Look } from "./look";
import { AddModal } from "./AddModal";
import { api, messageOf } from "./api";
import { BayMissionDrawer, type DiagnosisState } from "./BayMissionDrawer";
import { CampusMinimap } from "./CampusMinimap";
import { CourseSwitcher } from "./CourseSwitcher";
import { CampusStreetScene, type CampusFacilityId, type CampusPlayerTelemetry } from "./CampusStreetScene";
import { conceptsOf, conceptsOfLesson } from "./concepts";
import { DataCenterScene, type DataCenterBaySpec } from "./DataCenterScene";
import { DigitalLectureBoard, type Telling } from "./DigitalLectureBoard";
import { ArchivePanel, DecideCard, StationPanel } from "./FrontierPanel";
import { districtOf, EMPTY_STREET, LAB, loadStreet, looksLikePaper, type Paper, type Street, type Syllabus } from "./frontier";
import { HomeBaseView } from "./HomeBaseView";
import { LECTURE_PROFESSORS, LectureHallScene } from "./LectureHallScene";
import {
  DATACENTER_BAYS,
  DATACENTER_MISSIONS,
  DATACENTER_NPCS,
  getMissionsForBay,
  type DataCenterStageMission,
} from "./k8sMasteryData";
import { toSeminar, type Lesson } from "./lessonAdapter";
import type { DocSeminarLesson } from "./lectureSeminars";
import type { ModularWorldScene } from "./ModularWorldScene";
import { TemplateFacilityScene, type InteriorInspectionAngle } from "./TemplateFacilityScene";
import { RoboticsFoundryScene } from "./RoboticsFoundryScene";
import {
  ROBOTICS_BAYS,
  ROBOTICS_MISSIONS,
  ROBOTICS_NPCS,
  getRoboticsMissionsForBay,
} from "./roboticsMasteryData";
import { createChronPlan, ReviewPanel, type ChronPlanResult } from "./ReviewPanel";
import { InventoryPanel, ManualPanel, NpcDialogueModal, QuestPanel } from "./RpgPanels";
import {
  DISTRICT_DIALOGUES,
  DISTRICT_FAR_BRIDGES,
  DISTRICT_MANUAL_ENTRIES,
  ITEM_CATALOG,
  PROFESSION_OUTFITS,
  type NpcOption,
  type QuestStepAction,
} from "./rpgData";
import {
  backupAndMigrateLegacyProgress,
  buildResolvedQuests,
  courseSites,
  hydrateBackendCourseSteps,
  isBayMainCleared,
  learnedHalls,
  resolveCoursePlan,
  resolveObjective,
} from "./objectiveResolver";
import {
  computeCourseRoadLighting,
  findBuildingSpec,
  sceneViewForBuilding,
} from "./roadGraph";
import { BUILDING_STAGES, type TacticalStepDef } from "./stageCatalog";
import { useMarginNotes } from "./useMarginNotes";
import { useWorld, type Command } from "./useWorld";
import { loreVoice } from "./voicePlayer";

const SYSTEMS_STEPS: TacticalStepDef[] = [
  {
    id: "inspect",
    label: "檢查節點狀態",
    activeNode: "both",
    socraticQuestion: "在動手調整任何節點之前，你怎麼知道目前哪一台機器的心跳已經逾時？",
    output: "$ kubectl get nodes\ncontrol-plane   Ready\nworker-01       Ready\nworker-02       NotReady（心跳逾時）",
  },
  {
    id: "cordon",
    label: "隔離故障節點",
    activeNode: "workers",
    prereqHint: "請先檢查節點狀態，確認哪一台節點失聯再執行隔離。",
    socraticQuestion: "如果直接重啟服務而不標記異常節點，排程器會不會把新任務再次派回這台故障主機？",
    output: "$ kubectl cordon worker-02\nworker-02 已標記為不可排程，新工作將避開故障機櫃。",
  },
  {
    id: "reschedule",
    label: "重新調度工作負載",
    activeNode: "control",
    prereqHint: "請先隔離故障節點，避免排程器把負載再次送回異常主機。",
    socraticQuestion: "異常節點已經隔離，現在該由哪個平面重新把工作負載派發到健康節點？",
    output: "$ kubectl rollout restart deploy/api-gateway\n控制平面已將工作負載遷移至 worker-01，叢集恢復穩定，相鄰建築光纖已接通。",
  },
];

const ROBOTICS_STEPS: TacticalStepDef[] = [
  {
    id: "fk-check",
    label: "核對連桿座標與正運動學",
    activeNode: "control",
    socraticQuestion: "若不先對齊關節座標系方向，後面的誤差訊號正負號會發生什麼事？",
    output: "已完成三軸連桿 SE(3) 座標校準，末端實際位置與感測讀數一致。",
  },
  {
    id: "pd-damp",
    label: "補入微分阻尼抑制振盪",
    activeNode: "both",
    prereqHint: "請先核對連桿座標系，再調整閉迴路控制參數。",
    socraticQuestion: "機械臂過衝後反覆來回擺盪，哪一項控制力跟「速度方向」相反、能吸收多餘動能？",
    output: "已導入微分阻尼 D 項：階躍響應超調降至 3.8%，0.65 秒穩定收斂。",
  },
  {
    id: "gravity-ff",
    label: "啟用重力前饋補償",
    activeNode: "workers",
    prereqHint: "請先讓基本閉迴路停止振盪，再加入負重重力前饋。",
    socraticQuestion: "當末端抓起 2 公斤重物產生靜態下垂，直接提前算出重力力矩抵銷為何比狂拉 P 增益更穩？",
    output: "已疊加重力前饋與力矩限幅，通過 2 kg 負重測試，相鄰阻尼實驗室已解鎖供電。",
  },
];

type AppView = "home" | "map" | "street" | "datacenter" | "robotics" | "lecture" | "homebase" | "template" | "district";
type OverlayMode = "none" | "add" | "archive" | "station" | "quest" | "review" | "inventory" | "manual" | "dialogue" | "console" | "echo" | "settings";
type SettingsTab = "character" | "controls" | "theme";
type TimePhase = "morning" | "afternoon" | "dusk" | "night";

interface LoreThemeDef {
  id: string;
  name: string;
  dark: boolean;
  sw: [string, string, string, string];
}

const LORE_THEMES: LoreThemeDef[] = [
  { id: "hacker", name: "駭客終端", dark: true, sw: ["#121712", "#16c94d", "#39ff6a", "#a8ffbc"] },
  { id: "amber", name: "琥珀終端", dark: true, sw: ["#1c1a16", "#ff8a1f", "#ffb000", "#ffd98a"] },
  { id: "ice", name: "冰晶藍", dark: true, sw: ["#172028", "#2fb2e6", "#5ce1ff", "#b8f2ff"] },
  { id: "ultraviolet", name: "紫外線", dark: true, sw: ["#1b1530", "#8c5cff", "#ae7aff", "#dcc8ff"] },
  { id: "redalert", name: "紅色警戒", dark: true, sw: ["#1d1517", "#e8323f", "#ff4752", "#ffa3a8"] },
  { id: "neon", name: "霓虹夜市", dark: true, sw: ["#161731", "#ff3fb4", "#2de2e6", "#ffd23f"] },
  { id: "shibuya", name: "澀谷雨夜", dark: true, sw: ["#151c26", "#ff5fa2", "#4fd8ff", "#a98cff"] },
  { id: "hongkong", name: "香港霓虹", dark: true, sw: ["#122220", "#ff5147", "#2ee6a6", "#ffc845"] },
  { id: "synthwave", name: "落日合成", dark: true, sw: ["#1e1329", "#ff8a3d", "#ff4fa0", "#b691ff"] },
  { id: "aurora", name: "極光", dark: true, sw: ["#121b2a", "#4cf5a8", "#46c8ff", "#d58cff"] },
  { id: "lavender", name: "薰衣草", dark: false, sw: ["#ebe7f6", "#b7abdb", "#6f4fd0", "#5232ad"] },
  { id: "lemon", name: "檸檬塔", dark: false, sw: ["#faf2d2", "#ffdf5e", "#f5c518", "#e9a200"] },
  { id: "mint", name: "薄荷", dark: false, sw: ["#e2f3eb", "#9eccb5", "#0b7a5d", "#08604a"] },
  { id: "blueberry", name: "藍莓", dark: false, sw: ["#e3e8f6", "#a6b3db", "#3a4bb0", "#2a3888"] },
  { id: "strawberry", name: "草莓", dark: false, sw: ["#f9e4ea", "#d9a2b4", "#c8254f", "#9c1a3c"] },
  { id: "giftbox", name: "甜點禮盒", dark: false, sw: ["#f8efe4", "#e0457b", "#3ec7a0", "#f5c518"] },
  { id: "peachlavender", name: "蜜桃薰衣草", dark: false, sw: ["#fae7da", "#ff8a5c", "#9b7fe6", "#e86a9e"] },
  { id: "sakuramatcha", name: "櫻花抹茶", dark: false, sw: ["#f5eaee", "#f08cae", "#8dba4a", "#8c4f42"] },
  { id: "blueberrylemon", name: "藍莓檸檬", dark: false, sw: ["#e6ebf7", "#4a5fd0", "#f5c518", "#a462d4"] },
  { id: "caramelpistachio", name: "焦糖開心果", dark: false, sw: ["#f2e7d6", "#d68b3a", "#93c572", "#cf6f84"] },
];

const LORE_THEME_MAP = new Map(LORE_THEMES.map((t) => [t.id, t]));
const WALK_SPEED_STORAGE_KEY = "lcourse.walkSpeed.v1";
const DEFAULT_WALK_SPEED = 2.8;

function readInitialLoreThemeId(): string {
  try {
    const domId = document.documentElement.dataset.theme;
    if (domId && LORE_THEME_MAP.has(domId)) return domId;
    const raw = window.localStorage.getItem("lore.theme");
    const parsed = raw ? (raw.startsWith("\"") ? JSON.parse(raw) : raw) : null;
    if (typeof parsed === "string" && LORE_THEME_MAP.has(parsed)) return parsed;
  } catch { /* ignore storage errors */ }
  return "ice";
}

function readInitialWalkSpeed(): number {
  try {
    const raw = window.localStorage.getItem(WALK_SPEED_STORAGE_KEY);
    const n = raw ? Number(raw) : NaN;
    if (Number.isFinite(n) && n >= 1.0 && n <= 4.0) return Number(n.toFixed(1));
  } catch { /* ignore storage errors */ }
  return DEFAULT_WALK_SPEED;
}

interface PendingReward {
  id: string;
  name: string;
  image: string;
  note: string;
}

declare global {
  interface Window {
    __MODULAR_WORLD__?: {
      setView: (view: AppView) => void;
      openCreateCourse: (open: boolean) => void;
      openAdd: (start?: { reference?: string; field?: string }) => void;
      requestDeleteDistrict: (id: string | null) => void;
      teleport: (gx: number, gz: number, yaw?: number, distance?: number, pitch?: number) => void;
      setLayout: (layout: LayoutPreset) => void;
      setDistrict: (id: string) => void;
      setTheme: (dark: boolean) => void;
      setLoreTheme: (themeId: string) => void;
      openSettings: (open: boolean, tab?: SettingsTab) => void;
      setWalkSpeed: (mult: number) => void;
      setTimePhase: (phase: TimePhase) => void;
      openQuest: (open: boolean) => void;
      openReview: (open: boolean) => void;
      openManual: (open: boolean) => void;
      openDialogue: (open: boolean) => void;
      openEcho: (open: boolean) => void;
      selectFixtureByRole: (role: string) => void;
      openConsole: (open: boolean) => void;
      completeStageForTest: () => void;
      openInventory: (open: boolean) => void;
      selectOutfitForTest: (outfitId: string) => void;
      selectStation: (stationId: string | null) => void;
      selectBay: (bayId: string | null) => void;
      callMaster: (bayId: string, masterId?: string) => boolean;
      openLecture: (topicId?: string, focusBoard?: boolean) => void;
      setLectureFocused: (focused: boolean) => void;
      walkToLecturePodium: (professorId?: string) => void;
      walkToFacility: (facilityId: string) => void;
      enterBuilding: (buildingId: string) => void;
      inspectTemplateInterior: (buildingId: string) => void;
      focusBuildingExterior: (buildingId: string) => boolean;
      setInteriorCamera: (angle: InteriorInspectionAngle | null) => void;
      getGeometryDiagnostics: () => unknown;
      getState: () => unknown;
    };
  }
}

const NO_PROGRESS: string[] = [];
const CHRON_KEY = "lcourse.chron.v1";
const LAB_DISTRICT: DistrictOption = {
  id: LAB, title: "自選論文", shortTitle: "自選論文", topicSummary: "", domain: "custom",
  defaultLayout: "linear-avenue", accent: "#A78BFA", buildings: [],
};
const HOUSE_PROFESSOR = { id: "house", name: "駐館教授", title: "", accentHex: "#5DDEFA" };

/** The hall where a concept was learned: that building dims when it is due. */
function hallOf(buildingId: string): CampusFacilityId | "template" {
  if (buildingId.startsWith("bay-r")) return "robotics";
  if (buildingId.startsWith("bay-")) return "datacenter";
  return buildingId.startsWith("bldg-") ? "template" : "lecture";
}
const union = (...lists: Array<string[] | undefined>) => [...new Set(lists.flatMap((l) => l ?? []))];
function store(key: string, value: unknown) {
  try { window.localStorage.setItem(key, JSON.stringify(value)); } catch { /* kept on the server */ }
}

/** A lesson written from papers, open on the board. */
interface Guest { raw: Lesson; board: DocSeminarLesson; paperId?: string; stageId?: string }
const REPORTS: Record<string, string> = {
  "junior-an": "A 區有一台工作節點心跳逾時，能幫我查一下叢集狀態嗎？",
  "rob-intern-lin": "四足機器人一落地就打滑，能幫我到一號中控台檢查訓練設定嗎？",
};
const DISTRICTS_STORAGE_KEY = "lore-course-districts-v5";
const DEFAULT_OWNED_IDS = ITEM_CATALOG.filter((i) => i.ownedByDefault).map((i) => i.id);

function readCourseProgress(key: string): Record<string, string[]> {
  try {
    const stored = JSON.parse(window.localStorage.getItem(key) ?? "{}");
    const entries = Object.entries(stored).filter((entry): entry is [string, string[]] =>
      Array.isArray(entry[1]) && entry[1].every(id => typeof id === "string"));
    return Object.fromEntries(entries);
  } catch {
    return {};
  }
}

function loadInitialDistricts(): DistrictOption[] {
  try {
    const raw = window.localStorage.getItem(DISTRICTS_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as DistrictOption[];
      if (Array.isArray(parsed)) {
        const cleaned = parsed.filter((d) => d && d.id && d.id !== "medical-imaging");
        if (cleaned.length > 0) return ensureDistrictCoords(cleaned);
      }
    }
  } catch {
    // ignore storage errors
  }
  return ensureDistrictCoords(DEFAULT_DISTRICTS);
}

export function ModularApp() {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const streetHostRef = useRef<HTMLDivElement | null>(null);
  const dcHostRef = useRef<HTMLDivElement | null>(null);
  const robHostRef = useRef<HTMLDivElement | null>(null);
  const lectureHostRef = useRef<HTMLDivElement | null>(null);
  const sceneRef = useRef<ModularWorldScene | null>(null);
  const streetSceneRef = useRef<CampusStreetScene | null>(null);
  const dcSceneRef = useRef<DataCenterScene | null>(null);
  const robSceneRef = useRef<RoboticsFoundryScene | null>(null);
  const lectureSceneRef = useRef<LectureHallScene | null>(null);
  const templateHostRef = useRef<HTMLDivElement | null>(null);
  const templateSceneRef = useRef<TemplateFacilityScene | null>(null);
  const streetSpawnFacilityRef = useRef<string | undefined>(undefined);
  const districtIdRef = useRef("k8s-campaign");

  // Run M0 one-time legacy progress backup & exact-ID normalization before reading stored progress
  useMemo(() => {
    try {
      backupAndMigrateLegacyProgress(window.localStorage);
    } catch { /* non-browser or restricted storage */ }
  }, []);

  const [view, setView] = useState<AppView>("home");
  const [nearFacilityId, setNearFacilityId] = useState<CampusFacilityId | null>(null);
  const [activeBuildingId, setActiveBuildingId] = useState<string | null>(null);
  const [backendStepsRev, setBackendStepsRev] = useState(0);
  const [playerTelemetry, setPlayerTelemetry] = useState<CampusPlayerTelemetry>({
    x: 0,
    z: 1.4,
    yaw: Math.PI,
    nearBuildingId: null,
  });
  const [districts, setDistricts] = useState<DistrictOption[]>(loadInitialDistricts);
  const [districtId, setDistrictId] = useState<string>(() => loadInitialDistricts()[0]?.id ?? "k8s-campaign");
  const [themeId, setThemeId] = useState<string>(readInitialLoreThemeId);
  const lastDarkThemeRef = useRef<string>(LORE_THEME_MAP.get(readInitialLoreThemeId())?.dark ? readInitialLoreThemeId() : "ice");
  const lastLightThemeRef = useRef<string>(!LORE_THEME_MAP.get(readInitialLoreThemeId())?.dark ? readInitialLoreThemeId() : "giftbox");
  const darkMode = LORE_THEME_MAP.get(themeId)?.dark ?? true;
  const [timePhase, setTimePhase] = useState<TimePhase>(() => (LORE_THEME_MAP.get(readInitialLoreThemeId())?.dark ?? true) ? "night" : "afternoon");
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("character");
  const [walkSpeed, setWalkSpeedState] = useState<number>(readInitialWalkSpeed);
  const [characterAppearance, setCharacterAppearance] = useState<CharacterAppearance>(() => loadSavedAppearance());

  const selectLoreTheme = useCallback((nextId: string, persist = true) => {
    const def = LORE_THEME_MAP.get(nextId);
    if (!def) return;
    if (def.dark) lastDarkThemeRef.current = def.id;
    else lastLightThemeRef.current = def.id;
    setThemeId(def.id);
    if (persist) {
      try { window.localStorage.setItem("lore.theme", def.id); } catch { /* ignore */ }
      const loreTheme = (window as unknown as { LoreTheme?: { choose?: (id: string) => void } }).LoreTheme;
      if (loreTheme?.choose) {
        loreTheme.choose(def.id);
      } else {
        void fetch("/api/theme", {
          method: "PUT",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ theme: def.id }),
        }).catch(() => undefined);
      }
    }
  }, []);

  const setDarkMode = useCallback((next: boolean | ((prev: boolean) => boolean)) => {
    setThemeId((currId) => {
      const currDark = LORE_THEME_MAP.get(currId)?.dark ?? true;
      const wantDark = typeof next === "function" ? next(currDark) : next;
      if (wantDark === currDark) return currId;
      const targetId = wantDark ? lastDarkThemeRef.current : lastLightThemeRef.current;
      try { window.localStorage.setItem("lore.theme", targetId); } catch { /* ignore */ }
      return targetId;
    });
  }, []);

  const handleWalkSpeedChange = useCallback((mult: number) => {
    const clamped = Math.max(1.0, Math.min(4.0, Number((Number.isFinite(mult) ? mult : DEFAULT_WALK_SPEED).toFixed(1))));
    setWalkSpeedState(clamped);
    try { window.localStorage.setItem(WALK_SPEED_STORAGE_KEY, String(clamped)); } catch { /* ignore */ }
    streetSceneRef.current?.setWalkSpeedMultiplier(clamped);
    window.dispatchEvent(new CustomEvent("lcourse-walk-speed", { detail: clamped }));
  }, []);

  const handleAppearanceChange = useCallback((next: CharacterAppearance) => {
    setCharacterAppearance(next);
    saveAppearance(next);
    streetSceneRef.current?.applyAppearance(next);
    window.dispatchEvent(new CustomEvent("lcourse-appearance", { detail: next }));
  }, []);

  // v2 Shared Macro-Facility State (Supercompute Data Center + Robotics Foundry + Digital Lecture Hall + Home Base)
  const [dcBays, setDcBays] = useState<DataCenterBaySpec[]>(DATACENTER_BAYS);
  const [robBays, setRobBays] = useState<DataCenterBaySpec[]>(ROBOTICS_BAYS);
  const [activeBayId, setActiveBayId] = useState<string | null>(null);
  const [nearbyTarget, setNearbyTarget] = useState<SceneProximityTarget | null>(null);
  const [report, setReport] = useState<{ id: string; name: string; line: string } | null>(null);
  const [selectedStationId, setSelectedStationId] = useState<string | null>(null);
  const [selectedBayId, setSelectedBayId] = useState<string | null>(null);
  const [selectedMissionId, setSelectedMissionId] = useState<string | null>(null);
  // Course-instance-scoped progress (cloning a course NEVER contaminates another instance!)
  // The server keeps progress; these copies show a step at once and carry it while the server is away.
  const world = useWorld();
  const [localStages, setCompletedStagesByCourse] = useState(() => readCourseProgress("lcourse.completed.stages.v1"));
  const [localLectures, setCompletedLecturesByCourse] = useState(() =>
    readCourseProgress("lcourse.completed.lectures.v2"));
  const [localReports, setTalkedNpcsByCourse] = useState(() =>
    readCourseProgress("lcourse.confirmed.reports.v1"));
  const progressOf = useCallback((id: string) => ({
    completedStageIds: union(world.stages[id], localStages[id]),
    completedLectureIds: union(world.learning[id]?.completedLectures, localLectures[id]),
    talkedNpcIds: union(world.learning[id]?.confirmedReports, localReports[id]),
  }), [world.stages, world.learning, localStages, localLectures, localReports]);
  const { completedStageIds: completedDcStageIds, completedLectureIds, talkedNpcIds } = useMemo(() => progressOf(districtId), [progressOf, districtId]);
  const [masterWalkState, setMasterWalkState] = useState<"idle" | "walking" | "arrived">("idle");
  const [arrivedMasterName, setArrivedMasterName] = useState<string | null>(null);
  const [diagnosis, setDiagnosis] = useState<Record<string, DiagnosisState>>({});
  const [lectureTopicId, setLectureTopicId] = useState<string>("math-robotics-pid");
  const [lectureTopicSeq, setLectureTopicSeq] = useState<number>(0);
  const [lectureFocused, setLectureFocused] = useState<boolean>(false);
  const [nearProfessorId, setNearProfessorId] = useState<string | null>(null);
  const [telling, setTelling] = useState<Telling | null>(null);
  const [lectureReturnView, setLectureReturnView] = useState<AppView>("street");

  // Map-level modals, camera persistence (3D <-> Map continuity!) & frontier placement
  const [createOpen, setCreateOpen] = useState(false);
  const [adding, setAdding] = useState<{ reference?: string; file?: File; field?: string; topic?: string }>({});
  const [street, setStreet] = useState<Street>(EMPTY_STREET);
  const [paperId, setPaperId] = useState<string | null>(null);
  const [deciding, setDeciding] = useState<Paper | null>(null);
  const [guest, setGuest] = useState<Guest | null>(null);
  const [stationState, setStationState] = useState<{ busy: boolean; problem: string | null }>({ busy: false, problem: null });
  const [reviewScope, setReviewScope] = useState<string[] | undefined>(undefined);
  const [toast, setToast] = useState<string | null>(null);
  const [echoInlineOpen, setEchoInlineOpen] = useState(false);
  /** When the lesson or mission in front of the learner was opened: its real time goes to L-Chron. */
  const openedAt = useRef(Date.now());
  const minutesSpent = () => Math.min(120, Math.round((Date.now() - openedAt.current) / 6000) / 10);
  const [pendingTargetHex, setPendingTargetHex] = useState<HexCoord | null>(null);
  const [mapCamera, setMapCamera] = useState<MapCameraState | null>(null);
  const [focusCoord, setFocusCoord] = useState<HexCoord | null>(null);
  const [deleteTargetId, setDeleteTargetId] = useState<string | null>(null);
  const [mapBanner, setMapBanner] = useState<string | null>(null);

  // 3D District state
  const [blueprint, setBlueprint] = useState<DistrictBlueprint | null>(null);
  const [overlay, setOverlay] = useState<OverlayMode>("none");
  const [buildingTitle, setBuildingTitle] = useState<string | null>(null);
  const [selectedFixture, setSelectedFixture] = useState<FixtureAnchor | null>(null);
  const [selectedAccent, setSelectedAccent] = useState<string | null>(null);

  // Core RPG + Review State
  const [completedStepIdx, setCompletedStepIdx] = useState(0);
  const [terminalText, setTerminalText] = useState<string>("點擊下方指令依序排查叢集異常。");
  const [stageClearedByDistrict, setStageClearedByDistrict] = useState<Record<string, boolean>>({});
  const [talkedByDistrict, setTalkedByDistrict] = useState<Record<string, boolean>>({});
  const [pickedOptionByKey, setPickedOptionByKey] = useState<Record<string, string | null>>({});
  const [inspectedFixturesByDistrict, setInspectedFixturesByDistrict] = useState<Record<string, string[]>>({});
  const [chronPlanByDistrict, setChronPlanByDistrict] = useState<Record<string, ChronPlanResult | null>>(() => {
    try { return JSON.parse(window.localStorage.getItem(CHRON_KEY) ?? "{}") ?? {}; } catch { return {}; }
  });
  const [pendingReward, setPendingReward] = useState<PendingReward | null>(null);

  const [ownedItemIds, setOwnedItemIds] = useState<string[]>(DEFAULT_OWNED_IDS);
  const [equippedCyberware, setEquippedCyberware] = useState<boolean>(false);
  const [thoughtSlots, setThoughtSlots] = useState<Array<string | null>>([
    "artifact-axiom-ring",
    null,
    null,
    null,
  ]);
  const [internalizeProgress, setInternalizeProgress] = useState<Record<string, number>>({
    "artifact-axiom-ring": 1,
  });
  const [equippedOutfitId, setEquippedOutfitId] = useState<string>("academy-cadet");
  const [socraticCount, setSocraticCount] = useState<number>(3);
  const [talkedTerms, setDecodedTerms] = useState<string[]>([]);
  const [marginNotes, changeMarginNote] = useMarginNotes(setToast);

  // The course list lives on the server; this computer's copy is what shows while it is away.
  const courseSaving = useRef<"loading" | "ready">("loading");
  const lastSavedDistrictsJson = useRef<string>("");
  useEffect(() => {
    let alive = true;
    api<{ districts: DistrictOption[] | null }>("/api/courses/mine").then(async ({ districts: mine }) => {
      if (!alive) return;
      let list = mine ?? districts;
      // a paper sent from another app may stand on the lab's street before the map has one
      if (!list.some((d) => d.id === LAB) && (await loadStreet(LAB).catch(() => EMPTY_STREET)).stations.length > 0) {
        list = [...list, { ...LAB_DISTRICT, hexCoord: computeFrontierHexes(list, 1)[0] ?? [0, 1] }];
      }
      const normalized = ensureDistrictCoords(list);
      const serialized = JSON.stringify(normalized);
      lastSavedDistrictsJson.current = serialized;
      courseSaving.current = "ready";
      if (alive) setDistricts(normalized);
      if (!mine) await api("/api/courses/mine", "PUT", { districts: normalized });
    }).catch(() => { /* the list on this computer stays */ });
    return () => { alive = false; };
  }, []);
  useEffect(() => {
    store(DISTRICTS_STORAGE_KEY, districts);
    if (courseSaving.current !== "ready") return;
    const serialized = JSON.stringify(districts);
    if (serialized === lastSavedDistrictsJson.current) return;
    const t = window.setTimeout(() => {
      lastSavedDistrictsJson.current = serialized;
      void api("/api/courses/mine", "PUT", { districts }).catch((e) => setToast(`課程清單沒有存下來：${messageOf(e)}`));
    }, 300);
    return () => window.clearTimeout(t);
  }, [districts]);
  useEffect(() => store(CHRON_KEY, chronPlanByDistrict), [chronPlanByDistrict]);

  useEffect(() => {
    districtIdRef.current = districtId;
  }, [districtId]);

  useEffect(() => store("lcourse.completed.stages.v1", localStages), [localStages]);
  useEffect(() => store("lcourse.completed.lectures.v2", localLectures), [localLectures]);
  useEffect(() => store("lcourse.confirmed.reports.v1", localReports), [localReports]);

  // What was finished on this computer before the server kept it is handed over once.
  const handedOver = useRef(false);
  useEffect(() => {
    if (!world.loaded || handedOver.current) return;
    handedOver.current = true;
    const old: Command[] = [];
    for (const [d, ids] of Object.entries(localLectures)) for (const id of ids) {
      if (world.learning[d]?.completedLectures?.includes(id)) continue;
      old.push({ type: "COMPLETE_LECTURE", districtId: d, lectureId: id, title: id });
      const concepts = conceptsOf(id, "lecture", "lecture");
      if (concepts.length > 0) old.push({ type: "LEARN_CONCEPTS", districtId: d, concepts });
    }
    for (const [d, ids] of Object.entries(localReports)) for (const id of ids) {
      if (!world.learning[d]?.confirmedReports?.includes(id)) old.push({ type: "CONFIRM_REPORT", districtId: d, npcId: id });
    }
    if (old.length > 0) void world.save(old);
  }, [world.loaded]);

  useEffect(() => {
    setNearbyTarget(null);
    setReport(null);
    loreVoice.stop();
  }, [view]);

  const activeDistrict = useMemo(
    () => districts.find((d) => d.id === districtId) ?? districts[0] ?? null,
    [districts, districtId],
  );
  const activeLayout: LayoutPreset = activeDistrict?.defaultLayout ?? "linear-avenue";

  const isRobotics = activeDistrict?.domain === "robotics";
  const stageCleared = Boolean(stageClearedByDistrict[districtId]);
  const talkedToMentor = Boolean(talkedByDistrict[districtId]);
  const inspectedRoles = inspectedFixturesByDistrict[districtId] ?? [];

  const dynamicBuildingStage = buildingTitle ? BUILDING_STAGES[buildingTitle] ?? null : null;
  const activeStageKey = dynamicBuildingStage ? `${districtId}:${dynamicBuildingStage.stageId}` : districtId;

  const steps: TacticalStepDef[] = dynamicBuildingStage
    ? dynamicBuildingStage.steps
    : isRobotics
      ? ROBOTICS_STEPS
      : SYSTEMS_STEPS;
  const dialogueScenario =
    dynamicBuildingStage?.dialogue ?? DISTRICT_DIALOGUES[districtId] ?? DISTRICT_DIALOGUES["k8s-campaign"];
  const totalDueReviews = world.review.total;
  const dueHere = useMemo(() => new Set(world.review.dim.filter((d) => d.districtId === districtId).map((d) => d.buildingId)), [world.review, districtId]);
  const decodedTerms = useMemo(() => union(talkedTerms, [...DATACENTER_MISSIONS, ...ROBOTICS_MISSIONS]
    .filter((m) => completedDcStageIds.includes(m.stageId)).flatMap((m) => m.decodesTerms)), [talkedTerms, completedDcStageIds]);

  // Hydrate canonical course steps from backend (/api/courses/{id}/steps) whenever active course changes
  useEffect(() => {
    let alive = true;
    void hydrateBackendCourseSteps(districtId).then((plan) => {
      if (alive && plan) setBackendStepsRev((r) => r + 1);
    });
    return () => { alive = false; };
  }, [districtId]);

  const coursePlan = useMemo(
    () => resolveCoursePlan(activeDistrict, completedDcStageIds),
    [activeDistrict, completedDcStageIds, backendStepsRev],
  );
  const selectedStation = coursePlan.templateStations.find(st => st.id === selectedStationId);
  const stationDone = !!selectedStation && completedDcStageIds.includes(selectedStation.stageId);
  const courseProgress = useMemo(
    () => ({
      completedLectureIds, completedStageIds: completedDcStageIds, talkedNpcIds,
      frontier: street.stations[0] ? { id: street.stations[0].id, title: street.stations[0].title } : null,
    }),
    [completedLectureIds, completedDcStageIds, talkedNpcIds, street],
  );
  const resolvedObjective = useMemo(
    () => resolveObjective(activeDistrict, view, courseProgress),
    [activeDistrict, view, courseProgress],
  );
  const echoContext: EchoSceneContext = useMemo(() => {
    const rawFacility = activeBuildingId ?? nearFacilityId ?? resolvedObjective.targetBuildingId;
    const facilityName = rawFacility ? (findBuildingSpec(rawFacility)?.title ?? rawFacility) : null;
    return {
      scene: view,
      facility: facilityName,
      course: activeDistrict?.title ?? districtId,
      lesson: view === "lecture" ? lectureTopicId : guest?.board.id ?? null,
      step: resolvedObjective.stepId,
      objective: resolvedObjective.stepLabel,
      board: view === "lecture" && lectureFocused ? lectureTopicId : null,
      error: stationState.problem ?? null,
    };
  }, [
    view,
    activeBuildingId,
    nearFacilityId,
    resolvedObjective,
    activeDistrict,
    districtId,
    lectureTopicId,
    guest,
    lectureFocused,
    stationState.problem,
  ]);
  useEchoFocusContext(echoContext, view !== "home");
  useEffect(() => {
    if (report && (overlay !== "none" || selectedBayId || resolvedObjective.inViewTarget?.id !== report.id)) {
      loreVoice.stop();
      setReport(null);
    }
  }, [overlay, selectedBayId, report, resolvedObjective]);

  const manualEntries = DISTRICT_MANUAL_ENTRIES[districtId] ?? DISTRICT_MANUAL_ENTRIES["k8s-campaign"];
  const farBridges = DISTRICT_FAR_BRIDGES[districtId] ?? DISTRICT_FAR_BRIDGES["k8s-campaign"];
  const quests = useMemo(
    () => buildResolvedQuests(activeDistrict, courseProgress, totalDueReviews),
    [activeDistrict, courseProgress, totalDueReviews],
  );
  const primaryBuildingName = blueprint?.buildings[0]?.title ?? activeDistrict?.buildings[0]?.title ?? "首棟建築";

  // Home and map show what was really done and what is really due.
  const liveDistricts = useMemo(() => districts.map((d) => ({
    ...d,
    buildings: courseSites(d, progressOf(d.id), new Set(world.review.dim.filter((x) => x.districtId === d.id).map((x) => x.buildingId))),
  })), [districts, progressOf, world.review]);
  const clearedByDistrict = useMemo(() => Object.fromEntries(liveDistricts.map((d) => [d.id, d.buildings.length > 0 && d.buildings.every((b) => b.powerState === "cleared")])), [liveDistricts]);
  const clearedDistrictCount = Object.values(clearedByDistrict).filter(Boolean).length;

  const refreshStreet = useCallback(async (id: string) => {
    try { const next = { ...EMPTY_STREET, ...(await loadStreet(id)) }; if (districtIdRef.current === id) setStreet(next); } catch { if (districtIdRef.current === id) setStreet(EMPTY_STREET); }
  }, []);
  useEffect(() => { setStreet(EMPTY_STREET); void refreshStreet(districtId); }, [districtId, refreshStreet]);
  useEffect(() => { if (view === "street") void refreshStreet(districtId); }, [view]);

  // L-Deck shows this one step.
  useEffect(() => {
    if (!world.loaded || view === "home" || view === "map" || !activeDistrict) return;
    void world.save([{ type: "SET_NEXT_STEP", step: resolvedObjective.stepId === "all-done" ? null : { districtId, courseTitle: activeDistrict.title, label: resolvedObjective.stepLabel } }]);
  }, [world.loaded, view === "home" || view === "map", districtId, resolvedObjective.stepId]);

  // Each course has its own mood; its field decides until the learner chooses one.
  const [looks, setLooks] = useState<Record<string, Look>>({});
  const [lookFor, setLookFor] = useState<DistrictOption | null>(null);
  const look = useMemo(() => looks[districtId] ?? (activeDistrict ? moodOf(activeDistrict) : PLAIN), [looks, districtId, activeDistrict]);
  useEffect(() => {
    void api<{ look: Look | null }>(`/api/courses/${encodeURIComponent(districtId)}/look`)
      .then((r) => { if (r.look) setLooks((prev) => ({ ...prev, [districtId]: r.look! })); })
      .catch(() => undefined); // the mood of the field stays
  }, [districtId]);

  // Sync LoreForge 20-theme choice from shared /api/theme (private/shared/ui.toml) on mount & focus
  useEffect(() => {
    let alive = true;
    const pullSharedTheme = () => {
      void fetch("/api/theme", { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : null))
        .then((data: { theme?: string } | null) => {
          if (!alive || !data?.theme) return;
          if (LORE_THEME_MAP.has(data.theme)) selectLoreTheme(data.theme, false);
        })
        .catch(() => undefined);
    };
    pullSharedTheme();
    const onLoreTheme = (e: Event) => {
      const id = (e as CustomEvent<{ id?: string }>).detail?.id;
      if (id && LORE_THEME_MAP.has(id)) selectLoreTheme(id, false);
    };
    const onVisible = () => { if (!document.hidden) pullSharedTheme(); };
    document.addEventListener("lore-theme", onLoreTheme);
    window.addEventListener("focus", pullSharedTheme);
    document.addEventListener("visibilitychange", onVisible);

    // Also respect external direct data-theme changes (e.g. LoreTheme / tests)
    const obs = new MutationObserver(() => {
      const domId = document.documentElement.dataset.theme;
      if (domId && LORE_THEME_MAP.has(domId)) {
        const def = LORE_THEME_MAP.get(domId)!;
        if (def.dark) lastDarkThemeRef.current = def.id;
        else lastLightThemeRef.current = def.id;
        setThemeId((prev) => (prev === domId ? prev : domId));
      }
    });
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => {
      alive = false;
      document.removeEventListener("lore-theme", onLoreTheme);
      window.removeEventListener("focus", pullSharedTheme);
      document.removeEventListener("visibilitychange", onVisible);
      obs.disconnect();
    };
  }, [selectLoreTheme]);

  // Sync active LoreForge 20-theme across Home, Map, Data Center, Robotics Foundry, Lecture, HomeBase, and 3D scenes
  useEffect(() => {
    const root = document.documentElement;
    const def = LORE_THEME_MAP.get(themeId) ?? LORE_THEME_MAP.get("ice")!;
    setLook(look);
    if (root.dataset.theme !== def.id) root.dataset.theme = def.id;
    const modeStr = def.dark ? "dark" : "light";
    if (root.dataset.mode !== modeStr) root.dataset.mode = modeStr;
    sceneRef.current?.applyTheme(def.dark);
    streetSceneRef.current?.applyTheme(def.dark);
    dcSceneRef.current?.applyTheme(def.dark);
    robSceneRef.current?.applyTheme(def.dark);
    lectureSceneRef.current?.applyTheme(def.dark);
    templateSceneRef.current?.applyTheme(def.dark);
    setTimePhase(def.dark ? "night" : "afternoon");
  }, [themeId, look]);

  useEffect(() => {
    const outfit = PROFESSION_OUTFITS.find((o) => o.id === equippedOutfitId);
    if (outfit) {
      sceneRef.current?.applyOutfitAccent(outfit.id, outfit.accentHex);
      streetSceneRef.current?.applyOutfitAccent(outfit.id);
      dcSceneRef.current?.applyOutfitAccent(outfit.id);
      robSceneRef.current?.applyOutfitAccent(outfit.id, outfit.accentHex);
      lectureSceneRef.current?.applyOutfitAccent(outfit.id);
      templateSceneRef.current?.applyOutfitAccent(outfit.id);
    }
  }, [equippedOutfitId]);

  useEffect(() => {
    const cleared = !dynamicBuildingStage && Boolean(stageClearedByDistrict[districtId]);
    setCompletedStepIdx(cleared ? steps.length : 0);
    setTerminalText(
      dynamicBuildingStage
        ? `目前位於「${dynamicBuildingStage.stageTitle}」，點擊下方步驟依序驗證。`
        : isRobotics
          ? "點擊下方步驟依序完成閉迴路控制調校。"
          : "點擊下方指令依序排查叢集異常。",
    );
    setPendingReward(null);
    if (!dynamicBuildingStage) {
      sceneRef.current?.setStageCleared(cleared);
    }
  }, [districtId, activeStageKey, isRobotics]);

  const exitToStreetFrom = (facilityId?: string) => {
    setSelectedStationId(null);
    streetSpawnFacilityRef.current = facilityId === "template" ? (activeBuildingId ?? "template") : facilityId;
    setOverlay("none");
    setSelectedBayId(null);
    setMasterWalkState("idle");
    setArrivedMasterName(null);
    setView("street");
  };

  // 巡修: walking into a dimmed building asks what was learned there, then it lights up again.
  const openHall = useEffectEvent((hall: CampusFacilityId | "template") => {
    const due = [...dueHere].filter((b) => hallOf(b) === hall);
    setReviewScope(due.length > 0 ? due : undefined);
    setOverlay(due.length > 0 ? "review" : "none");
  });

  const enterCampusBuilding = useEffectEvent((buildingId: string) => {
    const targetView = sceneViewForBuilding(buildingId);
    setActiveBuildingId(buildingId);
    setSelectedBayId(null);
    setSelectedStationId(null);
    setMasterWalkState("idle");
    setArrivedMasterName(null);
    if (targetView === "datacenter" || targetView === "robotics" || targetView === "homebase" || targetView === "lecture") {
      openHall(targetView);
      if (targetView === "lecture") {
        setLectureReturnView("street");
        setLectureFocused(false);
        setNearProfessorId(null);
      }
      setView(targetView);
    } else {
      openHall("template");
      setView("template");
    }
  });

  const roadLighting = useMemo(
    () =>
      computeCourseRoadLighting(
        [playerTelemetry.x, playerTelemetry.z],
        coursePlan.buildingRouteIds,
        resolvedObjective.targetBuildingId,
      ),
    [playerTelemetry.x, playerTelemetry.z, coursePlan.buildingRouteIds, resolvedObjective.targetBuildingId],
  );

  // Mount Lore 3D Academy Campus Promenade ("street")
  useEffect(() => {
    if (view !== "street" || !streetHostRef.current) return;
    const street = new CampusStreetScene(streetHostRef.current, {
      onEnterStation: (id) => {
        setPaperId(id);
        setOverlay("station");
      },
      onEnterArchive: () => setOverlay("archive"),
      onEnterCustomFacility: (id) => {
        enterCampusBuilding(id);
      },
      onEnterBuilding: (buildingId) => {
        enterCampusBuilding(buildingId);
      },
      onEnterFacility: (fid) => {
        openHall(fid);
        setSelectedBayId(null);
        setMasterWalkState("idle");
        setArrivedMasterName(null);
        if (fid === "datacenter") { setActiveBuildingId("supercompute-datacenter"); setView("datacenter"); }
        else if (fid === "robotics") { setActiveBuildingId("robotics-foundry"); setView("robotics"); }
        else if (fid === "homebase") { setActiveBuildingId("home-base"); setView("homebase"); }
        else if (fid === "lecture") {
          setActiveBuildingId("digital-lecture-hall");
          setLectureReturnView("street");
          setLectureFocused(false);
          setNearProfessorId(null);
          setView("lecture");
        }
      },
      onNearbyTargetChange: setNearbyTarget,
      onNearFacilityChange: (fid) => {
        setNearFacilityId(fid);
      },
      onPlayerTelemetry: setPlayerTelemetry,
      onClickEcho: () => {
        setOverlay("echo");
      },
    });
    streetSceneRef.current = street;
    street.applyTheme(darkMode);
    street.setWalkSpeedMultiplier(walkSpeed);
    if (characterAppearance) street.applyAppearance(characterAppearance);
    else street.applyOutfitAccent(equippedOutfitId);
    street.setCourseRoadLighting(roadLighting, coursePlan.accentHex);

    return () => {
      street.dispose();
      streetSceneRef.current = null;
    };
  }, [view]);

  useEffect(() => {
    streetSceneRef.current?.setCourseRoadLighting(roadLighting, coursePlan.accentHex);
  }, [view, roadLighting, coursePlan.accentHex]);

  useEffect(() => {
    const street = streetSceneRef.current;
    if (!street) return;
    street.setCustomFacility(coursePlan.primaryFacility === "template" ? {
      id: "template",
      title: coursePlan.templateFacilityTitle ?? "學科實驗館",
      accentHex: coursePlan.accentHex,
      templateKind: coursePlan.templateKind ?? "generic-seminar",
    } : null);
    // Pavilion 05 must exist before looking up its exterior landing.
    if (streetSpawnFacilityRef.current) {
      street.spawnOutside(streetSpawnFacilityRef.current);
      streetSpawnFacilityRef.current = undefined;
    }
  }, [view, coursePlan]);

  useEffect(() => {
    streetSceneRef.current?.setFrontier(street.stations.map((p) => ({ id: p.id, title: p.title, ready: Boolean(p.ready), accent: activeDistrict?.accent ?? "#5DDEFA" })), street.library > 0);
  }, [view, street, activeDistrict]);
  useEffect(() => {
    streetSceneRef.current?.setHalls(new Set([...dueHere].map(hallOf)), learnedHalls(activeDistrict, courseProgress));
  }, [view, dueHere, coursePlan, courseProgress]);

  const selectStation = (id: string | null) => {
    loreVoice.stop();
    openedAt.current = Date.now();
    setStationState({ busy: false, problem: null });
    setOverlay("none");
    setSelectedStationId(id);
  };

  const nextStation = coursePlan.templateStations.find(st => st.id === resolvedObjective.bayId)
    ?? coursePlan.templateStations[0];
  const briefScholar = () => {
    if (!nextStation) return;
    selectStation(nextStation.id);
    void loreVoice.speak(nextStation.prompt, "tpl-scholar");
  };
  const onScholarClick = useEffectEvent(briefScholar);

  useEffect(() => {
    if (view !== "template" || !templateHostRef.current) return;
    const hall = new TemplateFacilityScene(templateHostRef.current, {
      onSelectStation: selectStation,
      onClickNpc: onScholarClick,
      onClickEcho: () => {
        selectStation(null);
        setOverlay("echo");
      },
      onNearbyTargetChange: setNearbyTarget,
      onExitToStreet: () => exitToStreetFrom("template"),
    });
    templateSceneRef.current = hall;
    hall.applyTheme(darkMode);
    hall.applyOutfitAccent(equippedOutfitId);
    return () => {
      hall.dispose();
      templateSceneRef.current = null;
    };
  }, [view]);

  useEffect(() => {
    const hall = templateSceneRef.current;
    if (!hall) return;
    const spec = activeBuildingId ? findBuildingSpec(activeBuildingId) ?? null : null;
    const tplKind =
      spec &&
      (spec.templateId === "observation-lab" ||
        spec.templateId === "immersion-street" ||
        spec.templateId === "seminar-salon" ||
        spec.templateId === "generic-seminar")
        ? spec.templateId
        : coursePlan.templateKind ?? "generic-seminar";
    const first = coursePlan.templateStations[0];
    hall.loadTemplate(
      tplKind,
      coursePlan.templateStations,
      {
        id: "tpl-scholar",
        name: first?.npcName ?? spec?.visualDiff.npcRoleLabel ?? coursePlan.defaultProfessorName,
        role: first?.npcRole ?? spec?.title ?? "學院駐館導師",
      },
      spec?.visualDiff.accentHex ?? coursePlan.accentHex,
      completedDcStageIds,
      spec,
    );
    if (selectedStationId) hall.walkToStation(selectedStationId);
  }, [view, coursePlan, activeBuildingId]);

  useEffect(() => {
    templateSceneRef.current?.updateCompletedStages(completedDcStageIds);
  }, [completedDcStageIds]);

  const onSceneNpcClick = useEffectEvent((id: string, bayId?: string) => {
    handleInteractWithFacilityNpc(id, view === "robotics", bayId);
  });

  // Mount Bright 3D Supercompute Data Center ONLY when in "datacenter" view
  useEffect(() => {
    if (view !== "datacenter" || !dcHostRef.current) return;
    const dc = new DataCenterScene(dcHostRef.current, {
      onSelectBay: (bayId) => {
        if (bayId) setOverlay("none");
        setSelectedBayId(bayId);
        setSelectedMissionId(null);
        setMasterWalkState("idle");
        setArrivedMasterName(null);
      },
      onActiveBayChange: (bayId) => {
        setActiveBayId(bayId);
      },
      onClickNpc: onSceneNpcClick,
      onClickEcho: () => {
        setSelectedBayId(null);
        setOverlay("echo");
      },
      onMasterArrived: (_bayId, masterId) => {
        const npc = DATACENTER_NPCS.find((n) => n.id === masterId);
        setMasterWalkState("arrived");
        setArrivedMasterName(npc?.name ?? "技術大師");
      },
      onNearbyTargetChange: setNearbyTarget,
      onExitToStreet: () => exitToStreetFrom("datacenter"),
    });
    dcSceneRef.current = dc;
    dc.applyTheme(darkMode);
    dc.applyOutfitAccent(equippedOutfitId);
    dc.loadFacility(dcBays, DATACENTER_NPCS);
    return () => {
      dc.dispose();
      dcSceneRef.current = null;
    };
  }, [view]);

  // Mount Bright 3D Robotics Full-Stack Foundry ONLY when in "robotics" view
  useEffect(() => {
    if (view !== "robotics" || !robHostRef.current) return;
    const rob = new RoboticsFoundryScene(robHostRef.current, {
      onSelectBay: (bayId) => {
        if (bayId) setOverlay("none");
        setSelectedBayId(bayId);
        setSelectedMissionId(null);
        setMasterWalkState("idle");
        setArrivedMasterName(null);
      },
      onActiveBayChange: (bayId) => {
        setActiveBayId(bayId);
      },
      onClickNpc: onSceneNpcClick,
      onClickEcho: () => {
        setSelectedBayId(null);
        setOverlay("echo");
      },
      onMasterArrived: (_bayId, masterId) => {
        const npc = ROBOTICS_NPCS.find((n) => n.id === masterId);
        setMasterWalkState("arrived");
        setArrivedMasterName(npc?.name ?? "機器人大師");
      },
      onNearbyTargetChange: setNearbyTarget,
      onExitToStreet: () => exitToStreetFrom("robotics"),
    });
    robSceneRef.current = rob;
    rob.applyTheme(darkMode);
    const outfit = PROFESSION_OUTFITS.find((o) => o.id === equippedOutfitId);
    if (outfit) rob.applyOutfitAccent(outfit.id, outfit.accentHex);
    rob.loadFacility(robBays, ROBOTICS_NPCS);

    return () => {
      rob.dispose();
      robSceneRef.current = null;
    };
  }, [view]);

  const openProfessorBoard = useEffectEvent((topicId: string, professorId: string) => {
    openBoardFor(professorId, topicId);
  });

  // Mount Real 3D Tiered Lecture Hall ONLY when in "lecture" view (kept mounted underneath focus view for instant return!)
  useEffect(() => {
    if (view !== "lecture" || !lectureHostRef.current) return;
    const hall = new LectureHallScene(lectureHostRef.current, {
      onOpenBoard: openProfessorBoard,
      onNearbyTargetChange: setNearbyTarget,
      onNearProfessorChange: (profId) => {
        setNearProfessorId(profId);
      },
      onExitToStreet: () => {
        setLectureFocused(false);
        exitToStreetFrom("lecture");
      },
      onSelectEcho: () => {
        setOverlay("echo");
      },
    });
    lectureSceneRef.current = hall;
    hall.applyTheme(darkMode);
    hall.applyOutfitAccent(equippedOutfitId);
    hall.setInputEnabled(!lectureFocused);
    hall.setOverlayPaused(lectureFocused);
    if (lectureTopicId.includes("k8s")) {
      hall.setActiveLecturePreview({
        professorId: "tower",
        title: "為什麼需要 Kubernetes 與控制平面架構",
        subtitle: "Cluster · Control Plane · Worker Node",
        mode: "doc",
      });
    } else if (lectureTopicId.includes("kr") || lectureTopicId.includes("kuberay")) {
      hall.setActiveLecturePreview({
        professorId: "flux",
        title: "認識 Operator Pattern：CRD、控制迴圈與 KubeRay",
        subtitle: "CRD · Operator Reconcile Loop",
        mode: "doc",
      });
    }

    return () => {
      hall.dispose();
      lectureSceneRef.current = null;
    };
  }, [view]);

  // Scene constructors run first. A theme change never rebuilds or re-seeds the world.
  useEffect(() => {
    const target = resolvedObjective.inViewTarget;
    streetSceneRef.current?.setActiveObjective(target);
    dcSceneRef.current?.setActiveObjective(target);
    robSceneRef.current?.setActiveObjective(target);
    lectureSceneRef.current?.setActiveObjective(target);
    templateSceneRef.current?.setActiveObjective(target);
  }, [view, resolvedObjective]);

  // The old open district: no course leads there any more, so it stays out of the built app.
  const [oldDistrict, setOldDistrict] = useState<typeof ModularWorldScene | null>(null);
  useEffect(() => {
    if (import.meta.env.DEV && view === "district") void import("./ModularWorldScene").then((m) => setOldDistrict(() => m.ModularWorldScene));
  }, [view]);
  useEffect(() => {
    if (!oldDistrict || view !== "district" || !hostRef.current) return;
    const world = new oldDistrict(hostRef.current, {
      onLocationChange: (title) => {
        setBuildingTitle(title);
      },
      onSelectFixture: (fixture, accent) => {
        setSelectedFixture(fixture);
        setSelectedAccent(accent);
        if (fixture) {
          const curDistrict = districtIdRef.current;
          setInspectedFixturesByDistrict((prev) => {
            const list = prev[curDistrict] ?? [];
            if (list.includes(fixture.role)) return prev;
            return { ...prev, [curDistrict]: [...list, fixture.role] };
          });
        }
      },
      onClickNpc: (bTitle) => {
        if (bTitle) setBuildingTitle(bTitle);
        setOverlay("dialogue");
      },
      onClickEcho: () => {
        setOverlay("echo");
      },
    });
    sceneRef.current = world;
    world.applyTheme(darkMode);
    const outfit = PROFESSION_OUTFITS.find((o) => o.id === equippedOutfitId);
    if (outfit) world.applyOutfitAccent(outfit.id, outfit.accentHex);

    return () => {
      world.dispose();
      sceneRef.current = null;
    };
  }, [view, oldDistrict]);

  useEffect(() => {
    const blocksInput = overlay !== "none" || !!report;
    const heavyOverlay =
      overlay !== "none" && overlay !== "quest" && overlay !== "echo" && overlay !== "dialogue" && overlay !== "station";
    sceneRef.current?.setInputEnabled(!blocksInput);
    sceneRef.current?.setOverlayPaused(heavyOverlay);
    sceneRef.current?.setOverlaysOpen(blocksInput);
    streetSceneRef.current?.setInputEnabled(!blocksInput);
    streetSceneRef.current?.setOverlayPaused(heavyOverlay);
    streetSceneRef.current?.setOverlaysOpen(blocksInput);
    dcSceneRef.current?.setInputEnabled(!blocksInput);
    dcSceneRef.current?.setOverlayPaused(heavyOverlay);
    dcSceneRef.current?.setOverlaysOpen(blocksInput || Boolean(selectedBayId));
    robSceneRef.current?.setInputEnabled(!blocksInput);
    robSceneRef.current?.setOverlayPaused(heavyOverlay);
    robSceneRef.current?.setOverlaysOpen(blocksInput || Boolean(selectedBayId));
    lectureSceneRef.current?.setInputEnabled(!blocksInput && !lectureFocused);
    lectureSceneRef.current?.setOverlayPaused(heavyOverlay || lectureFocused);
    templateSceneRef.current?.setInputEnabled(!blocksInput);
    templateSceneRef.current?.setOverlayPaused(heavyOverlay);
    templateSceneRef.current?.setOverlaysOpen(blocksInput || !!selectedStationId);
  }, [view, overlay, selectedStationId, selectedBayId, lectureFocused, report]);

  // Load district blueprint whenever entering or changing district/layout
  useEffect(() => {
    if (view !== "district" || !activeDistrict) return;
    let alive = true;
    fetchDistrictBlueprint(activeDistrict, activeLayout).then(({ blueprint: bp }) => {
      if (!alive) return;
      setBlueprint(bp);
      sceneRef.current?.loadBlueprint(bp);
      sceneRef.current?.setStageCleared(Boolean(stageClearedByDistrict[activeDistrict.id]));
      const outfit = PROFESSION_OUTFITS.find((o) => o.id === equippedOutfitId);
      if (outfit) sceneRef.current?.applyOutfitAccent(outfit.id, outfit.accentHex);
    });
    return () => {
      alive = false;
    };
  }, [view, oldDistrict, activeDistrict, activeLayout]);

  const toggleOverlay = (next: OverlayMode) => {
    if (view === "template" && selectedStationId) selectStation(null);
    setSelectedBayId(null);
    setOverlay((cur) => (cur === next ? "none" : next));
  };

  const grantItem = (itemId: string) => {
    setOwnedItemIds((prev) => (prev.includes(itemId) ? prev : [...prev, itemId]));
  };

  // Sync DataCenter bay visual statuses strictly to the active course plan & instance progress
  useEffect(() => {
    const relevant = new Set(coursePlan.relevantDataCenterBayIds);
    const activeTargetBayId =
      resolvedObjective.targetFacility === "datacenter" ? resolvedObjective.bayId : undefined;
    const nextBays: DataCenterBaySpec[] = DATACENTER_BAYS.map((bay) => {
      if (dueHere.has(bay.id)) return { ...bay, status: "dim" };
      if (isBayMainCleared(bay.id, completedDcStageIds)) {
        return { ...bay, status: "cleared" };
      }
      if (bay.id === activeTargetBayId) {
        return { ...bay, status: "alert" };
      }
      if (relevant.size > 0 && !relevant.has(bay.id)) {
        return { ...bay, status: "dim" };
      }
      return { ...bay, status: "lit" };
    });
    setDcBays(nextBays);
    if (dcSceneRef.current) {
      nextBays.forEach((b) => dcSceneRef.current?.updateBayStatus(b.id, b.status));
    }
  }, [coursePlan, resolvedObjective, completedDcStageIds, dueHere]);

  // Sync Robotics Foundry bay statuses strictly to the active course plan & instance progress
  useEffect(() => {
    const activeTargetBayId =
      resolvedObjective.targetFacility === "robotics" ? resolvedObjective.bayId : undefined;
    const nextRob: DataCenterBaySpec[] = ROBOTICS_BAYS.map((bay) => {
      if (dueHere.has(bay.id)) return { ...bay, status: "dim" };
      if (isBayMainCleared(bay.id, completedDcStageIds)) {
        return { ...bay, status: "cleared" };
      }
      if (bay.id === activeTargetBayId) {
        return { ...bay, status: "alert" };
      }
      return { ...bay, status: "lit" };
    });
    setRobBays(nextRob);
    if (robSceneRef.current) {
      nextRob.forEach((b) => robSceneRef.current?.updateBayStatus(b.id, b.status));
    }
  }, [resolvedObjective, completedDcStageIds, dueHere]);

  const handleEnterDistrict = (district: DistrictOption) => {
    const plan = resolveCoursePlan(district);
    setSelectedStationId(null);
    setDistrictId(district.id);
    setLectureTopicId(plan.defaultLectureTopicId);
    setLectureTopicSeq((s) => s + 1);
    setOverlay("none");
    setSelectedFixture(null);
    setBuildingTitle(null);
    setSelectedBayId(null);
    setMasterWalkState("idle");
    setArrivedMasterName(null);
    // Unified Campus Rule: EVERY course enters the same shared Academy Campus (never legacy ModularWorldScene!)
    streetSpawnFacilityRef.current = undefined;
    setView("street");
  };

  const handleCallMasterToBay = (bayId: string, masterId?: string): boolean => {
    const ok =
      view === "robotics"
        ? (robSceneRef.current?.callMasterToBay(bayId, masterId) ?? false)
        : (dcSceneRef.current?.callMasterToBay(bayId, masterId) ?? false);
    if (ok) {
      setMasterWalkState("walking");
      setArrivedMasterName(null);
    }
    return ok;
  };

  const handleOpenLecture = (topicId = "math-robotics-pid", focusBoard = true) => {
    openedAt.current = Date.now();
    setGuest(null);
    setLectureTopicId(topicId);
    setLectureTopicSeq((s) => s + 1);
    setLectureFocused(focusBoard);
    setLectureReturnView(view === "lecture" ? lectureReturnView : view);
    setOverlay("none");
    setView("lecture");
  };

  /** A lesson from papers opens on the same board as every other lecture. */
  const openGuest = (raw: Lesson, from: { paperId?: string; stageId?: string }) => {
    const board = toSeminar(raw, HOUSE_PROFESSOR);
    openedAt.current = Date.now();
    setGuest({ raw, board, ...from });
    setLectureTopicId(board.id);
    setLectureTopicSeq((s) => s + 1);
    setLectureReturnView(view === "template" ? "template" : "street");
    setLectureFocused(true);
    setOverlay("none");
    setView("lecture");
  };
  const leaveGuest = () => {
    const back = lectureReturnView === "template" ? "template" : "street";
    setGuest(null);
    setLectureFocused(false);
    setLectureTopicId(coursePlan.defaultLectureTopicId);
    setView(back);
  };

  /** Back to where the lesson was opened from. */
  const leaveLecture = () => {
    setTelling(null);
    if (guest) { leaveGuest(); return; }
    setLectureFocused(false);
    setView(lectureReturnView === "street" ? "lecture"
      : lectureReturnView === "template" || lectureReturnView === "homebase" || lectureReturnView === "robotics" ? lectureReturnView : "datacenter");
  };
  const lessonOf = (topicId: string) => {
    const home = districts.find((d) => world.learning[d.id]?.completedLectures?.includes(topicId)) ?? activeDistrict;
    const best = home && world.learning[home.id]?.teachBacks?.[topicId];
    return { districtId: home?.id ?? districtId, accent: home?.accent ?? "#5DDEFA", told: best && best.total > 0 ? Math.round(best.right * 100 / best.total) : null };
  };

  const startStation = async () => {
    if (!selectedStation) return;
    setStationState({ busy: true, problem: null });
    try {
      const { lesson } = await api<{ lesson: Lesson }>(`/api/courses/${encodeURIComponent(districtId)}/stages/${encodeURIComponent(selectedStation.stageId)}/lesson`, "POST", {});
      openGuest(lesson, { stageId: selectedStation.stageId });
      setSelectedStationId(null);
      setStationState({ busy: false, problem: null });
    } catch (e) {
      const none = (e as { status?: number }).status === 404;
      setStationState({ busy: false, problem: none ? "none" : messageOf(e) });
    }
  };

  const handleCompleteLecture = (courseId: string, lesson: DocSeminarLesson | null) => {
    const minutes = minutesSpent();
    openedAt.current = Date.now();
    if (guest && lesson?.id === guest.board.id) {
      if (guest.stageId) {
        recordStage(guest.stageId, `bldg-${guest.stageId}`, [{ type: "LEARN_CONCEPTS", districtId, concepts: guest.raw.concepts }], minutes);
      } else if (guest.paperId) {
        api<{ paper: Paper; decide: boolean }>(`/api/frontier/${encodeURIComponent(guest.paperId)}/done`, "POST", { minutes }).then(async (r) => {
          if (r.decide) setDeciding(r.paper);
          await Promise.all([refreshStreet(districtId), world.refresh(), world.refreshReview()]);
        }).catch((e) => setToast(messageOf(e)));
      }
      return;
    }
    // The lecture catalog and the course plan use different IDs for the same seminar.
    const progressId = courseId === "math-llm-attention" ? "math-transformer-attention" : courseId;
    if (completedLectureIds.includes(progressId)) return;
    setCompletedLecturesByCourse((prev) => ({ ...prev, [districtId]: union(prev[districtId], [progressId]) }));
    const concepts = lesson ? conceptsOfLesson(lesson, "lecture") : conceptsOf(courseId, "lecture", "lecture");
    void world.save([
      { type: "COMPLETE_LECTURE", districtId, lectureId: progressId, title: lesson?.title ?? courseId },
      ...(concepts.length > 0 ? [{ type: "LEARN_CONCEPTS" as const, districtId, concepts }] : []),
    ], minutes);
  };

  const markNpcTalked = (npcId: string) => {
    if (talkedNpcIds.includes(npcId)) return;
    setTalkedNpcsByCourse((prev) => ({ ...prev, [districtId]: union(prev[districtId], [npcId]) }));
    void world.save([{ type: "CONFIRM_REPORT", districtId, npcId }]);
  };

  const handleQuestAction = (action: QuestStepAction) => {
    setOverlay("none");
    if (action.kind === "review") {
      setOverlay("review");
      return;
    }
    if (action.kind === "lecture") {
      handleOpenLecture(action.targetId, true);
      return;
    }
    if (action.kind === "template-station") {
      setLectureFocused(false);
      if (view === "template") templateSceneRef.current?.walkToStation(action.targetId);
      else setView("template");
      selectStation(action.targetId);
      return;
    }
    if (action.kind === "datacenter-bay") {
      setSelectedMissionId(null);
      setMasterWalkState("idle");
      setArrivedMasterName(null);
      if (view === "datacenter") {
        dcSceneRef.current?.walkToBay(action.targetId);
        setSelectedBayId(action.targetId);
      } else {
        setView("datacenter");
        setSelectedBayId(action.targetId);
      }
      return;
    }
    if (action.kind === "robotics-bay") {
      setSelectedMissionId(null);
      setMasterWalkState("idle");
      setArrivedMasterName(null);
      if (view === "robotics") {
        robSceneRef.current?.walkToBay(action.targetId);
        setSelectedBayId(action.targetId);
      } else {
        setView("robotics");
        setSelectedBayId(action.targetId);
      }
    }
  };

  const handleInteractWithFacilityNpc = (npcId: string, isRoboticsHall: boolean, bayId?: string) => {
    const npcList = isRoboticsHall ? ROBOTICS_NPCS : DATACENTER_NPCS;
    const npc = npcList.find((n) => n.id === npcId);
    const target = resolvedObjective.inViewTarget;
    if (target?.kind === "npc" && target.id === npcId && REPORTS[npcId]) {
      const line = REPORTS[npcId];
      setSelectedBayId(null);
      setReport({ id: npcId, name: npc?.name.split(" · ")[0] ?? target.label, line });
      void loreVoice.speak(line, "echo");
      return;
    }
    const targetBayId = bayId ?? npc?.bayId ?? (isRoboticsHall ? "bay-r1-brain" : "bay-a-control");
    setOverlay("none");
    setSelectedBayId(targetBayId);
    setSelectedMissionId(null);
    if (npc?.role === "master" || npc?.role === "senior") {
      setMasterWalkState("arrived");
      setArrivedMasterName(npc.name);
      const missions = isRoboticsHall ? getRoboticsMissionsForBay(targetBayId) : getMissionsForBay(targetBayId);
      const firstHint = missions[0]?.masterSocraticHint;
      if (firstHint) {
        const profId = npc.id.includes("flux") ? "flux" : npc.id.includes("orbit") ? "orbit" : "tower";
        void loreVoice.speak(firstHint, profId);
      }
    } else {
      setMasterWalkState("idle");
      setArrivedMasterName(null);
      const missions = isRoboticsHall ? getRoboticsMissionsForBay(targetBayId) : getMissionsForBay(targetBayId);
      const cry = missions[0]?.juniorCry;
      if (cry && !talkedNpcIds.includes(npcId)) void loreVoice.speak(cry, "echo");
    }
  };

  const openBoardFor = (professorId?: string, requestedTopic?: string) => {
    const target = resolvedObjective.inViewTarget;
    const topic = target?.kind === "professor" && target.id === professorId
      ? resolvedObjective.lectureTopicId
      : requestedTopic ?? LECTURE_PROFESSORS.find(p => p.id === professorId)?.defaultTopicId;
    if (topic && topic !== lectureTopicId) {
      setLectureTopicId(topic);
      setLectureTopicSeq(s => s + 1);
    }
    setOverlay("none");
    setLectureFocused(true);
  };

  const interact = () => {
    if (report) {
      loreVoice.stop();
      markNpcTalked(report.id);
      setReport(null);
      return;
    }
    if (!nearbyTarget) return;
    const { kind, id, bayId } = nearbyTarget;
    if (kind === "portal") {
      if (view === "datacenter" || view === "robotics" || view === "lecture" || view === "template") exitToStreetFrom(view);
    } else if (kind === "facility-entrance") {
      streetSceneRef.current?.walkToFacility(id);
    } else if (kind === "professor") {
      openBoardFor(id);
    } else if (kind === "station") {
      selectStation(id);
    } else if (kind === "npc") {
      if (view === "template") briefScholar();
      else handleInteractWithFacilityNpc(id, view === "robotics", bayId);
    } else if (kind === "bay") {
      setSelectedBayId(id);
      setSelectedMissionId(null);
      setMasterWalkState("idle");
      setArrivedMasterName(null);
    }
  };

  const onExploreKey = useEffectEvent((e: KeyboardEvent) => {
    if (e.isComposing) return;
    if (e.code === "Escape" && overlay !== "none") { setOverlay("none"); setReviewScope(undefined); return; }
    if (e.repeat || e.ctrlKey || e.metaKey || e.altKey || overlay !== "none") return;
    if (view === "template" && selectedStationId) {
      if (e.code === "Escape") selectStation(null);
      return;
    }
    if (view === "lecture" && lectureFocused) return;
    if ((view === "datacenter" || view === "robotics") && selectedBayId) return;
    if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
    const scene = streetSceneRef.current ?? dcSceneRef.current ?? robSceneRef.current ?? lectureSceneRef.current ?? templateSceneRef.current;
    if (!scene) return;
    if (e.code === "KeyG") {
      e.preventDefault();
      scene.pingGuidance();
    } else if (e.code === "Space" && (report || nearbyTarget)) {
      e.preventDefault();
      interact();
    }
  });
  useEffect(() => {
    window.addEventListener("keydown", onExploreKey);
    return () => window.removeEventListener("keydown", onExploreKey);
  }, []);

  // A paper pasted or dropped on the map or the street is an offer to add it; text fields keep their paste.
  const onOffer = useEffectEvent((e: ClipboardEvent | DragEvent) => {
    if (view !== "map" && view !== "street") return;
    if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
    const data = "clipboardData" in e ? e.clipboardData : e.dataTransfer;
    if (e.type === "dragover") { e.preventDefault(); return; }
    const file = [...(data?.files ?? [])].find((f) => f.type === "application/pdf" || /\.pdf$/i.test(f.name));
    const text = (data?.getData("text/uri-list") || data?.getData("text/plain") || "").trim();
    if (e.type === "drop") e.preventDefault();
    if (file) openAdd({ file });
    else if (looksLikePaper(text)) openAdd({ reference: text });
  });
  useEffect(() => {
    const on = (e: Event) => onOffer(e as ClipboardEvent);
    for (const t of ["paste", "dragover", "drop"]) window.addEventListener(t, on);
    return () => { for (const t of ["paste", "dragover", "drop"]) window.removeEventListener(t, on); };
  }, []);

  // a course approved on the research page (public/research-page.js)
  useEffect(() => {
    const made = (e: Event) => handleNewCourse((e as CustomEvent<Syllabus>).detail);
    window.addEventListener("lore-course-made", made);
    return () => window.removeEventListener("lore-course-made", made);
  });

  // lore-crs://district/<id>, …/review, …/paper/<id> and lore-crs://lecture/<id> arrive as a query.
  const linked = useRef<URLSearchParams | null>(new URLSearchParams(window.location.search));
  useEffect(() => {
    const q = linked.current;
    if (!q || (!q.get("district") && !q.get("lecture"))) return;
    const d = districts.find((x) => x.id === q.get("district"));
    if (q.get("district") && !d) return; // the course list may still be on its way
    linked.current = null;
    window.history.replaceState(null, "", window.location.pathname);
    if (d) handleEnterDistrict(d);
    if (q.get("lecture")) handleOpenLecture(q.get("lecture")!, true);
    if (q.get("go") === "review") setOverlay("review");
    if (d && q.get("step")) { setPaperId(q.get("step")!); setOverlay("station"); }
  }, [districts]);

  const recordStage = (stageId: string, buildingId: string, more: Command[], minutes = minutesSpent()) => {
    openedAt.current = Date.now();
    const first = !completedDcStageIds.includes(stageId);
    setCompletedStagesByCourse((prev) => ({ ...prev, [districtId]: union(prev[districtId], [stageId]) }));
    void world.save([...(first ? [{ type: "COMPLETE_STAGE" as const, districtId, stageId, buildingId, baseCredits: 100 }] : []), ...more], minutes);
  };

  const handleCompleteDcMission = (mission: DataCenterStageMission, score: { right: number; total: number }) => {
    const concepts = conceptsOf(mission.stageId, mission.bayId, "stage");
    recordStage(mission.stageId, mission.bayId, [
      { type: "RECORD_DIAGNOSIS", districtId, stageId: mission.stageId, ...score },
      ...(concepts.length > 0 ? [{ type: "LEARN_CONCEPTS" as const, districtId, concepts }] : []),
    ]);
    streetSceneRef.current?.celebrate();
    (mission.bayId.startsWith("bay-r") ? robSceneRef : dcSceneRef).current?.celebrate(mission.bayId);
  };

  const handleChangeDistrictLayout = (id: string, nextLayout: LayoutPreset) => {
    setDistricts((prev) =>
      prev.map((d) => (d.id === id ? { ...d, defaultLayout: nextLayout } : d)),
    );
  };

  const planInChron = async (d: DistrictOption, deadline: string | null) => {
    try {
      const plan = await createChronPlan(d.id, d.title, d.buildings.map((b) => ({ stageId: b.stageId, title: b.title })), deadline);
      setChronPlanByDistrict((prev) => ({ ...prev, [d.id]: plan }));
      setMapBanner(plan.targetDeadline ? `已排進 L-Chron，目標 ${plan.targetDeadline}` : "已排進 L-Chron");
    } catch (e) {
      setMapBanner(`還沒排進 L-Chron：${messageOf(e)}`);
    }
  };

  const placeDistrict = (d: DistrictOption): DistrictOption => {
    const placed = { ...d, hexCoord: d.hexCoord ?? pendingTargetHex ?? computeFrontierHexes(districts, 1)[0] ?? [0, 1] };
    setDistricts((prev) => (prev.some((x) => x.id === d.id) ? prev : ensureDistrictCoords([...prev, placed])));
    setFocusCoord(placed.hexCoord as HexCoord);
    setPendingTargetHex(null);
    return placed;
  };
  const openAdd = (start: typeof adding = {}) => {
    setAdding(start);
    setOverlay("add");
  };
  const handleAdded = (id: string, title: string) => {
    setOverlay("none");
    if (id === LAB) placeDistrict(LAB_DISTRICT);
    if (id === districtId) void refreshStreet(id);
    const said = `已加到「${title}」`;
    if (view === "map") { setDistrictId(id); setMapBanner(said); } else setToast(said);
  };
  const handleNewCourse = (syllabus: Syllabus) => {
    const placed = placeDistrict(districtOf(syllabus));
    setOverlay("none");
    setDistrictId(placed.id);
    setView("map");
    setMapBanner(`「${placed.title}」開課了`);
    void planInChron(placed, null);
  };

  const handleCreateDistrict = async (
    newDistrict: DistrictOption,
    syncChron: boolean,
    deadline: string | null,
  ) => {
    const fallbackFrontier = computeFrontierHexes(districts, 1)[0] ?? [0, 1];
    const placedHex: HexCoord = newDistrict.hexCoord ?? pendingTargetHex ?? fallbackFrontier;
    const placed: DistrictOption = { ...newDistrict, hexCoord: placedHex };
    setDistricts((prev) => ensureDistrictCoords([...prev, placed]));
    setDistrictId(placed.id);
    setFocusCoord(placedHex);
    setPendingTargetHex(null);
    setCreateOpen(false);
    if (syncChron) await planInChron(placed, deadline);
  };

  const handleConfirmDeleteDistrict = (id: string) => {
    const target = districts.find((d) => d.id === id);
    const remaining = districts.filter((d) => d.id !== id);
    setDistricts(remaining);
    if (districtId === id) {
      setDistrictId(remaining[0]?.id ?? "");
    }
    setDeleteTargetId(null);
    if (target) {
      setMapBanner(`已移除「${target.title}」特區（L-Brain 與 L-Chron 學習紀錄已保留）。`);
    }
  };

  const handleChangeTimePhase = (phase: TimePhase) => {
    setTimePhase(phase);
    sceneRef.current?.setTimePhase(phase);
  };

  const finishStage = () => {
    setCompletedStepIdx(steps.length);
    setStageClearedByDistrict((prev) => ({ ...prev, [districtId]: true }));
    setOverlay("none");
    sceneRef.current?.setStageCleared(true);

    if (!equippedCyberware) {
      setInternalizeProgress((prev) => {
        const next = { ...prev };
        for (const id of thoughtSlots) {
          if (id) next[id] = (next[id] ?? 0) + 1;
        }
        return next;
      });
    }

    setDecodedTerms((prev) => {
      const merged = new Set(prev);
      for (const e of manualEntries) merged.add(e.termId);
      return Array.from(merged);
    });

    const rewardId = isRobotics ? "artifact-synapse-cube" : "artifact-prism-core";
    const rewardItem = ITEM_CATALOG.find((i) => i.id === rewardId) ?? ITEM_CATALOG[0];
    setPendingReward({
      id: rewardItem.id,
      name: rewardItem.name,
      image: rewardItem.image,
      note: dynamicBuildingStage
        ? `已完成「${dynamicBuildingStage.stageTitle}」實戰驗證，鄰近建築光纖供電已加強。`
        : isRobotics
          ? "完成閉迴路與重力前饋調校，已接通阻尼實驗室光纖。"
          : equippedCyberware
            ? "已修復節點危機（輔助義體模式；下次切回裸考可計入精通認證）。"
            : "裸考修復節點排程危機！街道光纖已點亮下一棟建築，思維閣內化進度 +1。",
    });
  };

  const handleStepClick = (idx: number) => {
    const step = steps[idx];
    if (idx < completedStepIdx) {
      setTerminalText(step.output);
      return;
    }
    if (idx > completedStepIdx) {
      setTerminalText(step.prereqHint ?? "請先完成前一個排查步驟。");
      return;
    }
    setTerminalText(step.output);
    setCompletedStepIdx(idx + 1);
  };

  const claimReward = () => {
    if (!pendingReward) return;
    grantItem(pendingReward.id);
    setPendingReward(null);
  };

  const handleNpcOption = (opt: NpcOption) => {
    setPickedOptionByKey((prev) => ({ ...prev, [activeStageKey]: opt.id }));
    if (opt.decodesTerms?.length) {
      setDecodedTerms((prev) => Array.from(new Set([...prev, ...opt.decodesTerms!])));
    }
    if (opt.grantsItemId) {
      grantItem(opt.grantsItemId);
    }
    if (opt.outcome === "correct") {
      setTalkedByDistrict((prev) => ({ ...prev, [districtId]: true }));
    }
  };

  const handleUseSocraticLens = () => {
    if (socraticCount <= 0) return;
    setSocraticCount((c) => c - 1);
    const curStep = steps[Math.min(completedStepIdx, steps.length - 1)];
    setTerminalText(`【蘇格拉底透鏡追問】\n${curStep.socraticQuestion}`);
    setOverlay("console");
  };

  useEffect(() => {
    window.__MODULAR_WORLD__ = {
      setView: (v) => setView(v),
      openCreateCourse: (o) => setCreateOpen(o),
      openAdd: (start) => openAdd(start),
      requestDeleteDistrict: (id) => setDeleteTargetId(id),
      teleport: (gx, gz, yaw, dist, pitch) => {
        sceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        streetSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        dcSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        robSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        templateSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        lectureSceneRef.current?.teleportForTest(gx, gz);
      },
      setLayout: (l) => handleChangeDistrictLayout(districtId, l),
      setDistrict: (id) => {
        setSelectedStationId(null);
        setDistricts((prev) => {
          if (prev.some((d) => d.id === id)) return prev;
          const tpl = COURSE_TEMPLATES.find((c) => c.id === id);
          if (tpl) return ensureDistrictCoords([...prev, tpl]);
          if (id === "kuberay-campaign") {
            return ensureDistrictCoords([
              ...prev,
              {
                id: "kuberay-campaign",
                title: "KubeRay 分散式算力",
                shortTitle: "KubeRay",
                topicSummary: "CRD · Operator · RayCluster · GPU 節點",
                domain: "systems",
                defaultLayout: "linear-avenue",
                accent: "#A3FF12",
                buildings: [],
              },
            ]);
          }
          if (id === "physical-ai") {
            return ensureDistrictCoords([
              ...prev,
              {
                id: "physical-ai",
                title: "Physical AI 跨域學程",
                shortTitle: "Physical AI",
                topicSummary: "基礎力學 · 控制理論 · 馬達致動 · 世界模型與機器人",
                domain: "robotics",
                defaultLayout: "branching-campus",
                accent: "#F59E0B",
                buildings: [],
              },
            ]);
          }
          return prev;
        });
        setDistrictId(id);
      },
      setTheme: (d) => setDarkMode(d),
      setLoreTheme: (id) => selectLoreTheme(id, true),
      openSettings: (o, tab) => {
        if (tab) setSettingsTab(tab);
        setOverlay(o ? "settings" : "none");
      },
      setWalkSpeed: (mult) => handleWalkSpeedChange(mult),
      setTimePhase: (p) => handleChangeTimePhase(p),
      openQuest: (o) => setOverlay(o ? "quest" : "none"),
      openReview: (o) => setOverlay(o ? "review" : "none"),
      openManual: (o) => setOverlay(o ? "manual" : "none"),
      openDialogue: (o) => setOverlay(o ? "dialogue" : "none"),
      openEcho: (o) => setOverlay(o ? "echo" : "none"),
      selectFixtureByRole: (role) => {
        const f =
          blueprint?.buildings[0]?.fixtures.find((x) => x.role === role) ??
          blueprint?.buildings[0]?.fixtures[0] ??
          null;
        sceneRef.current?.selectFixtureById(f?.id ?? null);
      },
      openConsole: (o) => setOverlay(o ? "console" : "none"),
      completeStageForTest: () => finishStage(),
      openInventory: (o) => setOverlay(o ? "inventory" : "none"),
      selectOutfitForTest: (id) => {
        setEquippedOutfitId(id);
        const found = PROFESSION_OUTFITS.find((o) => o.id === id);
        if (found) sceneRef.current?.applyOutfitAccent(found.id, found.accentHex);
        dcSceneRef.current?.applyOutfitAccent(id);
      },
      selectStation,
      selectBay: (bayId) => {
        if (bayId) setOverlay("none");
        setSelectedBayId(bayId);
        setSelectedMissionId(null);
        setMasterWalkState("idle");
        setArrivedMasterName(null);
      },
      callMaster: (bayId, masterId) => handleCallMasterToBay(bayId, masterId),
      openLecture: (topicId, focusBoard = true) => handleOpenLecture(topicId, focusBoard),
      setLectureFocused: (focused) => setLectureFocused(focused),
      walkToLecturePodium: (profId) => lectureSceneRef.current?.walkToPodium(profId),
      walkToFacility: (fid) => streetSceneRef.current?.walkToFacility(fid),
      enterBuilding: (buildingId) => enterCampusBuilding(buildingId),
      inspectTemplateInterior: (buildingId) => {
        setActiveBuildingId(buildingId);
        setOverlay("none");
        setSelectedStationId(null);
        setView("template");
      },
      focusBuildingExterior: (buildingId) => streetSceneRef.current?.focusBuildingExterior(buildingId) ?? false,
      setInteriorCamera: (angle) => templateSceneRef.current?.setInspectionCamera(angle),
      getGeometryDiagnostics: () => ({
        view,
        street: streetSceneRef.current?.getGeometryDiagnostics() ?? null,
        template: templateSceneRef.current?.getGeometryDiagnostics() ?? null,
      }),
      getState: () => ({
        view,
        districts: districts.map((d) => ({ id: d.id, title: d.title, layout: d.defaultLayout })),
        districtId,
        layout: activeLayout,
        timePhase,
        overlay,
        buildingTitle,
        activeStageId: dynamicBuildingStage?.stageId ?? `${districtId}-01`,
        stageCleared,
        talkedToMentor,
        inspectedCount: inspectedRoles.length,
        dueCount: totalDueReviews,
        frontierIds: street.stations.map((p) => p.id),
        guest: guest?.board.id ?? null,
        hasChronPlan: Boolean(chronPlanByDistrict[districtId]),
        ownedCount: ownedItemIds.length,
        decodedCount: decodedTerms.length,
        equippedCyberware,
        equippedOutfitId,
        selectedStationId,
        selectedBayId,
        activeBayId,
        masterWalkState,
        arrivedMasterName,
        completedDcStageIds,
        validation: blueprint?.validation,
        world: sceneRef.current?.getDebugState(),
        street: streetSceneRef.current?.getDebugState(),
        datacenter: dcSceneRef.current?.getDebugState(),
        robotics: robSceneRef.current?.getDebugState(),
        template: templateSceneRef.current?.getDebugState(),
        lectureFocused,
        lectureTopicId,
        lecture: lectureSceneRef.current?.getState(),
      }),
    };
  }, [
    view,
    districts,
    blueprint,
    districtId,
    activeLayout,
    timePhase,
    overlay,
    buildingTitle,
    dynamicBuildingStage,
    stageCleared,
    talkedToMentor,
    inspectedRoles.length,
    totalDueReviews,
    street,
    guest,
    chronPlanByDistrict,
    ownedItemIds.length,
    decodedTerms.length,
    equippedCyberware,
    equippedOutfitId,
    selectedStationId,
    selectedBayId,
    activeBayId,
    masterWalkState,
    arrivedMasterName,
    completedDcStageIds,
    lectureFocused,
    lectureTopicId,
  ]);

  const visibleTarget = resolvedObjective.inViewTarget;
  const hint = visibleTarget?.kind === "portal" ||
    (visibleTarget?.kind === "facility-entrance" && !resolvedObjective.stepLabel.startsWith(visibleTarget.label))
    ? `${visibleTarget.label} · ${resolvedObjective.stepLabel}`
    : visibleTarget?.kind === "npc"
      ? `找${visibleTarget.label.split(" · ")[0]}了解故障 · ${resolvedObjective.stepLabel}`
      : resolvedObjective.stepLabel;
  const objectiveHint = (
    <button type="button" className="hud-objective-hint" onClick={() => toggleOverlay("quest")}
      aria-label="開啟任務日誌" title={hint}>
      <span>{hint}</span>
      {visibleTarget && <kbd>G 導引</kbd>}
    </button>
  );

  const proximityHud = overlay === "none" && !echoInlineOpen && (
    report ? (
      <button type="button" className="hud-field-report" onClick={interact}>
        <strong>{report.name}</strong>
        <span aria-live="polite">{report.line}</span>
        <kbd>空白鍵</kbd>確認
      </button>
    ) : nearbyTarget && (
      <button type="button" key={nearbyTarget.id} className="hud-proximity-pill" onClick={interact}
        data-objective={nearbyTarget.isObjective || undefined}>
        {nearbyTarget.kind === "portal" ? "↑ 返回學院大道" : (
          <>
            <span>{nearbyTarget.label}{nearbyTarget.subtitle && <small> · {nearbyTarget.subtitle}</small>}</span>
            <kbd>空白鍵</kbd>{nearbyTarget.actionLabel}
          </>
        )}
      </button>
    )
  );

  const continueToday = () => {
    if (activeDistrict) handleEnterDistrict(activeDistrict);
    else { setView("map"); return; }
    if (totalDueReviews > 0) {
      setReviewScope(undefined);
      setOverlay("review");
    }
  };
  const inHallNow = view === "template";
  const paperCourse = (world.learning[districtId]?.concepts ?? []).filter((c) => !DISTRICT_MANUAL_ENTRIES[districtId] || !manualEntries.some((e) => e.title === c.term));
  const missions = view === "robotics" || coursePlan.primaryFacility === "robotics" ? ROBOTICS_MISSIONS
    : coursePlan.primaryFacility === "template" ? null : DATACENTER_MISSIONS;

  /** One of each panel, whatever screen is behind it. */
  const panels = activeDistrict && (
    <>
      {overlay === "quest" && <QuestPanel quests={quests} onClose={() => setOverlay("none")} onExecuteAction={handleQuestAction} />}
      {overlay === "review" && (
        <ReviewPanel
          key={districtId}
          districtId={districtId}
          districtTitle={activeDistrict.title}
          stages={missions ? missions.map((m) => ({ stageId: m.stageId, title: m.title })) : activeDistrict.buildings.map((b) => ({ stageId: b.stageId, title: b.title }))}
          learning={world.learning[districtId]}
          chronPlan={chronPlanByDistrict[districtId] ?? null}
          buildingIds={reviewScope}
          everywhere={view === "home" || view === "homebase" || dueHere.size === 0}
          onSave={world.save}
          onReviewed={() => void world.refreshReview()}
          onSaveChronPlan={(plan) => setChronPlanByDistrict((prev) => ({ ...prev, [districtId]: plan }))}
          onClose={() => { setReviewScope(undefined); setOverlay("none"); }}
        />
      )}
      {overlay === "inventory" && (
        <InventoryPanel
          ownedItemIds={ownedItemIds}
          equippedCyberware={equippedCyberware}
          thoughtSlots={thoughtSlots}
          internalizeProgress={internalizeProgress}
          equippedOutfitId={equippedOutfitId}
          socraticCount={socraticCount}
          onToggleCyberware={() => setEquippedCyberware((v) => !v)}
          onUseSocraticLens={inHallNow ? () => {
            if (socraticCount <= 0) return;
            setSocraticCount((count) => count - 1);
            briefScholar();
          } : handleUseSocraticLens}
          onAssignThoughtSlot={(idx, itemId) => setThoughtSlots((prev) => prev.map((v, i) => (i === idx ? itemId : v)))}
          onSelectOutfit={setEquippedOutfitId}
          onClose={() => setOverlay("none")}
        />
      )}
      {overlay === "manual" && (
        <ManualPanel
          districtTitle={activeDistrict.title}
          darkMode={darkMode}
          entries={[
            ...(DISTRICT_MANUAL_ENTRIES[districtId] ?? []),
            ...paperCourse.map((c) => ({ termId: c.term, title: c.term, summary: c.summary, keyRelation: c.questions.find((q) => q.kind === "relation")?.answer ?? "", unlockedByDefault: true })),
          ]}
          decodedTermIds={decodedTerms}
          farBridges={DISTRICT_FAR_BRIDGES[districtId] ?? []}
          marginNote={marginNotes[districtId] ?? ""}
          onChangeMarginNote={(text) => changeMarginNote(districtId, text)}
          onClose={() => setOverlay("none")}
        />
      )}
      {overlay === "station" && paperId && (
        <StationPanel id={paperId} onLesson={(o) => { if (o.lesson) openGuest(o.lesson, { paperId: o.paper.id }); }} onClose={() => setOverlay("none")} />
      )}
      {overlay === "archive" && (
        <ArchivePanel districtId={districtId} street={street}
          onOpen={(id) => { setPaperId(id); setOverlay("station"); }}
          onChanged={() => void refreshStreet(districtId)}
          onCourse={(topic) => openAdd({ field: topic, topic })}
          onClose={() => setOverlay("none")} />
      )}
      {view === "street" && overlay === "none" && (deciding ?? street.decide[0]) && (
        <DecideCard key={(deciding ?? street.decide[0]).id} paper={deciding ?? street.decide[0]} onDone={() => { setDeciding(null); void refreshStreet(districtId); }} />
      )}
    </>
  );

  return (
    <>
      {screen()}
      {panels}
      {view !== "home" && (
        <EchoInlineAsk
          context={echoContext}
          open={echoInlineOpen}
          onOpenChange={setEchoInlineOpen}
          onOralCourseCreated={(_pid, title) => setToast(`已透過 Echo 啟動「${title}」課程骨架`)}
        />
      )}
      {lookFor && (
        <LookModal district={lookFor} dark={darkMode} onApplied={(next) => setLooks((prev) => ({ ...prev, [lookFor.id]: next }))}
          onClose={() => { setLook(look); setLookFor(null); }} />
      )}
      {overlay === "add" && (
        <AddModal key={JSON.stringify([adding.reference, adding.field, adding.file?.name])} start={adding} onAdded={handleAdded} onCourse={handleNewCourse}
          onTemplate={view === "map" ? () => { setOverlay("none"); setCreateOpen(true); } : undefined}
          onClose={() => { setPendingTargetHex(null); setOverlay("none"); }} />
      )}
      {overlay === "settings" && (
        <div
          className="game-settings-scrim"
          role="dialog"
          aria-modal="true"
          aria-label="遊戲設定與角色造型"
          onClick={(e) => { if (e.target === e.currentTarget) setOverlay("none"); }}
        >
          <div className="game-settings-modal">
            <header className="game-settings-head">
              <div className="game-settings-title-wrap">
                <h2 className="game-settings-title">遊戲設定 · 角色造型</h2>
                <div className="game-settings-tabs" role="tablist" aria-label="設定分頁">
                  <button
                    type="button"
                    role="tab"
                    className="game-settings-tab"
                    aria-selected={settingsTab === "character"}
                    onClick={() => setSettingsTab("character")}
                  >
                    角色造型（捏臉・捏身材）
                  </button>
                  <button
                    type="button"
                    role="tab"
                    className="game-settings-tab"
                    aria-selected={settingsTab === "controls"}
                    onClick={() => setSettingsTab("controls")}
                  >
                    移動速度
                  </button>
                  <button
                    type="button"
                    role="tab"
                    className="game-settings-tab"
                    aria-selected={settingsTab === "theme"}
                    onClick={() => setSettingsTab("theme")}
                  >
                    外觀主題（20 套）
                  </button>
                </div>
              </div>
              <button
                type="button"
                className="hud-btn hud-btn-quiet"
                onClick={() => setOverlay("none")}
              >
                關閉
              </button>
            </header>

            <div className={`game-settings-body${settingsTab === "character" ? " is-studio" : ""}`}>
              {settingsTab === "character" && (
                <CharacterStudioPanel
                  appearance={characterAppearance}
                  onChange={handleAppearanceChange}
                  onClose={() => setOverlay("none")}
                  embedded
                />
              )}

              {settingsTab === "controls" && (
                <section className="settings-card">
                  <div className="settings-card-head">
                    <h3>角色移動速度倍率</h3>
                    <span className="settings-speed-readout">{walkSpeed.toFixed(1)}×</span>
                  </div>
                  <div className="settings-slider-row">
                    <span>1.0×</span>
                    <input
                      type="range"
                      min={1.0}
                      max={4.0}
                      step={0.1}
                      value={walkSpeed}
                      aria-label="角色移動速度倍率"
                      onChange={(e) => handleWalkSpeedChange(Number(e.target.value))}
                    />
                    <span>4.0×</span>
                  </div>
                  <div className="settings-speed-presets" role="group" aria-label="速度快捷預設">
                    {[1.0, 2.0, 2.8, 3.5, 4.0].map((v) => (
                      <button
                        key={v}
                        type="button"
                        className="settings-preset-btn"
                        aria-pressed={Math.abs(walkSpeed - v) < 0.05}
                        onClick={() => handleWalkSpeedChange(v)}
                      >
                        {v === 2.8 ? "2.8×（推薦）" : `${v.toFixed(1)}×`}
                      </button>
                    ))}
                  </div>
                </section>
              )}

              {settingsTab === "theme" && (
                <section className="settings-card">
                  <div className="settings-card-head">
                    <h3>LoreForge 20 套共用外觀主題</h3>
                    <span style={{ fontSize: 14, color: "var(--muted)" }}>
                      目前：{LORE_THEME_MAP.get(themeId)?.name ?? themeId}
                    </span>
                  </div>
                  <div>
                    <div className="settings-theme-group-title">淺色主題（10 套）</div>
                    <div className="settings-theme-grid">
                      {LORE_THEMES.filter((t) => !t.dark).map((t) => (
                        <button
                          key={t.id}
                          type="button"
                          className="settings-theme-btn"
                          aria-pressed={themeId === t.id}
                          onClick={() => selectLoreTheme(t.id, true)}
                        >
                          <span className="settings-theme-swatches" aria-hidden="true">
                            {t.sw.map((c, idx) => (
                              <span key={idx} className="settings-theme-swatch" style={{ background: c }} />
                            ))}
                          </span>
                          <span>{t.name}</span>
                        </button>
                      ))}
                    </div>
                  </div>
                  <div>
                    <div className="settings-theme-group-title">深色主題（10 套）</div>
                    <div className="settings-theme-grid">
                      {LORE_THEMES.filter((t) => t.dark).map((t) => (
                        <button
                          key={t.id}
                          type="button"
                          className="settings-theme-btn"
                          aria-pressed={themeId === t.id}
                          onClick={() => selectLoreTheme(t.id, true)}
                        >
                          <span className="settings-theme-swatches" aria-hidden="true">
                            {t.sw.map((c, idx) => (
                              <span key={idx} className="settings-theme-swatch" style={{ background: c }} />
                            ))}
                          </span>
                          <span>{t.name}</span>
                        </button>
                      ))}
                    </div>
                  </div>
                </section>
              )}
            </div>
          </div>
        </div>
      )}
      {(toast ?? world.notice) && (
        <button type="button" className="app-toast" role="status" onClick={() => setToast(null)}>{toast ?? world.notice}</button>
      )}
    </>
  );

  function screen() {
  if (view === "home") {
      return (
        <HomeView
          darkMode={darkMode}
          districts={liveDistricts}
          activeDistrict={activeDistrict}
          nextStep={activeDistrict ? resolvedObjective.stepLabel : null}
          dueReviewCount={totalDueReviews}
          clearedDistrictCount={clearedDistrictCount}
          onEnterMap={() => setView("map")}
          onContinue={continueToday}
          onOpenReview={() => setOverlay("review")}
          onOpenSettings={() => setOverlay("settings")}
          onToggleTheme={() => setDarkMode((v) => !v)}
        />
      );
    }
  
    if (view === "map") {
      const deleteTarget = deleteTargetId ? districts.find((d) => d.id === deleteTargetId) ?? null : null;
      return (
        <>
          <WorldMapView
            darkMode={darkMode}
            districts={liveDistricts}
            roads={world.roads}
            selectedDistrictId={districtId}
            chronPlanByDistrict={chronPlanByDistrict}
            clearedByDistrict={clearedByDistrict}
            statusBanner={mapBanner}
            savedCamera={mapCamera}
            focusCoord={focusCoord}
            onCameraChange={setMapCamera}
            onClearFocusCoord={() => setFocusCoord(null)}
            onDismissBanner={() => setMapBanner(null)}
            onBackHome={() => setView("home")}
            onSelectDistrict={(id) => setDistrictId(id)}
            onEnterDistrict={(d) => handleEnterDistrict(districts.find((x) => x.id === d.id) ?? d)}
            onOpenCreate={(targetHex) => {
              setPendingTargetHex(targetHex ?? null);
              openAdd();
            }}
            onRequestLook={setLookFor}
            onRequestDelete={(d) => setDeleteTargetId(d.id)}
            onOpenSettings={() => setOverlay("settings")}
            onToggleTheme={() => setDarkMode((v) => !v)}
          />
          {createOpen && (
            <CreateCourseModal
              existingIds={districts.map((d) => d.id)}
              targetHex={pendingTargetHex}
              onCreate={handleCreateDistrict}
              onClose={() => {
                setPendingTargetHex(null);
                setCreateOpen(false);
              }}
            />
          )}
          {deleteTarget && (
            <DeleteDistrictModal
              district={deleteTarget}
              onConfirmDelete={handleConfirmDeleteDistrict}
              onClose={() => setDeleteTargetId(null)}
            />
          )}
        </>
      );
    }
  
    if (view === "street" || view === "template") {
      const inHall = view === "template";
      const activeBuildingSpec = activeBuildingId ? findBuildingSpec(activeBuildingId) ?? null : null;
      const location = inHall
        ? activeBuildingSpec?.title ?? coursePlan.templateFacilityTitle ?? "學科實驗館"
        : "Lore 大學城";
      const echoDestination = inHall ? "template" : nearFacilityId ?? coursePlan.primaryFacility;
      const followEcho = () => {
        setOverlay("none");
        if (inHall && nextStation) templateSceneRef.current?.walkToStation(nextStation.id);
        else streetSceneRef.current?.walkToFacility(echoDestination);
      };
      const FACILITY_TITLES: Record<string, string> = {
        datacenter: "超級運算機房",
        lecture: "綜合講堂",
        robotics: "Physical AI 館",
        homebase: "宿舍",
      };
      return (
        <main className="modular-stage" aria-label={location}>
          <div className="modular-canvas-host" ref={inHall ? templateHostRef : streetHostRef} aria-label={`${location} 3D 場景`} />

          {!inHall && overlay === "none" && (
            <CampusMinimap
              darkMode={darkMode}
              playerX={playerTelemetry.x}
              playerZ={playerTelemetry.z}
              playerYaw={playerTelemetry.yaw}
              accentHex={coursePlan.accentHex}
              lighting={roadLighting}
              onSelectBuilding={(bid) => streetSceneRef.current?.walkToFacility(bid)}
            />
          )}
  
          <div className="hud-top-left">
            <button
              type="button"
              className="hud-btn hud-btn-quiet"
              onClick={() => {
                if (inHall) return exitToStreetFrom("template");
                setOverlay("none");
                setView("map");
              }}
            >
              {inHall ? "← 學院大道" : "← 學院地圖"}
            </button>
            <header className="hud-location hud-location-inline" role="status" aria-live="polite">
              <span className="hud-loc-primary">{location}</span>
              {!inHall && activeDistrict && (
                <>
                  <span className="hud-sep">·</span>
                  <CourseSwitcher
                    districts={districts}
                    activeDistrict={activeDistrict}
                    onSelect={(d) => handleEnterDistrict(d)}
                  />
                </>
              )}
            </header>
            {objectiveHint}
          </div>
  
          <div className="hud-top-actions">
            <button type="button" className="hud-btn" aria-expanded={overlay === "quest"} onClick={() => toggleOverlay("quest")}>
              任務
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "review"} onClick={() => toggleOverlay("review")}>
              複習
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "inventory"} onClick={() => toggleOverlay("inventory")}>
              背包
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "manual"} onClick={() => toggleOverlay("manual")}>
              手冊
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "settings"} onClick={() => toggleOverlay("settings")}>
              設定
            </button>
            <span className="hud-divider" aria-hidden="true" />
            <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
              {darkMode ? "切換淺色" : "切換深色"}
            </button>
          </div>
  
          {(!inHall || !selectedStation) && proximityHud}
          {inHall && selectedStation && overlay === "none" && (
            <aside className="bay-mission-drawer lore-reticle-panel station-study-drawer"
              aria-label={`${selectedStation.code} ${selectedStation.title} 研討`}>
              <div className="bay-drawer-head" style={{ borderLeftColor: coursePlan.accentHex }}>
                <h2 className="bay-drawer-title">{selectedStation.code} · {selectedStation.title}</h2>
                <button type="button" className="icon-close" aria-label="關閉" onClick={() => selectStation(null)}>×</button>
              </div>
              <div className="station-brief">
                <div>
                  <strong>{selectedStation.npcName}</strong>
                  <button type="button" className="sub-pill" onClick={() => void loreVoice.speak(selectedStation.prompt, "tpl-scholar")}>
                    朗讀
                  </button>
                </div>
                <small>{selectedStation.npcRole}</small>
                <p>{selectedStation.prompt}</p>
              </div>
              {stationState.problem === "none"
                ? <p className="panel-problem" role="alert">這門課還沒有教材。選幾篇回顧論文，教授就能備課</p>
                : stationState.problem && <p className="panel-problem" role="alert">{stationState.problem}</p>}
              <div className="bay-drawer-footer">
                {stationState.problem === "none" ? (
                  <button type="button" className="primary-btn bay-primary-full" onClick={() => openAdd({ field: activeDistrict?.title ?? "" })}>找回顧論文</button>
                ) : (
                  <button type="button" className="primary-btn bay-primary-full" disabled={stationState.busy} onClick={() => void startStation()}>
                    {stationState.busy ? "教授正在備課…" : stationDone ? "再上一次" : "開始這一站"}
                  </button>
                )}
              </div>
            </aside>
          )}
  
  
  
  
  
          {overlay === "echo" && (
            <EchoCompanionModal
              primaryBuildingName={echoDestination === "template" ? coursePlan.templateFacilityTitle ?? "學科實驗館" : FACILITY_TITLES[echoDestination]}
              studyHint={inHall ? resolvedObjective.allMainCleared ? "所有研討站都完成了，可以回顧筆記或複習。" :
                `前往「${nextStation?.title}」，找${nextStation?.npcName}上課。` : undefined}
              buildingTitle={inHall ? location : null}
              dueReviewCount={totalDueReviews}
              talkedToMentor={masterWalkState === "arrived"}
              stageCleared={completedDcStageIds.length > 0}
              onWalkIntoBuilding={followEcho}
              onOpenReview={() => setOverlay("review")}
              onOpenDialogue={inHall ? briefScholar : followEcho}
              onClose={() => setOverlay("none")}
            />
          )}
        </main>
      );
    }
  
    if (view === "lecture") {
      const boardTopic = lectureTopicId === "math-transformer-attention" ? "math-llm-attention" : lectureTopicId;
      const nearProf = nearProfessorId
        ? LECTURE_PROFESSORS.find((p) => p.id === nearProfessorId) ?? null
        : null;
  
      return (
        <main className="modular-stage" aria-label="數位講堂">
          <div
            className="modular-canvas-host"
            ref={lectureHostRef}
            aria-label="數位講堂 3D 階梯教室"
            style={lectureFocused ? { visibility: "hidden", pointerEvents: "none" } : undefined}
          />
  
          {!lectureFocused && (
            <>
              <div className="hud-top-left">
                <button
                  type="button"
                  className="hud-btn hud-btn-quiet"
                  onClick={() => exitToStreetFrom("lecture")}
                >
                  ← 學院大道
                </button>
                <header className="hud-location hud-location-inline" role="status" aria-live="polite">
                  <span className="hud-loc-primary">數位講堂</span>
                </header>
                {objectiveHint}
              </div>
  
              <div className="hud-top-actions">
                <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setLectureFocused(true)}>
                  聚焦黑板上課
                </button>
                <button type="button" className="hud-btn" aria-expanded={overlay === "quest"} onClick={() => toggleOverlay("quest")}>
                  任務
                </button>
                <button type="button" className="hud-btn" aria-expanded={overlay === "review"} onClick={() => toggleOverlay("review")}>
                  複習
                </button>
                <button type="button" className="hud-btn" aria-expanded={overlay === "inventory"} onClick={() => toggleOverlay("inventory")}>
                  背包
                </button>
                <button type="button" className="hud-btn" aria-expanded={overlay === "manual"} onClick={() => toggleOverlay("manual")}>
                  手冊
                </button>
                <span className="hud-divider" aria-hidden="true" />
                <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
                  {darkMode ? "切換淺色" : "切換深色"}
                </button>
              </div>
  
              {proximityHud}
  
  
  
  
  
              {overlay === "echo" && (
                <EchoCompanionModal
                  primaryBuildingName="數位講堂 · 雙黑板講台"
                  buildingTitle={nearProf ? `數位講堂 · ${nearProf.name}` : "數位講堂"}
                  dueReviewCount={totalDueReviews}
                  talkedToMentor={talkedToMentor}
                  stageCleared={completedDcStageIds.length > 0}
                  onWalkIntoBuilding={() => {
                    setOverlay("none");
                    lectureSceneRef.current?.walkToPodium("tower");
                  }}
                  onOpenReview={() => setOverlay("review")}
                  onOpenDialogue={() => {
                    setOverlay("none");
                    setLectureFocused(true);
                  }}
                  onClose={() => setOverlay("none")}
                />
              )}
            </>
          )}
  
          <div
            className="lecture-focus-overlay"
            style={{ display: lectureFocused ? "flex" : "none" }}
            aria-hidden={!lectureFocused}
          >
            <DigitalLectureBoard
              districtId={districtId}
              guest={guest?.board ?? null}
              onPredict={(predictionId, closeness) => void world.save([{ type: "RECORD_PREDICTION", districtId, predictionId, closeness }])}
              onTeach={(lesson) => { setTelling(lesson); setView("homebase"); }}
              initialTopicId={boardTopic}
              topicRequest={{ topicId: boardTopic, seq: lectureTopicSeq }}
              visible={lectureFocused}
              darkMode={darkMode}
              onToggleTheme={() => setDarkMode((v) => !v)}
              returnLabel={guest ? (lectureReturnView === "template" ? "返回研討站" : "回到街上") :
                lectureReturnView === "street"
                  ? "回到數位講堂"
                  : lectureReturnView === "homebase"
                    ? "返回主角的家"
                    : lectureReturnView === "robotics"
                      ? "返回機器人工廠"
                      : lectureReturnView === "template" ? "返回研討站" : "返回機櫃繼續實戰"
              }
              secondaryBackLabel={guest || lectureReturnView === "street" ? "離開至學院大道" : "進入 3D 教室"}
              onSecondaryBack={() => {
                if (guest) { leaveGuest(); exitToStreetFrom(activeBuildingId ?? undefined); return; }
                if (lectureReturnView === "street") {
                  setLectureFocused(false);
                  exitToStreetFrom("lecture");
                } else {
                  setLectureReturnView("street");
                  setLectureFocused(false);
                }
              }}
              onActiveLectureChange={(meta) => {
                if (!guest) setLectureTopicId(meta.topicId);
                lectureSceneRef.current?.setActiveLecturePreview(meta);
              }}
              onCompleteCourse={handleCompleteLecture}
              onReturnToBay={leaveLecture}
            />
          </div>
        </main>
      );
    }
  
    if (view === "homebase") {
      return (
        <HomeBaseView
          darkMode={darkMode}
          equippedOutfitId={equippedOutfitId}
          lessonOf={lessonOf}
          telling={telling}
          onSelfCheck={(d, topicId, covered, total) => void world.save([{ type: "RECORD_TEACH_BACK", districtId: d, topicId, covered, total }])}
          onTold={leaveLecture}
          covered={overlay !== "none"}
          dueReviewCount={totalDueReviews}
          onContinue={continueToday}
          onSelectOutfit={(id) => {
            setEquippedOutfitId(id);
            const presetPatch: Record<string, Partial<CharacterAppearance>> = {
              "academy-cadet": { jacket: "Cyber", trousers: "Tapered", fabric: "#24242f", bottom: "#21232c", accent: "#ffb326", bag: "None", glasses: "None" },
              "systems-architect": { jacket: "Trench", trousers: "Tapered", fabric: "#1c384a", bottom: "#151c26", accent: "#a3ff12", bag: "Satchel", glasses: "Square" },
              "robotics-builder": { jacket: "Bomber", trousers: "Cargo", fabric: "#32353d", bottom: "#22242a", accent: "#ffb84d", bag: "Rucksack", glasses: "Visor" },
              "research-scholar": { jacket: "Overcoat", trousers: "Wide", fabric: "#2c3144", bottom: "#212432", accent: "#66e8ff", bag: "Satchel", glasses: "Round" },
            };
            const patch = presetPatch[id];
            if (patch) handleAppearanceChange({ ...characterAppearance, ...patch });
          }}
          onOpenReview={() => setOverlay("review")}
          onOpenInventory={() => setOverlay("inventory")}
          onGoStreet={() => exitToStreetFrom("homebase")}
          onGoMap={() => { setTelling(null); setView("map"); }}
          onOpenSettings={() => { setSettingsTab("character"); setOverlay("settings"); }}
          onToggleTheme={() => setDarkMode((v) => !v)}
        />
      );
    }
  
    if (view === "robotics") {
      const selectedBay = selectedBayId ? robBays.find((b) => b.id === selectedBayId) ?? null : null;
      const activeBayObj = activeBayId ? robBays.find((b) => b.id === activeBayId) ?? null : null;
      return (
        <main className="modular-stage" aria-label="機器人全端工廠">
          <div className="modular-canvas-host" ref={robHostRef} aria-label="機器人全端工廠 3D 場景" />
  
          <div className="hud-top-left">
            <button
              type="button"
              className="hud-btn hud-btn-quiet"
              onClick={() => exitToStreetFrom("robotics")}
            >
              ← 學院大道
            </button>
  
            <header className="hud-location hud-location-inline" role="status" aria-live="polite">
              <span className="hud-loc-primary">機器人全端工廠</span>
            </header>
            {objectiveHint}
          </div>
  
          <div className="hud-top-actions">
            <button type="button" className="hud-btn" aria-expanded={overlay === "quest"} onClick={() => toggleOverlay("quest")}>
              任務
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "review"} onClick={() => toggleOverlay("review")}>
              複習
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "inventory"} onClick={() => toggleOverlay("inventory")}>
              背包
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "manual"} onClick={() => toggleOverlay("manual")}>
              手冊
            </button>
            <button type="button" className="hud-btn" aria-expanded={overlay === "settings"} onClick={() => toggleOverlay("settings")}>
              設定
            </button>
            <span className="hud-divider" aria-hidden="true" />
            <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
              {darkMode ? "切換淺色" : "切換深色"}
            </button>
          </div>
  
          {!selectedBay && proximityHud}
  
          {selectedBay && overlay === "none" && (
            <BayMissionDrawer
              bay={selectedBay}
              missions={getRoboticsMissionsForBay(selectedBay.id)}
              npcs={ROBOTICS_NPCS}
              completedStageIds={completedDcStageIds}
              activeMissionId={selectedMissionId}
              masterWalkState={masterWalkState}
              arrivedMasterName={arrivedMasterName}
              progress={diagnosis}
              onProgress={(stageId, next) => setDiagnosis((p) => ({ ...p, [stageId]: next }))}
              onSelectMission={(stageId) => setSelectedMissionId(stageId)}
              onCallMaster={(bId, mId) => handleCallMasterToBay(bId, mId)}
              onOpenLecture={(topicId) => handleOpenLecture(topicId)}
              onCompleteMission={handleCompleteDcMission}
              onClose={() => {
                loreVoice.stop();
                setSelectedBayId(null);
              }}
            />
          )}
  
  
  
  
  
          {overlay === "echo" && (
            <EchoCompanionModal
              primaryBuildingName="1 號工位 · 大腦中控與 RL 模擬區"
              buildingTitle={activeBayObj ? `${activeBayObj.code} · ${activeBayObj.title}` : "機器人全端工廠"}
              dueReviewCount={totalDueReviews}
              talkedToMentor={masterWalkState === "arrived"}
              stageCleared={completedDcStageIds.some((id) => id.startsWith("rob-"))}
              onWalkIntoBuilding={() => {
                setOverlay("none");
                setSelectedBayId("bay-r1-brain");
              }}
              onOpenReview={() => setOverlay("review")}
              onOpenDialogue={() => {
                setOverlay("none");
                setSelectedBayId("bay-r1-brain");
              }}
              onClose={() => setOverlay("none")}
            />
          )}
        </main>
      );
    }
  
    if (view === "datacenter") {
      const selectedBay = selectedBayId ? dcBays.find((b) => b.id === selectedBayId) ?? null : null;
      const activeBayObj = activeBayId ? dcBays.find((b) => b.id === activeBayId) ?? null : null;
      return (
        <main className="modular-stage" aria-label="超級運算機房">
          <div className="modular-canvas-host" ref={dcHostRef} aria-label="超級運算機房 3D 場景" />
  
          {/* Top-left: Lore Crisp Hairline Back-to-Street + Location Readout (ZERO ugly text tabs!) */}
          <div className="hud-top-left">
            <button
              type="button"
              className="hud-btn hud-btn-quiet"
              onClick={() => exitToStreetFrom("datacenter")}
            >
              ← 學院大道
            </button>
  
            <header className="hud-location hud-location-inline" role="status" aria-live="polite">
              <span className="hud-loc-primary">超級運算機房</span>
            </header>
            {objectiveHint}
          </div>
  
          {/* Top-right: Same clean RPG bar */}
          <div className="hud-top-actions">
            <button
              type="button"
              className="hud-btn"
              aria-expanded={overlay === "quest"}
              onClick={() => toggleOverlay("quest")}
            >
              任務
            </button>
            <button
              type="button"
              className="hud-btn"
              aria-expanded={overlay === "review"}
              onClick={() => toggleOverlay("review")}
            >
              複習
            </button>
            <button
              type="button"
              className="hud-btn"
              aria-expanded={overlay === "inventory"}
              onClick={() => toggleOverlay("inventory")}
            >
              背包
            </button>
            <button
              type="button"
              className="hud-btn"
              aria-expanded={overlay === "manual"}
              onClick={() => toggleOverlay("manual")}
            >
              手冊
            </button>
            <button
              type="button"
              className="hud-btn"
              aria-expanded={overlay === "settings"}
              onClick={() => toggleOverlay("settings")}
            >
              設定
            </button>
            <span className="hud-divider" aria-hidden="true" />
            <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
              {darkMode ? "切換淺色" : "切換深色"}
            </button>
          </div>
  
          {!selectedBay && proximityHud}
  
          {/* Right-Docked Bay Incident & Hands-On Cluster Terminal Drawer */}
          {selectedBay && overlay === "none" && (
            <BayMissionDrawer
              bay={selectedBay}
              completedStageIds={completedDcStageIds}
              activeMissionId={selectedMissionId}
              masterWalkState={masterWalkState}
              arrivedMasterName={arrivedMasterName}
              progress={diagnosis}
              onProgress={(stageId, next) => setDiagnosis((p) => ({ ...p, [stageId]: next }))}
              onSelectMission={(stageId) => setSelectedMissionId(stageId)}
              onCallMaster={(bId, mId) => handleCallMasterToBay(bId, mId)}
              onOpenLecture={(topicId) => handleOpenLecture(topicId)}
              onCompleteMission={handleCompleteDcMission}
              onClose={() => {
                loreVoice.stop();
                setSelectedBayId(null);
              }}
            />
          )}
  
  
  
  
  
          {overlay === "echo" && (
            <EchoCompanionModal
              primaryBuildingName="A 區 · 控制平面叢集"
              buildingTitle={activeBayObj ? `${activeBayObj.code} · ${activeBayObj.title}` : "超級運算機房"}
              dueReviewCount={totalDueReviews}
              talkedToMentor={masterWalkState === "arrived"}
              stageCleared={completedDcStageIds.length > 0}
              onWalkIntoBuilding={() => {
                setOverlay("none");
                dcSceneRef.current?.walkToBay("bay-a-control");
              }}
              onOpenReview={() => setOverlay("review")}
              onOpenDialogue={() => {
                setOverlay("none");
                setSelectedBayId("bay-a-control");
              }}
              onClose={() => setOverlay("none")}
            />
          )}
        </main>
      );
    }
  
    const fixtureDescription = (() => {
      if (!selectedFixture) return "";
      if (!isRobotics && !dynamicBuildingStage && selectedFixture.role === "worker-cluster") {
        return stageCleared
          ? "兩座工作節點皆已恢復穩定，正承接控制平面派發的工作負載。"
          : "右側第二座工作節點正在發出紅燈警示，可點擊導師或前往中央全息操作台排查。";
      }
      return selectedFixture.summaryZh;
    })();
  
    const activeNode =
      completedStepIdx > 0 ? steps[Math.min(completedStepIdx - 1, steps.length - 1)].activeNode : null;
  
    return (
      <main className="modular-stage">
        <div className="modular-canvas-host" ref={hostRef} aria-label="模組化數位學院 3D 場景" />
  
        {/* Top-left: Return to Academy Map + pure hairline location readout */}
        <div className="hud-top-left">
          <button
            type="button"
            className="hud-btn hud-btn-quiet"
            onClick={() => {
              setOverlay("none");
              setView("map");
            }}
          >
            ← 學院地圖
          </button>
          <header className="hud-location hud-location-inline" role="status" aria-live="polite">
            <span className="hud-loc-primary">{activeDistrict?.title ?? blueprint?.title ?? "Kubernetes 容器調度"}</span>
            {buildingTitle && (
              <>
                <span className="hud-sep">·</span>
                <span className="hud-loc-sub">{buildingTitle}</span>
              </>
            )}
          </header>
        </div>
  
        {/* Top-right: Clean RPG bar — NO awkward dev "切換場景" dropdown! */}
        <div className="hud-top-actions">
          <button
            type="button"
            className="hud-btn"
            aria-expanded={overlay === "quest"}
            onClick={() => toggleOverlay("quest")}
          >
            任務
          </button>
          <button
            type="button"
            className="hud-btn"
            aria-expanded={overlay === "review"}
            onClick={() => toggleOverlay("review")}
          >
            複習
          </button>
          <button
            type="button"
            className="hud-btn"
            aria-expanded={overlay === "inventory"}
            onClick={() => toggleOverlay("inventory")}
          >
            背包
          </button>
          <button
            type="button"
            className="hud-btn"
            aria-expanded={overlay === "manual"}
            onClick={() => toggleOverlay("manual")}
          >
            手冊
          </button>
          <button
            type="button"
            className="hud-btn"
            aria-expanded={overlay === "settings"}
            onClick={() => toggleOverlay("settings")}
          >
            設定
          </button>
          <span className="hud-divider" aria-hidden="true" />
          <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>
  
  
  
  
  
        {/* Constrained-Branch NPC Dialogue Modal */}
        {overlay === "dialogue" && (
          <NpcDialogueModal
            scenario={dialogueScenario}
            pickedOptionId={pickedOptionByKey[activeStageKey] ?? null}
            onSelectOption={handleNpcOption}
            onClose={() => setOverlay("none")}
            onOpenConsole={() => setOverlay("console")}
          />
        )}
  
        {/* Echo Companion Modal (triggered by clicking 3D Echo!) */}
        {overlay === "echo" && (
          <EchoCompanionModal
            primaryBuildingName={primaryBuildingName}
            buildingTitle={buildingTitle}
            dueReviewCount={totalDueReviews}
            talkedToMentor={talkedToMentor}
            stageCleared={stageCleared}
            onWalkIntoBuilding={() => {
              setOverlay("none");
              sceneRef.current?.walkToBuilding(0);
            }}
            onOpenReview={() => setOverlay("review")}
            onOpenDialogue={() => setOverlay("dialogue")}
            onClose={() => setOverlay("none")}
          />
        )}
  
        {/* Quiet bottom-right inspection card */}
        {selectedFixture && overlay === "none" && !pendingReward && (
          <section
            className="fixture-card"
            aria-label={selectedFixture.title}
            style={selectedAccent ? { borderLeftColor: selectedAccent } : undefined}
          >
            <div className="fixture-card-head">
              <h2 className="fixture-title">{selectedFixture.title}</h2>
              <button
                type="button"
                className="icon-close"
                aria-label="關閉"
                onClick={() => sceneRef.current?.selectFixtureById(null)}
              >
                ×
              </button>
            </div>
            <p className="fixture-desc">{fixtureDescription}</p>
            <div className="fixture-action-row">
              {selectedFixture.role === "holo-console" && (
                <button type="button" className="fixture-action" onClick={() => setOverlay("console")}>
                  開啟操作台
                </button>
              )}
              <button type="button" className="secondary-btn" onClick={() => setOverlay("dialogue")}>
                請教導師
              </button>
            </div>
          </section>
        )}
  
        {/* Post-Clear Collectible Reward Card */}
        {pendingReward && overlay === "none" && (
          <section className="reward-card" aria-label="獲得道具">
            <img className="reward-img" src={pendingReward.image} alt={pendingReward.name} />
            <div className="reward-body">
              <h2 className="fixture-title">{pendingReward.name}</h2>
              <p className="fixture-desc">{pendingReward.note}</p>
              <button type="button" className="fixture-action" onClick={claimReward}>
                收進背包
              </button>
            </div>
          </section>
        )}
  
        {/* Playable 3-Step Tactical Dispatch / Robotics Console */}
        {overlay === "console" && (
          <section className="console-sheet" aria-label="全息操作台">
            <div className="console-head">
              <div className="console-title-wrap">
                <h2>
                  {dynamicBuildingStage
                    ? `${dynamicBuildingStage.buildingTitle} · ${dynamicBuildingStage.stageTitle}`
                    : buildingTitle
                      ? `${buildingTitle} · 全息操作台`
                      : "全息操作台"}
                </h2>
                <span className="console-mode-tag">
                  {equippedCyberware ? "認知義體輔助中" : "裸考精通模式"}
                </span>
              </div>
              <button
                type="button"
                className="icon-close"
                aria-label="關閉操作台"
                onClick={() => setOverlay("none")}
              >
                ×
              </button>
            </div>
  
            <div className="console-grid">
              <div className="console-diagram">
                {isRobotics ? (
                  <div className="console-diagram-row">
                    <div className={`diag-box${activeNode === "control" || activeNode === "both" ? " active" : ""}`}>
                      目標軌跡與正運動學
                    </div>
                    <span>→</span>
                    <div className="diag-workers">
                      <div className={`diag-box${activeNode === "both" ? " active" : ""}`}>
                        PD 微分阻尼控制器
                      </div>
                      <div
                        className={`diag-box${
                          completedStepIdx >= 3 ? " recovered" : completedStepIdx >= 1 ? " active" : ""
                        }`}
                      >
                        {completedStepIdx >= 3 ? "重力前饋＋力矩限幅（已穩定）" : "關節馬達輸出（待補償）"}
                      </div>
                    </div>
                  </div>
                ) : (
                  <div className="console-diagram-row">
                    <div className={`diag-box${activeNode === "control" || activeNode === "both" ? " active" : ""}`}>
                      控制平面
                    </div>
                    <span>→</span>
                    <div className="diag-workers">
                      <div className={`diag-box${activeNode === "workers" || activeNode === "both" ? " active" : ""}`}>
                        工作節點 1
                      </div>
                      <div
                        className={`diag-box${
                          completedStepIdx >= 3 ? " recovered" : completedStepIdx >= 1 ? " fault" : ""
                        }`}
                      >
                        {completedStepIdx >= 3
                          ? "工作節點 2（已恢復）"
                          : completedStepIdx >= 2
                            ? "工作節點 2（已隔離）"
                            : "工作節點 2（異常）"}
                      </div>
                    </div>
                  </div>
                )}
              </div>
  
              <div className="console-term">
                <pre className="console-output">{terminalText}</pre>
              </div>
            </div>
  
            <div className="console-footer">
              <div className="hand-cards" role="group" aria-label="排查指令">
                {steps.map((step, idx) => (
                  <button
                    key={step.id}
                    type="button"
                    className="hand-card"
                    aria-pressed={idx < completedStepIdx}
                    onClick={() => handleStepClick(idx)}
                  >
                    {step.label}
                  </button>
                ))}
              </div>
  
              <div className="console-footer-right">
                {equippedCyberware && completedStepIdx < steps.length && (
                  <button
                    type="button"
                    className="secondary-btn"
                    onClick={() =>
                      setTerminalText(`【義體提示】\n${steps[completedStepIdx].socraticQuestion}`)
                    }
                  >
                    查看引導提問
                  </button>
                )}
                {completedStepIdx >= steps.length && (
                  <button type="button" className="fixture-action" onClick={finishStage}>
                    完成並接通光纖
                  </button>
                )}
              </div>
            </div>
          </section>
        )}
      </main>
    );
  }
}
