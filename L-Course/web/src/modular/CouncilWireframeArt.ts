import * as THREE from "three";
import type { BuildingPrefab, DistrictBlueprint } from "../../../contracts/types";

export interface WireframeMonumentRig {
  group: THREE.Group;
  update: (dt: number, nowSec: number) => void;
  dispose: () => void;
}

function pushCircle(
  pts: number[],
  cx: number,
  cy: number,
  cz: number,
  r: number,
  segs: number,
  dashed = false,
  plane: "xz" | "xy" = "xz",
) {
  for (let i = 0; i < segs; i++) {
    if (dashed && i % 3 === 2) continue;
    const a0 = (i / segs) * Math.PI * 2;
    const a1 = ((i + 1) / segs) * Math.PI * 2;
    if (plane === "xz") {
      pts.push(
        cx + Math.cos(a0) * r,
        cy,
        cz + Math.sin(a0) * r,
        cx + Math.cos(a1) * r,
        cy,
        cz + Math.sin(a1) * r,
      );
    } else {
      pts.push(
        cx + Math.cos(a0) * r,
        cy + Math.sin(a0) * r,
        cz,
        cx + Math.cos(a1) * r,
        cy + Math.sin(a1) * r,
        cz,
      );
    }
  }
}

function pushBoxWire(pts: number[], cx: number, y0: number, cz: number, w: number, h: number, d: number) {
  const hw = w / 2;
  const hd = d / 2;
  const y1 = y0 + h;
  const c = [
    [cx - hw, y0, cz - hd],
    [cx + hw, y0, cz - hd],
    [cx + hw, y0, cz + hd],
    [cx - hw, y0, cz + hd],
    [cx - hw, y1, cz - hd],
    [cx + hw, y1, cz - hd],
    [cx + hw, y1, cz + hd],
    [cx - hw, y1, cz + hd],
  ];
  const edges = [
    [0, 1],
    [1, 2],
    [2, 3],
    [3, 0],
    [4, 5],
    [5, 6],
    [6, 7],
    [7, 4],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
  ];
  for (const [u, v] of edges) {
    pts.push(c[u][0], c[u][1], c[u][2], c[v][0], c[v][1], c[v][2]);
  }
}

/**
 * Distinct fine-line architectural rooftop monuments & structural linework per BuildingPrefab.
 * Eliminates repetitive plain boxes while staying 100% procedural and course-agnostic.
 */
export function buildPrefabRoofMonument(opts: {
  prefab: BuildingPrefab;
  index: number;
  cx: number;
  cz: number;
  baseY: number;
  darkMode: boolean;
  accentHex: string;
}): { group: THREE.Group; spinner?: THREE.Object3D } {
  const { prefab, index, cx, cz, baseY, darkMode, accentHex } = opts;
  const group = new THREE.Group();

  const colMain = new THREE.Color(darkMode ? "#67E8F9" : "#3A4BB0");
  const colSub = new THREE.Color(darkMode ? accentHex : "#475569");
  const lineMat = new THREE.LineBasicMaterial({
    color: colMain,
    transparent: true,
    opacity: darkMode ? 0.42 : 0.34,
    depthWrite: false,
  });
  const accentMat = new THREE.LineBasicMaterial({
    color: colSub,
    transparent: true,
    opacity: darkMode ? 0.48 : 0.36,
    depthWrite: false,
  });

  const pts: number[] = [];
  let spinner: THREE.Object3D | undefined;

  // Choose varied silhouette by prefab (or index fallback so adjacent buildings never look identical)
  const variant =
    index === 0
      ? "control-tower"
      : index === 1
        ? "compute-rack"
        : index === 2
          ? "gateway-bridge"
          : index === 3
            ? "research-lab"
            : prefab;

  if (variant === "control-tower") {
    // Twisted fine-line hyperboloid crown spire + rotating astrolabe halo
    const h = 4.6;
    const rings = 7;
    const segs = 24;
    const rad = (u: number) => 1.55 - Math.sin(u * Math.PI) * 0.62 - u * 0.45;
    for (let ri = 0; ri <= rings; ri++) {
      const u = ri / rings;
      pushCircle(pts, cx, baseY + u * h, cz, rad(u), segs, ri % 2 === 1, "xz");
    }
    for (let si = 0; si < 10; si++) {
      const a = (si / 10) * Math.PI * 2;
      for (let ri = 0; ri < 6; ri++) {
        const u0 = ri / 6;
        const u1 = (ri + 1) / 6;
        const r0 = rad(u0);
        const r1 = rad(u1);
        const a0 = a + u0 * 0.42;
        const a1 = a + u1 * 0.42;
        pts.push(
          cx + Math.cos(a0) * r0,
          baseY + u0 * h,
          cz + Math.sin(a0) * r0,
          cx + Math.cos(a1) * r1,
          baseY + u1 * h,
          cz + Math.sin(a1) * r1,
        );
      }
    }
    // Rotating dashed orbital halo around the spire waist
    const haloPts: number[] = [];
    pushCircle(haloPts, 0, 0, 0, 3.1, 48, true, "xz");
    pushCircle(haloPts, 0, 0.3, 0, 2.55, 6, false, "xz");
    const haloGeo = new THREE.BufferGeometry();
    haloGeo.setAttribute("position", new THREE.Float32BufferAttribute(haloPts, 3));
    const halo = new THREE.LineSegments(haloGeo, accentMat);
    halo.position.set(cx, baseY + 2.1, cz);
    halo.rotation.z = 0.14;
    group.add(halo);
    spinner = halo;
  } else if (variant === "compute-rack") {
    // Triple stepped modular cooling-fin wireframe towers + horizontal louver ribs
    const offsets = [
      { dx: -1.9, h: 2.6, w: 1.5 },
      { dx: 0, h: 3.5, w: 1.7 },
      { dx: 1.9, h: 2.2, w: 1.5 },
    ];
    for (const o of offsets) {
      pushBoxWire(pts, cx + o.dx, baseY, cz, o.w, o.h, 3.2);
      for (let f = 1; f <= 4; f++) {
        const y = baseY + (o.h * f) / 5;
        pts.push(cx + o.dx - o.w / 2, y, cz + 1.6, cx + o.dx + o.w / 2, y, cz + 1.6);
        pts.push(cx + o.dx - o.w / 2, y, cz - 1.6, cx + o.dx + o.w / 2, y, cz - 1.6);
      }
    }
    // Overhead cable-tray bridge linking the 3 stacks
    pts.push(cx - 2.6, baseY + 2.0, cz, cx + 2.6, baseY + 2.0, cz);
    pts.push(cx - 2.6, baseY + 2.0, cz + 0.5, cx + 2.6, baseY + 2.0, cz + 0.5);
  } else if (variant === "gateway-bridge") {
    // Twin pylon frames + parabolic wireframe arch truss spanning the roof
    pushBoxWire(pts, cx - 2.3, baseY, cz, 1.1, 3.1, 2.4);
    pushBoxWire(pts, cx + 2.3, baseY, cz, 1.1, 3.1, 2.4);
    const segs = 12;
    for (let i = 0; i < segs; i++) {
      const t0 = i / segs;
      const t1 = (i + 1) / segs;
      const x0 = cx - 2.3 + t0 * 4.6;
      const x1 = cx - 2.3 + t1 * 4.6;
      const y0 = baseY + 1.4 + Math.sin(t0 * Math.PI) * 1.9;
      const y1 = baseY + 1.4 + Math.sin(t1 * Math.PI) * 1.9;
      pts.push(x0, y0, cz - 0.9, x1, y1, cz - 0.9);
      pts.push(x0, y0, cz + 0.9, x1, y1, cz + 0.9);
      pts.push(x0, y0, cz - 0.9, x0, y0, cz + 0.9);
      pts.push(x0, baseY + 1.4, cz, x0, y0, cz);
    }
  } else {
    // Geodesic wireframe observatory dome + floating calibration ring (research-lab / theater-dome / medical)
    const R = 2.65;
    for (let lat = 1; lat <= 4; lat++) {
      const phi = (lat / 5) * (Math.PI * 0.48);
      pushCircle(pts, cx, baseY + Math.sin(phi) * R * 0.95, cz, Math.cos(phi) * R, 24, false, "xz");
    }
    for (let lon = 0; lon < 10; lon++) {
      const a = (lon / 10) * Math.PI * 2;
      for (let s = 0; s < 6; s++) {
        const p0 = (s / 6) * (Math.PI * 0.48);
        const p1 = ((s + 1) / 6) * (Math.PI * 0.48);
        pts.push(
          cx + Math.cos(a) * Math.cos(p0) * R,
          baseY + Math.sin(p0) * R * 0.95,
          cz + Math.sin(a) * Math.cos(p0) * R,
          cx + Math.cos(a) * Math.cos(p1) * R,
          baseY + Math.sin(p1) * R * 0.95,
          cz + Math.sin(a) * Math.cos(p1) * R,
        );
      }
    }
    const ringPts: number[] = [];
    pushCircle(ringPts, 0, 0, 0, 3.15, 36, true, "xz");
    const ringGeo = new THREE.BufferGeometry();
    ringGeo.setAttribute("position", new THREE.Float32BufferAttribute(ringPts, 3));
    const ring = new THREE.LineSegments(ringGeo, accentMat);
    ring.position.set(cx, baseY + 1.1, cz);
    ring.rotation.x = 0.22;
    group.add(ring);
    spinner = ring;
  }

  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.Float32BufferAttribute(pts, 3));
  group.add(new THREE.LineSegments(geo, lineMat));
  return { group, spinner };
}

/**
 * Modern architectural fine-line road & plaza surface detailing (single draw call!):
 *   - Crisp double curb hairlines separating asphalt from sidewalks
 *   - Rhythmic sidewalk ruler ticks & geometric corner reticles
 *   - Subtle doorway approach chevron stripes
 *   - L-Council-inspired concentric radial circles on central plazas
 */
export function buildRoadAndPlazaLinework(
  bp: DistrictBlueprint,
  cs: number,
  darkMode: boolean,
  accentHex: string,
): THREE.Group {
  const group = new THREE.Group();
  const roadSet = new Set<string>();
  const sidewalkSet = new Set<string>();
  const plazaCells: Array<[number, number]> = [];

  for (const p of bp.pieces) {
    if (p.y !== 0) continue;
    const k = `${p.x},${p.z}`;
    if (p.pieceId === "road.asphalt-straight") roadSet.add(k);
    else if (p.pieceId === "road.sidewalk-slate") sidewalkSet.add(k);
    else if (p.pieceId === "road.plaza-hex") plazaCells.push([p.x, p.z]);
  }

  const linePts: number[] = [];
  const accentPts: number[] = [];
  const y = 0.022;
  const half = cs / 2;

  // 1. Crisp double-hairline curbs along every asphalt/sidewalk boundary + rhythmic road ticks
  for (const k of roadSet) {
    const [gx, gz] = k.split(",").map(Number);
    const wx = gx * cs;
    const wz = gz * cs;
    const neighbors: Array<[number, number, number, number, number, number]> = [
      [gx - 1, gz, wx - half + 0.08, wz - half, wx - half + 0.08, wz + half],
      [gx + 1, gz, wx + half - 0.08, wz - half, wx + half - 0.08, wz + half],
      [gx, gz - 1, wx - half, wz - half + 0.08, wx + half, wz - half + 0.08],
      [gx, gz + 1, wx - half, wz + half - 0.08, wx + half, wz + half - 0.08],
    ];
    for (const [nx, nz, x0, z0, x1, z1] of neighbors) {
      if (!roadSet.has(`${nx},${nz}`)) {
        linePts.push(x0, y, z0, x1, y, z1);
        // Inner parallel architectural rail (14cm inset)
        const ix = nx < gx ? 0.14 : nx > gx ? -0.14 : 0;
        const iz = nz < gz ? 0.14 : nz > gz ? -0.14 : 0;
        linePts.push(x0 + ix, y, z0 + iz, x1 + ix, y, z1 + iz);
      }
    }
  }

  // 2. Sidewalk architectural datum cross-ticks & chamfered corner marks (gives modern depth while walking!)
  for (const k of sidewalkSet) {
    const [gx, gz] = k.split(",").map(Number);
    const wx = gx * cs;
    const wz = gz * cs;
    if ((gx + gz) % 2 === 0) {
      // Subtle geometric corner bracket inside alternate tiles
      const s = half - 0.24;
      const tick = 0.28;
      linePts.push(wx - s, y, wz - s, wx - s + tick, y, wz - s);
      linePts.push(wx - s, y, wz - s, wx - s, y, wz - s + tick);
      linePts.push(wx + s, y, wz + s, wx + s - tick, y, wz + s);
      linePts.push(wx + s, y, wz + s, wx + s, y, wz + s - tick);
    }
  }

  // 3. Subtle doorway threshold guide brackets (quiet architectural framing pointing into every open door)
  for (const b of bp.buildings) {
    const ax = b.approachCell[0] * cs;
    const az = b.approachCell[1] * cs;
    const dx = b.doorCell[0] - b.approachCell[0];
    const dz = b.doorCell[1] - b.approachCell[1];
    // Perpendicular vector along doorway width
    const px = -dz;
    const pz = dx;
    for (const step of [0.15, 0.5]) {
      const cx = ax + dx * step * cs;
      const cz = az + dz * step * cs;
      const span = 0.62;
      accentPts.push(cx - px * span, y, cz - pz * span, cx + px * span, y, cz + pz * span);
    }
  }

  // 4. L-Council Concentric Radial Geometry on Central Plaza!
  if (plazaCells.length > 0) {
    let sumX = 0;
    let sumZ = 0;
    for (const [px, pz] of plazaCells) {
      sumX += px * cs;
      sumZ += pz * cs;
    }
    const cx = sumX / plazaCells.length;
    const cz = sumZ / plazaCells.length;
    pushCircle(accentPts, cx, y, cz, 2.4, 36, false, "xz");
    pushCircle(linePts, cx, y, cz, 4.6, 48, true, "xz");
    pushCircle(linePts, cx, y, cz, 6.6, 64, false, "xz");
    // 8 radial compass spokes
    for (let i = 0; i < 8; i++) {
      const a = (i / 8) * Math.PI * 2;
      linePts.push(
        cx + Math.cos(a) * 2.5,
        y,
        cz + Math.sin(a) * 2.5,
        cx + Math.cos(a) * 6.5,
        y,
        cz + Math.sin(a) * 6.5,
      );
    }
  }

  const baseGeo = new THREE.BufferGeometry();
  baseGeo.setAttribute("position", new THREE.Float32BufferAttribute(linePts, 3));
  const baseMat = new THREE.LineBasicMaterial({
    color: darkMode ? 0x67e8f9 : 0x475569,
    transparent: true,
    opacity: darkMode ? 0.28 : 0.32,
    depthWrite: false,
  });
  group.add(new THREE.LineSegments(baseGeo, baseMat));

  if (accentPts.length > 0) {
    const accGeo = new THREE.BufferGeometry();
    accGeo.setAttribute("position", new THREE.Float32BufferAttribute(accentPts, 3));
    const accMat = new THREE.LineBasicMaterial({
      color: new THREE.Color(darkMode ? accentHex : "#3A4BB0"),
      transparent: true,
      opacity: darkMode ? 0.36 : 0.3,
      depthWrite: false,
    });
    group.add(new THREE.LineSegments(accGeo, accMat));
  }

  return group;
}

/**
 * Procedural fine-line skyline monuments directly aligned with L-Council's
 * holo-chamber aesthetic (`L-Council/web/room.js`):
 *   - Twisted Hyperboloid Towers framing left & right upper sky
 *   - Counter-rotating Sacred-Geometry Astrolabe Totems clearly visible in upper wings
 *   - Grand Geodesic Academy Canopy Dome
 *   - High-Altitude 3D Neural Knowledge Constellation
 *   - Crisp Wireframe Horizon Blocks
 */
export function buildCouncilWireframeArt(opts: {
  center: THREE.Vector3;
  focalTowerCenter: THREE.Vector3;
  darkMode: boolean;
  accentHex: string;
  isMedical: boolean;
}): WireframeMonumentRig {
  const { center, darkMode } = opts;
  const root = new THREE.Group();
  const geometries: THREE.BufferGeometry[] = [];
  const materials: THREE.Material[] = [];

  const primaryCol = new THREE.Color(darkMode ? "#4A9AB8" : "#3A4BB0");

  const lineMat = (col: THREE.Color, opacity: number) => {
    const m = new THREE.LineBasicMaterial({
      color: col,
      transparent: true,
      opacity,
      depthWrite: false,
    });
    materials.push(m);
    return m;
  };

  const kAlpha = darkMode ? 0.54 : 0.78;

  // 1. Sleek Low-Profile Architectural Horizon Skyline (stays cleanly below top HUD bar, zero floating debug shapes!)
  {
    const pts: number[] = [];
    const blockCount = 18;
    for (let i = 0; i < blockCount; i++) {
      const a = (i / blockCount) * Math.PI * 2 + 0.08;
      const dist = 40 + (i % 3) * 11;
      const w = 5.5 + (i % 3) * 2.2;
      const d = 5.5 + ((i + 1) % 3) * 1.8;
      const h = 8 + ((i * 3) % 9);
      const bx = center.x + Math.cos(a) * dist;
      const bz = center.z + Math.sin(a) * dist;
      pushBoxWire(pts, bx, 0, bz, w, h, d);
      const hw = w / 2;
      const hd = d / 2;
      for (let f = 1; f <= 2; f++) {
        const y = (h * f) / 3;
        pts.push(bx - hw, y, bz - hd, bx + hw, y, bz - hd);
        pts.push(bx + hw, y, bz - hd, bx + hw, y, bz + hd);
        pts.push(bx + hw, y, bz + hd, bx - hw, y, bz + hd);
        pts.push(bx - hw, y, bz + hd, bx - hw, y, bz - hd);
      }
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.Float32BufferAttribute(pts, 3));
    geometries.push(geo);
    root.add(new THREE.LineSegments(geo, lineMat(primaryCol, (darkMode ? 0.24 : 0.16) * kAlpha)));
  }

  return {
    group: root,
    update(_dt: number, _nowSec: number) {
      // Quiet architectural skyline — zero distracting sky motion behind HUD
    },
    dispose() {
      for (const g of geometries) g.dispose();
      for (const m of materials) m.dispose();
    },
  };
}
