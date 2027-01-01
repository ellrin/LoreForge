export type FacilityTag =
  | "home"
  | "review"
  | "wardrobe"
  | "compute"
  | "k8s"
  | "kuberay"
  | "llm-infra"
  | "gpu-cluster"
  | "rl-training"
  | "theory"
  | "math"
  | "latex"
  | "algorithm"
  | "flow-diagram"
  | "robotics"
  | "mechanics"
  | "actuators"
  | "materials"
  | "fluid"
  | "language"
  | "japanese"
  | "roleplay"
  | "child-dev"
  | "psychology"
  | "cognitive"
  | "social"
  | "philosophy"
  | "posthumanism"
  | "existentialism"
  | "debate";

export interface FacilityNpcRecord {
  id: string;
  name: string;
  title: string;
  role: "junior" | "senior" | "master";
  specialties: FacilityTag[];
}

export type FacilityTemplateId =
  | "home-base"
  | "compute-lab"
  | "lecture-hall"
  | "engineering-lab"
  | "immersion-street"
  | "observation-lab"
  | "seminar-salon"
  | "generic-seminar";

/** Mirror of Rust `crs_core::facilities::normalize_facility_tag` so frontend and backend speak one vocabulary. */
export function normalizeFacilityTag(raw: string): string {
  const map: Record<string, string> = {
    compute: "compute-cluster",
    "gpu-cluster": "gpu-training",
    latex: "latex-math",
    theory: "theory-seminar",
    math: "algorithm-board",
    algorithm: "algorithm-board",
    robotics: "robotics-brain",
    actuators: "robotics-motor",
    mechanics: "robotics-joint",
    materials: "materials-mechanics",
    fluid: "fluid-mechanics",
    language: "language-immersion",
    roleplay: "dialogue-street",
    "child-dev": "child-dev-cognition",
    cognitive: "child-dev-cognition",
    psychology: "psychology-individual",
    social: "psychology-social",
    debate: "cyberpunk-ethics",
    review: "review-desk",
  };
  const key = raw.trim();
  return map[key] ?? key;
}

export interface SharedFacilityDef {
  id: string;
  title: string;
  shortTitle: string;
  templateId: FacilityTemplateId;
  status: "active" | "template-ready" | "planned";
  phase: 1 | 2 | 3;
  interiorScale: [number, number];
  lightingPreset: "bright-cyber-datacenter" | "bright-lecture-hall" | "warm-home-studio" | "industrial-foundry" | "immersion-street" | "clinical-observation" | "cyber-salon";
  tags: FacilityTag[];
  summary: string;
  residentNpcs: FacilityNpcRecord[];
}

export interface FacilityMatchResult {
  reusedFacilities: Array<{
    facility: SharedFacilityDef;
    matchedTags: FacilityTag[];
    needsNewNpc: boolean;
    missingSpecialties: FacilityTag[];
  }>;
  missingTags: FacilityTag[];
  recommendedNewFacilityTitle: string | null;
  recommendedNpcs: string[];
}

export const FACILITY_TAG_LABELS_ZH: Record<FacilityTag, string> = {
  home: "基地",
  review: "複習",
  wardrobe: "服裝",
  compute: "運算叢集",
  k8s: "容器調度",
  kuberay: "分散式算力",
  "llm-infra": "模型推論",
  "gpu-cluster": "GPU 算力",
  "rl-training": "強化學習訓練",
  theory: "核心理論",
  math: "數學推導",
  latex: "公式白板",
  algorithm: "演算法",
  "flow-diagram": "元件資料流",
  robotics: "機器人系統",
  mechanics: "機構力學",
  actuators: "馬達與致動",
  materials: "材料力學",
  fluid: "流體力學",
  language: "語言學習",
  japanese: "日語情境",
  roleplay: "實境對話",
  "child-dev": "兒童發展",
  psychology: "心理學",
  cognitive: "認知發展",
  social: "社會互動",
  philosophy: "哲學思辨",
  posthumanism: "後人類主義",
  existentialism: "存在主義",
  debate: "多方論證",
};

/**
 * Eight-Discipline Shared Campus Facility Registry (L-Course v2)
 * Multiple courses share macro facilities via tag matching instead of spawning duplicate tiny huts.
 */
export const CAMPUS_FACILITIES: SharedFacilityDef[] = [
  {
    id: "home-base",
    title: "主角的家",
    shortTitle: "主角的家",
    templateId: "home-base",
    status: "active",
    phase: 1,
    interiorScale: [10, 8],
    lightingPreset: "warm-home-studio",
    tags: ["home", "review", "wardrobe"],
    summary: "整理實戰手冊、切換職業服裝、檢視思維閣與 L-Chron 學習排程。",
    residentNpcs: [],
  },
  {
    id: "supercompute-datacenter",
    title: "超級運算機房",
    shortTitle: "運算機房",
    templateId: "compute-lab",
    status: "active",
    phase: 1,
    interiorScale: [20, 16],
    lightingPreset: "bright-cyber-datacenter",
    tags: ["compute", "k8s", "kuberay", "llm-infra", "gpu-cluster", "rl-training"],
    summary: "挑高明亮大型運算中心，容納 K8s、KubeRay、LLM 與 RL 訓練叢集子單元，多名工程師與領域大師常駐。",
    residentNpcs: [
      {
        id: "master-tower",
        name: "塔台教授",
        title: "Kubernetes 控制平面與宣告架構大師",
        role: "master",
        specialties: ["k8s", "compute"],
      },
      {
        id: "master-capsule",
        name: "艙位教授",
        title: "容器調度、自癒與分散式架構大師",
        role: "master",
        specialties: ["k8s", "compute"],
      },
      {
        id: "master-flux",
        name: "流光教授",
        title: "KubeRay 與分散式 AI 算力架構大師",
        role: "master",
        specialties: ["kuberay", "gpu-cluster", "rl-training", "llm-infra"],
      },
      {
        id: "junior-an",
        name: "小安",
        title: "菜鳥工程師（故障任務觸發）",
        role: "junior",
        specialties: ["k8s", "kuberay"],
      },
      {
        id: "senior-kai",
        name: "阿凱",
        title: "資深維運工程師",
        role: "senior",
        specialties: ["k8s", "compute"],
      },
    ],
  },
  {
    id: "digital-lecture-hall",
    title: "數位講堂",
    shortTitle: "數位講堂",
    templateId: "lecture-hall",
    status: "active",
    phase: 1,
    interiorScale: [16, 12],
    lightingPreset: "bright-lecture-hall",
    tags: ["theory", "math", "latex", "algorithm", "flow-diagram"],
    summary: "互動式巨型投影白板教室，支援 LaTeX 數學逐步推導與 Input → 元件 → Output 資料流故障實驗。",
    residentNpcs: [
      {
        id: "master-tower",
        name: "塔台教授",
        title: "架構原理主講人",
        role: "master",
        specialties: ["k8s", "flow-diagram"],
      },
      {
        id: "master-orbit",
        name: "軌跡教授",
        title: "控制理論與動力學數學教授",
        role: "master",
        specialties: ["math", "latex", "algorithm", "robotics"],
      },
      {
        id: "master-gradient",
        name: "梯度教授",
        title: "深度學習與大型語言模型主講人",
        role: "master",
        specialties: ["llm-infra", "algorithm", "math", "latex"],
      },
    ],
  },
  {
    id: "robotics-foundry",
    title: "機器人全端工廠",
    shortTitle: "機器人工廠",
    templateId: "engineering-lab",
    status: "active",
    phase: 2,
    interiorScale: [24, 18],
    lightingPreset: "industrial-foundry",
    tags: ["robotics", "mechanics", "actuators", "materials", "fluid"],
    summary: "涵蓋大腦中控（強化學習／世界模型／模糊控制）、心臟馬達能量物理、關節承重機構與材料／流體力學場地。",
    residentNpcs: [
      {
        id: "master-orbit",
        name: "軌跡教授",
        title: "控制與剛體動力學大師",
        role: "master",
        specialties: ["robotics", "mechanics", "math"],
      },
      {
        id: "master-gait",
        name: "步態教授",
        title: "足式機器人與 Sim-to-Real 大師",
        role: "master",
        specialties: ["robotics", "actuators", "rl-training"],
      },
    ],
  },
  {
    id: "language-quarter",
    title: "語文沉浸街區",
    shortTitle: "日語街區",
    templateId: "immersion-street",
    status: "template-ready",
    phase: 3,
    interiorScale: [20, 20],
    lightingPreset: "immersion-street",
    tags: ["language", "japanese", "roleplay"],
    summary: "日語教室桌椅＋車站、咖啡廳、研究室開放式對話街道，透過真實情境習得日文。",
    residentNpcs: [
      {
        id: "master-sato",
        name: "佐藤先生",
        title: "日語語用與情境指導教師",
        role: "master",
        specialties: ["language", "japanese", "roleplay"],
      },
    ],
  },
  {
    id: "mind-dev-lab",
    title: "心智與發展觀察館",
    shortTitle: "心智觀察館",
    templateId: "observation-lab",
    status: "template-ready",
    phase: 3,
    interiorScale: [18, 14],
    lightingPreset: "clinical-observation",
    tags: ["child-dev", "psychology", "cognitive", "social"],
    summary: "兒童發展六大面向（粗大／精細動作、語言表達／理解、認知、情緒）觀察室與個體／社會心理學實驗室。",
    residentNpcs: [
      {
        id: "master-blocks",
        name: "積木教授",
        title: "兒童認知發展階段大師",
        role: "master",
        specialties: ["child-dev", "cognitive"],
      },
      {
        id: "master-scaffold",
        name: "鷹架教授",
        title: "語言發展與鷹架學習理論大師",
        role: "master",
        specialties: ["child-dev", "social", "psychology"],
      },
    ],
  },
  {
    id: "philosophy-salon",
    title: "後人類思辨沙龍",
    shortTitle: "思辨沙龍",
    templateId: "seminar-salon",
    status: "template-ready",
    phase: 3,
    interiorScale: [16, 14],
    lightingPreset: "cyber-salon",
    tags: ["philosophy", "posthumanism", "existentialism", "debate"],
    summary: "存在主義、後人類主義與賽博格倫理圓桌辯論廳，原生串聯 L-Council 多角度論證。",
    residentNpcs: [
      {
        id: "master-choice",
        name: "抉擇教授",
        title: "存在主義哲學家",
        role: "master",
        specialties: ["philosophy", "existentialism", "debate"],
      },
      {
        id: "master-cyborg",
        name: "義體教授",
        title: "後人類與賽博格理論學者",
        role: "master",
        specialties: ["philosophy", "posthumanism", "debate"],
      },
    ],
  },
];

/**
 * Tag-Matching Reuse Engine:
 * When creating any new course, inspects existing active facilities by tags:
 * - Matching tags reuse existing facilities (and check whether a new specialist NPC should be dispatched).
 * - Unmatched tags signal that a brand-new macro facility should be constructed on the Academy World Map.
 */
export function matchFacilitiesForCourse(
  requiredTags: FacilityTag[],
  activeOnly = true,
): FacilityMatchResult {
  const pool = activeOnly
    ? CAMPUS_FACILITIES.filter((f) => f.status === "active")
    : CAMPUS_FACILITIES;

  const covered = new Set<FacilityTag>();
  const reusedFacilities: FacilityMatchResult["reusedFacilities"] = [];

  for (const facility of pool) {
    const matchedTags = requiredTags.filter((t) => facility.tags.includes(t));
    if (matchedTags.length === 0) continue;
    matchedTags.forEach((t) => covered.add(t));

    const coveredByNpc = new Set<FacilityTag>();
    for (const npc of facility.residentNpcs) {
      npc.specialties.forEach((s) => coveredByNpc.add(s));
    }
    const missingSpecialties = matchedTags.filter((t) => !coveredByNpc.has(t));
    reusedFacilities.push({
      facility,
      matchedTags,
      needsNewNpc: missingSpecialties.length > 0,
      missingSpecialties,
    });
  }

  const missingTags = requiredTags.filter((t) => !covered.has(t));
  let recommendedNewFacilityTitle: string | null = null;
  const matchedNpcs = new Set<string>();

  const GENERIC_TAGS = new Set<FacilityTag>(["compute", "theory", "math", "latex", "algorithm", "flow-diagram"]);
  const domainSpecificTags = requiredTags.filter((t) => !GENERIC_TAGS.has(t));
  const npcMatchTags = domainSpecificTags.length > 0 ? domainSpecificTags : requiredTags;

  for (const r of reusedFacilities) {
    for (const npc of r.facility.residentNpcs) {
      if (npc.role === "master" && npc.specialties.some((s) => npcMatchTags.includes(s))) {
        matchedNpcs.add(npc.name);
      }
    }
  }

  if (missingTags.length > 0) {
    const planned = CAMPUS_FACILITIES.find(
      (f) => (f.status === "planned" || f.status === "template-ready") && missingTags.some((t) => f.tags.includes(t)),
    );
    recommendedNewFacilityTitle = planned?.title ?? "專屬學科實驗館";
    if (planned) {
      for (const npc of planned.residentNpcs) {
        if (npc.role === "master") matchedNpcs.add(npc.name);
      }
    }
  }

  return {
    reusedFacilities,
    missingTags,
    recommendedNewFacilityTitle,
    recommendedNpcs: Array.from(matchedNpcs),
  };
}

export const COURSE_REQUIRED_TAGS: Record<string, FacilityTag[]> = {
  "k8s-campaign": ["compute", "k8s", "flow-diagram", "theory"],
  "kuberay-campaign": ["compute", "kuberay", "gpu-cluster", "flow-diagram"],
  "robotics-control": ["robotics", "mechanics", "actuators", "materials", "fluid", "compute", "rl-training", "math", "latex"],
  "ai-cluster-infra": ["compute", "gpu-cluster", "llm-infra", "math", "latex", "algorithm"],
  "llm-architecture": ["compute", "llm-infra", "math", "latex", "algorithm", "flow-diagram"],
  "child-development": ["child-dev", "cognitive", "social", "theory"],
  "japanese-immersion": ["language", "japanese", "roleplay"],
  "psychology-core": ["psychology", "cognitive", "social", "theory"],
  "posthuman-philosophy": ["philosophy", "posthumanism", "existentialism", "debate"],
};

export {
  CAMPUS_BUILDINGS,
  CAMPUS_ROAD_GRAPH,
  DEFAULT_CAMPUS_MAP,
  canonicalCampusBuildingId,
  findBuildingSpec,
} from "./roadGraph";
