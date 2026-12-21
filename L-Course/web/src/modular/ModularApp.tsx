import { useEffect, useMemo, useRef, useState } from "react";
import type { DistrictBlueprint, FixtureAnchor, LayoutPreset } from "../../../contracts/types";
import {
  CreateCourseModal,
  DeleteDistrictModal,
  EchoCompanionModal,
  HomeView,
  WorldMapView,
  createChronPlanForDistrict,
  type MapCameraState,
} from "./AcademyViews";
import { computeFrontierHexes, ensureDistrictCoords, type HexCoord } from "./academyMapLayout";
import {
  DEFAULT_DISTRICTS,
  fetchDistrictBlueprint,
  type DistrictOption,
} from "./blueprintData";
import { BayMissionDrawer } from "./BayMissionDrawer";
import { CampusStreetScene, type CampusFacilityId } from "./CampusStreetScene";
import { DataCenterScene, type DataCenterBaySpec, type NearbyInteractTarget } from "./DataCenterScene";
import { DigitalLectureBoard } from "./DigitalLectureBoard";
import { HomeBaseView } from "./HomeBaseView";
import { LECTURE_PROFESSORS, LectureHallScene } from "./LectureHallScene";
import {
  DATACENTER_BAYS,
  DATACENTER_MISSIONS,
  DATACENTER_NPCS,
  getMissionsForBay,
  type DataCenterStageMission,
} from "./k8sMasteryData";
import { ModularWorldScene } from "./ModularWorldScene";
import { RoboticsFoundryScene } from "./RoboticsFoundryScene";
import {
  ROBOTICS_BAYS,
  ROBOTICS_MISSIONS,
  ROBOTICS_NPCS,
  getRoboticsMissionsForBay,
} from "./roboticsMasteryData";
import { ReviewLorePanel, type ChronPlanResult, type EvoStatus } from "./ReviewLorePanel";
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
  buildResolvedQuests,
  isBayMainCleared,
  resolveCoursePlan,
  resolveObjective,
} from "./objectiveResolver";
import { BUILDING_STAGES, DISTRICT_REVIEW_CARDS, type TacticalStepDef } from "./stageCatalog";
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
type OverlayMode = "none" | "quest" | "review" | "inventory" | "manual" | "dialogue" | "console" | "echo";
type TimePhase = "morning" | "afternoon" | "dusk" | "night";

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
      requestDeleteDistrict: (id: string | null) => void;
      teleport: (gx: number, gz: number, yaw?: number, distance?: number, pitch?: number) => void;
      setLayout: (layout: LayoutPreset) => void;
      setDistrict: (id: string) => void;
      setTheme: (dark: boolean) => void;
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
      selectBay: (bayId: string | null) => void;
      callMaster: (bayId: string, masterId?: string) => boolean;
      openLecture: (topicId?: string, focusBoard?: boolean) => void;
      setLectureFocused: (focused: boolean) => void;
      walkToLecturePodium: (professorId?: string) => void;
      walkToFacility: (facilityId: CampusFacilityId) => void;
      getState: () => unknown;
    };
  }
}

const DISTRICTS_STORAGE_KEY = "lore-course-districts-v5";
const DEFAULT_OWNED_IDS = ITEM_CATALOG.filter((i) => i.ownedByDefault).map((i) => i.id);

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
  const streetSpawnFacilityRef = useRef<CampusFacilityId | undefined>(undefined);
  const districtIdRef = useRef("k8s-campaign");

  const [view, setView] = useState<AppView>("home");
  const [nearFacilityId, setNearFacilityId] = useState<CampusFacilityId | null>(null);
  const [districts, setDistricts] = useState<DistrictOption[]>(loadInitialDistricts);
  const [districtId, setDistrictId] = useState<string>(() => loadInitialDistricts()[0]?.id ?? "k8s-campaign");
  const [darkMode, setDarkMode] = useState(true);
  const [timePhase, setTimePhase] = useState<TimePhase>("night");

  // v2 Shared Macro-Facility State (Supercompute Data Center + Robotics Foundry + Digital Lecture Hall + Home Base)
  const [dcBays, setDcBays] = useState<DataCenterBaySpec[]>(DATACENTER_BAYS);
  const [robBays, setRobBays] = useState<DataCenterBaySpec[]>(ROBOTICS_BAYS);
  const [activeBayId, setActiveBayId] = useState<string | null>(null);
  const [nearbyTarget, setNearbyTarget] = useState<NearbyInteractTarget | null>(null);
  const [selectedBayId, setSelectedBayId] = useState<string | null>(null);
  const [selectedMissionId, setSelectedMissionId] = useState<string | null>(null);
  // Course-instance-scoped progress (cloning a course NEVER contaminates another instance!)
  const [completedStagesByCourse, setCompletedStagesByCourse] = useState<Record<string, string[]>>({});
  const [completedLecturesByCourse, setCompletedLecturesByCourse] = useState<Record<string, string[]>>(() => {
    try {
      const raw = window.localStorage.getItem("lcourse.completed.lectures.v2");
      const parsed = raw ? JSON.parse(raw) : {};
      return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
    } catch {
      return {};
    }
  });
  const [talkedNpcsByCourse, setTalkedNpcsByCourse] = useState<Record<string, string[]>>({});
  const completedDcStageIds = completedStagesByCourse[districtId] ?? [];
  const completedLectureIds = completedLecturesByCourse[districtId] ?? [];
  const talkedNpcIds = talkedNpcsByCourse[districtId] ?? [];
  const [masterWalkState, setMasterWalkState] = useState<"idle" | "walking" | "arrived">("idle");
  const [arrivedMasterName, setArrivedMasterName] = useState<string | null>(null);
  const [bayStepProgressByStage, setBayStepProgressByStage] = useState<Record<string, number>>({});
  const [bayTerminalLogByStage, setBayTerminalLogByStage] = useState<Record<string, string>>({});
  const [lectureTopicId, setLectureTopicId] = useState<string>("math-robotics-pid");
  const [lectureTopicSeq, setLectureTopicSeq] = useState<number>(0);
  const [lectureFocused, setLectureFocused] = useState<boolean>(false);
  const [nearProfessorId, setNearProfessorId] = useState<string | null>(null);
  const [lectureReturnView, setLectureReturnView] = useState<AppView>("street");

  // Map-level modals, camera persistence (3D <-> Map continuity!) & frontier placement
  const [createOpen, setCreateOpen] = useState(false);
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
  const [reviewedCardIds, setReviewedCardIds] = useState<string[]>([]);
  const [tripleLockSolvedByDistrict, setTripleLockSolvedByDistrict] = useState<Record<string, boolean>>({});
  const [chronPlanByDistrict, setChronPlanByDistrict] = useState<Record<string, ChronPlanResult | null>>({});
  const [paperExportedByDistrict, setPaperExportedByDistrict] = useState<Record<string, boolean>>({});
  const [evoStatusByDistrict, setEvoStatusByDistrict] = useState<Record<string, EvoStatus>>({});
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
  const [decodedTerms, setDecodedTerms] = useState<string[]>([]);
  const [marginNotes, setMarginNotes] = useState<Record<string, string>>(() => {
    try {
      const raw = window.localStorage.getItem("lore-course-margin-notes");
      return raw ? JSON.parse(raw) : {};
    } catch {
      return {};
    }
  });

  useEffect(() => {
    try {
      window.localStorage.setItem(DISTRICTS_STORAGE_KEY, JSON.stringify(districts));
    } catch {
      // ignore quota error
    }
  }, [districts]);

  useEffect(() => {
    districtIdRef.current = districtId;
  }, [districtId]);

  useEffect(() => {
    try {
      window.localStorage.setItem("lcourse.completed.lectures.v2", JSON.stringify(completedLecturesByCourse));
    } catch {
      // ignore storage failure
    }
  }, [completedLecturesByCourse]);

  useEffect(() => {
    setNearbyTarget(null);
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
  // Single source of truth for due review count: matches exact alert markers across the Academy Map!
  const totalDueReviews = useMemo(() => {
    return districts.reduce((sum, d) => {
      if (stageClearedByDistrict[d.id]) return sum;
      return sum + d.buildings.filter((b) => b.powerState === "alert").length;
    }, 0);
  }, [districts, stageClearedByDistrict]);

  const coursePlan = useMemo(() => resolveCoursePlan(activeDistrict), [activeDistrict]);
  const courseProgress = useMemo(
    () => ({ completedLectureIds, completedStageIds: completedDcStageIds, talkedNpcIds }),
    [completedLectureIds, completedDcStageIds, talkedNpcIds],
  );
  const resolvedObjective = useMemo(
    () => resolveObjective(activeDistrict, view, courseProgress),
    [activeDistrict, view, courseProgress],
  );
  const manualEntries = DISTRICT_MANUAL_ENTRIES[districtId] ?? DISTRICT_MANUAL_ENTRIES["k8s-campaign"];
  const farBridges = DISTRICT_FAR_BRIDGES[districtId] ?? DISTRICT_FAR_BRIDGES["k8s-campaign"];
  const quests = useMemo(
    () => buildResolvedQuests(activeDistrict, courseProgress, totalDueReviews),
    [activeDistrict, courseProgress, totalDueReviews],
  );
  const primaryBuildingName = blueprint?.buildings[0]?.title ?? activeDistrict?.buildings[0]?.title ?? "首棟建築";

  const clearedDistrictCount = useMemo(
    () => districts.filter((d) => stageClearedByDistrict[d.id]).length,
    [districts, stageClearedByDistrict],
  );

  // Sync dark/light theme across Home, Map, Data Center, Robotics Foundry, Lecture, HomeBase, and 3D scene
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = darkMode ? "ice" : "blueberry";
    root.dataset.mode = darkMode ? "dark" : "light";
    sceneRef.current?.applyTheme(darkMode);
    streetSceneRef.current?.applyTheme(darkMode);
    dcSceneRef.current?.applyTheme(darkMode);
    robSceneRef.current?.applyTheme(darkMode);
    lectureSceneRef.current?.applyTheme(darkMode);
    setTimePhase(darkMode ? "night" : "afternoon");
  }, [darkMode]);

  useEffect(() => {
    const blocksInput = overlay !== "none";
    const heavyOverlay =
      overlay === "inventory" || overlay === "manual" || overlay === "review" || overlay === "console";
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
  }, [overlay, selectedBayId, lectureFocused]);

  useEffect(() => {
    const outfit = PROFESSION_OUTFITS.find((o) => o.id === equippedOutfitId);
    if (outfit) {
      sceneRef.current?.applyOutfitAccent(outfit.id, outfit.accentHex);
      streetSceneRef.current?.applyOutfitAccent(outfit.id);
      dcSceneRef.current?.applyOutfitAccent(outfit.id);
      robSceneRef.current?.applyOutfitAccent(outfit.id, outfit.accentHex);
      lectureSceneRef.current?.applyOutfitAccent(outfit.id);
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

  const exitToStreetFrom = (facilityId?: CampusFacilityId) => {
    streetSpawnFacilityRef.current = facilityId;
    setOverlay("none");
    setSelectedBayId(null);
    setMasterWalkState("idle");
    setArrivedMasterName(null);
    setView("street");
  };

  // Mount Lore 3D Academy Campus Promenade ("street")
  useEffect(() => {
    if (view !== "street" || !streetHostRef.current) return;
    const street = new CampusStreetScene(streetHostRef.current, {
      onEnterFacility: (fid) => {
        setOverlay("none");
        setSelectedBayId(null);
        setMasterWalkState("idle");
        setArrivedMasterName(null);
        if (fid === "datacenter") setView("datacenter");
        else if (fid === "robotics") setView("robotics");
        else if (fid === "homebase") setView("homebase");
        else if (fid === "lecture") {
          setLectureReturnView("street");
          setLectureFocused(false);
          setNearProfessorId(null);
          setView("lecture");
        }
      },
      onNearFacilityChange: (fid) => {
        setNearFacilityId(fid);
      },
      onClickEcho: () => {
        setOverlay("echo");
      },
    });
    streetSceneRef.current = street;
    street.applyTheme(darkMode);
    street.applyOutfitAccent(equippedOutfitId);
    street.setFacilityAlert("datacenter", dcBays.some((b) => b.status === "alert"));
    street.setFacilityAlert("robotics", robBays.some((b) => b.status === "alert"));
    street.spawnOutside(streetSpawnFacilityRef.current);

    return () => {
      street.dispose();
      streetSceneRef.current = null;
    };
  }, [view]);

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
      onClickNpc: (npcId, bayId) => {
        const npc = DATACENTER_NPCS.find((n) => n.id === npcId);
        const targetBayId = bayId ?? npc?.bayId ?? "bay-a-control";
        setOverlay("none");
        setSelectedBayId(targetBayId);
        setSelectedMissionId(null);
        if (npc?.role === "master" || npc?.role === "senior") {
          setMasterWalkState("arrived");
          setArrivedMasterName(npc.name);
        } else {
          setMasterWalkState("idle");
          setArrivedMasterName(null);
        }
      },
      onClickEcho: () => {
        setSelectedBayId(null);
        setOverlay("echo");
      },
      onMasterArrived: (_bayId, masterId) => {
        const npc = DATACENTER_NPCS.find((n) => n.id === masterId);
        setMasterWalkState("arrived");
        setArrivedMasterName(npc?.name ?? "技術大師");
      },
      onNearbyTargetChange: (target) => {
        setNearbyTarget(target);
      },
      onExitToStreet: () => exitToStreetFrom("datacenter"),
    });
    dcSceneRef.current = dc;
    dc.applyTheme(darkMode);
    dc.applyOutfitAccent(equippedOutfitId);
    dc.loadFacility(dcBays, DATACENTER_NPCS);
    if (districtIdRef.current === "kuberay-campaign") {
      dc.walkToBay("bay-e-kuberay");
    }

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
      onClickNpc: (npcId, bayId) => {
        const npc = ROBOTICS_NPCS.find((n) => n.id === npcId);
        const targetBayId = bayId ?? npc?.bayId ?? "bay-r1-brain";
        setOverlay("none");
        setSelectedBayId(targetBayId);
        setSelectedMissionId(null);
        if (npc?.role === "master" || npc?.role === "senior") {
          setMasterWalkState("arrived");
          setArrivedMasterName(npc.name);
        } else {
          setMasterWalkState("idle");
          setArrivedMasterName(null);
        }
      },
      onClickEcho: () => {
        setSelectedBayId(null);
        setOverlay("echo");
      },
      onMasterArrived: (_bayId, masterId) => {
        const npc = ROBOTICS_NPCS.find((n) => n.id === masterId);
        setMasterWalkState("arrived");
        setArrivedMasterName(npc?.name ?? "機器人大師");
      },
      onNearbyTargetChange: (target) => {
        setNearbyTarget(target);
      },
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

  // Mount Real 3D Tiered Lecture Hall ONLY when in "lecture" view (kept mounted underneath focus view for instant return!)
  useEffect(() => {
    if (view !== "lecture" || !lectureHostRef.current) return;
    const hall = new LectureHallScene(lectureHostRef.current, {
      onOpenBoard: (topicId) => {
        setOverlay("none");
        if (topicId && topicId !== lectureTopicId) {
          setLectureTopicId(topicId);
          setLectureTopicSeq((s) => s + 1);
        }
        setLectureFocused(true);
      },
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
        professorId: "kelsey",
        title: "為什麼需要 Kubernetes 與控制平面架構",
        subtitle: "Cluster · Control Plane · Worker Node",
        mode: "doc",
      });
    } else if (lectureTopicId.includes("kr") || lectureTopicId.includes("kuberay")) {
      hall.setActiveLecturePreview({
        professorId: "ion",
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

  // Mount 3D ModularWorldScene ONLY when inside "district" view (saves 100% GPU on Home & WorldMap!)
  useEffect(() => {
    if (view !== "district" || !hostRef.current) return;
    const world = new ModularWorldScene(hostRef.current, {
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
  }, [view]);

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
  }, [view, activeDistrict, activeLayout]);

  const toggleOverlay = (next: OverlayMode) => {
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
  }, [coursePlan, resolvedObjective, completedDcStageIds]);

  // Sync Robotics Foundry bay statuses strictly to the active course plan & instance progress
  useEffect(() => {
    const activeTargetBayId =
      resolvedObjective.targetFacility === "robotics" ? resolvedObjective.bayId : undefined;
    const nextRob: DataCenterBaySpec[] = ROBOTICS_BAYS.map((bay) => {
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
  }, [resolvedObjective, completedDcStageIds]);

  const handleEnterDistrict = (district: DistrictOption) => {
    const plan = resolveCoursePlan(district);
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
    setLectureTopicId(topicId);
    setLectureTopicSeq((s) => s + 1);
    setLectureFocused(focusBoard);
    setLectureReturnView(view === "lecture" ? lectureReturnView : view);
    setOverlay("none");
    setView("lecture");
  };

  const handleCompleteLecture = (courseId: string) => {
    setCompletedLecturesByCourse((prev) => {
      const cur = prev[districtId] ?? [];
      if (cur.includes(courseId)) return prev;
      return { ...prev, [districtId]: [...cur, courseId] };
    });
  };

  const markNpcTalked = (npcId: string) => {
    setTalkedNpcsByCourse((prev) => {
      const cur = prev[districtId] ?? [];
      if (cur.includes(npcId)) return prev;
      return { ...prev, [districtId]: [...cur, npcId] };
    });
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
    markNpcTalked(npcId);
    const npcList = isRoboticsHall ? ROBOTICS_NPCS : DATACENTER_NPCS;
    const npc = npcList.find((n) => n.id === npcId);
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
        const profId = npc.id.includes("ion") ? "ion" : npc.id.includes("tedrake") ? "tedrake" : "kelsey";
        void loreVoice.speak(firstHint, profId);
      }
    } else {
      setMasterWalkState("idle");
      setArrivedMasterName(null);
      const missions = isRoboticsHall ? getRoboticsMissionsForBay(targetBayId) : getMissionsForBay(targetBayId);
      const cry = missions[0]?.juniorCry;
      if (cry) void loreVoice.speak(cry, "echo");
    }
  };

  // Global 3D Spacebar (IME-safe via e.code) to talk to nearby NPCs, enter facilities, or open bays!
  useEffect(() => {
    if (overlay !== "none") return;
    if (view === "lecture" && lectureFocused) return;
    if ((view === "datacenter" || view === "robotics") && selectedBayId) return;
    if (view !== "street" && view !== "lecture" && view !== "datacenter" && view !== "robotics") return;

    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || e.code !== "Space" || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
      e.preventDefault();
      if (document.activeElement instanceof HTMLElement && document.activeElement.tagName === "BUTTON") {
        document.activeElement.blur();
      }

      if (view === "street") {
        const recFacilityId: CampusFacilityId =
          resolvedObjective.targetFacility === "robotics"
            ? "robotics"
            : resolvedObjective.targetFacility === "datacenter"
              ? "datacenter"
              : "lecture";
        streetSceneRef.current?.walkToFacility(nearFacilityId ?? recFacilityId);
        return;
      }

      if (view === "lecture") {
        const nearProf = nearProfessorId
          ? LECTURE_PROFESSORS.find((p) => p.id === nearProfessorId) ?? null
          : null;
        if (nearProf && nearProf.defaultTopicId !== lectureTopicId) {
          setLectureTopicId(nearProf.defaultTopicId);
          setLectureTopicSeq((s) => s + 1);
        }
        setLectureFocused(true);
        return;
      }

      if (view === "datacenter") {
        if (nearbyTarget?.kind === "npc") {
          handleInteractWithFacilityNpc(nearbyTarget.id, false, nearbyTarget.bayId);
          return;
        }
        if (nearbyTarget?.kind === "bay") {
          setSelectedBayId(nearbyTarget.id);
          return;
        }
        const recBay =
          (districtId === "kuberay-campaign" ? dcBays.find((b) => b.id === "bay-e-kuberay") : null) ??
          dcBays.find((b) => b.status === "alert") ??
          dcBays.find((b) => b.status !== "cleared") ??
          dcBays[0];
        if (recBay) setSelectedBayId(recBay.id);
        return;
      }

      if (view === "robotics") {
        if (nearbyTarget?.kind === "npc") {
          handleInteractWithFacilityNpc(nearbyTarget.id, true, nearbyTarget.bayId);
          return;
        }
        if (nearbyTarget?.kind === "bay") {
          setSelectedBayId(nearbyTarget.id);
          return;
        }
        const recBay =
          robBays.find((b) => b.status === "alert") ??
          robBays.find((b) => b.status !== "cleared") ??
          robBays[0];
        if (recBay) setSelectedBayId(recBay.id);
      }
    };

    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [
    view,
    overlay,
    lectureFocused,
    selectedBayId,
    nearFacilityId,
    nearProfessorId,
    nearbyTarget,
    districtId,
    activeDistrict?.domain,
    lectureTopicId,
    dcBays,
    robBays,
  ]);

  const handleCompleteDcMission = (mission: DataCenterStageMission) => {
    const nextCompleted = completedDcStageIds.includes(mission.stageId)
      ? completedDcStageIds
      : [...completedDcStageIds, mission.stageId];
    setCompletedStagesByCourse((prev) => ({ ...prev, [districtId]: nextCompleted }));

    if (mission.decodesTerms.length > 0) {
      setDecodedTerms((prev) => Array.from(new Set([...prev, ...mission.decodesTerms])));
    }

    // Main-only bay completion (optional side quests never block bay completion!)
    const isRobBay = mission.bayId.startsWith("bay-r");
    if (isBayMainCleared(mission.bayId, nextCompleted)) {
      if (isRobBay) {
        robSceneRef.current?.updateBayStatus(mission.bayId, "cleared");
      } else {
        dcSceneRef.current?.updateBayStatus(mission.bayId, "cleared");
      }
    }

    const nextObj = resolveObjective(activeDistrict, view, {
      completedLectureIds,
      completedStageIds: nextCompleted,
      talkedNpcIds,
    });
    if (nextObj.allMainCleared) {
      setStageClearedByDistrict((prev) => ({ ...prev, [districtId]: true }));
    }

    void fetch("/api/cmd", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        cmd: "complete_stage",
        districtId,
        stageId: mission.stageId,
        buildingId: mission.bayId,
        scorePct: 100,
        usedCyberware: equippedCyberware,
      }),
    }).catch(() => {});
  };

  const handleChangeDistrictLayout = (id: string, nextLayout: LayoutPreset) => {
    setDistricts((prev) =>
      prev.map((d) => (d.id === id ? { ...d, defaultLayout: nextLayout } : d)),
    );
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
    if (syncChron) {
      const plan = await createChronPlanForDistrict(placed, deadline);
      setChronPlanByDistrict((prev) => ({ ...prev, [placed.id]: plan }));
      setMapBanner(
        `已建立「${placed.title}」並同步建立 L-Chron 學習時間軸（${
          plan.targetDeadline ? `建議目標日 ${plan.targetDeadline}` : "自訂節奏"
        }）。`,
      );
    } else {
      setMapBanner(`已建立「${placed.title}」，點選右側即可進入探索。`);
    }
    setCreateOpen(false);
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

    void fetch("/api/cmd", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        cmd: "complete_stage",
        districtId,
        stageId: dynamicBuildingStage?.stageId ?? blueprint?.buildings[0]?.stageId ?? `${districtId}-01`,
        buildingId: blueprint?.buildings[0]?.buildingId ?? "d01",
        scorePct: 100,
        usedCyberware: equippedCyberware,
      }),
    }).catch(() => {});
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

  const handleRateReviewCard = (cardId: string, term: string, rating: 1 | 2 | 3 | 4, _nextDays: number) => {
    setReviewedCardIds((prev) => (prev.includes(cardId) ? prev : [...prev, cardId]));
    void fetch("/api/cmd", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        cmd: "review_fsrs",
        districtId,
        termKey: `${districtId}|${term}`,
        rating,
      }),
    }).catch(() => {});
  };

  const handleUseSocraticLens = () => {
    if (socraticCount <= 0) return;
    setSocraticCount((c) => c - 1);
    const curStep = steps[Math.min(completedStepIdx, steps.length - 1)];
    setTerminalText(`【蘇格拉底透鏡追問】\n${curStep.socraticQuestion}`);
    setOverlay("console");
  };

  const handleChangeMarginNote = (text: string) => {
    setMarginNotes((prev) => {
      const next = { ...prev, [districtId]: text };
      try {
        window.localStorage.setItem("lore-course-margin-notes", JSON.stringify(next));
      } catch {
        // ignore quota error
      }
      return next;
    });
  };

  useEffect(() => {
    window.__MODULAR_WORLD__ = {
      setView: (v) => setView(v),
      openCreateCourse: (o) => setCreateOpen(o),
      requestDeleteDistrict: (id) => setDeleteTargetId(id),
      teleport: (gx, gz, yaw, dist, pitch) => {
        sceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        streetSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        dcSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        robSceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch);
        lectureSceneRef.current?.teleportForTest(gx, gz);
      },
      setLayout: (l) => handleChangeDistrictLayout(districtId, l),
      setDistrict: (id) => setDistrictId(id),
      setTheme: (d) => setDarkMode(d),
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
        reviewedCount: reviewedCardIds.length,
        tripleLockSolved: Boolean(tripleLockSolvedByDistrict[districtId]),
        hasChronPlan: Boolean(chronPlanByDistrict[districtId]),
        ownedCount: ownedItemIds.length,
        decodedCount: decodedTerms.length,
        equippedCyberware,
        equippedOutfitId,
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
    reviewedCardIds.length,
    tripleLockSolvedByDistrict,
    chronPlanByDistrict,
    ownedItemIds.length,
    decodedTerms.length,
    equippedCyberware,
    equippedOutfitId,
    selectedBayId,
    activeBayId,
    masterWalkState,
    arrivedMasterName,
    completedDcStageIds,
    lectureFocused,
    lectureTopicId,
  ]);

  if (view === "home") {
    return (
      <HomeView
        darkMode={darkMode}
        districts={districts}
        activeDistrict={activeDistrict}
        dueReviewCount={totalDueReviews}
        clearedDistrictCount={clearedDistrictCount}
        onEnterMap={() => setView("map")}
        onContinueDistrict={(id) => {
          const found = districts.find((d) => d.id === id);
          if (found) handleEnterDistrict(found);
          else setView("map");
        }}
        onOpenReview={() => {
          setView("street");
          setOverlay("review");
        }}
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
          districts={districts}
          selectedDistrictId={districtId}
          chronPlanByDistrict={chronPlanByDistrict}
          clearedByDistrict={stageClearedByDistrict}
          statusBanner={mapBanner}
          savedCamera={mapCamera}
          focusCoord={focusCoord}
          onCameraChange={setMapCamera}
          onClearFocusCoord={() => setFocusCoord(null)}
          onDismissBanner={() => setMapBanner(null)}
          onBackHome={() => setView("home")}
          onSelectDistrict={(id) => setDistrictId(id)}
          onEnterDistrict={handleEnterDistrict}
          onOpenCreate={(targetHex) => {
            setPendingTargetHex(targetHex ?? null);
            setCreateOpen(true);
          }}
          onRequestDelete={(d) => setDeleteTargetId(d.id)}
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

  if (view === "street") {
    const FACILITY_TITLES: Record<CampusFacilityId, string> = {
      datacenter: "超級運算機房",
      lecture: "數位講堂",
      robotics: "機器人全端工廠",
      homebase: "主角的家",
    };
    const recFacilityId: CampusFacilityId =
      resolvedObjective.targetFacility === "robotics"
        ? "robotics"
        : resolvedObjective.targetFacility === "datacenter"
          ? "datacenter"
          : "lecture";
    const targetFacilityId: CampusFacilityId = nearFacilityId ?? recFacilityId;
    const streetObjectiveTitle = resolvedObjective.allMainCleared
      ? `${coursePlan.title} · 主線已完成`
      : `下個目標：${resolvedObjective.stepLabel}`;
    const streetObjectiveSub = `前往${FACILITY_TITLES[targetFacilityId]} · WASD 移動`;

    return (
      <main className="modular-stage" aria-label="Lore 學院大道">
        <div className="modular-canvas-host" ref={streetHostRef} aria-label="Lore 學院大道 3D 場景" />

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
            <span className="hud-loc-primary">Lore 學院大道</span>
            {activeDistrict && (
              <>
                <span className="hud-sep">·</span>
                <span className="hud-loc-sub">{activeDistrict.title}</span>
              </>
            )}
          </header>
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
          <span className="hud-divider" aria-hidden="true" />
          <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>

        {overlay === "none" && (
          <aside className="hud-next-dock" aria-label="下一步引導">
            <div className="hud-next-copy">
              <strong className="hud-next-title">{streetObjectiveTitle}</strong>
              <span className="hud-next-sub">{streetObjectiveSub}</span>
            </div>
            <button
              type="button"
              className="hud-btn hud-btn-primary hud-next-cta"
              onClick={() => streetSceneRef.current?.walkToFacility(targetFacilityId)}
            >
              前往{FACILITY_TITLES[targetFacilityId]}（空白鍵）→
            </button>
          </aside>
        )}

        {overlay === "quest" && (
          <QuestPanel
            quests={quests}
            onClose={() => setOverlay("none")}
            onExecuteAction={handleQuestAction}
          />
        )}

        {overlay === "review" && activeDistrict && (
          <ReviewLorePanel
            districtId={activeDistrict.id}
            districtTitle="Lore 學院大道 · 綜合複習"
            stageTitles={DATACENTER_MISSIONS.map((m) => ({ stageId: m.stageId, title: m.title }))}
            reviewedCardIds={reviewedCardIds}
            tripleLockSolved={Boolean(tripleLockSolvedByDistrict[activeDistrict.id])}
            chronPlan={chronPlanByDistrict[activeDistrict.id] ?? null}
            paperExported={Boolean(paperExportedByDistrict[activeDistrict.id])}
            evoStatus={evoStatusByDistrict[activeDistrict.id] ?? "pending"}
            onRateCard={handleRateReviewCard}
            onSaveChronPlan={(plan) =>
              setChronPlanByDistrict((prev) => ({ ...prev, [activeDistrict.id]: plan }))
            }
            onExportPaperDone={() =>
              setPaperExportedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
            }
            onChangeEvoStatus={(status) =>
              setEvoStatusByDistrict((prev) => ({ ...prev, [activeDistrict.id]: status }))
            }
            onSolveTripleLock={() =>
              setTripleLockSolvedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
            }
            onClose={() => setOverlay("none")}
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
            onUseSocraticLens={handleUseSocraticLens}
            onAssignThoughtSlot={(idx, itemId) =>
              setThoughtSlots((prev) => prev.map((v, i) => (i === idx ? itemId : v)))
            }
            onSelectOutfit={(id) => {
              setEquippedOutfitId(id);
              streetSceneRef.current?.applyOutfitAccent(id);
            }}
            onClose={() => setOverlay("none")}
          />
        )}

        {overlay === "manual" && (
          <ManualPanel
            districtTitle="Lore 學院 · 實戰手冊"
            darkMode={darkMode}
            entries={manualEntries}
            decodedTermIds={decodedTerms}
            farBridges={farBridges}
            marginNote={marginNotes[districtId] ?? ""}
            onChangeMarginNote={handleChangeMarginNote}
            onClose={() => setOverlay("none")}
          />
        )}

        {overlay === "echo" && (
          <EchoCompanionModal
            primaryBuildingName={nearFacilityId ? FACILITY_TITLES[nearFacilityId] : "超級運算機房"}
            buildingTitle={null}
            dueReviewCount={totalDueReviews}
            talkedToMentor={masterWalkState === "arrived"}
            stageCleared={completedDcStageIds.length > 0}
            onWalkIntoBuilding={() => {
              setOverlay("none");
              streetSceneRef.current?.walkToFacility(nearFacilityId ?? "datacenter");
            }}
            onOpenReview={() => setOverlay("review")}
            onOpenDialogue={() => {
              setOverlay("none");
              streetSceneRef.current?.walkToFacility(nearFacilityId ?? "datacenter");
            }}
            onClose={() => setOverlay("none")}
          />
        )}
      </main>
    );
  }

  if (view === "lecture") {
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
                {nearProf && (
                  <>
                    <span className="hud-sep">·</span>
                    <span className="hud-loc-sub">
                      {nearProf.name}（{nearProf.role}）
                    </span>
                  </>
                )}
              </header>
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
              <span className="hud-divider" aria-hidden="true" />
              <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
                {darkMode ? "切換淺色" : "切換深色"}
              </button>
            </div>

            {overlay === "none" && (
              <aside className="hud-next-dock" aria-label="課堂引導">
                <div className="hud-next-copy">
                  <strong className="hud-next-title">
                    {nearProf
                      ? `靠近講者：${nearProf.name}`
                      : `目前課程：${
                          lectureTopicId.includes("k8s")
                            ? "Kelsey Hightower · K8s 控制平面"
                            : lectureTopicId.includes("kr") || lectureTopicId.includes("kuberay")
                              ? "Ion Stoica · KubeRay Operator"
                              : "Russ Tedrake · 機器人 PID 控制"
                        }`}
                  </strong>
                  <span className="hud-next-sub">點講台教授換題，或按空白鍵直接開始講課</span>
                </div>
                <button
                  type="button"
                  className="hud-btn hud-btn-primary hud-next-cta"
                  onClick={() => {
                    setOverlay("none");
                    if (nearProf && nearProf.defaultTopicId !== lectureTopicId) {
                      setLectureTopicId(nearProf.defaultTopicId);
                      setLectureTopicSeq((s) => s + 1);
                    }
                    setLectureFocused(true);
                  }}
                >
                  {nearProf ? `與 ${nearProf.name} 上課（空白鍵）` : "開始聽講（空白鍵）"}
                </button>
              </aside>
            )}

            {overlay === "quest" && (
              <QuestPanel
                quests={quests}
                onClose={() => setOverlay("none")}
                onExecuteAction={handleQuestAction}
              />
            )}

            {overlay === "review" && activeDistrict && (
              <ReviewLorePanel
                districtId={activeDistrict.id}
                districtTitle="數位講堂 · 綜合複習"
                stageTitles={DATACENTER_MISSIONS.map((m) => ({ stageId: m.stageId, title: m.title }))}
                reviewedCardIds={reviewedCardIds}
                tripleLockSolved={Boolean(tripleLockSolvedByDistrict[activeDistrict.id])}
                chronPlan={chronPlanByDistrict[activeDistrict.id] ?? null}
                paperExported={Boolean(paperExportedByDistrict[activeDistrict.id])}
                evoStatus={evoStatusByDistrict[activeDistrict.id] ?? "pending"}
                onRateCard={handleRateReviewCard}
                onSaveChronPlan={(plan) =>
                  setChronPlanByDistrict((prev) => ({ ...prev, [activeDistrict.id]: plan }))
                }
                onExportPaperDone={() =>
                  setPaperExportedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
                }
                onChangeEvoStatus={(status) =>
                  setEvoStatusByDistrict((prev) => ({ ...prev, [activeDistrict.id]: status }))
                }
                onSolveTripleLock={() =>
                  setTripleLockSolvedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
                }
                onClose={() => setOverlay("none")}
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
                onUseSocraticLens={handleUseSocraticLens}
                onAssignThoughtSlot={(idx, itemId) =>
                  setThoughtSlots((prev) => prev.map((v, i) => (i === idx ? itemId : v)))
                }
                onSelectOutfit={(id) => {
                  setEquippedOutfitId(id);
                  lectureSceneRef.current?.applyOutfitAccent(id);
                }}
                onClose={() => setOverlay("none")}
              />
            )}

            {overlay === "manual" && (
              <ManualPanel
                districtTitle="數位講堂 · 實戰手冊"
                darkMode={darkMode}
                entries={manualEntries}
                decodedTermIds={decodedTerms}
                farBridges={farBridges}
                marginNote={marginNotes[districtId] ?? ""}
                onChangeMarginNote={handleChangeMarginNote}
                onClose={() => setOverlay("none")}
              />
            )}

            {overlay === "echo" && (
              <EchoCompanionModal
                primaryBuildingName="數位講堂 · 雙黑板講台"
                buildingTitle={nearProf ? `數位講堂 · ${nearProf.name}` : "數位講堂"}
                dueReviewCount={totalDueReviews}
                talkedToMentor={talkedToMentor}
                stageCleared={completedDcStageIds.length > 0}
                onWalkIntoBuilding={() => {
                  setOverlay("none");
                  lectureSceneRef.current?.walkToPodium("kelsey");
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
            initialTopicId={lectureTopicId}
            topicRequest={{ topicId: lectureTopicId, seq: lectureTopicSeq }}
            visible={lectureFocused}
            darkMode={darkMode}
            onToggleTheme={() => setDarkMode((v) => !v)}
            returnLabel={
              lectureReturnView === "street"
                ? "回到數位講堂"
                : lectureReturnView === "homebase"
                  ? "返回主角的家"
                  : lectureReturnView === "robotics"
                    ? "返回機器人工廠"
                    : "返回機櫃繼續實戰"
            }
            secondaryBackLabel={lectureReturnView === "street" ? "離開至學院大道" : "進入 3D 教室"}
            onSecondaryBack={() => {
              if (lectureReturnView === "street") {
                setLectureFocused(false);
                exitToStreetFrom("lecture");
              } else {
                setLectureReturnView("street");
                setLectureFocused(false);
              }
            }}
            onActiveLectureChange={(meta) => {
              setLectureTopicId(meta.topicId);
              lectureSceneRef.current?.setActiveLecturePreview(meta);
            }}
            onCompleteCourse={handleCompleteLecture}
            onReturnToBay={() => {
              if (lectureReturnView === "street") {
                setLectureFocused(false);
              } else {
                setLectureFocused(false);
                setView(
                  lectureReturnView === "homebase"
                    ? "homebase"
                    : lectureReturnView === "robotics"
                      ? "robotics"
                      : "datacenter",
                );
              }
            }}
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
        completedStageCount={completedDcStageIds.length}
        totalStageCount={DATACENTER_MISSIONS.length + ROBOTICS_MISSIONS.length}
        dueReviewCount={totalDueReviews}
        onSelectOutfit={(id) => setEquippedOutfitId(id)}
        onOpenReview={() => {
          setView("datacenter");
          setOverlay("review");
        }}
        onOpenManual={() => {
          setView("datacenter");
          setOverlay("manual");
        }}
        onOpenInventory={() => {
          setView("datacenter");
          setOverlay("inventory");
        }}
        onGoDataCenter={() => setView("datacenter")}
        onGoRobotics={() => {
          setSelectedBayId(null);
          setMasterWalkState("idle");
          setArrivedMasterName(null);
          setView("robotics");
        }}
        onGoLecture={() => handleOpenLecture(lectureTopicId, false)}
        onGoStreet={() => exitToStreetFrom("homebase")}
        onGoMap={() => setView("map")}
        onToggleTheme={() => setDarkMode((v) => !v)}
      />
    );
  }

  if (view === "robotics") {
    const selectedBay = selectedBayId ? robBays.find((b) => b.id === selectedBayId) ?? null : null;
    const activeBayObj = activeBayId ? robBays.find((b) => b.id === activeBayId) ?? null : null;
    const recRobBay =
      robBays.find((b) => b.status === "alert") ??
      robBays.find((b) => b.status !== "cleared") ??
      robBays[0];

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
            {activeBayObj && (
              <>
                <span className="hud-sep">·</span>
                <span className="hud-loc-sub">
                  {activeBayObj.code} · {activeBayObj.title}
                </span>
              </>
            )}
          </header>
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
          <span className="hud-divider" aria-hidden="true" />
          <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>

        {!selectedBay && overlay === "none" && recRobBay && (
          <aside className="hud-next-dock" aria-label="工位任務起點">
            <div className="hud-next-copy">
              <strong className="hud-next-title">
                {nearbyTarget?.kind === "npc"
                  ? `靠近角色：${nearbyTarget.label}`
                  : nearbyTarget?.kind === "bay"
                    ? `靠近工位：${nearbyTarget.label}`
                    : `建議起點：${recRobBay.code} · ${recRobBay.title}`}
              </strong>
              <span className="hud-next-sub">
                {nearbyTarget?.kind === "npc"
                  ? "按空白鍵直接與角色對話並展開排查 · WASD 移動"
                  : "靠近 NPC 或工位按空白鍵互動 · WASD 移動"}
              </span>
            </div>
            <button
              type="button"
              className="hud-btn hud-btn-primary hud-next-cta"
              onClick={() => {
                if (nearbyTarget?.kind === "npc") {
                  handleInteractWithFacilityNpc(nearbyTarget.id, true, nearbyTarget.bayId);
                } else if (nearbyTarget?.kind === "bay") {
                  setSelectedBayId(nearbyTarget.id);
                } else {
                  setSelectedBayId(recRobBay.id);
                }
              }}
            >
              {nearbyTarget?.kind === "npc"
                ? "對話（空白鍵）→"
                : nearbyTarget?.kind === "bay"
                  ? "檢查工位（空白鍵）→"
                  : `進入 ${recRobBay.code}（空白鍵）→`}
            </button>
          </aside>
        )}

        {selectedBay && overlay === "none" && (
          <BayMissionDrawer
            bay={selectedBay}
            missions={getRoboticsMissionsForBay(selectedBay.id)}
            npcs={ROBOTICS_NPCS}
            completedStageIds={completedDcStageIds}
            activeMissionId={selectedMissionId}
            masterWalkState={masterWalkState}
            arrivedMasterName={arrivedMasterName}
            stepProgressByStage={bayStepProgressByStage}
            terminalLogByStage={bayTerminalLogByStage}
            onUpdateStageProgress={(stageId, nextStepCount, log) => {
              setBayStepProgressByStage((p) => ({ ...p, [stageId]: nextStepCount }));
              setBayTerminalLogByStage((p) => ({ ...p, [stageId]: log }));
            }}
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

        {overlay === "quest" && (
          <QuestPanel
            quests={quests}
            onClose={() => setOverlay("none")}
            onExecuteAction={handleQuestAction}
          />
        )}

        {overlay === "review" && activeDistrict && (
          <ReviewLorePanel
            districtId="robotics-control"
            districtTitle="機器人全端工廠 · 控制與力學"
            stageTitles={ROBOTICS_MISSIONS.map((m) => ({ stageId: m.stageId, title: m.title }))}
            reviewedCardIds={reviewedCardIds}
            tripleLockSolved={Boolean(tripleLockSolvedByDistrict["robotics-control"])}
            chronPlan={chronPlanByDistrict["robotics-control"] ?? null}
            paperExported={Boolean(paperExportedByDistrict["robotics-control"])}
            evoStatus={evoStatusByDistrict["robotics-control"] ?? "pending"}
            onRateCard={handleRateReviewCard}
            onSaveChronPlan={(plan) =>
              setChronPlanByDistrict((prev) => ({ ...prev, "robotics-control": plan }))
            }
            onExportPaperDone={() =>
              setPaperExportedByDistrict((prev) => ({ ...prev, "robotics-control": true }))
            }
            onChangeEvoStatus={(status) =>
              setEvoStatusByDistrict((prev) => ({ ...prev, "robotics-control": status }))
            }
            onSolveTripleLock={() =>
              setTripleLockSolvedByDistrict((prev) => ({ ...prev, "robotics-control": true }))
            }
            onClose={() => setOverlay("none")}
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
            onUseSocraticLens={handleUseSocraticLens}
            onAssignThoughtSlot={(idx, itemId) =>
              setThoughtSlots((prev) => prev.map((v, i) => (i === idx ? itemId : v)))
            }
            onSelectOutfit={(id) => {
              setEquippedOutfitId(id);
              const found = PROFESSION_OUTFITS.find((o) => o.id === id);
              if (found) robSceneRef.current?.applyOutfitAccent(found.id, found.accentHex);
            }}
            onClose={() => setOverlay("none")}
          />
        )}

        {overlay === "manual" && (
          <ManualPanel
            districtTitle="機器人全端工廠 · 實戰手冊"
            darkMode={darkMode}
            entries={DISTRICT_MANUAL_ENTRIES["robotics-control"] ?? manualEntries}
            decodedTermIds={decodedTerms}
            farBridges={DISTRICT_FAR_BRIDGES["robotics-control"] ?? farBridges}
            marginNote={marginNotes["robotics-control"] ?? ""}
            onChangeMarginNote={handleChangeMarginNote}
            onClose={() => setOverlay("none")}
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
    const recDcBay =
      (districtId === "kuberay-campaign" ? dcBays.find((b) => b.id === "bay-e-kuberay") : null) ??
      dcBays.find((b) => b.status === "alert") ??
      dcBays.find((b) => b.status !== "cleared") ??
      dcBays[0];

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
            {activeBayObj && (
              <>
                <span className="hud-sep">·</span>
                <span className="hud-loc-sub">
                  {activeBayObj.code} · {activeBayObj.title}
                </span>
              </>
            )}
          </header>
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
          <span className="hud-divider" aria-hidden="true" />
          <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>

        {!selectedBay && overlay === "none" && recDcBay && (
          <aside className="hud-next-dock" aria-label="機櫃任務起點">
            <div className="hud-next-copy">
              <strong className="hud-next-title">
                {nearbyTarget?.kind === "npc"
                  ? `靠近角色：${nearbyTarget.label}`
                  : nearbyTarget?.kind === "bay"
                    ? `靠近機櫃：${nearbyTarget.label}`
                    : `建議起點：${recDcBay.code} · ${recDcBay.title}`}
              </strong>
              <span className="hud-next-sub">
                {nearbyTarget?.kind === "npc"
                  ? "按空白鍵直接與角色對話並展開排查 · WASD 移動"
                  : "靠近 NPC 或機櫃按空白鍵互動 · WASD 移動"}
              </span>
            </div>
            <button
              type="button"
              className="hud-btn hud-btn-primary hud-next-cta"
              onClick={() => {
                if (nearbyTarget?.kind === "npc") {
                  handleInteractWithFacilityNpc(nearbyTarget.id, false, nearbyTarget.bayId);
                } else if (nearbyTarget?.kind === "bay") {
                  setSelectedBayId(nearbyTarget.id);
                } else {
                  setSelectedBayId(recDcBay.id);
                }
              }}
            >
              {nearbyTarget?.kind === "npc"
                ? "對話（空白鍵）→"
                : nearbyTarget?.kind === "bay"
                  ? "檢查機櫃（空白鍵）→"
                  : `檢查 ${recDcBay.code}（空白鍵）→`}
            </button>
          </aside>
        )}

        {/* Right-Docked Bay Incident & Hands-On Cluster Terminal Drawer */}
        {selectedBay && overlay === "none" && (
          <BayMissionDrawer
            bay={selectedBay}
            completedStageIds={completedDcStageIds}
            activeMissionId={selectedMissionId}
            masterWalkState={masterWalkState}
            arrivedMasterName={arrivedMasterName}
            stepProgressByStage={bayStepProgressByStage}
            terminalLogByStage={bayTerminalLogByStage}
            onUpdateStageProgress={(stageId, nextStepCount, log) => {
              setBayStepProgressByStage((p) => ({ ...p, [stageId]: nextStepCount }));
              setBayTerminalLogByStage((p) => ({ ...p, [stageId]: log }));
            }}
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

        {/* Shared RPG Drawers inside Data Center */}
        {overlay === "quest" && (
          <QuestPanel
            quests={quests}
            onClose={() => setOverlay("none")}
            onExecuteAction={handleQuestAction}
          />
        )}

        {overlay === "review" && activeDistrict && (
          <ReviewLorePanel
            districtId={activeDistrict.id}
            districtTitle="超級運算機房 · K8s 與 KubeRay"
            stageTitles={DATACENTER_MISSIONS.map((m) => ({ stageId: m.stageId, title: m.title }))}
            reviewedCardIds={reviewedCardIds}
            tripleLockSolved={Boolean(tripleLockSolvedByDistrict[activeDistrict.id])}
            chronPlan={chronPlanByDistrict[activeDistrict.id] ?? null}
            paperExported={Boolean(paperExportedByDistrict[activeDistrict.id])}
            evoStatus={evoStatusByDistrict[activeDistrict.id] ?? "pending"}
            onRateCard={handleRateReviewCard}
            onSaveChronPlan={(plan) =>
              setChronPlanByDistrict((prev) => ({ ...prev, [activeDistrict.id]: plan }))
            }
            onExportPaperDone={() =>
              setPaperExportedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
            }
            onChangeEvoStatus={(status) =>
              setEvoStatusByDistrict((prev) => ({ ...prev, [activeDistrict.id]: status }))
            }
            onSolveTripleLock={() =>
              setTripleLockSolvedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
            }
            onClose={() => setOverlay("none")}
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
            onUseSocraticLens={handleUseSocraticLens}
            onAssignThoughtSlot={(idx, itemId) =>
              setThoughtSlots((prev) => prev.map((v, i) => (i === idx ? itemId : v)))
            }
            onSelectOutfit={(id) => {
              setEquippedOutfitId(id);
              dcSceneRef.current?.applyOutfitAccent(id);
            }}
            onClose={() => setOverlay("none")}
          />
        )}

        {overlay === "manual" && (
          <ManualPanel
            districtTitle="超級運算機房 · 實戰手冊"
            darkMode={darkMode}
            entries={manualEntries}
            decodedTermIds={decodedTerms}
            farBridges={farBridges}
            marginNote={marginNotes[districtId] ?? ""}
            onChangeMarginNote={handleChangeMarginNote}
            onClose={() => setOverlay("none")}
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
        <span className="hud-divider" aria-hidden="true" />
        <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setDarkMode((v) => !v)}>
          {darkMode ? "切換淺色" : "切換深色"}
        </button>
      </div>

      {/* Quest Log Drawer */}
      {overlay === "quest" && (
        <QuestPanel
          quests={quests}
          onClose={() => setOverlay("none")}
          onExecuteAction={handleQuestAction}
        />
      )}

      {/* Review, LEAM Heatmap, Lore Bridge & Rumor Triple-Lock */}
      {overlay === "review" && activeDistrict && (
        <ReviewLorePanel
          districtId={activeDistrict.id}
          districtTitle={blueprint?.title ?? activeDistrict.title}
          stageTitles={activeDistrict.buildings.map((b) => ({ stageId: b.stageId, title: b.title }))}
          reviewedCardIds={reviewedCardIds}
          tripleLockSolved={Boolean(tripleLockSolvedByDistrict[activeDistrict.id])}
          chronPlan={chronPlanByDistrict[activeDistrict.id] ?? null}
          paperExported={Boolean(paperExportedByDistrict[activeDistrict.id])}
          evoStatus={evoStatusByDistrict[activeDistrict.id] ?? "pending"}
          onRateCard={handleRateReviewCard}
          onSaveChronPlan={(plan) =>
            setChronPlanByDistrict((prev) => ({ ...prev, [activeDistrict.id]: plan }))
          }
          onExportPaperDone={() =>
            setPaperExportedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
          }
          onChangeEvoStatus={(status) =>
            setEvoStatusByDistrict((prev) => ({ ...prev, [activeDistrict.id]: status }))
          }
          onSolveTripleLock={() =>
            setTripleLockSolvedByDistrict((prev) => ({ ...prev, [activeDistrict.id]: true }))
          }
          onClose={() => setOverlay("none")}
        />
      )}

      {/* Full 4-Category Inventory + Thought Cabinet + Pack F Profession Outfits */}
      {overlay === "inventory" && (
        <InventoryPanel
          ownedItemIds={ownedItemIds}
          equippedCyberware={equippedCyberware}
          thoughtSlots={thoughtSlots}
          internalizeProgress={internalizeProgress}
          equippedOutfitId={equippedOutfitId}
          socraticCount={socraticCount}
          onToggleCyberware={() => setEquippedCyberware((v) => !v)}
          onUseSocraticLens={handleUseSocraticLens}
          onAssignThoughtSlot={(idx, itemId) =>
            setThoughtSlots((prev) => prev.map((v, i) => (i === idx ? itemId : v)))
          }
          onSelectOutfit={(id) => {
            setEquippedOutfitId(id);
            const found = PROFESSION_OUTFITS.find((o) => o.id === id);
            if (found) sceneRef.current?.applyOutfitAccent(found.id, found.accentHex);
          }}
          onClose={() => setOverlay("none")}
        />
      )}

      {/* Tunic-Style Progressive Decoded Field Manual */}
      {overlay === "manual" && (
        <ManualPanel
          districtTitle={blueprint?.title ?? activeDistrict?.title ?? "容器調度特區"}
          darkMode={darkMode}
          entries={manualEntries}
          decodedTermIds={decodedTerms}
          farBridges={farBridges}
          marginNote={marginNotes[districtId] ?? ""}
          onChangeMarginNote={handleChangeMarginNote}
          onClose={() => setOverlay("none")}
        />
      )}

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
