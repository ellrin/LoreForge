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
  domain: "systems" | "medical" | "robotics";
  defaultLayout: LayoutPreset;
  accent: string;
  buildings: Array<{
    id: string;
    stageId: string;
    title: string;
    powerState: "lit" | "dim" | "alert";
  }>;
}

export const DISTRICT_OPTIONS: DistrictOption[] = [
  {
    id: "k8s-campaign",
    title: "容器調度特區",
    shortTitle: "容器調度",
    domain: "systems",
    defaultLayout: "linear-avenue",
    accent: "#A3FF12",
    buildings: [
      { id: "d01", stageId: "k8s-01-why-k8s-architecture", title: "調度塔", powerState: "lit" },
      { id: "d02", stageId: "k8s-02-yaml-declarative-apply", title: "宣告工坊", powerState: "lit" },
      { id: "d03", stageId: "k8s-04-pod-anatomy", title: "容器機房", powerState: "dim" },
      { id: "d04", stageId: "k8s-07-replicaset-healing-scale", title: "自癒實驗室", powerState: "alert" },
      { id: "d05", stageId: "k8s-10-service-clusterip-endpoints", title: "閘道橋", powerState: "dim" },
      { id: "d06", stageId: "k8s-12-coredns-microservices", title: "邊界穹頂", powerState: "dim" },
    ],
  },
  {
    id: "kuberay-campaign",
    title: "算力港灣特區",
    shortTitle: "算力港灣",
    domain: "systems",
    defaultLayout: "linear-avenue",
    accent: "#38BDF8",
    buildings: [
      { id: "r01", stageId: "ray-01", title: "主節點港塔", powerState: "lit" },
      { id: "r02", stageId: "ray-02", title: "物件儲存艙", powerState: "lit" },
      { id: "r03", stageId: "ray-03", title: "自動伸縮塢", powerState: "dim" },
      { id: "r04", stageId: "ray-04", title: "推論服務橋", powerState: "alert" },
    ],
  },
  {
    id: "robotics-control",
    title: "機器人控制特區",
    shortTitle: "機器人控制",
    domain: "robotics",
    defaultLayout: "branching-campus",
    accent: "#F59E0B",
    buildings: [
      { id: "rob01", stageId: "rob-01-kinematics-vocab", title: "關節自由度站", powerState: "lit" },
      { id: "rob02", stageId: "rob-02-pid-microlab", title: "阻尼實驗室", powerState: "lit" },
      { id: "rob03", stageId: "rob-03-dynamics-build", title: "動力學工坊", powerState: "dim" },
      { id: "rob04", stageId: "rob-04-mpc-debug", title: "軌跡調度台", powerState: "alert" },
      { id: "rob05", stageId: "rob-05-wbc-frontier", title: "全身控制廳", powerState: "dim" },
      { id: "rob06", stageId: "rob-side-rl-sim2real", title: "強化學習艙", powerState: "dim" },
    ],
  },
  {
    id: "medical-imaging",
    title: "醫學影像特區",
    shortTitle: "醫學影像",
    domain: "medical",
    defaultLayout: "central-plaza",
    accent: "#2DD4BF",
    buildings: [
      { id: "m01", stageId: "med-01", title: "斷層閱片館", powerState: "lit" },
      { id: "m02", stageId: "med-02", title: "解剖對照室", powerState: "lit" },
      { id: "m03", stageId: "med-03", title: "鑑別診斷廳", powerState: "dim" },
      { id: "m04", stageId: "med-04", title: "病例研究館", powerState: "dim" },
    ],
  },
];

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
  districtId: string,
  preset: LayoutPreset,
  customAccent?: string,
  customSign0?: string,
): DistrictBlueprint {
  const opt = DISTRICT_OPTIONS.find((d) => d.id === districtId) ?? DISTRICT_OPTIONS[0];
  const accent = customAccent || opt.accent;
  const floorPiece = opt.domain === "medical" ? "floor.interior-tech" : "floor.interior-tech";
  const wallPiece = opt.domain === "medical" ? "wall.warm-stone" : "wall.titanium-panel";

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
    const tint = b.powerState === "lit" ? accent : b.powerState === "alert" ? "#FB7185" : "#64748B";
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

    const isMed = opt.domain === "medical";
    const hubPiece = isMed ? "equip.medical-scanner" : "equip.control-hub";
    const hubTitle = isMed ? "影像判讀主台" : "控制平面";
    const hubSummary = isMed
      ? "檢視多平面斷層切片，定位並比對核心病灶區域。"
      : "統一接收指令、排程決策並維持叢集期望狀態。";
    const clusterPiece = isMed ? "equip.lab-bench" : "equip.server-rack";
    const clusterTitle = isMed ? "對照樣本台" : "工作節點";
    const clusterSummary = isMed
      ? "並排比對正常與異常切片的灰階密度與解剖邊界。"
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
      powerState: b.powerState,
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
  districtId: string,
  preset: LayoutPreset,
  customAccent?: string,
  customSign0?: string,
): Promise<{ blueprint: DistrictBlueprint; source: "server" | "local" }> {
  if (!customAccent && !customSign0 && districtId !== "medical-imaging") {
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
    blueprint: buildLocalBlueprint(districtId, preset, customAccent, customSign0),
    source: "local",
  };
}
