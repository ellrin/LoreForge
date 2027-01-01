import * as THREE from "three";
import {
  CAMPUS_BLOCK_SPACING_M as L,
  CAMPUS_BUILDINGS,
  CAMPUS_BUILDING_VISUAL_SCALE as S,
  CAMPUS_GRID_COLS as COLS,
  CAMPUS_GRID_ROWS as ROWS,
  CAMPUS_PLAYABLE_MAX,
  CAMPUS_ROAD_GRAPH,
  CAMPUS_ROAD_WIDTH_M as W,
} from "../../roadGraph";
import { paletteOf, type StreetPalette } from "./palette";

/**
 * Wide tree-lined university boulevards (28 m grid, 12 m paved road: 7 m carriageway + 2.5 m promenades),
 * junction plazas, block lawns + forecourts, futurist lamps, sculpted trees and the perimeter promenade.
 *
 * Layering (top surfaces, metres) — every coplanar pair is separated ≥ 2 cm AND polygon-offset,
 * and surfaces at the same height never overlap, so there is zero z-fighting at overview distance:
 *   apron -0.06 · lawn 0 · paving / carriageway / junction / forecourt 0.02 · curb glow 0.035
 *   zebra 0.03 · centre line 0.045 (owned by the scene) · guidance 0.05+ (guidance.ts)
 */
export const HALF_ROAD = W / 2; // 6
export const CARRIAGE_HALF = 3.5;
export const DECK_Y = 0.02;
/** Centre-line offset of the block footpath ring from each road centre (pedestrian loop). */
export const FOOTPATH_INSET = 6.4;
export const LINE_Y = 0.045;
const OUTER_X = (COLS / 2) * L; // 84
const OUTER_Z = (ROWS / 2) * L; // 56
export const WALL_X = CAMPUS_PLAYABLE_MAX[0] + 2.5; // 95.5
export const WALL_Z = CAMPUS_PLAYABLE_MAX[1] + 2.5; // 69.5
const GATE_GAP = 8.9; // half-width of the south gate opening (pylons at ±8)

type Tint = (p: StreetPalette, i: number) => number;

/** One instanced draw call per (geometry, material); optional per-instance day/night colours. */
class Batch {
  private readonly matrices: THREE.Matrix4[] = [];
  private readonly tints: Array<[Tint, number]> = [];
  mesh?: THREE.InstancedMesh;
  constructor(readonly geometry: THREE.BufferGeometry, readonly material: THREE.Material, readonly tinted = false) {}
  add(matrix: THREE.Matrix4, tint?: Tint, index = 0) {
    this.matrices.push(matrix);
    if (this.tinted) this.tints.push([tint ?? (() => 0xffffff), index]);
  }
  mount(parent: THREE.Object3D, name: string) {
    if (!this.matrices.length) return;
    const mesh = new THREE.InstancedMesh(this.geometry, this.material, this.matrices.length);
    mesh.name = name;
    this.matrices.forEach((m, i) => mesh.setMatrixAt(i, m));
    mesh.instanceMatrix.needsUpdate = true;
    mesh.computeBoundingSphere();
    mesh.computeBoundingBox();
    parent.add(mesh);
    this.mesh = mesh;
  }
  theme(p: StreetPalette) {
    if (!this.mesh || !this.tinted) return;
    const c = new THREE.Color();
    this.tints.forEach(([tint, i], k) => this.mesh!.setColorAt(k, c.setHex(tint(p, i))));
    if (this.mesh.instanceColor) this.mesh.instanceColor.needsUpdate = true;
  }
}

const flatGeo = () => new THREE.PlaneGeometry(1, 1).rotateX(-Math.PI / 2);
const at = (x: number, y: number, z: number, sx = 1, sy = 1, sz = 1, yaw = 0) =>
  new THREE.Matrix4().compose(
    new THREE.Vector3(x, y, z),
    new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(0, 1, 0), yaw),
    new THREE.Vector3(sx, sy, sz),
  );

function offset<M extends THREE.Material>(mat: M, units: number): M {
  mat.polygonOffset = true;
  mat.polygonOffsetFactor = -units * 0.5;
  mat.polygonOffsetUnits = -units * 2;
  return mat;
}

/** World-space UVs so a tile texture lines up across every instanced deck regardless of its scale. */
function worldTiled(mat: THREE.MeshStandardMaterial, tile: number, key: string) {
  mat.onBeforeCompile = (shader) => {
    shader.vertexShader = shader.vertexShader.replace(
      "#include <uv_vertex>",
      `#include <uv_vertex>
#ifdef USE_MAP
  #ifdef USE_INSTANCING
    vMapUv = (modelMatrix * instanceMatrix * vec4(position, 1.0)).xz * ${tile.toFixed(4)};
  #else
    vMapUv = (modelMatrix * vec4(position, 1.0)).xz * ${tile.toFixed(4)};
  #endif
#endif`,
    );
  };
  mat.customProgramCacheKey = () => "campus-world-uv-" + key;
  return mat;
}

function tileTexture(base: number, grout: number, alt: number) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 256;
  const c = canvas.getContext("2d")!;
  const hex = (v: number) => "#" + v.toString(16).padStart(6, "0");
  c.fillStyle = hex(base);
  c.fillRect(0, 0, 256, 256);
  // 2 x 2 large porcelain slabs with a fine offset grout + faint mineral speckle
  c.fillStyle = hex(alt);
  c.fillRect(2, 2, 124, 124);
  c.fillRect(130, 130, 124, 124);
  c.strokeStyle = hex(grout);
  c.lineWidth = 3;
  c.strokeRect(1.5, 1.5, 125, 125);
  c.strokeRect(129.5, 1.5, 125, 125);
  c.strokeRect(1.5, 129.5, 125, 125);
  c.strokeRect(129.5, 129.5, 125, 125);
  let seed = 9;
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < 900; i++) {
    c.fillStyle = `rgba(${rnd() > 0.5 ? "255,255,255" : "0,0,0"},${0.02 + rnd() * 0.035})`;
    c.fillRect(rnd() * 256, rnd() * 256, 1 + rnd() * 2, 1 + rnd() * 2);
  }
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.wrapS = tex.wrapT = THREE.RepeatWrapping;
  tex.anisotropy = 8;
  return tex;
}

function lawnTexture(a: number, b: number) {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 256;
  const c = canvas.getContext("2d")!;
  const hex = (v: number) => "#" + v.toString(16).padStart(6, "0");
  c.fillStyle = hex(a);
  c.fillRect(0, 0, 256, 256);
  let seed = 31;
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  c.globalAlpha = 0.16;
  for (let i = 0; i < 420; i++) {
    c.fillStyle = hex(b);
    c.beginPath();
    c.arc(rnd() * 256, rnd() * 256, 3 + rnd() * 9, 0, Math.PI * 2);
    c.fill();
  }
  c.globalAlpha = 1;
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.wrapS = tex.wrapT = THREE.RepeatWrapping;
  tex.anisotropy = 8;
  return tex;
}

export interface Boulevard {
  group: THREE.Group;
  applyTheme(dark: boolean): void;
  dispose(): void;
}

export function buildBoulevard(): Boulevard {
  const group = new THREE.Group();
  group.name = "campus-boulevard";
  const nodeMap = new Map(CAMPUS_ROAD_GRAPH.nodes.map((n) => [n.id, n]));
  const flat = flatGeo();

  // ---------- materials ----------
  const apronMat = new THREE.MeshStandardMaterial({ roughness: 1, metalness: 0 });
  const lawnMat = new THREE.MeshStandardMaterial({ roughness: 0.95, metalness: 0 });
  const pavingMat = offset(worldTiled(new THREE.MeshStandardMaterial({ roughness: 0.62, metalness: 0.04 }), 0.25, "paving"), 1);
  const carriageMat = offset(new THREE.MeshStandardMaterial({ roughness: 0.7, metalness: 0.1 }), 1);
  const junctionMat = offset(worldTiled(new THREE.MeshStandardMaterial({ roughness: 0.5, metalness: 0.12 }), 0.125, "junction"), 1);
  const zebraMat = offset(new THREE.MeshStandardMaterial({ roughness: 0.6, metalness: 0 }), 2);
  const glowMat = offset(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 3);
  const silverMat = new THREE.MeshStandardMaterial({ roughness: 0.26, metalness: 0.86 });
  const porcelainMat = new THREE.MeshStandardMaterial({ roughness: 0.34, metalness: 0.06 });
  const trunkMat = new THREE.MeshStandardMaterial({ roughness: 0.4, metalness: 0.2 });
  const canopyMat = new THREE.MeshStandardMaterial({ roughness: 0.78, metalness: 0, flatShading: false });
  const lampGlowMat = new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false });
  const furnitureGlowMat = new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false });
  const treeOrnamentMat = new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false });

  // ---------- big planes ----------
  const apron = new THREE.Mesh(new THREE.PlaneGeometry(1400, 1400).rotateX(-Math.PI / 2), apronMat);
  apron.position.y = -0.06;
  apron.name = "campus-apron";
  const lawnW = WALL_X * 2 + 16, lawnD = WALL_Z * 2 + 16;
  const lawn = new THREE.Mesh(new THREE.PlaneGeometry(lawnW, lawnD).rotateX(-Math.PI / 2), lawnMat);
  lawn.name = "campus-lawn";
  group.add(apron, lawn);

  const paving = new Batch(flat, pavingMat);
  const carriage = new Batch(flat, carriageMat);
  const junction = new Batch(flat, junctionMat);
  const zebra = new Batch(flat, zebraMat);
  const curbGlow = new Batch(new THREE.BoxGeometry(1, 0.03, 1), glowMat, true);
  const box = new THREE.BoxGeometry(1, 1, 1);
  const poles = new Batch(new THREE.CylinderGeometry(0.06, 0.1, 1, 12).translate(0, 0.5, 0), silverMat);
  const arms = new Batch(box, silverMat);
  const lampHeads = new Batch(box, lampGlowMat, true);
  const lampRings = new Batch(new THREE.TorusGeometry(0.22, 0.03, 8, 24).rotateX(Math.PI / 2), lampGlowMat, true);
  const trunks = new Batch(new THREE.CylinderGeometry(0.09, 0.16, 1, 10).translate(0, 0.5, 0), trunkMat);
  const canopies = new Batch(new THREE.SphereGeometry(1, 20, 14), canopyMat, true);
  // Cyberpunk night-only fairy-light ornaments (Christmas-tree style glowing bulbs + canopy halo ring).
  const treeOrnaments = new Batch(new THREE.OctahedronGeometry(0.11, 0), treeOrnamentMat, true);
  const treeHalos = new Batch(new THREE.TorusGeometry(1, 0.028, 6, 24).rotateX(Math.PI / 2), treeOrnamentMat, true);
  const planters = new Batch(new THREE.CylinderGeometry(0.72, 0.78, 0.34, 32).translate(0, 0.17, 0), porcelainMat);
  const planterRims = new Batch(new THREE.TorusGeometry(0.73, 0.022, 8, 40).rotateX(Math.PI / 2), furnitureGlowMat, true);
  const walls = new Batch(box, porcelainMat);
  const benches = new Batch(new THREE.CapsuleGeometry(0.28, 1, 6, 16).rotateZ(Math.PI / 2), porcelainMat);
  const benchGlow = new Batch(box, furnitureGlowMat, true);
  const benchParts = new Batch(box, porcelainMat);

  let lampIndex = 0, treeIndex = 0, curbIndex = 0;

  const addTree = (x: number, z: number, big = 1) => {
    const i = treeIndex++;
    const kind = (i * 7 + Math.floor(x * 0.13) + Math.floor(z * 0.11)) % 3;
    const h = (2.8 + ((i * 37) % 7) * 0.14) * big;
    const tint = (alt: boolean): Tint => (p, k) => ((k % 2 === 0) !== alt ? p.canopy : p.canopyAlt);
    planters.add(at(x, DECK_Y, z, 0.8 * big, 1, 0.8 * big));
    planterRims.add(at(x, DECK_Y + 0.34, z, 0.8 * big, 1, 0.8 * big), (p, k) => p.planterRim(k), i);
    const ornamentTint = (p: StreetPalette, k: number) => p.lampHead(k);
    const spiralBulbs = (cy: number, rx: number, ry: number, count: number, seed: number) => {
      for (let b = 0; b < count; b++) {
        const t = (b + 0.5) / count;
        const elev = (t - 0.5) * 1.38; // -0.69..+0.69 on canopy ellipsoid
        const ringR = Math.sqrt(Math.max(0.12, 1 - elev * elev)) * (rx + 0.08 * big);
        const ang = seed * 1.7 + b * 2.39996; // golden angle spiral
        treeOrnaments.add(
          at(x + Math.cos(ang) * ringR, cy + elev * ry, z + Math.sin(ang) * ringR, big, big, big, ang),
          ornamentTint,
          seed + b,
        );
      }
      treeHalos.add(at(x, cy - ry * 0.18, z, rx + 0.1 * big, 1, rx + 0.1 * big), ornamentTint, seed);
    };
    if (kind === 0) {
      // sculpted "lollipop": tall soft ellipsoid + offset cap
      trunks.add(at(x, DECK_Y + 0.3, z, 0.8 * big, h, 0.8 * big));
      const cy = DECK_Y + 0.3 + h + 0.35 * big;
      canopies.add(at(x, cy, z, 1.02 * big, 1.2 * big, 1.02 * big), tint(false), i);
      canopies.add(at(x + 0.16 * big, DECK_Y + 0.3 + h + 1.35 * big, z - 0.1 * big, 0.66 * big, 0.62 * big, 0.66 * big), tint(true), i);
      spiralBulbs(cy, 1.02 * big, 1.2 * big, 7, i);
    } else if (kind === 1) {
      // columnar cypress: slim, tall spindle crown
      const hh = h * 0.62;
      trunks.add(at(x, DECK_Y + 0.3, z, 0.7 * big, hh, 0.7 * big));
      const cy = DECK_Y + 0.3 + hh + 1.25 * big;
      canopies.add(at(x, cy, z, 0.7 * big, 1.65 * big, 0.7 * big), tint(true), i);
      spiralBulbs(cy, 0.7 * big, 1.65 * big, 7, i);
    } else {
      // umbrella crown: higher trunk, wide flat disc canopy + small crown
      const hh = h * 1.12;
      trunks.add(at(x, DECK_Y + 0.3, z, 0.75 * big, hh, 0.75 * big));
      const cy = DECK_Y + 0.3 + hh + 0.3 * big;
      canopies.add(at(x, cy, z, 1.32 * big, 0.78 * big, 1.32 * big), tint(false), i);
      canopies.add(at(x - 0.12 * big, DECK_Y + 0.3 + hh + 0.95 * big, z + 0.1 * big, 0.8 * big, 0.6 * big, 0.8 * big), tint(true), i);
      spiralBulbs(cy, 1.32 * big, 0.78 * big, 7, i);
    }
  };

  /** Sculpted seat facing local +z: rounded cushion on two porcelain legs, slim backrest, soft lip light. */
  const addBench = (x: number, z: number, yaw: number, glowIndex: number) => {
    const local = (lx: number, lz: number) => {
      const c = Math.cos(yaw), sn = Math.sin(yaw);
      return [x + lx * c + lz * sn, z - lx * sn + lz * c] as const;
    };
    benches.add(at(x, DECK_Y + 0.42, z, 0.95, 0.42, 0.9, yaw));
    for (const e of [-1, 1]) {
      const [lx, lz] = local(e * 0.48, 0);
      benchParts.add(at(lx, DECK_Y + 0.15, lz, 0.1, 0.3, 0.34, yaw));
    }
    const [bx, bz] = local(0, -0.23);
    benchParts.add(at(bx, DECK_Y + 0.68, bz, 1.25, 0.34, 0.06, yaw));
    const [gx, gz] = local(0, 0.27);
    benchGlow.add(at(gx, DECK_Y + 0.4, gz, 1.0, 0.025, 0.025, yaw), (p, k) => p.benchGlow(k), glowIndex);
  };

  /** Lamp on a promenade at road-relative offset; arm reaches toward the carriageway. */
  const addLamp = (x: number, z: number, dirX: number, dirZ: number) => {
    const i = lampIndex++;
    const yaw = Math.atan2(dirX, dirZ);
    poles.add(at(x, DECK_Y, z, 1, 5.4, 1));
    arms.add(at(x + dirX * 0.7, DECK_Y + 5.42, z + dirZ * 0.7, 0.12, 0.08, 1.5, yaw));
    lampHeads.add(at(x + dirX * 0.85, DECK_Y + 5.35, z + dirZ * 0.85, 0.2, 0.05, 1.1, yaw), (p, k) => p.lampHead(k), i);
  };

  // ---------- road segments (stop at junction squares → no overlap) ----------
  const seg = L - W; // 16 m between junction plazas
  for (const edge of CAMPUS_ROAD_GRAPH.edges) {
    const a = nodeMap.get(edge.fromNodeId)!, b = nodeMap.get(edge.toNodeId)!;
    const mx = (a.x + b.x) / 2, mz = (a.z + b.z) / 2;
    const h = edge.orientation === "horizontal";
    // local frame: u = along, v = across
    const put = (u: number, v: number) => (h ? [mx + u, mz + v] : [mx + v, mz + u]) as [number, number];
    const sz = (lu: number, lv: number) => (h ? [lu, lv] : [lv, lu]) as [number, number];
    {
      const [x, z] = put(0, 0), [sx, szz] = sz(seg, CARRIAGE_HALF * 2);
      carriage.add(at(x, DECK_Y, z, sx, 1, szz));
    }
    for (const s of [-1, 1]) {
      const [x, z] = put(0, s * (CARRIAGE_HALF + HALF_ROAD) / 2);
      const [sx, szz] = sz(seg, HALF_ROAD - CARRIAGE_HALF);
      paving.add(at(x, DECK_Y, z, sx, 1, szz));
      // flowing teal / neon curb edge line
      const [gx, gz] = put(0, s * (CARRIAGE_HALF + 0.06));
      const [gsx, gsz] = sz(seg, 0.1);
      curbGlow.add(at(gx, DECK_Y + 0.015, gz, gsx, 1, gsz), (p, k) => p.curb(k), curbIndex++);
      // zebra crossings at both ends of the carriageway
      for (const e of [-1, 1]) {
        for (let k = 0; k < 6; k++) {
          const v = -CARRIAGE_HALF + 0.55 + k * 1.18;
          const [zx, zz] = put(e * (seg / 2 - 1.1), v);
          const [zsx, zsz] = sz(1.4, 0.62);
          if (s < 0) zebra.add(at(zx, DECK_Y + 0.01, zz, zsx, 1, zsz));
        }
      }
    }
    // Promenade trees frame each hall entrance; lamps stand at the block corners, never on a door axis.
    for (const s of [-1, 1]) {
      const doorEdge = h && edge.buildingIds.length > 0;
      // Keep each hall's entrance fan (≈ ±30° from its door) free of trees, and leave the opposite
      // promenade open so the entrance reads clearly from across the boulevard.
      for (const u of doorEdge && s > 0 ? [] : h ? [-5.7, 5.7] : [-4.4, 4.4]) {
        const [x, z] = put(u, s * 5.15);
        addTree(x, z);
      }
      for (const u of [-7.1, 7.1]) {
        const [x, z] = put(u, s * 4.25);
        const [dx, dz] = h ? [0, -s] : [-s, 0];
        addLamp(x, z, dx, dz);
      }
      // glowing promenade benches mid-block on the cross streets
      if (!h) {
        const [bx, bz] = put(0, s * 5.15);
        addBench(bx, bz, -s * Math.PI / 2, curbIndex);
      }
    }
  }

  // ---------- junction plazas ----------
  for (const n of CAMPUS_ROAD_GRAPH.nodes) junction.add(at(n.x, DECK_Y, n.z, W, 1, W));

  // ---------- block forecourts + benches (one per hall, in front of its door) ----------
  for (const spec of CAMPUS_BUILDINGS) {
    const [cx, cz] = spec.worldCenter;
    const front = cz + (spec.footprint[1] / 2) * S;
    const roadEdge = cz + L / 2 - HALF_ROAD;
    const depth = roadEdge - front;
    forecourt(cx, front + depth / 2, 11, depth);
    for (const s of [-1, 1]) {
      const bx = cx + s * 3.9, bz = front + depth * 0.55;
      addBench(bx, bz, 0, spec.gridCol + spec.gridRow);
    }
  }
  // Tree-lined footpath ring inside every block (widens each promenade, gives walkers a loop)
  for (let col = 0; col < COLS; col++) {
    for (let row = 0; row < ROWS; row++) {
      const x0 = (col - COLS / 2) * L, z0 = (row - ROWS / 2) * L;
      const inner = L - 2 * FOOTPATH_INSET;
      for (const s of [-1, 1]) {
        paving.add(at(x0 + L / 2, DECK_Y, z0 + L / 2 + s * (L / 2 - FOOTPATH_INSET), inner + 1.4, 1, 1.4));
        paving.add(at(x0 + L / 2 + s * (L / 2 - FOOTPATH_INSET), DECK_Y, z0 + L / 2, 1.4, 1, inner - 1.4));
      }
    }
  }
  function forecourt(x: number, z: number, w: number, d: number) {
    if (d <= 0.05) return;
    paving.add(at(x, DECK_Y, z, w, 1, d));
  }

  // ---------- perimeter promenade + low porcelain wall with glow coping ----------
  const promX = (WALL_X - (OUTER_X + HALF_ROAD)), promZ = (WALL_Z - (OUTER_Z + HALF_ROAD));
  for (const s of [-1, 1]) {
    paving.add(at(0, DECK_Y, s * (OUTER_Z + HALF_ROAD + promZ / 2), (OUTER_X + HALF_ROAD) * 2, 1, promZ));
    paving.add(at(s * (OUTER_X + HALF_ROAD + promX / 2), DECK_Y, 0, promX, 1, (WALL_Z) * 2));
    if (s > 0) {
      // south wall opens for the campus gate (plaza.ts) between its two pylons
      const seg = WALL_X + 0.3 - GATE_GAP;
      for (const e of [-1, 1]) {
        walls.add(at(e * (GATE_GAP + seg / 2), 0.45, WALL_Z, seg, 0.9, 0.6));
        curbGlow.add(at(e * (GATE_GAP + seg / 2), 0.915, WALL_Z, seg + 0.02, 1, 0.12), (p) => p.wallGlow, 0);
      }
    } else {
      walls.add(at(0, 0.45, s * WALL_Z, WALL_X * 2 + 0.6, 0.9, 0.6));
      curbGlow.add(at(0, 0.915, s * WALL_Z, WALL_X * 2 + 0.62, 1, 0.12), (p) => p.wallGlow, 0);
    }
    walls.add(at(s * WALL_X, 0.45, 0, 0.6, 0.9, WALL_Z * 2 + 0.6));
    curbGlow.add(at(s * WALL_X, 0.915, 0, 0.12, 1, WALL_Z * 2 + 0.62), (p) => p.wallGlow, 0);
    for (let x = -WALL_X + 4; x <= WALL_X - 4; x += 9) addTree(x, s * (WALL_Z + 3.2), 1.15);
    for (let z = -WALL_Z + 4; z <= WALL_Z - 4; z += 9) addTree(s * (WALL_X + 3.2), z, 1.15);
  }

  const batches: Array<[Batch, string]> = [
    [paving, "promenade-paving"], [carriage, "carriageway"], [junction, "junction-plaza"], [zebra, "zebra"],
    [curbGlow, "curb-glow"], [poles, "lamp-poles"], [arms, "lamp-arms"], [lampHeads, "lamp-heads"],
    [lampRings, "lamp-rings"], [trunks, "tree-trunks"], [canopies, "tree-canopies"],
    [treeOrnaments, "tree-ornaments"], [treeHalos, "tree-halos"], [planters, "planters"],
    [planterRims, "planter-rims"], [walls, "perimeter-wall"], [benches, "benches"], [benchParts, "bench-parts"], [benchGlow, "bench-glow"],
  ];
  for (const [b, name] of batches) b.mount(group, name);

  let pavingTex: THREE.Texture | null = null, junctionTex: THREE.Texture | null = null, lawnTex: THREE.Texture | null = null;

  function applyTheme(dark: boolean) {
    const p = paletteOf(dark);
    apronMat.color.setHex(p.apron);
    lawnTex?.dispose();
    lawnTex = lawnTexture(p.lawn, p.lawnAlt);
    lawnTex.repeat.set(lawnW / 6, lawnD / 6);
    lawnMat.map = lawnTex;
    lawnMat.color.setHex(0xffffff);
    lawnMat.needsUpdate = true;
    pavingTex?.dispose();
    pavingTex = tileTexture(p.paving, p.pavingGrout, dark ? p.paving + 0x020204 : 0xd5e1ea);
    pavingMat.map = pavingTex;
    pavingMat.roughness = dark ? 0.62 : 0.78;
    pavingMat.needsUpdate = true;
    junctionTex?.dispose();
    junctionTex = tileTexture(p.junction, p.pavingGrout, dark ? 0x191c34 : 0xcbd8e2);
    junctionMat.map = junctionTex;
    junctionMat.metalness = dark ? 0.4 : 0.05;
    junctionMat.roughness = dark ? 0.32 : 0.72;
    junctionMat.needsUpdate = true;
    carriageMat.color.setHex(p.carriage);
    carriageMat.metalness = p.carriageMetal;
    carriageMat.roughness = p.carriageRough;
    zebraMat.color.setHex(p.zebra);
    silverMat.color.setHex(p.pole);
    porcelainMat.color.setHex(p.planter);
    trunkMat.color.setHex(p.trunk);
    canopyMat.color.setHex(0xffffff);
    canopyMat.emissive.setHex(dark ? 0x163d4f : 0x000000);
    if (treeOrnaments.mesh) treeOrnaments.mesh.visible = dark;
    if (treeHalos.mesh) treeHalos.mesh.visible = dark;
    treeOrnamentMat.color.setScalar(dark ? 1.38 : 0);
    for (const [b] of batches) b.theme(p);
    // Night neon is slightly hotter so the bloom pass catches it; day glow stays crisp and calm.
    // Neon hierarchy: course route > hall branches > building outlines > street furniture (dimmest).
    lampGlowMat.color.setScalar(dark ? 1.15 : 1);
    glowMat.color.setScalar(dark ? 0.52 : 0.9);
    furnitureGlowMat.color.setScalar(dark ? 0.45 : 0.75);
  }

  function dispose() {
    lawnTex?.dispose();
    pavingTex?.dispose();
    junctionTex?.dispose();
  }

  return { group, applyTheme, dispose };
}
