import type {
  BuildingMassing,
  CampusBuildingSpec,
  CampusCollege,
  CampusMap,
  ClassroomTemplateId,
  RoadEdge,
  RoadGraph,
  RoadNode,
} from "../../../contracts/types";

export const CAMPUS_GRID_COLS = 6;
export const CAMPUS_GRID_ROWS = 4;
export const CAMPUS_BLOCK_SPACING_M = 28;
/** Paved university boulevard width (carriageway + tree-lined promenades), metres. */
export const CAMPUS_ROAD_WIDTH_M = 12;
/** Street-view sculpture scale applied to every hall exterior (collision + door follow it). */
export const CAMPUS_BUILDING_VISUAL_SCALE = 1.3;
/** Playable boundary: outer road edges + a 3–5 m perimeter promenade. */
export const CAMPUS_PLAYABLE_MIN: [number, number] = [-93, -67];
export const CAMPUS_PLAYABLE_MAX: [number, number] = [93, 67];

export const LEGACY_FACILITY_ALIASES: Record<string, string> = {
  "language-quarter": "dept-lang",
  "mind-dev-lab": "dept-psy",
  "philosophy-salon": "dept-phil",
  datacenter: "supercompute-datacenter",
  lecture: "digital-lecture-hall",
  robotics: "robotics-foundry",
  homebase: "home-base",
};

export function canonicalCampusBuildingId(raw: string): string {
  const k = raw.trim();
  return LEGACY_FACILITY_ALIASES[k] ?? k;
}

export function sceneViewForBuilding(
  buildingId: string,
): "homebase" | "datacenter" | "lecture" | "robotics" | "template" {
  const id = canonicalCampusBuildingId(buildingId);
  if (id === "home-base") return "homebase";
  if (id === "supercompute-datacenter") return "datacenter";
  if (id === "digital-lecture-hall") return "lecture";
  if (id === "robotics-foundry") return "robotics";
  return "template";
}

// Compact tuple schema synced with crs_core::facilities::default_campus_map():
// [id, alias, code, title, short, college, col, row, w, d, h, floors, massing, tpl, tempK, hex, view, chart, prop, npc, tagsCsv]
type RowTuple = readonly [
  string, string | undefined, string, string, string, CampusCollege,
  number, number, number, number, number, number,
  BuildingMassing, ClassroomTemplateId, number, string,
  string, string, string, string, string,
];

const ROWS: readonly RowTuple[] = [
  ["dept-ce", undefined, "CE", "土木館", "土木館", "engineering", 0, 0, 7.4, 5.6, 5.2, 2, "workshop", "engineering-lab", 4600, "#D97706", "bridge-truss-yard", "truss-stress-diagram", "suspension-bridge-rig", "結構工程教授", "civil-engineering,structural-mechanics,geotechnical"],
  ["dept-me", undefined, "ME", "機械館", "機械館", "engineering", 1, 0, 7.6, 5.8, 5.4, 2, "workshop", "engineering-lab", 3800, "#F59E0B", "foundry-courtyard", "gear-kinematics-cutaway", "articulated-robot-arm", "機械設計教授", "mechanical-engineering,thermodynamics,cad-cam"],
  ["dept-che", undefined, "ChE", "化工館", "化工館", "engineering", 2, 0, 7.2, 5.6, 6.4, 3, "slab", "observation-lab", 5200, "#14B8A6", "piping-terrace", "distillation-flowsheet", "glass-reactor-column", "製程工程教授", "chemical-engineering,process-control,transport-phenomena"],
  ["dept-mse", undefined, "MSE", "材料館", "材料館", "engineering", 3, 0, 7.2, 5.6, 6.2, 3, "slab", "observation-lab", 5400, "#06B6D4", "clean-plaza", "phase-diagram-wall", "crystal-lattice-model", "材料科學教授", "materials-science,metallurgy,crystallography"],
  ["dept-phys", undefined, "PHY", "物理館", "物理館", "science", 4, 0, 7.0, 5.8, 7.4, 3, "tower", "observation-lab", 5600, "#60A5FA", "observatory-sky", "maxwell-feynman-wall", "optical-interferometer", "物理教授", "physics,earth-science,quantum-mechanics,electromagnetism"],
  ["dept-chem", undefined, "CHM", "化學館", "化學館", "science", 5, 0, 7.2, 5.6, 6.4, 3, "slab", "observation-lab", 5800, "#2DD4BF", "botanical-east", "periodic-orbital-chart", "molecular-hood-bench", "化學教授", "chemistry,organic-synthesis,spectroscopy"],

  ["dept-math", undefined, "MTH", "數學館", "數學館", "science", 0, 1, 7.4, 5.6, 6.2, 3, "courtyard", "lecture-hall", 5000, "#818CF8", "bamboo-courtyard", "riemann-surface-formulas", "minimal-surface-sculpture", "數學教授", "pure-math,linear-algebra,probability,calculus"],
  ["dept-photonics-semi", undefined, "OE", "光電與半導體館", "光電半導體", "eecs", 1, 1, 7.2, 5.8, 7.6, 3, "tower", "compute-lab", 6200, "#38BDF8", "cleanroom-atrium", "wafer-lithography-map", "silicon-wafer-probe", "半導體教授", "photonics,semiconductor,ic-design,wafer-physics"],
  ["supercompute-datacenter", undefined, "01", "超級運算機房", "運算機房", "shared", 2, 1, 7.8, 5.8, 5.2, 2, "workshop", "compute-lab", 6500, "#58D9F5", "cooling-louvers", "cluster-topology-wall", "dual-rack-gpu-spine", "塔台與流光教授", "compute-cluster,k8s,kuberay,gpu-training,llm-infra,rl-training"],
  ["digital-lecture-hall", undefined, "02", "綜合講堂", "綜合講堂", "shared", 3, 1, 8.0, 5.8, 5.6, 2, "courtyard", "lecture-hall", 4200, "#A6C9FF", "palm-boulevard", "chalkboard-derivation-wall", "tiered-lecture-podium", "梯度與軌跡教授", "algorithm-board,latex-math,flow-diagram,theory-seminar,control-theory"],
  ["robotics-foundry", undefined, "03", "Physical AI 館", "Physical AI", "interdisciplinary", 4, 1, 7.8, 5.8, 5.4, 2, "workshop", "engineering-lab", 3900, "#EDAE5D", "gantry-skyline", "sim2real-kinematics-wall", "quadruped-test-gantry", "軌跡與步態教授", "robotics-brain,robotics-motor,robotics-joint,robotics-locomotion,materials-mechanics,fluid-mechanics,fuzzy-control"],
  ["dept-csie", undefined, "CSIE", "資工館", "資工館", "eecs", 5, 1, 7.4, 5.8, 8.2, 4, "tower", "compute-lab", 6400, "#A3FF12", "glass-skybridge", "distributed-dag-topology", "dual-terminal-cluster-wall", "系統架構教授", "csie,distributed-systems,systems-programming,k8s,kuberay,ai-systems"],

  ["dept-ee", undefined, "EE", "電機館", "電機館", "eecs", 0, 2, 7.4, 5.6, 6.8, 3, "slab", "engineering-lab", 5600, "#0EA5E9", "antenna-terrace", "bode-circuit-schematic", "oscilloscope-power-bench", "電機控制教授", "electrical-engineering,signal-processing,embedded-systems,control-systems"],
  ["home-base", undefined, "04", "宿舍", "宿舍", "shared", 1, 2, 6.8, 5.2, 4.2, 2, "courtyard", "home-base", 3200, "#F3CC84", "warm-campus-lawn", "study-pinboard-map", "oak-desk-and-bookshelf", "Echo 學伴", "home,wardrobe,review-desk,progress-hub"],
  ["central-library", undefined, "LIB", "總圖書館", "總圖書館", "shared", 2, 2, 8.2, 6.0, 6.8, 3, "courtyard", "generic-seminar", 4000, "#EAB308", "royal-palm-axis", "knowledge-index-wall", "atrium-reading-rotunda", "總圖館員", "library,research-archive,literature-review,knowledge-hub"],
  ["dept-psy", "mind-dev-lab", "PSY", "心理與兒童發展館", "心理兒發館", "science", 3, 2, 7.2, 5.6, 5.0, 2, "courtyard", "observation-lab", 4100, "#34D399", "sunlit-garden", "developmental-stages-chart", "oneway-observation-mirror", "積木與直覺教授", "child-dev-motor,child-dev-language,child-dev-cognition,child-dev-emotion,psychology-individual,psychology-social"],
  ["dept-ls", undefined, "LS", "生命科學館", "生命科學館", "bio-med-agri", 4, 2, 7.2, 5.6, 6.4, 3, "slab", "observation-lab", 5200, "#22C55E", "greenhouse-court", "dna-pathway-diagram", "fluorescence-microscope-bay", "分生教授", "life-science,molecular-biology,genetics,neuroscience"],
  ["dept-med", undefined, "MED", "醫學與公衛館", "醫學公衛館", "bio-med-agri", 5, 2, 7.4, 5.8, 8.0, 4, "tower", "observation-lab", 5900, "#38BDF8", "clinical-courtyard", "anatomical-imaging-wall", "dicom-lightbox-console", "醫學影像教授", "medicine,public-health,medical-imaging,biostatistics"],

  ["dept-lang", "language-quarter", "LNG", "語言文學館", "語言文學館", "humanities", 0, 3, 7.4, 5.6, 5.0, 2, "courtyard", "immersion-street", 3500, "#F472B6", "arcade-lantern-lane", "syntax-pragmatics-board", "immersion-cafe-counter", "佐藤先生", "language-immersion,japanese,dialogue-street,linguistics"],
  ["dept-phil", "philosophy-salon", "PHL", "哲學館", "哲學館", "humanities", 1, 3, 7.2, 5.6, 5.0, 2, "courtyard", "seminar-salon", 3300, "#C084FC", "cypress-cloister", "dialectic-argument-map", "roundtable-debate-dais", "抉擇與義體教授", "philosophy,posthumanism,existentialism,cyberpunk-ethics"],
  ["dept-law", undefined, "LAW", "法律館", "法律館", "social-science", 2, 3, 7.4, 5.6, 6.4, 3, "slab", "generic-seminar", 4400, "#94A3B8", "colonnade-plaza", "precedent-tree-chart", "moot-court-bench", "法學教授", "law,constitutional-law,ai-governance,case-analysis"],
  ["dept-mgmt", undefined, "MGT", "管理館", "管理館", "social-science", 3, 3, 7.4, 5.8, 7.4, 3, "tower", "generic-seminar", 4800, "#F59E0B", "glass-campus-south", "strategy-matrix-board", "case-amphitheater-table", "策略管理教授", "management,strategy,operations,finance"],
  ["dept-econ", undefined, "ECN", "經濟與社會館", "經濟社會館", "social-science", 4, 3, 7.2, 5.6, 6.2, 3, "slab", "seminar-salon", 4300, "#FB7185", "south-promenade", "equilibrium-curves-wall", "policy-roundtable-ring", "經濟學教授", "economics,sociology,game-theory,public-policy"],
  ["dept-agri", undefined, "AGR", "生機與農學館", "生機農學館", "bio-med-agri", 5, 3, 7.4, 5.6, 5.0, 2, "workshop", "observation-lab", 4500, "#84CC16", "experimental-farm", "ecosystem-sensor-chart", "hydroponic-sensor-rig", "生機教授", "agriculture,bio-mechatronics,ecology,smart-farming"],
];

export const CAMPUS_BUILDINGS: CampusBuildingSpec[] = ROWS.map(
  ([id, legacyAlias, code, title, shortTitle, college, gridCol, gridRow, w, d, height, floors, massing, templateId, colorTempK, accentHex, windowView, wallChart, centerpieceProp, npcRoleLabel, tagsCsv]) => {
    const cx = (gridCol - 2.5) * CAMPUS_BLOCK_SPACING_M;
    const cz = (gridRow - 1.5) * CAMPUS_BLOCK_SPACING_M;
    const roadZ = (gridRow + 1 - 2) * CAMPUS_BLOCK_SPACING_M;
    return {
      id,
      legacyAlias,
      code,
      title,
      shortTitle,
      college,
      gridCol,
      gridRow,
      worldCenter: [cx, cz],
      footprint: [w, d],
      height,
      floors,
      massing,
      facing: "south",
      doorWorld: [cx, cz + d / 2 + 0.1],
      roadApproachWorld: [cx, roadZ],
      roadEdgeId: `e-h-${gridCol}-${gridRow + 1}`,
      templateId,
      tags: tagsCsv.split(","),
      visualDiff: { colorTempK, accentHex, windowView, wallChart, centerpieceProp, npcRoleLabel },
    };
  },
);

export function buildRoadGraph(buildings: CampusBuildingSpec[]): RoadGraph {
  const nodes: RoadNode[] = [];
  for (let iz = 0; iz <= CAMPUS_GRID_ROWS; iz++) {
    for (let ix = 0; ix <= CAMPUS_GRID_COLS; ix++) {
      nodes.push({
        id: `n-${ix}-${iz}`,
        ix,
        iz,
        x: (ix - CAMPUS_GRID_COLS / 2) * CAMPUS_BLOCK_SPACING_M,
        z: (iz - CAMPUS_GRID_ROWS / 2) * CAMPUS_BLOCK_SPACING_M,
        isPerimeter: ix === 0 || ix === CAMPUS_GRID_COLS || iz === 0 || iz === CAMPUS_GRID_ROWS,
      });
    }
  }
  const byEdge = new Map<string, string[]>();
  for (const b of buildings) {
    const list = byEdge.get(b.roadEdgeId) ?? [];
    list.push(b.id);
    byEdge.set(b.roadEdgeId, list);
  }
  const edges: RoadEdge[] = [];
  for (let iz = 0; iz <= CAMPUS_GRID_ROWS; iz++) {
    for (let ix = 0; ix < CAMPUS_GRID_COLS; ix++) {
      const id = `e-h-${ix}-${iz}`;
      edges.push({ id, fromNodeId: `n-${ix}-${iz}`, toNodeId: `n-${ix + 1}-${iz}`, orientation: "horizontal", lengthM: CAMPUS_BLOCK_SPACING_M, buildingIds: byEdge.get(id) ?? [] });
    }
  }
  for (let ix = 0; ix <= CAMPUS_GRID_COLS; ix++) {
    for (let iz = 0; iz < CAMPUS_GRID_ROWS; iz++) {
      const id = `e-v-${ix}-${iz}`;
      edges.push({ id, fromNodeId: `n-${ix}-${iz}`, toNodeId: `n-${ix}-${iz + 1}`, orientation: "vertical", lengthM: CAMPUS_BLOCK_SPACING_M, buildingIds: byEdge.get(id) ?? [] });
    }
  }
  return {
    schema: "lore.course.road-graph/1",
    cols: CAMPUS_GRID_COLS,
    rows: CAMPUS_GRID_ROWS,
    blockSpacingM: CAMPUS_BLOCK_SPACING_M,
    nodes,
    edges,
    activeCourseEdgeIds: [],
    nextStepEdgeIds: [],
  };
}

export const CAMPUS_ROAD_GRAPH: RoadGraph = buildRoadGraph(CAMPUS_BUILDINGS);

export const DEFAULT_CAMPUS_MAP: CampusMap = {
  schema: "lore.course.campus-map/1",
  cols: CAMPUS_GRID_COLS,
  rows: CAMPUS_GRID_ROWS,
  blockSpacingM: CAMPUS_BLOCK_SPACING_M,
  playableBoundsMin: CAMPUS_PLAYABLE_MIN,
  playableBoundsMax: CAMPUS_PLAYABLE_MAX,
  spawnWorld: [0, 0],
  buildings: CAMPUS_BUILDINGS,
  roadGraph: CAMPUS_ROAD_GRAPH,
};

const BUILDING_BY_ID = new Map<string, CampusBuildingSpec>();
for (const b of CAMPUS_BUILDINGS) {
  BUILDING_BY_ID.set(b.id, b);
  if (b.legacyAlias) BUILDING_BY_ID.set(b.legacyAlias, b);
}

export function findBuildingSpec(id: string): CampusBuildingSpec | undefined {
  return BUILDING_BY_ID.get(canonicalCampusBuildingId(id)) ?? BUILDING_BY_ID.get(id);
}

export interface RoadPathResult {
  nodeIds: string[];
  edgeIds: string[];
  waypoints: Array<[number, number]>;
  totalDistanceM: number;
}

export function nearestRoadNode(pos: [number, number], graph: RoadGraph = CAMPUS_ROAD_GRAPH): RoadNode {
  let best = graph.nodes[0], bestD2 = Infinity;
  for (const n of graph.nodes) {
    const d2 = (n.x - pos[0]) ** 2 + (n.z - pos[1]) ** 2;
    if (d2 < bestD2) { bestD2 = d2; best = n; }
  }
  return best;
}

export function findShortestRoadPath(
  fromPos: [number, number],
  toTarget: [number, number] | string,
  graph: RoadGraph = CAMPUS_ROAD_GRAPH,
): RoadPathResult {
  const targetBuilding = typeof toTarget === "string" ? findBuildingSpec(toTarget) : undefined;
  const endPos: [number, number] = targetBuilding ? targetBuilding.roadApproachWorld : Array.isArray(toTarget) ? toTarget : [0, 0];
  const startNode = nearestRoadNode(fromPos, graph);
  const endNode = nearestRoadNode(endPos, graph);
  const nodeMap = new Map(graph.nodes.map((n) => [n.id, n]));
  const adj = new Map<string, Array<{ to: string; edgeId: string; len: number }>>();
  for (const e of graph.edges) {
    (adj.get(e.fromNodeId) ?? adj.set(e.fromNodeId, []).get(e.fromNodeId)!).push({ to: e.toNodeId, edgeId: e.id, len: e.lengthM });
    (adj.get(e.toNodeId) ?? adj.set(e.toNodeId, []).get(e.toNodeId)!).push({ to: e.fromNodeId, edgeId: e.id, len: e.lengthM });
  }
  const dist = new Map<string, number>([[startNode.id, 0]]);
  const prev = new Map<string, { nodeId: string; edgeId: string }>();
  const unvisited = new Set(graph.nodes.map((n) => n.id));
  while (unvisited.size > 0) {
    let cur: string | null = null, best = Infinity;
    for (const id of unvisited) {
      const d = dist.get(id) ?? Infinity;
      if (d < best) { best = d; cur = id; }
    }
    if (!cur || best === Infinity) break;
    unvisited.delete(cur);
    if (cur === endNode.id) break;
    for (const next of adj.get(cur) ?? []) {
      if (!unvisited.has(next.to)) continue;
      const alt = best + next.len;
      if (alt < (dist.get(next.to) ?? Infinity)) {
        dist.set(next.to, alt);
        prev.set(next.to, { nodeId: cur, edgeId: next.edgeId });
      }
    }
  }
  const nodeIds: string[] = [], edgeIds: string[] = [];
  let cursor = endNode.id;
  while (cursor !== startNode.id) {
    nodeIds.unshift(cursor);
    const step = prev.get(cursor);
    if (!step) break;
    edgeIds.unshift(step.edgeId);
    cursor = step.nodeId;
  }
  nodeIds.unshift(startNode.id);
  if (targetBuilding && !edgeIds.includes(targetBuilding.roadEdgeId)) edgeIds.push(targetBuilding.roadEdgeId);
  const waypoints: Array<[number, number]> = nodeIds
    .map((id) => nodeMap.get(id))
    .filter((n): n is RoadNode => Boolean(n))
    .map((n) => [n.x, n.z]);
  if (targetBuilding) waypoints.push(targetBuilding.roadApproachWorld, targetBuilding.doorWorld);
  return { nodeIds, edgeIds, waypoints, totalDistanceM: dist.get(endNode.id) ?? 0 };
}

export interface CourseRoadLightingPlan {
  orderedCourseEdgeIds: string[];
  nextStepEdgeIds: string[];
  routeBuildingIds: string[];
  nextBuildingId: string | null;
}

export function computeCourseRoadLighting(
  fromPos: [number, number],
  buildingRouteIds: string[],
  nextBuildingId: string | null,
  graph: RoadGraph = CAMPUS_ROAD_GRAPH,
): CourseRoadLightingPlan {
  const canonicalRoute = buildingRouteIds
    .map(canonicalCampusBuildingId)
    .filter((id, idx, arr) => Boolean(findBuildingSpec(id)) && arr.indexOf(id) === idx);
  const canonicalNext = nextBuildingId ? canonicalCampusBuildingId(nextBuildingId) : canonicalRoute[0] ?? null;
  const orderedTargets: string[] = [];
  if (canonicalNext && findBuildingSpec(canonicalNext)) orderedTargets.push(canonicalNext);
  for (const id of canonicalRoute) if (!orderedTargets.includes(id)) orderedTargets.push(id);
  const orderedCourseEdgeIds: string[] = [];
  let nextStepEdgeIds: string[] = [];
  let cursorPos: [number, number] = fromPos;
  orderedTargets.forEach((bid, idx) => {
    const path = findShortestRoadPath(cursorPos, bid, graph);
    if (idx === 0) nextStepEdgeIds = [...path.edgeIds];
    for (const eid of path.edgeIds) if (!orderedCourseEdgeIds.includes(eid)) orderedCourseEdgeIds.push(eid);
    const spec = findBuildingSpec(bid);
    if (spec) cursorPos = spec.roadApproachWorld;
  });
  return { orderedCourseEdgeIds, nextStepEdgeIds, routeBuildingIds: canonicalRoute, nextBuildingId: canonicalNext };
}

let cachedServerCampusMap: CampusMap | null = null;
export async function fetchCampusMapFromServer(): Promise<CampusMap> {
  if (cachedServerCampusMap) return cachedServerCampusMap;
  try {
    const res = await fetch("/api/campus/map", { cache: "no-cache" });
    if (res.ok) {
      const data = (await res.json()) as CampusMap;
      if (data?.schema === "lore.course.campus-map/1" && data.buildings?.length === 24) {
        cachedServerCampusMap = data;
        return data;
      }
    }
  } catch { /* offline fallback */ }
  return DEFAULT_CAMPUS_MAP;
}
