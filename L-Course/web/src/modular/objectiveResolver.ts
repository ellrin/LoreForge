/**
 * Single Source of Truth: CoursePlan + ObjectiveResolver (L-Course P0)
 *
 * Guarantees that QuestPanel, Proximity HUD, Street Entrances, 3D Objective Beacons,
 * and Ground Guidance Pulses ALL point to the exact same next step across EVERY
 * course instance — with zero cross-course contamination and zero legacy fallback.
 */

import type { CoursePlanResponse, CourseStepSpec } from "../../../contracts/types";
import type { DistrictOption } from "./blueprintData";
import { LAB } from "./frontier";
import type { FacilityTemplateId } from "./facilityRegistry";
import { DATACENTER_MISSIONS } from "./k8sMasteryData";
import { canonicalCampusBuildingId, findBuildingSpec } from "./roadGraph";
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
  /** Ordered 24-building campus itinerary IDs for RoadGraph lighting */
  buildingRouteIds: string[];
  /** Ordered main-line progression steps */
  mainSteps: Array<{
    id: string;
    label: string;
    facility: "lecture" | "datacenter" | "robotics" | "template";
    buildingId?: string;
    lectureTopicId?: string;
    professorId?: string;
    bayId?: string;
    npcId?: string;
    npcName?: string;
    stageIds?: string[];
    action: QuestStepAction;
  }>;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

export const PROGRESS_BACKUP_KEY = "lcourse.progress.backup.v1";
export const PROGRESS_MIGRATION_VERSION_KEY = "lcourse.progress.schema.v3";

/** Explicit, exact legacy-to-canonical lecture ID mapping (NEVER substring matching!). */
export const LEGACY_LECTURE_ID_ALIASES: Record<string, string> = {
  "math-llm-attention": "math-transformer-attention",
  "k8s-01": "doc-k8s-01",
  "kuberay-01": "doc-kr-01",
  "robotics-pid": "math-robotics-pid",
};

/**
 * Backup legacy localStorage progress verbatim before normalizing explicit alias IDs.
 * Idempotent: runs at most once per browser profile unless forced.
 */
export function backupAndMigrateLegacyProgress(storage: StorageLike): {
  backedUp: boolean;
  migratedLectures: number;
} {
  const LECTURES_KEY = "lcourse.completed.lectures.v2";
  const STAGES_KEY = "lcourse.completed.stages.v1";
  const REPORTS_KEY = "lcourse.confirmed.reports.v1";

  const alreadyMigrated = storage.getItem(PROGRESS_MIGRATION_VERSION_KEY) === "exact-id-v1";
  if (alreadyMigrated) {
    return { backedUp: false, migratedLectures: 0 };
  }

  const rawLectures = storage.getItem(LECTURES_KEY);
  const rawStages = storage.getItem(STAGES_KEY);
  const rawReports = storage.getItem(REPORTS_KEY);

  let backedUp = false;
  if (!storage.getItem(PROGRESS_BACKUP_KEY) && (rawLectures || rawStages || rawReports)) {
    storage.setItem(
      PROGRESS_BACKUP_KEY,
      JSON.stringify({
        backedUpAt: new Date().toISOString(),
        lectures: rawLectures ? JSON.parse(rawLectures) : {},
        stages: rawStages ? JSON.parse(rawStages) : {},
        reports: rawReports ? JSON.parse(rawReports) : {},
      }),
    );
    backedUp = true;
  }

  let migratedLectures = 0;
  if (rawLectures) {
    try {
      const parsed = JSON.parse(rawLectures) as Record<string, unknown>;
      const next: Record<string, string[]> = {};
      for (const [courseId, list] of Object.entries(parsed)) {
        if (!Array.isArray(list)) continue;
        const normalized: string[] = [];
        for (const item of list) {
          if (typeof item !== "string") continue;
          const mapped = LEGACY_LECTURE_ID_ALIASES[item] ?? item;
          if (mapped !== item) migratedLectures++;
          if (!normalized.includes(mapped)) normalized.push(mapped);
        }
        next[courseId] = normalized;
      }
      storage.setItem(LECTURES_KEY, JSON.stringify(next));
    } catch {
      // Keep raw value intact if unparseable
    }
  }

  storage.setItem(PROGRESS_MIGRATION_VERSION_KEY, "exact-id-v1");
  return { backedUp, migratedLectures };
}

/** Cache of backend-owned course steps fetched from `/api/courses/{id}/steps`. */
const backendCourseStepsCache = new Map<string, CoursePlanResponse>();

export function registerBackendCourseSteps(courseId: string, plan: CoursePlanResponse): void {
  backendCourseStepsCache.set(courseId, plan);
}

export async function hydrateBackendCourseSteps(courseId: string): Promise<CoursePlanResponse | null> {
  if (backendCourseStepsCache.has(courseId)) {
    return backendCourseStepsCache.get(courseId)!;
  }
  try {
    const res = await fetch(`/api/courses/${encodeURIComponent(courseId)}/steps`, { cache: "no-cache" });
    if (res.ok) {
      const data = (await res.json()) as CoursePlanResponse;
      if (data?.courseId && Array.isArray(data.steps)) {
        backendCourseStepsCache.set(courseId, data);
        return data;
      }
    }
  } catch {
    // Offline fallback stays active
  }
  return null;
}

function backendStepsToPlanSteps(steps: CourseStepSpec[]): CoursePlan["mainSteps"] {
  return steps.map((s) => ({
    id: s.id,
    label: s.label,
    facility: s.facility,
    buildingId: canonicalCampusBuildingId(s.buildingId),
    lectureTopicId: s.lectureTopicId,
    professorId: s.professorId,
    bayId: s.bayId,
    npcId: s.npcId,
    npcName: s.npcName,
    stageIds: s.stageIds?.length ? s.stageIds : undefined,
    action: {
      kind: s.actionKind,
      targetId: s.targetId,
      ctaLabel: s.ctaLabel,
    },
  }));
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
  /** Canonical 24-building ID on the 6x4 CampusMap for RoadGraph & Minimap guidance */
  targetBuildingId: string;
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
  if (id.startsWith("kuberay-campaign") || id.includes("kuberay")) return "kuberay-campaign";
  if (id.startsWith("robotics-control") || id.includes("physical-ai") || district.domain === "robotics") return "robotics-control";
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
      relevantDataCenterBayIds: [], templateStations: [], buildingRouteIds: ["central-library", "digital-lecture-hall"], mainSteps: [],
    };
  }

  const key = classifyTemplateKey(district);
  const cachedBackend = backendCourseStepsCache.get(district.id) ?? backendCourseStepsCache.get(key);

  // Compact offline fallback; canonical steps live in Rust crs_core::facilities::default_course_plan_steps (/api/courses/{id}/steps).
  type CompactCoreDef = {
    accent: string;
    primary: "datacenter" | "robotics";
    lectureTopic: string;
    profId: string;
    profName: string;
    bays: string[];
    route: string[];
    offlineSteps: Array<[string, string, "lecture" | "datacenter" | "robotics", string, string, string?, string?, string[]?]>;
  };

  const CORE_PLANS: Record<string, CompactCoreDef> = {
    "k8s-campaign": {
      accent: "#38BDF8", primary: "datacenter", lectureTopic: "doc-k8s-01", profId: "tower", profName: "塔台教授",
      bays: ["bay-a-control", "bay-b-pods", "bay-c-deploy", "bay-d-network"],
      route: ["digital-lecture-hall", "dept-csie", "dept-math", "supercompute-datacenter", "dept-ee", "central-library"],
      offlineSteps: [
        ["k-lec", "綜合講堂 · 精讀控制平面與容器隔離（Ch 1–3）", "lecture", "digital-lecture-hall", "doc-k8s-01", "tower"],
        ["k-a", "A 區 · 控制平面、YAML 宣告與排錯鐵三角", "datacenter", "supercompute-datacenter", "bay-a-control", "junior-an", "小安", ["k8s-01-why-k8s-architecture", "k8s-02-yaml-declarative-apply", "k8s-03-kubectl-debug-triangle"]],
        ["k-lec-wn", "資工館 · Workloads、Service 與 NetworkPolicy（Ch 4–6）", "lecture", "dept-csie", "doc-k8s-04-workloads-network", "tower"],
        ["k-b", "B 區 · 診斷 Pod 隔離、Probe 與 OOMKilled", "datacenter", "supercompute-datacenter", "bay-b-pods", "master-capsule", "艙位教授", ["k8s-04-pod-anatomy"]],
        ["k-c", "C 區 · 自癒擴縮與 Deployment 滾動升級", "datacenter", "dept-math", "bay-c-deploy", "master-capsule", "艙位教授", ["k8s-08-deployment-rolling-update"]],
        ["k-d", "D 區 · Service、CoreDNS 與零信任網路排查", "datacenter", "dept-ee", "bay-d-network", "senior-kai", "阿凱", ["k8s-10-service-clusterip-endpoints"]],
        ["k-lec-op", "總圖書館 · RBAC、HPA 與 CRD Operator 銜接（Ch 7–10）", "lecture", "central-library", "doc-k8s-07-rbac-hpa-operator", "tower"],
      ],
    },
    "kuberay-campaign": {
      accent: "#A3FF12", primary: "datacenter", lectureTopic: "doc-kr-01", profId: "flux", profName: "流光教授",
      bays: ["bay-e-kuberay"],
      route: ["dept-csie", "dept-math", "supercompute-datacenter", "digital-lecture-hall", "dept-ee", "central-library"],
      offlineSteps: [
        ["kr-lec", "資工館 · Ray Task/Actor、Plasma 與 RayCluster CRD（Ch 1–2）", "lecture", "dept-csie", "doc-kr-01", "flux"],
        ["kr-e", "E 區 · 部署並排查 RayCluster 與 KubeRay Operator", "datacenter", "supercompute-datacenter", "bay-e-kuberay", "master-flux", "流光教授", ["ray-01-operator-cluster"]],
        ["kr-lec-2", "數學館 · RayJob 批次生命週期與 RayService 藍綠升級（Ch 3–4）", "lecture", "dept-math", "doc-kr-02", "flux"],
        ["kr-e-2", "E 區 · 演練 RayJob TTL 與 RayService 零停機切換", "datacenter", "supercompute-datacenter", "bay-e-kuberay", "master-flux", "流光教授", ["ray-02-rayjob-serve"]],
        ["kr-lec-3", "綜合講堂 · GPU 拓撲排程、/dev/shm OOM 與 GCS HA（Ch 5–6）", "lecture", "digital-lecture-hall", "doc-kr-03", "flux"],
        ["kr-e-3", "電機館 · 排查 Plasma /dev/shm OOM 與 GCS Head 故障切換", "datacenter", "dept-ee", "bay-e-kuberay", "master-flux", "流光教授", ["ray-03-gpu-oom-gcs-debug"]],
      ],
    },
    "robotics-control": {
      accent: "#F59E0B", primary: "robotics", lectureTopic: "math-robotics-pid", profId: "orbit", profName: "軌跡教授",
      bays: ["bay-e-kuberay"],
      route: ["dept-me", "robotics-foundry", "dept-math", "digital-lecture-hall"],
      offlineSteps: [
        ["r-lec", "機械館 · 關節 PID 與微分阻尼", "lecture", "dept-me", "math-robotics-pid", "orbit"],
        ["r-b1", "1 號工位 · 大腦中控與 JAX RL", "robotics", "robotics-foundry", "bay-r1-brain", "rob-intern-lin", "林澄", ["rob-01-brain-rl-jax", "rob-02-brain-fuzzy-pid"]],
        ["r-b2", "2 號工位 · 馬達焦耳熱與能量預算", "robotics", "dept-me", "bay-r2-heart", "rob-master-orbit", "軌跡教授", ["rob-03-heart-motor-energy"]],
        ["r-b3", "3 號工位 · 關節承重與背隙", "robotics", "robotics-foundry", "bay-r3-joints", "rob-senior-hao", "浩宇", ["rob-04-joints-gear-load"]],
        ["r-b4", "4 號工位 · 材料抗彎與四足步態", "robotics", "robotics-foundry", "bay-r4-locomotion", "rob-master-gait", "步態教授", ["rob-05-locomotion-materials-fluid"]],
      ],
    },
    "llm-architecture": {
      accent: "#60A5FA", primary: "datacenter", lectureTopic: "math-transformer-attention", profId: "gradient", profName: "梯度教授",
      bays: ["bay-e-kuberay"],
      route: ["digital-lecture-hall", "dept-csie", "supercompute-datacenter"],
      offlineSteps: [
        ["llm-lec", "綜合講堂 · Attention 與縮放點積", "lecture", "digital-lecture-hall", "math-transformer-attention", "gradient"],
        ["llm-gpu", "E 區 · GPU 訓練與分散推論", "datacenter", "supercompute-datacenter", "bay-e-kuberay", "master-flux", "流光教授", ["ray-01-operator-cluster"]],
      ],
    },
  };
  const core = CORE_PLANS[key === "ai-cluster-infra" ? "llm-architecture" : key];
  if (core) {
    const fallbackSteps: CoursePlan["mainSteps"] = core.offlineSteps.map(([id, label, facility, buildingId, targetId, npcOrProf, npcName, stageIds]) =>
      facility === "lecture"
        ? { id, label, facility, buildingId, lectureTopicId: targetId, professorId: npcOrProf, action: { kind: "lecture", targetId, ctaLabel: "前往上課" } }
        : {
            id, label, facility, buildingId, bayId: targetId, npcId: npcOrProf, npcName, stageIds,
            action: { kind: facility === "robotics" ? "robotics-bay" : "datacenter-bay", targetId, ctaLabel: "前往工位" },
          },
    );
    const mergedRoute = Array.from(new Set([...core.route, ...(cachedBackend?.buildingRouteIds ?? [])]));
    const useBackendSteps =
      Boolean(cachedBackend?.steps?.length) && (cachedBackend?.steps?.length ?? 0) > fallbackSteps.length;
    return {
      courseInstanceId: district.id,
      templateKey: key,
      title: district.title,
      accentHex: district.accent || core.accent,
      primaryFacility: core.primary,
      defaultLectureTopicId: core.lectureTopic,
      defaultProfessorId: core.profId,
      defaultProfessorName: core.profName,
      relevantDataCenterBayIds: core.bays,
      templateStations: [],
      buildingRouteIds: mergedRoute,
      mainSteps: useBackendSteps ? backendStepsToPlanSteps(cachedBackend!.steps) : fallbackSteps,
    };
  }

  // Unified Template Facilities for Child Dev, Psychology, Japanese, Philosophy, and ANY Custom Course!
  const templateMeta: Record<
    string,
    { kind: TemplateRoomKind; buildingId: string; facilityTitle: string; npcName: string; npcRole: string; lectureTopicId: string; profId: string }
  > = {
    "child-development": {
      kind: "observation-lab",
      buildingId: "dept-psy",
      facilityTitle: "心理與兒童發展館",
      npcName: "積木教授",
      npcRole: "兒童認知發展教授",
      lectureTopicId: "doc-paper-robotics-control",
      profId: "gradient",
    },
    "psychology-core": {
      kind: "observation-lab",
      buildingId: "dept-psy",
      facilityTitle: "心理與兒童發展館",
      npcName: "直覺教授",
      npcRole: "認知與決策心理學者",
      lectureTopicId: "math-focal-loss",
      profId: "gradient",
    },
    "japanese-immersion": {
      kind: "immersion-street",
      buildingId: "dept-lang",
      facilityTitle: "語言文學館",
      npcName: "佐藤先生",
      npcRole: "日語語用指導教師",
      lectureTopicId: "math-transformer-attention",
      profId: "gradient",
    },
    "posthuman-philosophy": {
      kind: "seminar-salon",
      buildingId: "dept-phil",
      facilityTitle: "哲學館",
      npcName: "義體教授",
      npcRole: "後人類與賽博格理論學者",
      lectureTopicId: "math-transformer-attention",
      profId: "gradient",
    },
    custom: {
      kind: "generic-seminar",
      buildingId: "central-library",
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
    buildingId:
      manifest.templateKind === "immersion-street"
        ? "dept-lang"
        : manifest.templateKind === "observation-lab"
          ? "dept-psy"
          : manifest.templateKind === "seminar-salon"
            ? "dept-phil"
            : "central-library",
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
    buildingRouteIds: cachedBackend?.buildingRouteIds?.length
      ? cachedBackend.buildingRouteIds
      : [meta.buildingId, "digital-lecture-hall"],
    mainSteps: stations.map((st) => ({
      id: `tpl-${st.id}`,
      label: `${meta.facilityTitle} · ${st.code} ${st.title}`,
      facility: "template" as const,
      buildingId: meta.buildingId,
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
  const doneSet = new Set(completedStageIds);
  return pool.every((m) => doneSet.has(m.stageId));
}

/**
 * Exact ID comparison ONLY (M0 fix: eliminates substring false positives such as "1" matching "10"
 * or "doc-k8s-01" matching "doc-k8s-10").
 */
export function isStepDone(
  step: Pick<CoursePlan["mainSteps"][number], "facility" | "lectureTopicId" | "stageIds">,
  progress: Pick<ObjectiveProgressState, "completedLectureIds" | "completedStageIds">,
): boolean {
  if (step.facility === "lecture" && step.lectureTopicId) {
    const completed = new Set(progress.completedLectureIds);
    return completed.has(step.lectureTopicId);
  }
  if (step.stageIds && step.stageIds.length > 0) {
    const completed = new Set(progress.completedStageIds);
    return step.stageIds.every((sid) => completed.has(sid));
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
    const primaryBuildingId =
      plan.buildingRouteIds[0] ??
      (plan.primaryFacility === "robotics"
        ? "robotics-foundry"
        : plan.primaryFacility === "datacenter"
          ? "supercompute-datacenter"
          : "central-library");
    return {
      courseInstanceId: plan.courseInstanceId,
      courseTitle: plan.title,
      stepId: f ? `frontier-${f.id}` : "all-done",
      stepLabel: f ? `新發現 · ${f.title}` : "主線完成",
      targetFacility: plan.primaryFacility,
      targetBuildingId: primaryBuildingId,
      templateKind: plan.templateKind,
      inViewTarget: !f ? null
        : currentView === "street" ? { kind: "facility-entrance", id: `frontier:${f.id}`, label: "新發現", actionLabel: "進去看" }
          : indoors ? { kind: "portal", id: "south-exit", label: "返回學院大道", actionLabel: "離開" } : null,
      allMainCleared: true,
      completedCount,
      totalCount,
    };
  }

  const targetBuildingId = canonicalCampusBuildingId(
    nextStep.buildingId ??
      (nextStep.facility === "lecture"
        ? "digital-lecture-hall"
        : nextStep.facility === "robotics"
          ? "robotics-foundry"
          : nextStep.facility === "datacenter"
            ? "supercompute-datacenter"
            : plan.buildingRouteIds[0] ?? "central-library"),
  );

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
      findBuildingSpec(targetBuildingId)?.shortTitle ??
      (facilityId === "lecture"
        ? "綜合講堂"
        : facilityId === "robotics"
          ? "Physical AI 館"
          : facilityId === "template"
            ? (plan.templateFacilityTitle ?? "學科實驗館")
            : "超級運算機房");
    inViewTarget = {
      kind: "facility-entrance",
      id: targetBuildingId,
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
    targetBuildingId,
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
    sideSteps.push(
      {
        id: "k-side-hpa",
        label: "公式推導 · HPA 自動擴容副本數曲線（Ch 8）",
        done: progress.completedLectureIds.includes("math-k8s-hpa"),
        action: { kind: "lecture", targetId: "math-k8s-hpa", ctaLabel: "推導 HPA 公式" },
      },
      {
        id: "k-side-docker",
        label: "支線 · B 區排查 Linux Namespace 與 cgroups 底層隔離",
        done: progress.completedStageIds.includes("side-docker-isolation"),
        action: { kind: "datacenter-bay", targetId: "bay-b-pods", ctaLabel: "前往 B 區支線" },
      },
    );
  } else if (plan.templateKey === "robotics-control") {
    sideSteps.push({
      id: "r-side-paper",
      label: "前沿精讀 · Sim-to-Real 足式控制綜述論文",
      done: progress.completedLectureIds.includes("doc-paper-robotics-control"),
      action: { kind: "lecture", targetId: "doc-paper-robotics-control", ctaLabel: "開啟論文精讀" },
    });
  } else if (plan.templateKey === "kuberay-campaign") {
    sideSteps.push(
      {
        id: "kr-side-bridge",
        label: "一頁橋接 · K8s CRD 與 Operator 控制迴圈（Ch 9 銜接）",
        done: progress.completedLectureIds.includes("doc-k8s-07-rbac-hpa-operator"),
        action: { kind: "lecture", targetId: "doc-k8s-07-rbac-hpa-operator", ctaLabel: "開啟 CRD 橋接課" },
      },
      {
        id: "kr-side-hpa",
        label: "公式推導 · HPA 自動擴容副本數曲線",
        done: progress.completedLectureIds.includes("math-k8s-hpa"),
        action: { kind: "lecture", targetId: "math-k8s-hpa", ctaLabel: "推導 HPA 公式" },
      },
    );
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
