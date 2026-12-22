/**
 * Single Source of Truth: CoursePlan + ObjectiveResolver (L-Course P0)
 *
 * Guarantees that QuestPanel, Proximity HUD, Street Entrances, 3D Objective Beacons,
 * and Ground Guidance Pulses ALL point to the exact same next step across EVERY
 * course instance — with zero cross-course contamination and zero legacy fallback.
 */

import type { DistrictOption } from "./blueprintData";
import { LAB } from "./frontier";
import type { FacilityTemplateId } from "./facilityRegistry";
import { DATACENTER_MISSIONS } from "./k8sMasteryData";
import { ROBOTICS_MISSIONS } from "./roboticsMasteryData";
import type { QuestDef, QuestStepAction } from "./rpgData";

export type ActiveSceneView =
  | "home"
  | "map"
  | "street"
  | "datacenter"
  | "robotics"
  | "lecture"
  | "homebase"
  | "template"
  | "district";

export type TemplateRoomKind =
  | "observation-lab"
  | "immersion-street"
  | "seminar-salon"
  | "generic-seminar";

export interface CourseStationSpec {
  id: string;
  code: string;
  title: string;
  stageId: string;
  npcName: string;
  npcRole: string;
  prompt: string;
  lectureTopicId: string;
}

export interface CoursePlan {
  courseInstanceId: string;
  templateKey: string;
  title: string;
  accentHex: string;
  primaryFacility: "datacenter" | "robotics" | "template";
  templateKind?: TemplateRoomKind;
  templateFacilityTitle?: string;
  defaultLectureTopicId: string;
  defaultProfessorId: string;
  defaultProfessorName: string;
  /** Which DataCenter bay IDs belong to this course (prevents Bay A flashing red for KubeRay/LLM!) */
  relevantDataCenterBayIds: string[];
  /** Custom stations when rendered in the shared TemplateFacilityScene */
  templateStations: CourseStationSpec[];
  /** Ordered main-line progression steps */
  mainSteps: Array<{
    id: string;
    label: string;
    facility: "lecture" | "datacenter" | "robotics" | "template";
    lectureTopicId?: string;
    professorId?: string;
    bayId?: string;
    npcId?: string;
    npcName?: string;
    stageIds?: string[];
    action: QuestStepAction;
  }>;
}

export interface ResolvedInViewTarget {
  kind: "npc" | "bay" | "portal" | "facility-entrance" | "professor" | "station";
  id: string;
  bayId?: string;
  label: string;
  actionLabel: string;
}

export interface ResolvedObjective {
  courseInstanceId: string;
  courseTitle: string;
  stepId: string;
  stepLabel: string;
  targetFacility: "lecture" | "datacenter" | "robotics" | "template";
  templateKind?: TemplateRoomKind;
  inViewTarget: ResolvedInViewTarget | null;
  lectureTopicId?: string;
  bayId?: string;
  npcId?: string;
  allMainCleared: boolean;
  completedCount: number;
  totalCount: number;
  action?: QuestStepAction;
}

export interface ObjectiveProgressState {
  completedLectureIds: string[];
  completedStageIds: string[];
  talkedNpcIds: string[];
  /** The next lit frontier station of this street: where to go once the main line is done. */
  frontier?: { id: string; title: string } | null;
}

function classifyTemplateKey(district: DistrictOption): string {
  const id = district.id.toLowerCase();
  // Explicit room choices on user-created courses take precedence over title keywords.
  if (id.startsWith("course-") && district.manifest?.templateKind) return "custom";
  const text = `${district.id} ${district.title} ${district.topicSummary}`.toLowerCase();
  if (id.startsWith("k8s-campaign")) return "k8s-campaign";
  if (id.startsWith("kuberay-campaign")) return "kuberay-campaign";
  if (id.startsWith("robotics-control") || district.domain === "robotics") return "robotics-control";
  if (id.startsWith("ai-cluster") || text.includes("gpu 拓撲") || text.includes("nvlink")) return "ai-cluster-infra";
  if (id.startsWith("llm-architecture") || text.includes("語言模型") || text.includes("transformer")) return "llm-architecture";
  if (id.startsWith("child-development") || text.includes("兒童發展")) return "child-development";
  if (id.startsWith("japanese-immersion") || text.includes("日語") || text.includes("日文")) return "japanese-immersion";
  if (id.startsWith("psychology-core") || text.includes("心理學")) return "psychology-core";
  if (id.startsWith("posthuman-philosophy") || text.includes("哲學") || text.includes("存在主義")) return "posthuman-philosophy";
  return "custom";
}

const HALL_STATIONS = 4;

/** One station per stage of the course. */
function makeStations(district: DistrictOption, npcName: string, npcRole: string, lectureTopicId: string): CourseStationSpec[] {
  return district.buildings.map((b, idx) => ({
    id: `station-${idx + 1}`,
    code: String(idx + 1).padStart(2, "0"),
    title: b.title,
    stageId: b.stageId,
    npcName,
    npcRole,
    prompt: b.topic || b.title,
    lectureTopicId,
  }));
}

/** Resolve any DistrictOption (built-in, cloned, or user-created) into a unified Campus CoursePlan. */
/** Only what the packs on this computer really have. */
export function resolveCoursePlan(district: DistrictOption | null, completedStageIds: string[] = []): CoursePlan {
  const plan = planOf(district, completedStageIds);
  const missing = (id: string) => /^(k8s|side-docker|ray)-/.test(id) && !DATACENTER_MISSIONS.some((m) => m.stageId === id);
  return {
    ...plan,
    relevantDataCenterBayIds: plan.relevantDataCenterBayIds.filter((bay) => DATACENTER_MISSIONS.some((m) => m.bayId === bay)),
    mainSteps: plan.mainSteps.filter((s) => !s.stageIds?.length || !s.stageIds.every(missing)),
  };
}

function planOf(district: DistrictOption | null, completedStageIds: string[]): CoursePlan {
  if (!district) {
    return planOf({
      id: "k8s-campaign",
      title: "Kubernetes 容器調度",
      shortTitle: "Kubernetes",
      topicSummary: "控制平面 · YAML · Pod · 自癒 · Service · DNS",
      domain: "systems",
      defaultLayout: "linear-avenue",
      accent: "#38BDF8",
      buildings: [],
    }, completedStageIds);
  }

  if (district.id === LAB) {
    return {
      courseInstanceId: LAB, templateKey: LAB, title: district.title, accentHex: district.accent,
      primaryFacility: "datacenter", defaultLectureTopicId: "doc-k8s-01", defaultProfessorId: "gradient", defaultProfessorName: "駐館教授",
      relevantDataCenterBayIds: [], templateStations: [], mainSteps: [],
    };
  }

  const key = classifyTemplateKey(district);

  if (key === "k8s-campaign") {
    return {
      courseInstanceId: district.id,
      templateKey: key,
      title: district.title,
      accentHex: district.accent || "#38BDF8",
      primaryFacility: "datacenter",
      defaultLectureTopicId: "doc-k8s-01",
      defaultProfessorId: "tower",
      defaultProfessorName: "塔台教授",
      relevantDataCenterBayIds: ["bay-a-control", "bay-b-pods", "bay-c-deploy", "bay-d-network"],
      templateStations: [],
      mainSteps: [
        {
          id: "k-lec",
          label: "數位講堂 · 向塔台教授精讀控制平面架構",
          facility: "lecture",
          lectureTopicId: "doc-k8s-01",
          professorId: "tower",
          action: { kind: "lecture", targetId: "doc-k8s-01", ctaLabel: "前往數位講堂聽課" },
        },
        {
          id: "k-a",
          label: "A 區 · 排查控制平面叢集（01–03 關）",
          facility: "datacenter",
          bayId: "bay-a-control",
          npcId: "junior-an",
          npcName: "小安 · 菜鳥工程師",
          stageIds: ["k8s-01-why-k8s-architecture", "k8s-02-yaml-declarative-apply", "k8s-03-kubectl-debug-triangle"],
          action: { kind: "datacenter-bay", targetId: "bay-a-control", ctaLabel: "前往 A 區機櫃" },
        },
        {
          id: "k-b",
          label: "B 區 · 診斷 Pod 隔離與 OOMKilled",
          facility: "datacenter",
          bayId: "bay-b-pods",
          npcId: "master-capsule",
          npcName: "艙位教授",
          stageIds: ["k8s-04-pod-anatomy", "k8s-05-pod-resources-oom"],
          action: { kind: "datacenter-bay", targetId: "bay-b-pods", ctaLabel: "前往 B 區機櫃" },
        },
        {
          id: "k-c",
          label: "C 區 · 演練自癒擴縮與滾動升級",
          facility: "datacenter",
          bayId: "bay-c-deploy",
          npcId: "master-capsule",
          npcName: "艙位教授",
          stageIds: ["k8s-07-replicaset-healing-scale", "k8s-08-deployment-rolling-update"],
          action: { kind: "datacenter-bay", targetId: "bay-c-deploy", ctaLabel: "前往 C 區機櫃" },
        },
        {
          id: "k-d",
          label: "D 區 · 打通 Service 與 CoreDNS 路由",
          facility: "datacenter",
          bayId: "bay-d-network",
          npcId: "senior-kai",
          npcName: "阿凱 · 資深維運工程師",
          stageIds: ["k8s-10-service-clusterip-endpoints", "k8s-12-coredns-microservices"],
          action: { kind: "datacenter-bay", targetId: "bay-d-network", ctaLabel: "前往 D 區機櫃" },
        },
      ],
    };
  }

  if (key === "kuberay-campaign") {
    return {
      courseInstanceId: district.id,
      templateKey: key,
      title: district.title,
      accentHex: district.accent || "#A3FF12",
      primaryFacility: "datacenter",
      defaultLectureTopicId: "doc-kr-01",
      defaultProfessorId: "flux",
      defaultProfessorName: "流光教授",
      relevantDataCenterBayIds: ["bay-e-kuberay"],
      templateStations: [],
      mainSteps: [
        {
          id: "kr-lec",
          label: "數位講堂 · 向流光教授精讀 CRD 與 Operator 控制迴圈",
          facility: "lecture",
          lectureTopicId: "doc-kr-01",
          professorId: "flux",
          action: { kind: "lecture", targetId: "doc-kr-01", ctaLabel: "前往數位講堂聽課" },
        },
        {
          id: "kr-e",
          label: "E 區 · 排查 RayCluster 五大標準埠與 GPU 節點",
          facility: "datacenter",
          bayId: "bay-e-kuberay",
          npcId: "master-flux",
          npcName: "流光教授",
          stageIds: ["ray-01-operator-cluster"],
          action: { kind: "datacenter-bay", targetId: "bay-e-kuberay", ctaLabel: "前往 E 區算力區" },
        },
      ],
    };
  }

  if (key === "robotics-control") {
    return {
      courseInstanceId: district.id,
      templateKey: key,
      title: district.title,
      accentHex: district.accent || "#F59E0B",
      primaryFacility: "robotics",
      defaultLectureTopicId: "math-robotics-pid",
      defaultProfessorId: "orbit",
      defaultProfessorName: "軌跡教授",
      relevantDataCenterBayIds: ["bay-e-kuberay"],
      templateStations: [],
      mainSteps: [
        {
          id: "r-lec",
          label: "數位講堂 · 向軌跡教授學習關節 PID 與微分阻尼",
          facility: "lecture",
          lectureTopicId: "math-robotics-pid",
          professorId: "orbit",
          action: { kind: "lecture", targetId: "math-robotics-pid", ctaLabel: "前往數位講堂上課" },
        },
        {
          id: "r-b1",
          label: "1 號工位 · 調校大腦中控與 JAX 平行強化學習",
          facility: "robotics",
          bayId: "bay-r1-brain",
          npcId: "rob-intern-lin",
          npcName: "林澄 · 機構實習生",
          stageIds: ["rob-01-brain-rl-jax", "rob-02-brain-fuzzy-pid"],
          action: { kind: "robotics-bay", targetId: "bay-r1-brain", ctaLabel: "前往 1 號工位" },
        },
        {
          id: "r-b2",
          label: "2 號工位 · 排查心臟馬達焦耳熱與能量預算",
          facility: "robotics",
          bayId: "bay-r2-heart",
          npcId: "rob-master-orbit",
          npcName: "軌跡教授",
          stageIds: ["rob-03-heart-motor-energy"],
          action: { kind: "robotics-bay", targetId: "bay-r2-heart", ctaLabel: "前往 2 號工位" },
        },
        {
          id: "r-b3",
          label: "3 號工位 · 校準行星減速關節承重與背隙",
          facility: "robotics",
          bayId: "bay-r3-joints",
          npcId: "rob-senior-hao",
          npcName: "浩宇 · 資深機電工程師",
          stageIds: ["rob-04-joints-gear-load"],
          action: { kind: "robotics-bay", targetId: "bay-r3-joints", ctaLabel: "前往 3 號工位" },
        },
        {
          id: "r-b4",
          label: "4 號工位 · 驗證材料抗彎與四足步態動力學",
          facility: "robotics",
          bayId: "bay-r4-locomotion",
          npcId: "rob-master-gait",
          npcName: "步態教授",
          stageIds: ["rob-05-locomotion-materials-fluid"],
          action: { kind: "robotics-bay", targetId: "bay-r4-locomotion", ctaLabel: "前往 4 號工位" },
        },
      ],
    };
  }

  if (key === "llm-architecture" || key === "ai-cluster-infra") {
    return {
      courseInstanceId: district.id,
      templateKey: key,
      title: district.title,
      accentHex: district.accent || "#60A5FA",
      primaryFacility: "datacenter",
      defaultLectureTopicId: "math-transformer-attention",
      defaultProfessorId: "gradient",
      defaultProfessorName: "梯度教授",
      relevantDataCenterBayIds: ["bay-e-kuberay"],
      templateStations: [],
      mainSteps: [
        {
          id: "llm-lec",
          label: "數位講堂 · 向梯度教授推導 Attention 與縮放點積",
          facility: "lecture",
          lectureTopicId: "math-transformer-attention",
          professorId: "gradient",
          action: { kind: "lecture", targetId: "math-transformer-attention", ctaLabel: "前往數位講堂上課" },
        },
        {
          id: "llm-gpu",
          label: "E 區 · 超級運算機房 GPU 訓練與分散推論實測",
          facility: "datacenter",
          bayId: "bay-e-kuberay",
          npcId: "master-flux",
          npcName: "流光教授",
          stageIds: ["ray-01-operator-cluster"],
          action: { kind: "datacenter-bay", targetId: "bay-e-kuberay", ctaLabel: "前往 E 區算力區" },
        },
      ],
    };
  }

  // Unified Template Facilities for Child Dev, Psychology, Japanese, Philosophy, and ANY Custom Course!
  const templateMeta: Record<
    string,
    { kind: TemplateRoomKind; facilityTitle: string; npcName: string; npcRole: string; lectureTopicId: string; profId: string }
  > = {
    "child-development": {
      kind: "observation-lab",
      facilityTitle: "心智與發展觀察館",
      npcName: "積木教授",
      npcRole: "兒童認知發展教授",
      lectureTopicId: "doc-paper-robotics-control",
      profId: "gradient",
    },
    "psychology-core": {
      kind: "observation-lab",
      facilityTitle: "心智與發展觀察館",
      npcName: "直覺教授",
      npcRole: "認知與決策心理學者",
      lectureTopicId: "math-focal-loss",
      profId: "gradient",
    },
    "japanese-immersion": {
      kind: "immersion-street",
      facilityTitle: "語文沉浸街區",
      npcName: "佐藤先生",
      npcRole: "日語語用指導教師",
      lectureTopicId: "math-transformer-attention",
      profId: "gradient",
    },
    "posthuman-philosophy": {
      kind: "seminar-salon",
      facilityTitle: "後人類思辨沙龍",
      npcName: "義體教授",
      npcRole: "後人類與賽博格理論學者",
      lectureTopicId: "math-transformer-attention",
      profId: "gradient",
    },
    custom: {
      kind: "generic-seminar",
      facilityTitle: `${district.shortTitle} 研討實驗館`,
      npcName: "學院駐館導師",
      npcRole: `${district.shortTitle} 專題指導`,
      lectureTopicId: "math-transformer-attention",
      profId: "gradient",
    },
  };

  const manifest = district.manifest;
  const meta = key === "custom" && manifest?.templateKind ? {
    ...templateMeta.custom,
    kind: manifest.templateKind,
    facilityTitle: manifest.facilityTitle ?? templateMeta.custom.facilityTitle,
    npcName: manifest.residentNpcName ?? templateMeta.custom.npcName,
    npcRole: manifest.residentNpcRole ?? templateMeta.custom.npcRole,
  } : templateMeta[key] ?? templateMeta.custom;
  const stations = makeStations(district, meta.npcName, meta.npcRole, meta.lectureTopicId);
  // the hall holds four stations: show the group the learner is in
  const at = stations.findIndex((st) => !completedStageIds.includes(st.stageId));
  const from = Math.floor((at < 0 ? stations.length - 1 : at) / HALL_STATIONS) * HALL_STATIONS;

  return {
    courseInstanceId: district.id,
    templateKey: key,
    title: district.title,
    accentHex: district.accent || "#38BDF8",
    primaryFacility: "template",
    templateKind: meta.kind,
    templateFacilityTitle: meta.facilityTitle,
    defaultLectureTopicId: meta.lectureTopicId,
    defaultProfessorId: meta.profId,
    defaultProfessorName: meta.npcName,
    relevantDataCenterBayIds: [],
    templateStations: stations.slice(Math.max(0, from), Math.max(0, from) + HALL_STATIONS),
    mainSteps: stations.map((st) => ({
      id: `tpl-${st.id}`,
      label: `${meta.facilityTitle} · ${st.code} ${st.title}`,
      facility: "template" as const,
      bayId: st.id,
      npcId: "tpl-scholar",
      npcName: st.npcName,
      stageIds: [st.stageId],
      action: { kind: "template-station" as const, targetId: st.id, ctaLabel: `前往 ${st.title}` },
    })),
  };
}

/** Check whether all NON-SIDE main missions in a bay are cleared. */
export function isBayMainCleared(bayId: string, completedStageIds: string[]): boolean {
  const isRob = bayId.startsWith("bay-r");
  const pool = isRob
    ? ROBOTICS_MISSIONS.filter((m) => m.bayId === bayId && !m.isSide)
    : DATACENTER_MISSIONS.filter((m) => m.bayId === bayId && !m.isSide);
  if (pool.length === 0) return false;
  return pool.every((m) => completedStageIds.includes(m.stageId));
}

function isStepDone(
  step: CoursePlan["mainSteps"][number],
  progress: ObjectiveProgressState,
): boolean {
  if (step.facility === "lecture" && step.lectureTopicId) {
    const key = step.lectureTopicId;
    return progress.completedLectureIds.some(
      (id) =>
        id === key ||
        (key.includes("k8s") && id.includes("k8s") && !id.includes("hpa")) ||
        (key.includes("kr") && (id.includes("kr") || id.includes("kuberay"))) ||
        (key.includes("pid") && (id.includes("pid") || id.includes("robotics"))),
    );
  }
  if (step.stageIds && step.stageIds.length > 0) {
    return step.stageIds.every((sid) => progress.completedStageIds.includes(sid));
  }
  return false;
}

/**
 * Single Source of Truth ObjectiveResolver:
 * Returns the ONE active objective for the current course + current 3D view.
 */
export function resolveObjective(
  district: DistrictOption | null,
  currentView: ActiveSceneView,
  progress: ObjectiveProgressState,
): ResolvedObjective {
  const plan = resolveCoursePlan(district, progress.completedStageIds);
  const completedCount = plan.mainSteps.filter((st) => isStepDone(st, progress)).length;
  const totalCount = plan.mainSteps.length;
  const nextStep = plan.mainSteps.find((st) => !isStepDone(st, progress)) ?? null;

  if (!nextStep) {
    const f = progress.frontier;
    const indoors = ["lecture", "datacenter", "robotics", "template"].includes(currentView);
    return {
      courseInstanceId: plan.courseInstanceId,
      courseTitle: plan.title,
      stepId: f ? `frontier-${f.id}` : "all-done",
      stepLabel: f ? `新發現 · ${f.title}` : "主線完成",
      targetFacility: plan.primaryFacility,
      templateKind: plan.templateKind,
      inViewTarget: !f ? null
        : currentView === "street" ? { kind: "facility-entrance", id: `frontier:${f.id}`, label: "新發現", actionLabel: "進去看" }
          : indoors ? { kind: "portal", id: "south-exit", label: "返回學院大道", actionLabel: "離開" } : null,
      allMainCleared: true,
      completedCount,
      totalCount,
    };
  }

  // Determine exact target inside the CURRENT view (including exit portal handoff!)
  let inViewTarget: ResolvedInViewTarget | null = null;

  if (currentView === "street") {
    const facilityId =
      nextStep.facility === "lecture"
        ? "lecture"
        : nextStep.facility === "robotics"
          ? "robotics"
          : nextStep.facility === "template"
            ? "template"
            : "datacenter";
    const facilityName =
      facilityId === "lecture"
        ? "數位講堂"
        : facilityId === "robotics"
          ? "機器人全端工廠"
          : facilityId === "template"
            ? (plan.templateFacilityTitle ?? "學科實驗館")
            : "超級運算機房";
    inViewTarget = {
      kind: "facility-entrance",
      id: facilityId,
      label: facilityName,
      actionLabel: "進入",
    };
  } else if (currentView === nextStep.facility) {
    if (nextStep.facility === "lecture") {
      inViewTarget = {
        kind: "professor",
        id: nextStep.professorId ?? plan.defaultProfessorId,
        label: plan.defaultProfessorName,
        actionLabel: "聽課",
      };
    } else if (nextStep.facility === "datacenter" || nextStep.facility === "robotics") {
      // RPG Rhythm A: If step has a trigger NPC (e.g. Junior An) not yet briefed, glow NPC first, then glow the Bay!
      const needsNpcBriefing =
        Boolean(nextStep.npcId) &&
        (nextStep.npcId === "junior-an" || nextStep.npcId === "rob-intern-lin") &&
        !progress.talkedNpcIds.includes(nextStep.npcId!);
      if (needsNpcBriefing && nextStep.npcId) {
        inViewTarget = {
          kind: "npc",
          id: nextStep.npcId,
          bayId: nextStep.bayId,
          label: nextStep.npcName ?? "現場工程師",
          actionLabel: "對話",
        };
      } else if (nextStep.bayId) {
        inViewTarget = {
          kind: "bay",
          id: nextStep.bayId,
          bayId: nextStep.bayId,
          label: nextStep.label,
          actionLabel: "檢查",
        };
      }
    } else if (nextStep.facility === "template" && nextStep.bayId) {
      inViewTarget = {
        kind: "station",
        id: nextStep.bayId,
        bayId: nextStep.bayId,
        label: nextStep.label,
        actionLabel: "研討",
      };
    }
  } else if (
    currentView === "lecture" ||
    currentView === "datacenter" ||
    currentView === "robotics" ||
    currentView === "template"
  ) {
    // Player is inside a different hall than the next objective -> glow the South Exit Portal!
    inViewTarget = {
      kind: "portal",
      id: "south-exit",
      label: "返回學院大道",
      actionLabel: "離開",
    };
  }

  return {
    courseInstanceId: plan.courseInstanceId,
    courseTitle: plan.title,
    stepId: nextStep.id,
    stepLabel: nextStep.label,
    targetFacility: nextStep.facility,
    templateKind: plan.templateKind,
    inViewTarget,
    lectureTopicId: nextStep.lectureTopicId,
    bayId: nextStep.bayId,
    npcId: nextStep.npcId,
    allMainCleared: false,
    completedCount,
    totalCount,
    action: nextStep.action,
  };
}

/** Build live QuestPanel entries straight from CoursePlan + per-instance progress (zero drift!). */
export function buildResolvedQuests(
  district: DistrictOption | null,
  progress: ObjectiveProgressState,
  dueReviewCount: number,
): QuestDef[] {
  const plan = resolveCoursePlan(district, progress.completedStageIds);
  const mainQuest: QuestDef = {
    id: `q-main-${plan.courseInstanceId}`,
    districtId: plan.courseInstanceId,
    kind: "main",
    title: plan.title,
    location:
      plan.primaryFacility === "datacenter"
        ? "數位講堂 → 超級運算機房"
        : plan.primaryFacility === "robotics"
          ? "數位講堂 → 機器人全端工廠"
          : `${plan.templateFacilityTitle ?? "學科實驗館"} · 數位講堂`,
    rewardItemId: plan.primaryFacility === "robotics" ? "artifact-synapse-cube" : "artifact-prism-core",
    steps: plan.mainSteps.map((st) => ({
      id: st.id,
      label: st.label,
      done: isStepDone(st, progress),
      action: st.action,
    })),
  };

  const sideSteps: QuestDef["steps"] = [];
  if (plan.templateKey === "k8s-campaign") {
    sideSteps.push({
      id: "k-side-docker",
      label: "支線 · B 區排查 Linux Namespace 與 cgroups 底層隔離",
      done: progress.completedStageIds.includes("side-docker-isolation"),
      action: { kind: "datacenter-bay", targetId: "bay-b-pods", ctaLabel: "前往 B 區支線" },
    });
  } else if (plan.templateKey === "robotics-control") {
    sideSteps.push({
      id: "r-side-paper",
      label: "前沿精讀 · Sim-to-Real 足式控制綜述論文",
      done: progress.completedLectureIds.some((id) => id.includes("paper-robotics")),
      action: { kind: "lecture", targetId: "doc-paper-robotics-control", ctaLabel: "開啟論文精讀" },
    });
  } else if (plan.templateKey === "kuberay-campaign") {
    sideSteps.push({
      id: "kr-side-hpa",
      label: "公式推導 · HPA 自動擴容副本數曲線",
      done: progress.completedLectureIds.includes("math-k8s-hpa"),
      action: { kind: "lecture", targetId: "math-k8s-hpa", ctaLabel: "推導 HPA 公式" },
    });
  }

  sideSteps.push({
    id: "side-review",
    label: dueReviewCount > 0 ? `複習 ${dueReviewCount} 個概念` : "今天沒有要複習的",
    done: dueReviewCount === 0,
    action: { kind: "review", targetId: "review", ctaLabel: "開始複習" },
  });

  return [
    mainQuest,
    {
      id: `q-side-${plan.courseInstanceId}`,
      districtId: plan.courseInstanceId,
      kind: "alert",
      title: "支線探索與記憶複習",
      location: "學院複習抽屜 · 數位講堂",
      rewardItemId: "blueprint-protocol-slate",
      steps: sideSteps,
    },
  ];
}

export function templateIdForKind(kind?: TemplateRoomKind): FacilityTemplateId {
  return kind ?? "generic-seminar";
}

export type SiteState = "cleared" | "lit" | "dim" | "alert";

/** What a course is made of and how far it is, for the map: only what was really done or is really due. */
/** The halls of this course where every step is finished. */
export function learnedHalls(district: DistrictOption | null, progress: ObjectiveProgressState): Set<string> {
  const steps = resolveCoursePlan(district, progress.completedStageIds).mainSteps;
  return new Set(steps.map((s) => s.facility).filter((f) => steps.every((s) => s.facility !== f || isStepDone(s, progress))));
}

export function courseSites(district: DistrictOption, progress: ObjectiveProgressState, dueBuildings: Set<string>): DistrictOption["buildings"] {
  const plan = resolveCoursePlan(district, progress.completedStageIds);
  let open = true;
  return plan.mainSteps.map((step, i) => {
    const done = isStepDone(step, progress);
    const due = [step.bayId, step.facility === "lecture" ? "lecture" : "", `bldg-${step.stageIds?.[0]}`].some((b) => !!b && dueBuildings.has(b));
    const powerState: SiteState = due ? "alert" : done ? "cleared" : open ? "lit" : "dim";
    if (!done) open = false;
    const [place, what] = step.label.split(" · ");
    return { id: `${district.id}-${step.id}`, stageId: step.stageIds?.[0] ?? step.id, title: place, topic: plan.primaryFacility === "template" ? district.buildings[i]?.title ?? what : what ?? place, powerState };
  });
}
