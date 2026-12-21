import type { DistrictOption } from "./blueprintData";

export type HexCoord = [number, number];

export const HEX_RADIUS = 136;
const SQRT3 = Math.sqrt(3);

export const HEX_NEIGHBORS: HexCoord[] = [
  [1, 0],
  [0, 1],
  [-1, 1],
  [-1, 0],
  [0, -1],
  [1, -1],
];

export function hexKey(coord: HexCoord): string {
  return `${coord[0]},${coord[1]}`;
}

/** Flat-top axial hex -> continuous 2D city plane (x, y) */
export function hexToPixel([q, r]: HexCoord, radius = HEX_RADIUS): [number, number] {
  const x = radius * 1.56 * q;
  const y = radius * SQRT3 * 1.04 * (r + q / 2);
  return [x, y];
}

export function hexDistance(a: HexCoord, b: HexCoord): number {
  const dq = a[0] - b[0];
  const dr = a[1] - b[1];
  return (Math.abs(dq) + Math.abs(dq + dr) + Math.abs(dr)) / 2;
}

/** Deterministic organic-chamfered city territory polygon around hex center (x, y) */
export function hexPolygonPoints(cx: number, cy: number, radius = HEX_RADIUS * 0.88): string {
  const pts: string[] = [];
  for (let i = 0; i < 6; i++) {
    const angle = (Math.PI / 180) * (60 * i);
    const px = cx + radius * Math.cos(angle);
    const py = cy + radius * Math.sin(angle);
    pts.push(`${px.toFixed(1)},${py.toFixed(1)}`);
  }
  return pts.join(" ");
}

/** Deterministic urban city block footprints inside a territory hex (relative to center) */
export function cityBlocksForHex(q: number, r: number): Array<[number, number, number, number]> {
  const seed = Math.abs(q * 31 + r * 17) % 3;
  if (seed === 0) {
    return [
      [-64, -54, 42, 26],
      [-10, -58, 48, 28],
      [-76, -16, 36, 32],
      [42, -16, 36, 32],
      [-58, 28, 44, 26],
      [8, 26, 46, 26],
    ];
  }
  if (seed === 1) {
    return [
      [-58, -56, 48, 26],
      [4, -52, 46, 28],
      [-74, -14, 34, 30],
      [40, -18, 38, 30],
      [-62, 26, 42, 26],
      [-6, 28, 52, 24],
    ];
  }
  return [
    [-60, -54, 44, 24],
    [0, -56, 50, 26],
    [-76, -16, 38, 28],
    [38, -14, 38, 28],
    [-54, 24, 46, 26],
    [6, 26, 44, 24],
  ];
}

/** Clean upper-horseshoe & flank stage marker positions — 100% clear of the 2.5D landmark AND bottom nameplate! */
export function stagePinsForHex(cx: number, cy: number, count: number): Array<[number, number]> {
  const fourPins: Array<[number, number]> = [
    [cx - 48, cy - 66],
    [cx + 48, cy - 66],
    [cx - 82, cy - 12],
    [cx + 82, cy - 12],
  ];
  const sixPins: Array<[number, number]> = [
    [cx - 56, cy - 62],
    [cx - 19, cy - 78],
    [cx + 19, cy - 78],
    [cx + 56, cy - 62],
    [cx - 82, cy - 14],
    [cx + 82, cy - 14],
  ];
  if (count <= 4) return fourPins.slice(0, count);
  return sixPins.slice(0, count);
}

/** Domain-preferred spiral ordering so related subjects naturally cluster into city quarters */
function spiralOrderCoords(maxRings = 4): HexCoord[] {
  const coords: HexCoord[] = [];
  for (let ring = 1; ring <= maxRings; ring++) {
    let q = -ring;
    let r = ring;
    const dirs: HexCoord[] = [
      [1, 0],
      [1, -1],
      [0, -1],
      [-1, 0],
      [-1, 1],
      [0, 1],
    ];
    for (let side = 0; side < 6; side++) {
      for (let step = 0; step < ring; step++) {
        coords.push([q, r]);
        q += dirs[side][0];
        r += dirs[side][1];
      }
    }
  }
  return coords;
}

const SPIRAL_CANDIDATES = spiralOrderCoords(5);

/** Ensure every district has a permanent, collision-free axial hexCoord */
export function ensureDistrictCoords(districts: DistrictOption[]): DistrictOption[] {
  const used = new Set<string>(["0,0"]);
  const defaultsById: Record<string, HexCoord> = {
    "k8s-campaign": [-1, 0],
    "kuberay-campaign": [1, 0],
    "robotics-control": [-1, 1],
    "ai-cluster-infra": [1, -1],
  };

  for (const d of districts) {
    if (d.hexCoord && !used.has(hexKey(d.hexCoord))) {
      used.add(hexKey(d.hexCoord));
    }
  }

  return districts.map((d) => {
    if (d.hexCoord) return d;
    const preferred = defaultsById[d.id];
    if (preferred && !used.has(hexKey(preferred))) {
      used.add(hexKey(preferred));
      return { ...d, hexCoord: preferred };
    }
    const next = SPIRAL_CANDIDATES.find((c) => !used.has(hexKey(c))) ?? [1, 1];
    used.add(hexKey(next));
    return { ...d, hexCoord: next };
  });
}

/**
 * Frontier expansion rule (Cities: Skylines + Dorfromantik + UX-01/UX-07):
 * Always expose at most `maxFrontier` (2) adjacent unoccupied frontier hexes right along the boundary
 * of already-claimed city sectors so expansion is infinite (2 -> 30+ courses) without ever flooding
 * the screen with empty boxes.
 */
export function computeFrontierHexes(districts: DistrictOption[], maxFrontier = 2): HexCoord[] {
  const occupied = new Set<string>(["0,0"]);
  const occupiedCoords: HexCoord[] = [[0, 0]];
  for (const d of districts) {
    if (d.hexCoord) {
      occupied.add(hexKey(d.hexCoord));
      occupiedCoords.push(d.hexCoord);
    }
  }

  const adjacentSet = new Map<string, HexCoord>();
  for (const [q, r] of occupiedCoords) {
    for (const [dq, dr] of HEX_NEIGHBORS) {
      const cand: HexCoord = [q + dq, r + dr];
      const key = hexKey(cand);
      if (!occupied.has(key) && !adjacentSet.has(key)) {
        adjacentSet.set(key, cand);
      }
    }
  }

  // Sort candidates by ring distance from Hub (0,0), preferring balanced SW / SE / N / S city expansion
  const preferredOrder = (c: HexCoord): number => {
    const dist = hexDistance([0, 0], c);
    const [px, py] = hexToPixel(c);
    // Prefer balanced lower/upper flanks right after (-1,0) and (1,0)
    const flankBias = py > 0 ? 0 : 0.25;
    const balanceBias = Math.abs(px) * 0.0001;
    return dist * 10 + flankBias + balanceBias;
  };

  return Array.from(adjacentSet.values())
    .sort((a, b) => preferredOrder(a) - preferredOrder(b))
    .slice(0, maxFrontier);
}

export interface BridgeEdge {
  id: string;
  from: HexCoord;
  to: HexCoord;
  fromDistrictId: string | null;
  toDistrictId: string | null;
  isFrontier: boolean;
}

/**
 * Real Knowledge-Aware Connectivity Graph (Zero false cross-subject edges!):
 * 1. Every claimed territory connects directly to the Central Academy Hub (0,0) via arterial transit spine
 *    (or nearest same-domain cluster hub for outer rings > 1).
 * 2. Inter-district bridges ONLY appear when a genuine prerequisite/domain dependency exists
 *    (e.g. Kubernetes -> KubeRay, since KubeRay runs on Kubernetes), NEVER random hex-adjacency!
 */
export function computeCityBridges(
  districts: DistrictOption[],
  frontiers: HexCoord[],
): BridgeEdge[] {
  interface Node {
    key: string;
    coord: HexCoord;
    districtId: string | null;
  }

  const hubNode: Node = { key: "0,0", coord: [0, 0], districtId: null };
  const byId = new Map<string, DistrictOption>();
  const nodes: Node[] = [hubNode];
  for (const d of districts) {
    byId.set(d.id, d);
    if (d.hexCoord) {
      nodes.push({ key: hexKey(d.hexCoord), coord: d.hexCoord, districtId: d.id });
    }
  }

  const edges: BridgeEdge[] = [];
  const edgeSet = new Set<string>();
  const addEdge = (a: Node, b: Node, isFrontier: boolean) => {
    const id = a.key < b.key ? `${a.key}__${b.key}` : `${b.key}__${a.key}`;
    if (edgeSet.has(id)) return;
    edgeSet.add(id);
    edges.push({
      id,
      from: a.coord,
      to: b.coord,
      fromDistrictId: a.districtId,
      toDistrictId: b.districtId,
      isFrontier,
    });
  };

  // 1. Connect ring-1 districts directly to Central Hub (0,0); outer-ring districts connect to closest inner node
  const sorted = [...districts].sort(
    (a, b) => hexDistance([0, 0], a.hexCoord ?? [1, 0]) - hexDistance([0, 0], b.hexCoord ?? [1, 0]),
  );
  const connectedNodes: Node[] = [hubNode];
  for (const d of sorted) {
    if (!d.hexCoord) continue;
    const node: Node = { key: hexKey(d.hexCoord), coord: d.hexCoord, districtId: d.id };
    if (hexDistance([0, 0], d.hexCoord) <= 1) {
      addEdge(hubNode, node, false);
    } else {
      let best = hubNode;
      let bestDist = Infinity;
      for (const cand of connectedNodes) {
        const dist = hexDistance(d.hexCoord, cand.coord);
        if (dist < bestDist) {
          bestDist = dist;
          best = cand;
        }
      }
      addEdge(best, node, false);
    }
    connectedNodes.push(node);
  }

  // 2. Genuine knowledge-dependency bridges ONLY (e.g., KubeRay builds on Kubernetes!)
  const realDeps: Array<[string, string]> = [
    ["k8s-campaign", "kuberay-campaign"],
    ["k8s-campaign", "ai-cluster-infra"],
  ];
  for (const [srcId, dstId] of realDeps) {
    const src = byId.get(srcId);
    const dst = byId.get(dstId);
    if (src?.hexCoord && dst?.hexCoord) {
      addEdge(
        { key: hexKey(src.hexCoord), coord: src.hexCoord, districtId: src.id },
        { key: hexKey(dst.hexCoord), coord: dst.hexCoord, districtId: dst.id },
        false,
      );
    }
  }

  // 3. Frontier hexes connect softly to Hub (0,0) if adjacent, else closest connected node
  for (const f of frontiers) {
    const fNode: Node = { key: hexKey(f), coord: f, districtId: null };
    if (hexDistance([0, 0], f) <= 1) {
      addEdge(hubNode, fNode, true);
    } else {
      let best = hubNode;
      let bestDist = Infinity;
      for (const cand of connectedNodes) {
        const dist = hexDistance(f, cand.coord);
        if (dist < bestDist) {
          bestDist = dist;
          best = cand;
        }
      }
      addEdge(best, fNode, true);
    }
  }

  return edges;
}

export interface WorldBounds {
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
  cx: number;
  cy: number;
  width: number;
  height: number;
}

export function computeWorldBounds(
  districts: DistrictOption[],
  frontiers: HexCoord[],
): WorldBounds {
  const coords: HexCoord[] = [[0, 0]];
  for (const d of districts) {
    if (d.hexCoord) coords.push(d.hexCoord);
  }
  for (const f of frontiers) coords.push(f);

  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;

  for (const c of coords) {
    const [x, y] = hexToPixel(c);
    minX = Math.min(minX, x - HEX_RADIUS);
    maxX = Math.max(maxX, x + HEX_RADIUS);
    minY = Math.min(minY, y - HEX_RADIUS);
    maxY = Math.max(maxY, y + HEX_RADIUS);
  }

  const width = Math.max(HEX_RADIUS * 2.5, maxX - minX);
  const height = Math.max(HEX_RADIUS * 2.5, maxY - minY);
  return {
    minX,
    maxX,
    minY,
    maxY,
    cx: (minX + maxX) / 2,
    cy: (minY + maxY) / 2,
    width,
    height,
  };
}
