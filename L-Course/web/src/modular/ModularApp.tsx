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
import { ModularWorldScene } from "./ModularWorldScene";
import { ReviewLorePanel, type ChronPlanResult, type EvoStatus } from "./ReviewLorePanel";
import { InventoryPanel, ManualPanel, NpcDialogueModal, QuestPanel } from "./RpgPanels";
import {
  DISTRICT_DIALOGUES,
  DISTRICT_FAR_BRIDGES,
  DISTRICT_MANUAL_ENTRIES,
  ITEM_CATALOG,
  PROFESSION_OUTFITS,
  buildDistrictQuests,
  type NpcOption,
} from "./rpgData";
import { BUILDING_STAGES, DISTRICT_REVIEW_CARDS, type TacticalStepDef } from "./stageCatalog";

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

type AppView = "home" | "map" | "district";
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
  const sceneRef = useRef<ModularWorldScene | null>(null);
  const districtIdRef = useRef("k8s-campaign");

  const [view, setView] = useState<AppView>("home");
  const [districts, setDistricts] = useState<DistrictOption[]>(loadInitialDistricts);
  const [districtId, setDistrictId] = useState<string>(() => loadInitialDistricts()[0]?.id ?? "k8s-campaign");
  const [darkMode, setDarkMode] = useState(true);
  const [timePhase, setTimePhase] = useState<TimePhase>("night");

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
  const manualEntries = DISTRICT_MANUAL_ENTRIES[districtId] ?? DISTRICT_MANUAL_ENTRIES["k8s-campaign"];
  const farBridges = DISTRICT_FAR_BRIDGES[districtId] ?? DISTRICT_FAR_BRIDGES["k8s-campaign"];
  const quests = buildDistrictQuests(districtId, talkedToMentor, inspectedRoles.length, stageCleared);
  const primaryBuildingName = blueprint?.buildings[0]?.title ?? activeDistrict?.buildings[0]?.title ?? "首棟建築";

  const totalDueReviews = useMemo(() => {
    const cards = DISTRICT_REVIEW_CARDS[districtId] ?? DISTRICT_REVIEW_CARDS["k8s-campaign"];
    return cards.filter((c) => !reviewedCardIds.includes(c.id)).length;
  }, [districtId, reviewedCardIds]);

  const clearedDistrictCount = useMemo(
    () => districts.filter((d) => stageClearedByDistrict[d.id]).length,
    [districts, stageClearedByDistrict],
  );

  // Sync dark/light theme across Home, Map, and 3D scene
  useEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = darkMode ? "ice" : "blueberry";
    root.dataset.mode = darkMode ? "dark" : "light";
    sceneRef.current?.applyTheme(darkMode);
    setTimePhase(darkMode ? "night" : "afternoon");
  }, [darkMode]);

  useEffect(() => {
    const blocksInput = overlay !== "none";
    const heavyOverlay =
      overlay === "inventory" || overlay === "manual" || overlay === "review" || overlay === "console";
    sceneRef.current?.setInputEnabled(!blocksInput);
    sceneRef.current?.setOverlayPaused(heavyOverlay);
    sceneRef.current?.setOverlaysOpen(blocksInput);
  }, [overlay]);

  useEffect(() => {
    const outfit = PROFESSION_OUTFITS.find((o) => o.id === equippedOutfitId);
    if (outfit) {
      sceneRef.current?.applyOutfitAccent(outfit.id, outfit.accentHex);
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
    setOverlay((cur) => (cur === next ? "none" : next));
  };

  const grantItem = (itemId: string) => {
    setOwnedItemIds((prev) => (prev.includes(itemId) ? prev : [...prev, itemId]));
  };

  const handleEnterDistrict = (district: DistrictOption) => {
    setDistrictId(district.id);
    setOverlay("none");
    setSelectedFixture(null);
    setBuildingTitle(null);
    setView("district");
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
      teleport: (gx, gz, yaw, dist, pitch) => sceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch),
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
      },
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
        validation: blueprint?.validation,
        world: sceneRef.current?.getDebugState(),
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
          isIndoors={Boolean(buildingTitle)}
          talkedToMentor={talkedToMentor}
          stageCleared={stageCleared}
          primaryBuildingName={primaryBuildingName}
          onClose={() => setOverlay("none")}
          onWalkIntoBuilding={() => {
            setOverlay("none");
            sceneRef.current?.walkToBuilding(0);
          }}
          onStartDialogue={() => setOverlay("dialogue")}
          onOpenConsole={() => setOverlay("console")}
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
