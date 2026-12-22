import type {
  BlueprintValidationReport,
  BuildingInteriorAnchor,
  DistrictBlueprint,
  LayoutPreset,
  PlacedPiece,
} from "../../../contracts/types";

export interface DistrictOption {
  id: string;
  title: string;
  shortTitle: string;
  topicSummary: string;
  domain: "systems" | "robotics" | "ai" | "custom";
  defaultLayout: LayoutPreset;
  accent: string;
  manifest?: {
    requiredTags: string[];
    templateKind?: "observation-lab" | "immersion-street" | "seminar-salon" | "generic-seminar";
    facilityTitle?: string;
    residentNpcName?: string;
    residentNpcRole?: string;
  };
  /** Permanent axial hex coordinate [q, r] on the infinite Academy City map (never shifts when other districts are deleted!) */
  hexCoord?: [number, number];
  buildings: Array<{
    id: string;
    stageId: string;
    title: string;
    topic?: string;
    powerState: "cleared" | "lit" | "dim" | "alert";
  }>;
}

export const DEFAULT_DISTRICTS: DistrictOption[] = [
  {
    id: "k8s-campaign",
    title: "Kubernetes 容器調度",
    shortTitle: "Kubernetes",
    topicSummary: "控制平面 · YAML · Pod · 自癒 · Service · DNS",
    domain: "systems",
    defaultLayout: "linear-avenue",
    accent: "#38BDF8",
    hexCoord: [-1, 0],
    buildings: [
      { id: "d01", stageId: "k8s-01-why-k8s-architecture", title: "調度塔", topic: "控制平面與工作節點架構", powerState: "alert" },
      { id: "d02", stageId: "k8s-02-yaml-declarative-apply", title: "宣告工坊", topic: "宣告式 YAML 與 apply", powerState: "lit" },
      { id: "d03", stageId: "k8s-04-pod-anatomy", title: "容器機房", topic: "Pod 最小調度與共享網路", powerState: "lit" },
      { id: "d04", stageId: "k8s-07-replicaset-healing-scale", title: "自癒實驗室", topic: "ReplicaSet 自癒與擴縮", powerState: "dim" },
      { id: "d05", stageId: "k8s-10-service-clusterip-endpoints", title: "閘道橋", topic: "Service 固定入口與 Endpoints", powerState: "dim" },
      { id: "d06", stageId: "k8s-12-coredns-microservices", title: "邊界穹頂", topic: "CoreDNS 微服務名稱解析", powerState: "dim" },
    ],
  },
  {
    id: "kuberay-campaign",
    title: "KubeRay 分散式算力",
    shortTitle: "KubeRay",
    topicSummary: "RayCluster · 物件儲存 · 自動伸縮 · 推論服務",
    domain: "systems",
    defaultLayout: "linear-avenue",
    accent: "#A3FF12",
    hexCoord: [1, 0],
    buildings: [
      { id: "r01", stageId: "ray-01", title: "主節點港塔", topic: "RayCluster 與 Head 節點架構", powerState: "alert" },
      { id: "r02", stageId: "ray-02", title: "物件儲存艙", topic: "Plasma 共享記憶體零拷貝", powerState: "lit" },
      { id: "r03", stageId: "ray-03", title: "自動伸縮塢", topic: "Worker 群組自動擴縮調度", powerState: "dim" },
      { id: "r04", stageId: "ray-04", title: "推論服務橋", topic: "Ray Serve 線上推論部署", powerState: "dim" },
    ],
  },
];

export const COURSE_TEMPLATES: DistrictOption[] = [
  {
    id: "robotics-control",
    title: "機器人控制工程",
    shortTitle: "機器人控制",
    topicSummary: "運動學 · PID 阻尼 · 動力學 · MPC · 強化學習",
    domain: "robotics",
    defaultLayout: "branching-campus",
    accent: "#F59E0B",
    buildings: [
      { id: "rob01", stageId: "rob-01-kinematics-vocab", title: "關節自由度站", topic: "自由度與正運動學（FK）", powerState: "lit" },
      { id: "rob02", stageId: "rob-02-pid-microlab", title: "阻尼實驗室", topic: "PID 閉迴路與微分阻尼", powerState: "dim" },
      { id: "rob03", stageId: "rob-03-dynamics-build", title: "動力學工坊", topic: "剛體動力學與重力前饋補償", powerState: "dim" },
      { id: "rob04", stageId: "rob-04-mpc-debug", title: "軌跡調度台", topic: "模型預測控制（MPC）調度", powerState: "dim" },
      { id: "rob05", stageId: "rob-05-wbc-frontier", title: "全身控制廳", topic: "足式與人形全身控制（WBC）", powerState: "dim" },
      { id: "rob06", stageId: "rob-side-rl-sim2real", title: "強化學習艙", topic: "RL 策略與 Sim-to-Real 遷移", powerState: "dim" },
    ],
  },
  {
    id: "ai-cluster-infra",
    title: "AI 訓練叢集架構",
    shortTitle: "AI 訓練叢集",
    topicSummary: "GPU 拓撲 · NVLink / IB · 分散訓練 · 推論排程",
    domain: "ai",
    defaultLayout: "central-plaza",
    accent: "#22D3EE",
    buildings: [
      { id: "ai01", stageId: "ai-01-gpu-topology", title: "GPU 算力塔", topic: "多卡 GPU 節點與記憶體頻寬", powerState: "lit" },
      { id: "ai02", stageId: "ai-02-nvlink-ib", title: "高速互連廳", topic: "NVLink 與 InfiniBand 通訊拓撲", powerState: "dim" },
      { id: "ai03", stageId: "ai-03-distributed-train", title: "分散訓練艙", topic: "資料／張量／管線並行訓練", powerState: "dim" },
      { id: "ai04", stageId: "ai-04-inference-serve", title: "推論排程站", topic: "KV Cache 與動態批次推論排程", powerState: "dim" },
    ],
  },
  {
    id: "llm-architecture",
    title: "大型語言模型原理",
    shortTitle: "語言模型",
    topicSummary: "Transformer · Attention · 訓練 · KV Cache · 推理",
    domain: "ai",
    defaultLayout: "central-plaza",
    accent: "#60A5FA",
    buildings: [
      { id: "llm01", stageId: "llm-01-token-embed", title: "詞元嵌入站", topic: "Tokenization 與高維詞向量空間", powerState: "lit" },
      { id: "llm02", stageId: "llm-02-attention", title: "注意力講堂", topic: "Self-Attention 與多頭矩陣運算", powerState: "dim" },
      { id: "llm03", stageId: "llm-03-pretrain-rlhf", title: "對齊訓練艙", topic: "預訓練、指令微調與偏好對齊", powerState: "dim" },
      { id: "llm04", stageId: "llm-04-inference", title: "量化推論台", topic: "KV Cache、FP8 量化與長上下文", powerState: "dim" },
    ],
  },
  {
    id: "child-development",
    title: "兒童發展六大面向",
    shortTitle: "兒童發展",
    topicSummary: "粗大動作 · 精細動作 · 語言表達 · 語言理解 · 認知 · 情緒",
    domain: "custom",
    defaultLayout: "central-plaza",
    accent: "#34D399",
    buildings: [
      { id: "cd01", stageId: "cd-01-gross-motor", title: "粗大動作室", topic: "粗大動作與姿勢平衡里程碑", powerState: "lit" },
      { id: "cd02", stageId: "cd-02-fine-motor", title: "精細動作室", topic: "手眼協調與精細抓握發展", powerState: "dim" },
      { id: "cd03", stageId: "cd-03-expressive-lang", title: "語言表達室", topic: "語言表達、構音與敘事能力", powerState: "dim" },
      { id: "cd04", stageId: "cd-04-receptive-lang", title: "語言理解室", topic: "語言理解、指令接收與語用", powerState: "dim" },
      { id: "cd05", stageId: "cd-05-cognitive", title: "認知發展室", topic: "皮亞傑認知階段與物體恆存", powerState: "dim" },
      { id: "cd06", stageId: "cd-06-emotion", title: "情緒依附室", topic: "依附安全感、情緒辨識與調節", powerState: "dim" },
    ],
  },
  {
    id: "japanese-immersion",
    title: "日語情境實戰",
    shortTitle: "日語學習",
    topicSummary: "基礎語法 · 車站問路 · 咖啡館 · 研究室敬語",
    domain: "custom",
    defaultLayout: "linear-avenue",
    accent: "#F472B6",
    buildings: [
      { id: "jp01", stageId: "jp-01-station", title: "車站票口", topic: "基礎句型與交通問路對話", powerState: "lit" },
      { id: "jp02", stageId: "jp-02-cafe", title: "街角咖啡館", topic: "點餐寒暄與日常聽說反應", powerState: "dim" },
      { id: "jp03", stageId: "jp-03-lab", title: "研究室討論", topic: "敬語表達與技術討論情境", powerState: "dim" },
      { id: "jp04", stageId: "jp-04-reading", title: "日文閱讀室", topic: "助詞脈絡與長句結構拆解", powerState: "dim" },
    ],
  },
  {
    id: "psychology-core",
    title: "個體與社會心理學",
    shortTitle: "心理學",
    topicSummary: "認知偏誤 · 記憶與動機 · 社會從眾 · 群體決策",
    domain: "custom",
    defaultLayout: "central-plaza",
    accent: "#A78BFA",
    buildings: [
      { id: "psy01", stageId: "psy-01-cognitive-bias", title: "認知偏誤廳", topic: "快思慢想與直覺判斷偏誤", powerState: "lit" },
      { id: "psy02", stageId: "psy-02-memory-emotion", title: "記憶情緒室", topic: "記憶提取、壓力與情緒調節", powerState: "dim" },
      { id: "psy03", stageId: "psy-03-social-influence", title: "社會互動廳", topic: "從眾效應、歸因偏誤與說服", powerState: "dim" },
      { id: "psy04", stageId: "psy-04-group-dynamics", title: "群體決策室", topic: "群體極化與合作賽局實驗", powerState: "dim" },
    ],
  },
  {
    id: "posthuman-philosophy",
    title: "後人類與存在主義哲學",
    shortTitle: "賽博哲學",
    topicSummary: "存在主義 · 自由與責任 · 賽博格宣言 · 後人類意識",
    domain: "custom",
    defaultLayout: "central-plaza",
    accent: "#E879F9",
    buildings: [
      { id: "phi01", stageId: "phi-01-existentialism", title: "存在主義廳", topic: "沙特：存在先於本質與自由選擇", powerState: "lit" },
      { id: "phi02", stageId: "phi-02-cyborg", title: "賽博格沙龍", topic: "哈拉維：人機邊界與身體政治", powerState: "dim" },
      { id: "phi03", stageId: "phi-03-posthuman", title: "後人類論壇", topic: "意識上傳、增強倫理與技術奇點", powerState: "dim" },
      { id: "phi04", stageId: "phi-04-cyberpunk", title: "夜城倫理廳", topic: "高科技低生活與演算法主體性", powerState: "dim" },
    ],
  },
];

export const DISTRICT_OPTIONS: DistrictOption[] = [...DEFAULT_DISTRICTS, ...COURSE_TEMPLATES];

const WHITELIST = new Set([
  "road.asphalt-straight",
  "road.sidewalk-slate",
  "road.plaza-hex",
  "floor.interior-tech",
  "floor.interior-warm",
  "wall.concrete-cyber",
  "wall.titanium-panel",
  "wall.glass-facade",
  "wall.warm-stone",
  "shell.open-portal",
  "shell.roof-slab",
  "shell.signboard",
  "shell.power-strip",
  "equip.control-hub",
  "equip.server-rack",
  "equip.holo-console",
  "equip.lab-bench",
  "equip.medical-scanner",
  "equip.bookshelf",
  "prop.street-lamp",
  "prop.guide-strip",
  "prop.plaza-pillar",
]);

const WALKABLE_FLOOR = new Set([
  "road.asphalt-straight",
  "road.sidewalk-slate",
  "road.plaza-hex",
  "floor.interior-tech",
  "floor.interior-warm",
]);

const EXTERIOR_ROAD = new Set([
  "road.asphalt-straight",
  "road.sidewalk-slate",
  "road.plaza-hex",
]);

const BLOCKING_Y1 = new Set([
  "wall.concrete-cyber",
  "wall.titanium-panel",
  "wall.glass-facade",
  "wall.warm-stone",
  "equip.control-hub",
  "equip.server-rack",
  "equip.holo-console",
  "equip.lab-bench",
  "equip.medical-scanner",
  "equip.bookshelf",
  "prop.street-lamp",
  "prop.plaza-pillar",
]);

export function validateBlueprintClient(bp: DistrictBlueprint): BlueprintValidationReport {
  const unknownPieces: string[] = [];
  const overlapCells: Array<[number, number, number]> = [];
  const occupied = new Set<string>();
  const groundWalkable = new Set<string>();
  const groundBlocked = new Set<string>();
  const exteriorRoads = new Set<string>();
  let invalidRotations = 0;
  let outOfBoundsPieces = 0;

  for (const p of bp.pieces) {
    if (p.x < 0 || p.x >= bp.gridWidth || p.z < 0 || p.z >= bp.gridDepth || p.y < 0) {
      outOfBoundsPieces++;
    }
    if (![0, 90, 180, 270].includes(p.rot)) {
      invalidRotations++;
    }
    if (!WHITELIST.has(p.pieceId)) {
      unknownPieces.push(p.pieceId);
      continue;
    }
    const k3 = `${p.x},${p.y},${p.z}`;
    if (occupied.has(k3)) overlapCells.push([p.x, p.y, p.z]);
    occupied.add(k3);
    const k2 = `${p.x},${p.z}`;
    if (p.y === 0 && WALKABLE_FLOOR.has(p.pieceId)) {
      groundWalkable.add(k2);
      if (EXTERIOR_ROAD.has(p.pieceId)) exteriorRoads.add(k2);
    }
    if (p.y === 1 && BLOCKING_Y1.has(p.pieceId)) {
      groundBlocked.add(k2);
    }
  }

  const passable = (x: number, z: number) => groundWalkable.has(`${x},${z}`) && !groundBlocked.has(`${x},${z}`);

  const blockedDoors: string[] = [];
  for (const b of bp.buildings) {
    const [dx, dz] = b.doorCell;
    const [ax, az] = b.approachCell;
    if (!passable(dx, dz) || !passable(ax, az) || !exteriorRoads.has(`${ax},${az}`)) {
      blockedDoors.push(b.buildingId);
    }
  }

  const visited = new Set<string>();
  const queue: Array<[number, number]> = [];
  if (passable(bp.spawnCell[0], bp.spawnCell[1])) {
    visited.add(`${bp.spawnCell[0]},${bp.spawnCell[1]}`);
    queue.push(bp.spawnCell);
  }
  while (queue.length > 0) {
    const [cx, cz] = queue.shift()!;
    for (const [nx, nz] of [
      [cx + 1, cz],
      [cx - 1, cz],
      [cx, cz + 1],
      [cx, cz - 1],
    ]) {
      const k = `${nx},${nz}`;
      if (passable(nx, nz) && !visited.has(k)) {
        visited.add(k);
        queue.push([nx, nz]);
      }
    }
  }

  let reachableBuildings = 0;
  let reachableFixtures = 0;
  let totalFixtures = 0;
  const unreachableTargets: string[] = [];

  for (const b of bp.buildings) {
    const ok =
      visited.has(`${b.doorCell[0]},${b.doorCell[1]}`) &&
      visited.has(`${b.interiorCenter[0]},${b.interiorCenter[1]}`);
    if (ok) reachableBuildings++;
    else unreachableTargets.push(`building:${b.buildingId}`);

    for (const f of b.fixtures) {
      totalFixtures++;
      if (visited.has(`${f.standCell[0]},${f.standCell[1]}`)) reachableFixtures++;
      else unreachableTargets.push(`fixture:${b.buildingId}:${f.id}`);
    }
  }

  return {
    passed:
      unknownPieces.length === 0 &&
      overlapCells.length === 0 &&
      invalidRotations === 0 &&
      outOfBoundsPieces === 0 &&
      blockedDoors.length === 0 &&
      unreachableTargets.length === 0 &&
      bp.buildings.length > 0,
    totalPieces: bp.pieces.length,
    reachableBuildings,
    totalBuildings: bp.buildings.length,
    reachableFixtures,
    totalFixtures,
    unknownPieces,
    overlapCells,
    invalidRotations,
    outOfBoundsPieces,
    blockedDoors,
    unreachableTargets,
  };
}

interface Slot {
  ox: number;
  oz: number;
  facing: 0 | 90 | 180 | 270;
}

export function buildLocalBlueprint(
  districtOrId: string | DistrictOption,
  preset: LayoutPreset,
  customAccent?: string,
  customSign0?: string,
): DistrictBlueprint {
  const opt =
    typeof districtOrId === "string"
      ? DISTRICT_OPTIONS.find((d) => d.id === districtOrId) ?? DEFAULT_DISTRICTS[0]
      : districtOrId;
  const accent = customAccent || opt.accent;
  const floorPiece = "floor.interior-tech";
  const wallPiece = "wall.titanium-panel";

  const map = new Map<string, PlacedPiece>();
  const put = (p: PlacedPiece) => map.set(`${p.x},${p.y},${p.z}`, p);

  const count = opt.buildings.length;
  let gridWidth = 17;
  let gridDepth = 24;
  let spawnCell: [number, number] = [8, 10];
  let slots: Slot[] = [];

  if (preset === "linear-avenue") {
    const rows = Math.ceil(Math.max(0, count - 1) / 2);
    gridWidth = 17;
    gridDepth = Math.max(20, 12 + rows * 6);
    spawnCell = [8, 8];
    for (let z = 6; z < gridDepth - 1; z++) {
      for (let x = 7; x <= 9; x++) {
        put({ x, y: 0, z, rot: 0, pieceId: x === 8 ? "road.asphalt-straight" : "road.sidewalk-slate" });
      }
    }
    for (let r = 0; r < rows; r++) {
      const dz = 9 + r * 6;
      put({ x: 6, y: 0, z: dz, rot: 0, pieceId: "road.sidewalk-slate" });
      put({ x: 10, y: 0, z: dz, rot: 0, pieceId: "road.sidewalk-slate" });
    }
    slots.push({ ox: 6, oz: 1, facing: 0 });
    for (let i = 1; i < count; i++) {
      const r = Math.floor((i - 1) / 2);
      const oz = 7 + r * 6;
      slots.push((i - 1) % 2 === 0 ? { ox: 1, oz, facing: 90 } : { ox: 11, oz, facing: 270 });
    }
  } else if (preset === "central-plaza") {
    gridWidth = 23;
    gridDepth = 23;
    spawnCell = [11, 11];
    for (let x = 6; x <= 16; x++) {
      for (let z = 6; z <= 16; z++) {
        const isCenter = x >= 8 && x <= 14 && z >= 8 && z <= 14;
        put({ x, y: 0, z, rot: 0, pieceId: isCenter ? "road.plaza-hex" : "road.sidewalk-slate" });
      }
    }
    const candidates: Slot[] = [
      { ox: 9, oz: 1, facing: 0 },
      { ox: 1, oz: 6, facing: 90 },
      { ox: 17, oz: 6, facing: 270 },
      { ox: 1, oz: 12, facing: 90 },
      { ox: 17, oz: 12, facing: 270 },
      { ox: 9, oz: 17, facing: 180 },
    ];
    slots = candidates.slice(0, count);
  } else {
    gridWidth = 25;
    gridDepth = 23;
    spawnCell = [12, 10];
    for (let z = 6; z <= 21; z++) {
      for (let x = 11; x <= 13; x++) {
        put({ x, y: 0, z, rot: 0, pieceId: x === 12 ? "road.asphalt-straight" : "road.sidewalk-slate" });
      }
    }
    for (let x = 2; x <= 22; x++) {
      for (let z = 7; z <= 9; z++) {
        put({ x, y: 0, z, rot: 90, pieceId: z === 8 ? "road.asphalt-straight" : "road.sidewalk-slate" });
      }
    }
    for (const [ax, az] of [
      [4, 6],
      [20, 6],
      [4, 10],
      [20, 10],
      [14, 19],
    ]) {
      put({ x: ax, y: 0, z: az, rot: 0, pieceId: "road.sidewalk-slate" });
    }
    const candidates: Slot[] = [
      { ox: 10, oz: 1, facing: 0 },
      { ox: 2, oz: 1, facing: 0 },
      { ox: 18, oz: 1, facing: 0 },
      { ox: 2, oz: 11, facing: 180 },
      { ox: 18, oz: 11, facing: 180 },
      { ox: 15, oz: 17, facing: 270 },
    ];
    slots = candidates.slice(0, count);
  }

  const buildings: BuildingInteriorAnchor[] = [];

  opt.buildings.forEach((b, index) => {
    const slot = slots[index];
    if (!slot) return;
    const title = index === 0 && customSign0 ? customSign0 : b.title;
    const normalizedPower = b.powerState === "cleared" ? "lit" : b.powerState;
    const tint = normalizedPower === "lit" ? accent : normalizedPower === "alert" ? "#FB7185" : "#64748B";
    const w = 5;
    const d = 5;
    const { ox, oz, facing } = slot;

    const [doorX, doorZ, appX, appZ]: [number, number, number, number] =
      facing === 0
        ? [ox + 2, oz + d - 1, ox + 2, oz + d]
        : facing === 180
          ? [ox + 2, oz, ox + 2, oz - 1]
          : facing === 90
            ? [ox + w - 1, oz + 2, ox + w, oz + 2]
            : [ox, oz + 2, ox - 1, oz + 2];

    for (let dx = 0; dx < w; dx++) {
      for (let dz = 0; dz < d; dz++) {
        const x = ox + dx;
        const z = oz + dz;
        put({ x, y: 0, z, rot: 0, pieceId: floorPiece, buildingId: b.id });
        const edge = dx === 0 || dx === w - 1 || dz === 0 || dz === d - 1;
        if (edge) {
          if (x === doorX && z === doorZ) {
            put({
              x,
              y: 1,
              z,
              rot: facing,
              pieceId: "shell.open-portal",
              tint,
              label: title,
              buildingId: b.id,
              role: "entrance",
            });
            put({
              x,
              y: 2,
              z,
              rot: facing,
              pieceId: "shell.signboard",
              tint,
              label: title,
              buildingId: b.id,
              role: "signboard",
            });
          } else {
            const isEwSide = dx === 0 || dx === w - 1;
            const win = (dx === 2 && (dz === 0 || dz === d - 1)) || (dz === 2 && isEwSide);
            put({
              x,
              y: 1,
              z,
              rot: win && isEwSide ? 90 : 0,
              pieceId: win ? "wall.glass-facade" : wallPiece,
              tint,
              buildingId: b.id,
            });
          }
        }
        if (!(x === doorX && z === doorZ)) {
          put({
            x,
            y: 2,
            z,
            rot: 0,
            pieceId: "shell.roof-slab",
            tint,
            buildingId: b.id,
            role: "roof",
          });
        }
      }
    }

    const isRobotics = opt.domain === "robotics";
    const hubPiece = "equip.control-hub";
    const hubTitle = isRobotics ? "運動學主控台" : "控制平面";
    const hubSummary = isRobotics
      ? "統籌各關節目標軌跡、座標變換與閉迴路增益參數。"
      : "統一接收指令、排程決策並維持叢集期望狀態。";
    const clusterPiece = isRobotics ? "equip.lab-bench" : "equip.server-rack";
    const clusterTitle = isRobotics ? "致動器測試台" : "工作節點";
    const clusterSummary = isRobotics
      ? "觀測關節力矩響應、阻尼衰減與重力補償表現。"
      : "實際執行容器程式並回報健康狀態的運算機群。";

    const layoutCoords =
      facing === 0
        ? {
            hub: [ox + 1, oz + 2] as [number, number],
            racks: [
              [ox + 3, oz + 1] as [number, number],
              [ox + 3, oz + 2] as [number, number],
            ],
            console: [ox + 2, oz + 1] as [number, number],
          }
        : facing === 180
          ? {
              hub: [ox + 3, oz + 2] as [number, number],
              racks: [
                [ox + 1, oz + 2] as [number, number],
                [ox + 1, oz + 3] as [number, number],
              ],
              console: [ox + 2, oz + 3] as [number, number],
            }
          : facing === 90
            ? {
                hub: [ox + 2, oz + 3] as [number, number],
                racks: [
                  [ox + 1, oz + 1] as [number, number],
                  [ox + 2, oz + 1] as [number, number],
                ],
                console: [ox + 1, oz + 2] as [number, number],
              }
            : {
                hub: [ox + 2, oz + 1] as [number, number],
                racks: [
                  [ox + 2, oz + 3] as [number, number],
                  [ox + 3, oz + 3] as [number, number],
                ],
                console: [ox + 3, oz + 2] as [number, number],
              };

    put({
      x: layoutCoords.hub[0],
      y: 1,
      z: layoutCoords.hub[1],
      rot: facing,
      pieceId: hubPiece,
      tint: "#38BDF8",
      label: hubTitle,
      buildingId: b.id,
      role: "primary-hub",
    });

    layoutCoords.racks.forEach((rc, rIdx) => {
      put({
        x: rc[0],
        y: 1,
        z: rc[1],
        rot: facing,
        pieceId: clusterPiece,
        tint: "#F59E0B",
        label: `${clusterTitle} ${rIdx + 1}`,
        buildingId: b.id,
        role: "worker-cluster",
      });
    });

    put({
      x: layoutCoords.console[0],
      y: 1,
      z: layoutCoords.console[1],
      rot: facing,
      pieceId: "equip.holo-console",
      tint: accent,
      label: "全息操作台",
      buildingId: b.id,
      role: "holo-console",
    });

    buildings.push({
      buildingId: b.id,
      stageId: b.stageId,
      title,
      prefab: "control-tower",
      powerState: normalizedPower,
      doorCell: [doorX, doorZ],
      approachCell: [appX, appZ],
      interiorCenter: [ox + 2, oz + 2],
      boundsMin: [ox, oz],
      boundsMax: [ox + w - 1, oz + d - 1],
      fixtures: [
        {
          id: `${b.id}-hub`,
          pieceId: hubPiece,
          role: "primary-hub",
          title: hubTitle,
          summaryZh: hubSummary,
          cell: layoutCoords.hub,
          standCell: [ox + 2, oz + 2],
        },
        {
          id: `${b.id}-workers`,
          pieceId: clusterPiece,
          role: "worker-cluster",
          title: clusterTitle,
          summaryZh: clusterSummary,
          cell: layoutCoords.racks[0],
          standCell: [ox + 2, oz + 2],
        },
        {
          id: `${b.id}-console`,
          pieceId: "equip.holo-console",
          role: "holo-console",
          title: "全息操作台",
          summaryZh: "對照架構流向並直接執行指令手牌。",
          cell: layoutCoords.console,
          standCell: [ox + 2, oz + 2],
        },
      ],
    });
  });

  const bp: DistrictBlueprint = {
    schema: "lore.course.blueprint/1",
    districtId: opt.id,
    title: opt.title,
    layoutPreset: preset,
    gridWidth,
    gridDepth,
    cellSizeM: 2.0,
    spawnCell,
    spawnYawDeg: 0,
    skyAsset: "skies/sky-night.png",
    accentColor: accent,
    pieces: Array.from(map.values()),
    buildings,
    validation: {
      passed: false,
      totalPieces: 0,
      reachableBuildings: 0,
      totalBuildings: 0,
      reachableFixtures: 0,
      totalFixtures: 0,
      unknownPieces: [],
      overlapCells: [],
      invalidRotations: 0,
      outOfBoundsPieces: 0,
      blockedDoors: [],
      unreachableTargets: [],
    },
  };
  bp.validation = validateBlueprintClient(bp);
  return bp;
}

export async function fetchDistrictBlueprint(
  districtOrId: string | DistrictOption,
  preset: LayoutPreset,
  customAccent?: string,
  customSign0?: string,
): Promise<{ blueprint: DistrictBlueprint; source: "server" | "local" }> {
  const districtId = typeof districtOrId === "string" ? districtOrId : districtOrId.id;
  const isBuiltinServerPack = districtId === "k8s-campaign" || districtId === "kuberay-campaign";
  if (!customAccent && !customSign0 && isBuiltinServerPack) {
    try {
      const res = await fetch(`/api/districts/${encodeURIComponent(districtId)}/blueprint?layout=${encodeURIComponent(preset)}`);
      if (res.ok) {
        const data = (await res.json()) as DistrictBlueprint;
        if (data?.schema === "lore.course.blueprint/1") {
          return { blueprint: data, source: "server" };
        }
      }
    } catch {
      // Offline / static preview fallback
    }
  }
  return {
    blueprint: buildLocalBlueprint(districtOrId, preset, customAccent, customSign0),
    source: "local",
  };
}
