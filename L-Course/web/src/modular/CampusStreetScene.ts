import {
  Assembly, release, buildChassisBadge, createCampusHorizon, GuidancePulseRibbon, objectiveLight, ProximitySelector,
  type SceneObjectiveTarget, type SceneProximityTarget,
} from "./CampusAtmosphere";
import * as THREE from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import type {
  ArtBuildingHooks,
  ArtExteriorBuildResult,
  CampusBuildingSpec,
} from "../../../contracts/types";
import { buildArchive, buildLandmark, buildPaperStation } from "./frontierRow";
import { activeLook } from "./look";
import {
  CAMPUS_BUILDINGS,
  CAMPUS_BUILDING_VISUAL_SCALE,
  CAMPUS_PLAYABLE_MAX,
  CAMPUS_PLAYABLE_MIN,
  CAMPUS_ROAD_GRAPH,
  canonicalCampusBuildingId,
  computeCourseRoadLighting,
  findShortestRoadPath,
  type CourseRoadLightingPlan,
} from "./roadGraph";
import { buildBoulevard, DECK_Y, FOOTPATH_INSET } from "./art/street/boulevard";
import { buildCampusPlaza } from "./art/street/plaza";
import { CampusGuidance, DOOR_MAT } from "./art/street/guidance";
import { paletteOf } from "./art/street/palette";
import { skin, tinted } from "./skins";
import { Stage } from "./stage";
import { loadCast, type Cast, type Look } from "../arrival/cast";
import { loadSavedAppearance, type CharacterAppearance } from "./character";

export type CampusFacilityId = "datacenter" | "lecture" | "robotics" | "homebase";

/** A paper waiting on the street. Its station is only drawn in lines until the lesson can be opened. */
export type StreetPaper = { id: string; title: string; ready: boolean; accent: string };
type SiteId = string;

const CORE_BUILDING_TO_FACILITY: Record<string, CampusFacilityId> = {
  "supercompute-datacenter": "datacenter",
  "digital-lecture-hall": "lecture",
  "robotics-foundry": "robotics",
  "home-base": "homebase",
};

const isCoreFacility = (id: string): id is CampusFacilityId =>
  id === "datacenter" || id === "lecture" || id === "robotics" || id === "homebase";

// Frontier paper stations sit along the north perimeter promenade without blocking roads or buildings.
const STATION_Z = CAMPUS_PLAYABLE_MIN[1] + 2;
const STATION_SPOTS: [number, number, number][] = [[-28, STATION_Z, 0], [0, STATION_Z, 0], [28, STATION_Z, 0]];
const S = CAMPUS_BUILDING_VISUAL_SCALE;
/** Rounded two-tier plinth allowance around every sculpted hall (scaled metres). */
const PLINTH = { side: .9 * S, back: .9 * S, front: .45 * S };

type CustomFacility = { id: string; title: string; accentHex: string; templateKind: string };

export interface CampusPlayerTelemetry {
  x: number;
  z: number;
  yaw: number;
  nearBuildingId: string | null;
}

export interface CampusStreetCallbacks {
  onNearbyTargetChange?: (target: SceneProximityTarget | null) => void;
  onEnterCustomFacility?: (id: string) => void;
  onEnterBuilding?: (buildingId: string) => void;
  onEnterStation?: (paperId: string) => void;
  onEnterArchive?: () => void;
  onEnterFacility: (facilityId: CampusFacilityId) => void;
  onNearFacilityChange?: (facilityId: CampusFacilityId | null) => void;
  onPlayerTelemetry?: (telemetry: CampusPlayerTelemetry) => void;
  onClickEcho: () => void;
}

export interface StreetGeometryDiagnostics {
  buildingCount: number;
  roadEdgeCount: number;
  drawCalls: number;
  fps: number;
  overlappingBuildings: Array<[string, string]>;
  outOfBoundsBuildings: string[];
  artHookBuildings: string[];
  playerInBounds: boolean;
}

const { clamp, smoothstep, radToDeg, degToRad } = THREE.MathUtils;
const point = (x: number, z: number) => new THREE.Vector2(x, z);
type Point = THREE.Vector2;
const origin = point(0, 0);
// Campus perimeter bounds (168m x 112m boulevard grid + outer promenades)
const bounds = new THREE.Box2(point(...CAMPUS_PLAYABLE_MIN), point(...CAMPUS_PLAYABLE_MAX));
const standbyAmber = new THREE.Color(0xc99049);
const HOME_LIGHT = .78;
const PUSH_MS = 480;

// Dynamic zero-conflict binding to @astra-builder's web/src/modular/art/index.ts
const artModules = import.meta.glob<{
  artBuildingHooks?: ArtBuildingHooks<THREE.Group>;
  default?: ArtBuildingHooks<THREE.Group>;
}>("./art/index.ts", { eager: true });

function resolveArtHooks(): ArtBuildingHooks<THREE.Group> | null {
  for (const mod of Object.values(artModules)) {
    const hooks = mod.artBuildingHooks ?? mod.default;
    if (hooks?.version === "campus-art/1") return hooks;
  }
  return null;
}

const outfits: Record<string, Look> = {
  "academy-cadet": { jacket: "Cyber", trousers: "Tapered", fabric: "#24242f", bottom: "#21232c", accent: "#ffb326", bag: "None", glasses: "None" },
  "systems-architect": { jacket: "Trench", trousers: "Tapered", fabric: "#1c384a", bottom: "#151c26", accent: "#a3ff12", bag: "Satchel", glasses: "Square" },
  "ops-engineer": { jacket: "Bomber", trousers: "Cargo", fabric: "#3c5244", bottom: "#252b27", accent: "#f59e0b", bag: "Rucksack", glasses: "None" },
  "lab-researcher": { jacket: "Overcoat", trousers: "Tapered", fabric: "#d6e0eb", bottom: "#232c38", accent: "#fb923c", bag: "None", glasses: "Round" },
  "academic-scholar": { jacket: "Trench", trousers: "Pleated", fabric: "#33264d", bottom: "#1e1a2b", accent: "#c084fc", bag: "Satchel", glasses: "Round" },
  "design-craftsman": { jacket: "Bomber", trousers: "Wide", fabric: "#3a3542", bottom: "#202028", accent: "#f472b6", bag: "Satchel", glasses: "None" },
  "language-fellow": { jacket: "Overcoat", trousers: "Tapered", fabric: "#244366", bottom: "#1a2230", accent: "#60a5fa", bag: "Satchel", glasses: "None" },
};

function canvasMap(w: number, h: number) {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const map = new THREE.CanvasTexture(canvas);
  map.colorSpace = THREE.SRGBColorSpace;
  map.anisotropy = 8;
  return map;
}

function flat(color: number, map: THREE.Texture | null = null) {
  return new THREE.MeshBasicMaterial({ color, map, toneMapped: false });
}

function finish(color: number, metalness = .25, roughness = .48) {
  return new THREE.MeshStandardMaterial({ color, metalness, roughness });
}

function ground(parent: THREE.Object3D, material: THREE.Material, w: number, d: number, y: number) {
  const plane = new THREE.Mesh(new THREE.PlaneGeometry(w, d), material);
  plane.rotation.x = -Math.PI / 2;
  plane.position.y = y;
  parent.add(plane);
  return plane;
}

function stroke(color: number, opacity: number) {
  return new THREE.LineBasicMaterial({ color, transparent: true, opacity, depthWrite: false });
}

// Fine, low-contrast grain keeps the oak readable at shoulder height without
// turning the long parallel fins into high-frequency stripes in the overview.
export function oakFinish() {
  const mat = finish(0xd69b64, .04, .52);
  const map = canvasMap(256, 512);
  const ctx = map.image.getContext("2d")!;
  ctx.fillStyle = "#f6ede6";
  ctx.fillRect(0, 0, 256, 512);
  for (let i = 0; i < 128; i++) {
    const x = i * 2, bend = Math.sin(i * .18) * 5;
    ctx.beginPath();
    ctx.moveTo(x, 0);
    ctx.bezierCurveTo(x - bend, 105, x + bend, 370, x, 512);
    ctx.strokeStyle = i % 3 ? "#9656352a" : "#ffffff7a";
    ctx.lineWidth = .6 + .45 * Math.cos(i * 5);
    ctx.stroke();
  }
  mat.map = map;
  return mat;
}

export function brushedSill() {
  const mat = finish(0xa6b5c1, .66, .39);
  const map = canvasMap(128, 64);
  const ctx = map.image.getContext("2d")!;
  for (let y = 0; y < 64; y++) {
    const level = Math.round(235 + 12 * Math.sin(y * 2.6) + 6 * Math.cos(y * .43));
    ctx.fillStyle = `rgb(${level}, ${level}, ${level})`;
    ctx.fillRect(0, y, 128, 1);
  }
  mat.map = map;
  return mat;
}

/** Shared material pool across all 24 campus buildings (keeps GPU state changes & draw calls minimal). */
class SharedCampusMaterials {
  readonly sill = brushedSill();
  readonly stone = finish(0xd5e1eb);
  readonly steel = finish(0x97acbf, .64, .33);
  readonly slate = finish(0x25394b, .46);
  readonly oak = oakFinish();
  readonly birch = finish(0xe6ba82, .04);
  readonly bezel = finish(0x192938, .27, .68);
  readonly glass = new THREE.MeshStandardMaterial({
    color: 0x8fd7f1, transparent: true, opacity: .24, depthWrite: false, metalness: .38, roughness: .18,
  });
  readonly lamp = flat(0xffdf9d);
  readonly ice = flat(0x9ceaff);
  readonly hedge = finish(0x2d5a42, .05, .82);
  readonly wall = finish(0x4a5d70, .15, .72);
  readonly blueLine = stroke(0x5ce1ff, .42);
  dark = true;

  applyTheme(dark: boolean) {
    this.dark = dark;
    const { facade } = activeLook();
    const lampMul = dark ? 1.28 : 1.0;
    this.oak.color.setHex(0xd69b64);
    this.birch.color.setHex(0xdcb88c);
    this.stone.color.setHex(dark ? 0x4d6479 : 0xdde5ee);
    this.steel.color.setHex(dark ? 0x90a8bc : 0xabbfd1);
    this.slate.color.copy(tinted(dark ? 0x22364a : 0x5a738b, facade, dark));
    this.glass.color.setHex(dark ? 0x8fd7f1 : 0x6ea8c4);
    this.lamp.color.setHex(0xffdf9d).multiplyScalar(lampMul);
    this.ice.color.setHex(0x9ceaff).multiplyScalar(lampMul);
    this.hedge.color.setHex(dark ? 0x244a38 : 0x487c5c);
    this.wall.color.setHex(dark ? 0x384b5e : 0xc6d3df);
    this.blueLine.color.setHex(dark ? 0x5ce1ff : 0x247ca7);
    skin(this.slate, facade);
    skin(this.stone, "panel", .8);
    skin(this.birch, "wood", .45);
  }

  dispose() {
    for (const mat of [
      this.sill, this.stone, this.steel, this.slate, this.oak, this.birch,
      this.bezel, this.glass, this.lamp, this.ice, this.hedge, this.wall, this.blueLine,
    ]) {
      if ("map" in mat && mat.map && !mat.map.userData.sharedAtlas) mat.map.dispose();
      mat.dispose();
    }
  }
}

function makeBuildingSignTexture(code: string, title: string, accentHex: string, dark: boolean): THREE.CanvasTexture {
  const map = canvasMap(512, 128);
  const ctx = map.image.getContext("2d")!;
  ctx.fillStyle = dark ? "#122030" : "#eef4f9";
  ctx.fillRect(0, 0, 512, 128);
  ctx.fillStyle = accentHex;
  ctx.fillRect(0, 0, 16, 128);
  ctx.fillRect(16, 114, 496, 14);
  ctx.fillStyle = dark ? "#8fb3cc" : "#3a5670";
  ctx.font = "bold 30px monospace";
  ctx.textBaseline = "middle";
  ctx.fillText(code, 34, 64);
  ctx.fillStyle = dark ? "#eef6ff" : "#162636";
  ctx.font = 'bold 42px "Noto Sans TC", "PingFang TC", sans-serif';
  ctx.fillText(title, 132, 66, 360);
  map.needsUpdate = true;
  return map;
}

function roundedRectShape(w: number, d: number, r: number): THREE.Shape {
  const hw = w / 2, hd = d / 2, cr = Math.min(r, hw * 0.45, hd * 0.45);
  const s = new THREE.Shape();
  s.moveTo(-hw + cr, -hd);
  s.lineTo(hw - cr, -hd);
  s.quadraticCurveTo(hw, -hd, hw, -hd + cr);
  s.lineTo(hw, hd - cr);
  s.quadraticCurveTo(hw, hd, hw - cr, hd);
  s.lineTo(-hw + cr, hd);
  s.quadraticCurveTo(-hw, hd, -hw, hd - cr);
  s.lineTo(-hw, -hd + cr);
  s.quadraticCurveTo(-hw, -hd, -hw + cr, -hd);
  return s;
}

/** Low 0.24m two-tier architectural ground podium shown ONLY while an occluding hall hides its superstructure. */
function buildLowPodium(w: number, d: number, baseMat: THREE.Material, rimMat: THREE.Material): THREE.Group {
  const g = new THREE.Group();
  const tier = (tw: number, td: number, h: number, y: number, r: number, mat: THREE.Material) => {
    const geo = new THREE.ExtrudeGeometry(roundedRectShape(tw, td, r), { depth: h, bevelEnabled: false, curveSegments: 8 });
    geo.rotateX(-Math.PI / 2);
    const mesh = new THREE.Mesh(geo, mat);
    mesh.position.y = y;
    mesh.raycast = () => undefined;
    g.add(mesh);
  };
  tier(w, d, .1, .025, .9, baseMat);
  tier(w - .6, d - .55, .1, .125, .75, baseMat);
  tier(w - .56, d - .51, .02, .225, .75, rimMat);
  tier(w - .8, d - .75, .024, .225, .65, baseMat);
  return g;
}

class Site {
  readonly root = new THREE.Group();
  readonly edge = flat(0xffffff);
  readonly frost = finish(0xffffff, .22, .39);
  readonly crown = flat(0xffffff);
  readonly tint = new THREE.Color();
  readonly mat: THREE.Box2;
  readonly walls: THREE.Box2[];
  readonly entrance = objectiveLight();
  readonly front: number;
  readonly door: Point;
  readonly body: THREE.Box2;
  signMesh?: THREE.Mesh;
  artResult?: ArtExteriorBuildResult<THREE.Group>;
  /** Real top of the sculpted exterior (art bbox), used for occlusion culling and beacons. */
  roof = 0;
  /** Low ground-level podium shown ONLY while the superstructure is hidden for camera clearance. */
  podium?: THREE.Group;

  setOccluded(occluded: boolean) {
    this.root.visible = !occluded;
    if (this.podium) this.podium.visible = occluded;
  }
  dimmed = false;
  inActiveCourse = true;
  learned = false;
  alert = false;

  constructor(
    readonly id: SiteId,
    readonly title: string,
    readonly center: Point,
    readonly width: number,
    readonly depth: number,
    readonly height: number,
    readonly accent: number,
    readonly yaw = 0,
    readonly spec?: CampusBuildingSpec,
    plinth?: { side: number; back: number; front: number },
  ) {
    this.root.name = id;
    this.root.position.set(center.x, 0, center.y);
    this.root.rotation.y = yaw;
    this.front = depth / 2;
    this.body = new THREE.Box2(point(-width / 2, -this.front), point(width / 2, this.front));
    if (plinth) {
      // Sculpted hall: collision wraps the rounded plinth; the walk-in mat sits just past its front lip.
      const lip = this.front + plinth.front;
      const half = DOOR_MAT.halfWidth;
      this.mat = new THREE.Box2(
        point(-half, this.front + DOOR_MAT.start),
        point(half, this.front + DOOR_MAT.start + DOOR_MAT.depth),
      );
      this.door = this.world(0, this.front + DOOR_MAT.start + .4);
      const side = width / 2 + plinth.side + .22;
      this.walls = [
        new THREE.Box2(point(-side, -this.front - plinth.back - .22), point(side, lip)),
        new THREE.Box2(point(-side, lip - .01), point(-half - .05, lip + .24)),
        new THREE.Box2(point(half + .05, lip - .01), point(side, lip + .24)),
      ];
      return;
    }
    this.door = this.world(0, this.front + .15);
    this.mat = new THREE.Box2(point(-1.75, this.front), point(1.75, this.front + 1.45));
    const side = width / 2 + .28;
    const lip = this.front + .01;
    this.walls = [
      new THREE.Box2(point(-side, -this.front - .28), point(side, lip)),
      new THREE.Box2(point(-side, lip), point(-1.35, this.front + .28)),
      new THREE.Box2(point(1.35, lip), point(side, this.front + .28)),
    ];
  }

  local(p: Point) {
    return p.clone().sub(this.center).rotateAround(origin, this.yaw);
  }

  world(x: number, z: number) {
    return point(x, z).rotateAround(origin, -this.yaw).add(this.center);
  }

  illuminate(distance: number, now: number, dark: boolean) {
    const approach = 1 - smoothstep(distance, 0, 3.2);
    const courseFactor = this.inActiveCourse ? 1 : .42;
    const power = (this.dimmed ? .15 : 1) * courseFactor;
    const isObjective = this.entrance.visible;
    const boost = isObjective ? 1.35 : 1;
    this.edge.color.copy(this.tint).multiplyScalar((.58 + .22 * approach) * power * boost * (dark ? 1.2 : .95));
    // Keep threshold mat calm and desaturated unless this building is the single active UX-01 objective
    this.frost.emissiveIntensity = isObjective
      ? (.06 + .06 * approach) * power
      : (.01 + .02 * approach) * (this.id === "home-base" ? HOME_LIGHT : 1) * power;
    this.crown.color.copy(this.tint).multiplyScalar(
      this.dimmed ? .12 : isObjective ? (dark ? 1.9 : 1.2) : this.learned ? (dark ? 1.6 : 1.0) : this.inActiveCourse ? .65 : .22,
    );
    this.entrance.opacity = .84 + .12 * Math.sin(now * Math.PI / 1600);
    if (this.alert && !isObjective) this.edge.color.lerp(standbyAmber, .22);
  }
}

/**
 * Build a low-draw-call architectural shell (<= 7 instanced batches) using shared campus materials.
 * Differentiates the 4 massings: slab, tower, courtyard, workshop + per-building visualDiff accent & signage.
 */
function buildBuildingShell(site: Site, m: SharedCampusMaterials, dark: boolean) {
  const { root, width: w, depth: d, height: h, front, spec } = site;
  const massing = spec?.massing ?? "slab";
  const warm = (spec?.visualDiff.colorTempK ?? 5000) < 4400;
  const light = warm ? m.lamp : m.ice;
  const wallMat = massing === "courtyard" ? m.stone : massing === "workshop" ? m.slate : m.stone;
  const trimMat = warm ? m.oak : m.steel;
  const clear = Math.min(3.4, h - 1.1);
  const b = new Assembly();

  // Plinth + recessed ground floor
  b.box(m.slate, w + .24, .14, d + .24, 0, .07, 0);
  b.box(warm ? m.birch : m.steel, w - .12, .04, d - .12, 0, .14, 0);

  // Back & side structural shells
  b.box(wallMat, w, h - .25, .2, 0, h / 2, -front + .1);
  for (const s of [-1, 1]) {
    b.box(wallMat, .22, h - .25, d - .24, s * (w / 2 - .11), h / 2, 0);
    // Side glazing bands per floor
    const floors = spec?.floors ?? 2;
    for (let fl = 0; fl < floors; fl++) {
      const fy = 1.55 + fl * ((h - 1.6) / Math.max(1, floors));
      b.box(m.glass, .06, Math.min(1.15, (h - 1.8) / floors), d - 1.2, s * (w / 2 + .02), fy, 0);
    }
    // Front doorway jambs + flanking glass
    const jamb = s * 1.62;
    const sidePane = Math.max(.2, w / 2 - 1.62);
    b.box(m.glass, sidePane, clear, .06, s * (1.62 + sidePane / 2), clear / 2 + .14, front - .08);
    b.box(m.steel, .14, clear, .26, jamb, clear / 2 + .14, front);
    // Entrance objective light pillars (only visible for active target!)
    b.box(site.entrance, .09, clear + .35, .06, jamb, clear / 2 + .2, front + .18);
    b.box(site.entrance, .08, .02, 1.4, s * 1.62, .05, front + .78);
    b.box(site.edge, .045, clear, .04, jamb, clear / 2 + .14, front + .14);
    b.box(m.sill, .09, .04, 1.5, s * 1.72, .02, front + .78);
  }

  // Upper facade spandrel & roof parapet
  const upperH = Math.max(.65, h - clear - .14);
  b.box(wallMat, w, upperH, d, 0, clear + .14 + upperH / 2, 0);
  b.box(trimMat, w + .32, .18, d + .32, 0, h - .06, 0);

  // Massing-specific silhouette detail (keeps 4 archetypes distinct at a glance!)
  if (massing === "tower") {
    b.box(m.slate, w * .68, 1.05, d * .64, 0, h + .52, -.2);
    b.box(m.glass, w * .62, .55, d * .58, 0, h + .45, -.2);
    b.box(m.steel, .12, 1.8, .12, w * .24, h + 1.4, -.3);
  } else if (massing === "courtyard") {
    // Timber pergola fins + warm entrance canopy
    for (let i = -4; i <= 4; i++) {
      b.box(m.oak, .12, .16, d * .78, i * (w * .1), h + .14, 0);
    }
    b.box(m.oak, 3.8, .14, 1.15, 0, clear + .22, front + .55);
  } else if (massing === "workshop") {
    // Sawtooth industrial gantry frames on roof
    for (const z of [-d * .28, 0, d * .28]) {
      b.box(m.steel, w + .24, .18, .18, 0, h + .52, z);
      for (const s of [-1, 1]) {
        b.box(m.steel, .18, .65, .18, s * (w / 2 + .03), h + .22, z);
      }
    }
  } else {
    // Clean modern slab with horizontal sun-shading louvers
    b.box(m.steel, w + .22, .12, .55, 0, clear + .2, front + .25);
    b.box(m.slate, w * .55, .48, d * .5, 0, h + .24, -.2);
  }

  // Roof crown & doorway objective lintel + mat
  b.box(site.crown, w + .36, .06, .06, 0, h + .04, front + .16);
  b.box(site.crown, w + .36, .06, .06, 0, h + .04, -front - .16);
  b.box(site.entrance, 3.4, .09, .06, 0, clear + .34, front + .18);
  b.box(light, w - .3, .05, .09, 0, clear - .02, front - .04);
  b.box(m.bezel, 3.4, .024, 1.42, 0, .012, front + .76);
  b.box(site.frost, 3.24, .009, 1.32, 0, .026, front + .76);

  b.mount(root);

  // Crisp readable Chinese department signboard above entrance
  const signTex = makeBuildingSignTexture(
    spec?.code ?? "00",
    spec?.shortTitle ?? site.title,
    spec?.visualDiff.accentHex ?? "#" + new THREE.Color(site.accent).getHexString(),
    dark,
  );
  const signMesh = new THREE.Mesh(
    new THREE.PlaneGeometry(3.5, .86),
    new THREE.MeshBasicMaterial({ map: signTex, toneMapped: false }),
  );
  signMesh.position.set(0, clear + .72, front + .04);
  root.add(signMesh);
  site.signMesh = signMesh;

  const emblem = buildChassisBadge(
    spec?.code ?? "00",
    spec?.visualDiff.accentHex ?? "#" + new THREE.Color(site.accent).getHexString(),
  );
  emblem.position.set(-w / 2 + .58, clear + .52, front + .04);
  root.add(emblem);
}

function crosses(a: Point, b: Point, wall: THREE.Box2) {
  let enter = 0, exit = 1;
  for (const axis of ["x", "y"] as const) {
    const delta = b[axis] - a[axis];
    const min = wall.min[axis] + 1e-6, max = wall.max[axis] - 1e-6;
    if (Math.abs(delta) < 1e-8) {
      if (a[axis] <= min || a[axis] >= max) return false;
    } else {
      const t = (min - a[axis]) / delta, u = (max - a[axis]) / delta;
      enter = Math.max(enter, Math.min(t, u));
      exit = Math.min(exit, Math.max(t, u));
    }
  }
  return enter < exit;
}

/** Fast RoadGraph-backed routing for the 24-building campus (O(35) Dijkstra instead of O(N^2) corner visibility!). */
function routeOnCampus(sites: Site[], start: Point, end: Point, destination?: Site): Point[] {
  const clear = (p: Point, q: Point) =>
    sites.every((site) => {
      const a = site.local(p), b = site.local(q);
      if (site.walls.some((w) => crosses(a, b, w))) return false;
      if (site !== destination && !site.mat.containsPoint(site.local(start)) && crosses(a, b, site.mat)) {
        return false;
      }
      return true;
    });
  if (clear(start, end)) return [end];

  const graphPath = findShortestRoadPath([start.x, start.y], destination ? destination.id : [end.x, end.y]);
  const pts = graphPath.waypoints.map(([x, z]) => point(x, z));
  // Sculpted halls are drawn at 1.3x: finish on the real (scaled) doorway, along the glowing branch.
  if (destination?.spec && pts.length) pts[pts.length - 1] = destination.door.clone();
  if (!destination) pts.push(end);
  return pts.length > 0 ? pts : [end];
}

class Actor {
  readonly root = new THREE.Group();
  readonly shadow: THREE.MeshBasicMaterial;
  readonly pos = point(0, 0);
  handle?: ReturnType<Cast["make"]>;
  facing = Math.PI;
  phase = 0;

  constructor() {
    const map = canvasMap(128, 128);
    this.shadow = flat(0xffffff, map);
    const ctx = map.image.getContext("2d")!;
    const gradient = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
    gradient.addColorStop(0, "#08142fbb");
    gradient.addColorStop(1, "#09112500");
    ctx.fillStyle = gradient;
    ctx.fillRect(0, 0, 128, 128);
    this.shadow.transparent = true;
    this.shadow.depthWrite = false;
    ground(this.root, this.shadow, 1.48, 1.06, .062);
  }

  dress(cast: Cast, outfit?: Look) {
    const look = outfit ? cast.restore({ ...cast.restore(null, false), ...outfit }, false) : cast.restore(null, true);
    const handle = cast.make(look, !outfit);
    this.undress();
    this.handle = handle;
    this.root.add(handle.root);
    handle.pose(0, false);
  }

  undress() {
    this.handle?.root.removeFromParent();
    this.handle?.dispose();
    this.handle = undefined;
  }

  pose(dt: number, moved: number) {
    const delta = this.facing - this.root.rotation.y;
    this.root.rotation.y += Math.atan2(Math.sin(delta), Math.cos(delta)) * (1 - Math.exp(-15 * dt));
    this.root.position.set(this.pos.x, DECK_Y, this.pos.y);
    // Cap leg-swing rate at high walk multipliers so stride stays crisp & natural
    this.phase += Math.min(moved * 1.65, dt * 15.5);
    this.handle?.pose(this.phase, moved > .001);
  }
}

export class CampusStreetScene {
  private readonly scene = new THREE.Scene();
  // near .25: 3x finer depth precision at overview distance → no shimmering between stacked ground layers
  private readonly camera = new THREE.PerspectiveCamera(56, 1, .25, 520);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly hemi = new THREE.HemisphereLight(0xdbeafe, 0x8596ab);
  private readonly key = new THREE.DirectionalLight(0xfff4df);
  private readonly sharedMats = new SharedCampusMaterials();
  private readonly boulevard = buildBoulevard();
  private readonly plaza = buildCampusPlaza();
  private readonly podiumMat = new THREE.MeshStandardMaterial({ color: 0x222745, roughness: .64, metalness: .2 });
  private readonly podiumRimMat = new THREE.MeshBasicMaterial({ color: 0x4c4b8c, toneMapped: false });
  /** Students & staff strolling the block footpath loops (street life; no collisions, no interaction). */
  private readonly walkers: Array<{ actor: Actor; loop: Point[]; length: number; s: number; speed: number; dir: number }> = [];
  private guidance!: CampusGuidance;
  // Push the distant skyline well beyond the 168m x 112m campus and its perimeter promenade
  private readonly horizon = createCampusHorizon({ radiusScale: 2.7, campus: true });
  private readonly ribbon = new GuidancePulseRibbon();
  private readonly proximity = new ProximitySelector();
  // Nearest-4 point light pool (strict performance redline: never 24 simultaneous point lights!)
  private readonly nearestLights: THREE.PointLight[] = Array.from(
    { length: 4 },
    () => new THREE.PointLight(0x8debff, 5.5, 18, 2),
  );
  private readonly artHooks = resolveArtHooks();

  private objective: SceneObjectiveTarget | null = null;
  private custom?: CustomFacility;
  private papers: [StreetPaper[], boolean] = [[], false];
  private papersKey = "";
  private end = new THREE.Group();
  private stage!: Stage;
  private entering?: { site: Site; at: number };
  private dark = true;
  private readonly sites: Site[] = [];
  private readonly buildingSites: Site[] = [];
  private readonly player = new Actor();
  private readonly echo = new Actor();
  private readonly echoHit = new THREE.Mesh(
    new THREE.CylinderGeometry(.45, .45, 1.94, 12),
    new THREE.MeshBasicMaterial({ visible: false }),
  );
  private cast?: Cast;
  private outfitId = "academy-cadet";
  private customAppearance: CharacterAppearance | null = loadSavedAppearance();
  private walkSpeedMultiplier = 2.8;
  private yaw = 0;
  private distance = 12.4;
  private pitch = .32;
  private path: Point[] = [];
  private near: CampusFacilityId | null = null;
  private nearBuildingId: string | null = null;
  private entered?: Site;
  private exitGraceUntil = 0;
  private paused = false;
  private inputEnabled = true;
  private overlaysOpen = false;
  private disposed = false;

  // Dynamic glowing RoadGraph state (zero scene rebuild on course switch!)
  private roadPlan: CourseRoadLightingPlan = computeCourseRoadLighting(
    [0, 0],
    ["digital-lecture-hall", "supercompute-datacenter", "dept-csie"],
    "digital-lecture-hall",
  );
  private courseAccentColor = new THREE.Color("#38BDF8");
  private roadLitProgress = 0;
  private roadColorScratch = new THREE.Color();
  private lastTelemetryAt = 0;
  private fpsSamples: number[] = [];

  private readonly keys = new Set<string>();
  private readonly events = new AbortController();
  private readonly resize: ResizeObserver;
  private readonly raycaster = new THREE.Raycaster();
  private drag?: { id: number; x: number; y: number; moved: boolean };
  private raf = 0;
  private lastTime = performance.now();

  constructor(host: HTMLElement, private callbacks: CampusStreetCallbacks) {
    const renderer = this.renderer;
    renderer.domElement.style.cssText = "display:block;width:100%;height:100%;touch-action:none";
    host.appendChild(renderer.domElement);
    const generator = new THREE.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    this.environment = generator.fromScene(room, .04);
    this.scene.environment = this.environment.texture;
    room.dispose();
    generator.dispose();
    // High east-south-east sun: shadows rake sideways across the boulevards so they read from the south.
    this.key.position.set(84, 110, 46);
    this.stage = new Stage(renderer, this.scene, this.camera, {
      centre: [0, 0],
      reach: 104,
      sun: this.key,
      floorY: DECK_Y + .006,
    });
    // The 168m campus needs a deeper sun frustum than the room-sized default.
    this.key.shadow.camera.far = 340;
    this.key.shadow.normalBias = .06;
    this.key.shadow.camera.updateProjectionMatrix();
    this.echoHit.position.y = .97;
    this.echo.root.add(this.echoHit);
    this.scene.add(
      this.horizon.group,
      this.boulevard.group,
      this.plaza.group,
      this.ribbon,
      this.hemi,
      this.key,
      ...this.nearestLights,
      this.player.root,
      this.echo.root,
    );

    // Mount all 24 NTU-mapped campus halls on the 6x4 boulevard grid (28m spacing), sculptures at 1.3x
    const fronts = new Map<string, number>(), roofs = new Map<string, number>(), beaconZ = new Map<string, number>();
    for (const spec of CAMPUS_BUILDINGS) {
      const accentInt = new THREE.Color(spec.visualDiff.accentHex).getHex();
      const art = this.artHooks?.buildBuildingExterior(spec, { dark: true });
      const scale = art ? S : 1;
      const site = new Site(
        spec.id,
        spec.title,
        point(spec.worldCenter[0], spec.worldCenter[1]),
        spec.footprint[0] * scale,
        spec.footprint[1] * scale,
        spec.height * scale,
        accentInt,
        0,
        spec,
        art ? PLINTH : undefined,
      );
      if (art) {
        site.artResult = art;
        art.group.scale.setScalar(S);
        site.root.add(art.group);
        // Objective-only entrance portal (UX-01: only the active target hall's doorway glows).
        const b = new Assembly();
        const deck = .22 * S, clear = 2.7 * S, jamb = 1.36 * S;
        for (const s of [-1, 1]) b.box(site.entrance, .06, clear, .05, s * jamb, deck + clear / 2, site.front + .07);
        b.box(site.entrance, jamb * 2 + .06, .06, .05, 0, deck + clear, site.front + .07);
        // Walk-in mat: calm stone pad with the objective tint, inside the guidance light frame.
        b.box(site.frost, DOOR_MAT.halfWidth * 2 - .24, .012, DOOR_MAT.depth - .26, 0, DECK_Y + .006,
          site.front + DOOR_MAT.start + DOOR_MAT.depth / 2);
        b.mount(site.root);
        site.root.updateMatrixWorld(true);
        const box = new THREE.Box3().setFromObject(art.group);
        site.roof = Number.isFinite(box.max.y) ? box.max.y : spec.height * S;
        if (Number.isFinite(box.max.z)) beaconZ.set(spec.id, Math.max(site.center.y + site.front, box.max.z));
        roofs.set(spec.id, site.roof);
      } else {
        buildBuildingShell(site, this.sharedMats, true);
        site.roof = spec.height + 1.2;
        roofs.set(spec.id, site.roof);
      }
      fronts.set(spec.id, site.center.y + site.front);
      site.podium = buildLowPodium(site.width + PLINTH.side * 1.6, site.depth + PLINTH.back + PLINTH.front, this.podiumMat, this.podiumRimMat);
      site.podium.position.set(site.center.x, 0, site.center.y - (PLINTH.back - PLINTH.front) * 0.35);
      site.podium.visible = false;
      this.sites.push(site);
      this.buildingSites.push(site);
      this.scene.add(site.root, site.podium);
    }
    this.guidance = new CampusGuidance(fronts, roofs, beaconZ);
    this.scene.add(this.guidance.group);

    this.applyTheme(true);
    this.resize = new ResizeObserver(() => this.fit());
    this.resize.observe(host);
    this.fit();
    this.spawnOutside();
    this.bindEvents();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then((cast) => {
      if (this.disposed) return;
      this.cast = cast;
      this.applyOutfitAccent(this.outfitId);
      this.echo.dress(cast);
      this.spawnWalkers(cast);
    }).catch((error) => console.warn("Campus character load failed", error));
  }

  private spawnWalkers(cast: Cast) {
    const blocks: Array<[number, number]> = [[1, 1], [3, 1], [4, 2], [2, 2], [0, 3], [5, 0], [2, 0], [3, 3], [1, 2], [4, 0], [5, 2], [0, 1]];
    const looks = Object.values(outfits);
    blocks.forEach(([col, row], i) => {
      const x0 = (col - 3) * 28 + FOOTPATH_INSET, x1 = (col - 2) * 28 - FOOTPATH_INSET;
      const z0 = (row - 2) * 28 + FOOTPATH_INSET, z1 = (row - 1) * 28 - FOOTPATH_INSET;
      const loop = [point(x0, z0), point(x1, z0), point(x1, z1), point(x0, z1)];
      const actor = new Actor();
      actor.dress(cast, looks[(i * 3 + 1) % looks.length]);
      actor.shadow.opacity = this.dark ? .6 : .3;
      actor.root.traverse((o) => { o.raycast = () => undefined; });
      const length = 2 * ((x1 - x0) + (z1 - z0));
      this.walkers.push({ actor, loop, length, s: ((i * 0.37) % 1) * length, speed: 1.15 + (i % 4) * .14, dir: i % 2 ? 1 : -1 });
      this.scene.add(actor.root);
    });
  }

  private updateWalkers(dt: number) {
    for (const w of this.walkers) {
      w.s = (w.s + w.dir * w.speed * dt + w.length) % w.length;
      let rest = w.s, i = 0;
      while (i < 4) {
        const seg = w.loop[i].distanceTo(w.loop[(i + 1) % 4]);
        if (rest <= seg) break;
        rest -= seg;
        i++;
      }
      const a = w.loop[i % 4], b = w.loop[(i + 1) % 4];
      const prev = w.actor.pos.clone();
      w.actor.pos.copy(a).lerp(b, rest / Math.max(.001, a.distanceTo(b)));
      const moved = prev.distanceTo(w.actor.pos);
      if (moved > .0005 && moved < 2) w.actor.facing = Math.atan2(w.actor.pos.x - prev.x, w.actor.pos.y - prev.y);
      w.actor.pose(dt, moved < 2 ? moved : 0);
    }
  }

  private fit() {
    const host = this.renderer.domElement.parentElement;
    if (!host) return;
    const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
    const aspect = w / h;
    this.camera.fov = radToDeg(2 * Math.atan(Math.tan(degToRad(56 / 2)) * Math.max(1, 1.55 / aspect)));
    this.camera.clearViewOffset();
    this.stage.setSize(w, h);
    this.updateCamera();
  }

  public applyTheme(dark: boolean): void {
    this.dark = dark;
    const pal = paletteOf(dark);
    this.horizon.applyTheme(dark);
    this.stage.theme(dark);
    this.sharedMats.applyTheme(dark);
    this.boulevard.applyTheme(dark);
    this.plaza.applyTheme(dark);
    this.podiumMat.color.setHex(dark ? 0x222745 : 0xd6e1ea);
    this.podiumMat.roughness = dark ? .64 : .58;
    this.podiumMat.metalness = dark ? .2 : .06;
    this.podiumRimMat.color.setHex(dark ? 0x4c4b8c : 0x2dd4bf);
    for (const w of this.walkers) w.actor.shadow.opacity = dark ? .6 : .3;
    this.scene.environmentIntensity = pal.environment;
    this.hemi.color.setHex(pal.hemiSky);
    this.hemi.groundColor.setHex(pal.hemiGround);
    this.hemi.intensity = pal.hemiIntensity;
    this.key.color.setHex(pal.sun);
    this.key.intensity = pal.sunIntensity;
    this.player.shadow.opacity = this.echo.shadow.opacity = dark ? .68 : .34;

    for (const site of this.sites) {
      site.artResult?.applyTheme?.({ dark });
      this.dressSite(site);
    }
    this.setFrontier(...this.papers);
    release(this.end);
    this.end = new THREE.Group();
    const landmark = buildLandmark(dark);
    // Off the boulevard axis so the vanishing point belongs to the halls, not the skyline landmark.
    landmark.position.set(-138, 0, -150);
    landmark.scale.setScalar(1.15);
    this.end.add(landmark);
    this.scene.add(this.end);
    this.guidance.setRoute(this.roadPlan.routeBuildingIds, this.roadPlan.nextBuildingId, this.courseAccentColor, dark);
    this.updateRoadCenterColors(performance.now() / 1000);
  }

  private dressSite(site: Site) {
    const { dark } = this;
    site.tint.setHex(site.accent);
    if (!dark) site.tint.multiplyScalar(.82);
    // Architectural stone/slate threshold mat: calm in both dark & light modes (never neon block, UX-06)
    const isObj = site.entrance.visible;
    site.frost.color
      .setHex(dark ? 0x263442 : 0xc6d2dc)
      .lerp(site.tint, isObj ? .16 : .03)
      .multiplyScalar(site.dimmed ? .45 : 1);
    site.frost.emissive.setHex(dark ? 0x263442 : 0x9ab0c2).lerp(site.tint, isObj ? .45 : .12);
    if (site.signMesh && site.spec) {
      const mat = site.signMesh.material as THREE.MeshBasicMaterial;
      const next = makeBuildingSignTexture(
        site.spec.code,
        site.spec.shortTitle,
        site.spec.visualDiff.accentHex,
        dark,
      );
      mat.map?.dispose();
      mat.map = next;
      mat.needsUpdate = true;
    }
    site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), performance.now(), dark);
  }

  /** Update glowing RoadGraph course route + building highlight without rebuilding the 3D scene! */
  public setCourseRoadLighting(plan: CourseRoadLightingPlan, accentHex: string): void {
    const changed =
      this.roadPlan.nextBuildingId !== plan.nextBuildingId ||
      this.roadPlan.orderedCourseEdgeIds.join(",") !== plan.orderedCourseEdgeIds.join(",");
    this.roadPlan = plan;
    this.courseAccentColor.set(accentHex || "#38BDF8");
    this.ribbon.setColor(this.courseAccentColor);
    if (changed) {
      this.roadLitProgress = 0;
      this.pingGuidance();
    }
    const activeSet = new Set(plan.routeBuildingIds);
    if (plan.nextBuildingId) activeSet.add(plan.nextBuildingId);
    for (const site of this.buildingSites) {
      site.inActiveCourse = activeSet.size === 0 || activeSet.has(site.id);
    }
    this.guidance.setRoute(plan.routeBuildingIds, plan.nextBuildingId, this.courseAccentColor, this.dark);
    this.updateRoadCenterColors(performance.now() / 1000);
  }

  private updateRoadCenterColors(nowSec: number) {
    const inst = this.guidance.centerline;
    const baseHex = paletteOf(this.dark).lineBase;
    const nextEdgeSet = new Set(this.roadPlan.nextStepEdgeIds);
    const ordered = this.roadPlan.orderedCourseEdgeIds;
    const litCount = Math.floor(this.roadLitProgress);
    const litFrac = this.roadLitProgress - litCount;
    const pulse = .85 + .15 * Math.sin(nowSec * 3.8);

    // Reset all 58 segments to subtle dim base
    this.roadColorScratch.setHex(baseHex);
    for (let i = 0; i < CAMPUS_ROAD_GRAPH.edges.length; i++) {
      inst.setColorAt(i, this.roadColorScratch);
    }

    // Sequentially light course itinerary segments in the active course's accent color
    // (night: hot neon for bloom; day: deepened accent so it reads on pale porcelain paving)
    const routeCol = this.dark
      ? this.courseAccentColor.clone().multiplyScalar(1.15)
      : this.courseAccentColor.clone().lerp(new THREE.Color(0x0b3b44), .18);
    const nextBoost = this.dark
      ? this.courseAccentColor.clone().lerp(new THREE.Color(0xffffff), .26).multiplyScalar(1.5)
      : this.courseAccentColor.clone().lerp(new THREE.Color(0x0b3b44), .05);
    for (let k = 0; k < ordered.length; k++) {
      const idx = this.guidance.edgeIndexById.get(ordered[k]);
      if (idx === undefined) continue;
      if (k > litCount) continue;
      const fade = k === litCount ? smoothstep(litFrac, 0, 1) : 1;
      const isNext = nextEdgeSet.has(ordered[k]);
      this.roadColorScratch.setHex(baseHex);
      if (isNext) {
        this.roadColorScratch.lerp(nextBoost, fade * (.88 + .12 * pulse));
      } else {
        this.roadColorScratch.lerp(routeCol, fade * (this.dark ? .94 : .9));
      }
      inst.setColorAt(idx, this.roadColorScratch);
    }
    if (inst.instanceColor) inst.instanceColor.needsUpdate = true;
    this.guidance.syncNodes();
  }

  private updateNearestPointLights() {
    const ranked = this.buildingSites
      .map((s) => ({ s, d2: s.door.distanceToSquared(this.player.pos) }))
      .sort((a, b) => a.d2 - b.d2)
      .slice(0, this.nearestLights.length);

    ranked.forEach(({ s }, i) => {
      const light = this.nearestLights[i];
      const pos = s.world(0, s.front + 1.2);
      light.position.set(pos.x, 3.6, pos.y);
      const warm = (s.spec?.visualDiff.colorTempK ?? 5000) < 4400;
      light.color.setHex(warm ? 0xffe8c8 : 0xdceeff).lerp(new THREE.Color(s.accent), s.entrance.visible ? .35 : .15);
      const scale = s.dimmed ? .15 : s.entrance.visible ? 1.25 : s.inActiveCourse ? .85 : .4;
      light.intensity = (this.dark ? 4.8 : 2.2) * scale;
    });
  }

  public setFrontier(papers: StreetPaper[], archive: boolean): void {
    const key = JSON.stringify([papers, archive, this.dark, activeLook()]);
    if (key === this.papersKey) return;
    this.papersKey = key;
    this.papers = [papers, archive];
    for (let i = this.sites.length - 1; i >= 0; i--) {
      const site = this.sites[i];
      if (site.spec) continue;
      this.sites.splice(i, 1);
      release(site.root);
      if (this.entered === site) this.entered = undefined;
    }
    papers.slice(0, STATION_SPOTS.length).forEach((paper, i) => {
      const [x, z, yaw] = STATION_SPOTS[i];
      const site = new Site(
        `frontier:${paper.id}`,
        paper.title,
        point(x, z),
        4.2,
        3.2,
        3.4,
        new THREE.Color(paper.accent).getHex(),
        yaw,
      );
      buildPaperStation(site.root, site.accent, paper.ready, this.dark);
      this.addMat(site);
    });
    if (archive) {
      const site = new Site("archive", "檔案館", point(-56, STATION_Z), 5.2, 3.2, 3.4, 0xf3cc84, 0);
      buildArchive(site.root, this.dark, 5.2, 3.2, 3.4);
      this.addMat(site);
    }
    this.path = [];
    this.player.pos.copy(this.safePoint(this.player.pos));
    this.setActiveObjective(this.objective);
  }

  private addMat(site: Site) {
    const b = new Assembly();
    b.box(site.frost, 3.1, .02, 1.35, 0, .014, site.front + .75);
    for (const side of [-1, 1]) {
      b.box(site.edge, .032, .008, 1.38, side * 1.56, .031, site.front + .75);
      b.box(site.entrance, .072, .016, 1.4, side * 1.56, .046, site.front + .75);
      b.box(site.entrance, .076, 2.8, .035, side * 1.45, 1.4, site.front + .04);
    }
    b.mount(site.root);
    this.sites.push(site);
    this.scene.add(site.root);
    this.dressSite(site);
  }

  public setHalls(dimmed: Set<string>, learned: Set<string>): void {
    const dimmedCanon = new Set([...dimmed].map(canonicalCampusBuildingId));
    const learnedCanon = new Set([...learned].map(canonicalCampusBuildingId));
    for (const site of this.buildingSites) {
      const d = dimmedCanon.has(site.id);
      const l = learnedCanon.has(site.id);
      if (d === site.dimmed && l === site.learned) continue;
      if (site.dimmed && !d) this.stage.pulse(site.center.x, site.center.y, site.tint, 10);
      site.dimmed = d;
      site.learned = l;
      this.dressSite(site);
    }
  }

  public celebrate(): void {
    this.stage.pulse(this.player.pos.x, this.player.pos.y, activeLook().accent, 22);
  }

  public setCustomFacility(spec: CustomFacility | null) {
    this.custom = spec ?? undefined;
    // On the 24-building campus, custom courses map directly onto matching NTU department buildings!
    this.setActiveObjective(this.objective);
  }

  public setActiveObjective(target: SceneObjectiveTarget | null) {
    const prevId = this.objective?.id;
    let resolved = target;
    if (target?.kind === "facility-entrance") {
      const mapped =
        target.id === "template" && this.custom?.id
          ? canonicalCampusBuildingId(this.custom.id)
          : canonicalCampusBuildingId(target.id);
      resolved = { ...target, id: mapped };
    }
    if (resolved?.id !== prevId || resolved?.kind !== this.objective?.kind) this.pingGuidance();
    this.objective = resolved;
    for (const site of this.sites) {
      // UX-01: ONLY the single next target building entrance glows!
      site.entrance.visible =
        this.objective?.kind === "facility-entrance" && site.id === this.objective.id;
    }
    this.updateNear();
  }

  public pingGuidance() {
    this.ribbon.ping();
  }

  public applyOutfitAccent(outfitId: string): void {
    this.outfitId = outfitId;
    if (this.cast) {
      const look: Look = this.customAppearance
        ? ({ ...this.customAppearance } as unknown as Look)
        : (outfits[outfitId] ?? outfits["academy-cadet"]);
      this.player.dress(this.cast, look);
    }
  }

  public applyAppearance(appearance: CharacterAppearance | null): void {
    this.customAppearance = appearance;
    if (this.cast) {
      const look: Look = appearance
        ? ({ ...appearance } as unknown as Look)
        : (outfits[this.outfitId] ?? outfits["academy-cadet"]);
      this.player.dress(this.cast, look);
    }
  }

  public setWalkSpeedMultiplier(mult: number): void {
    this.walkSpeedMultiplier = clamp(Number.isFinite(mult) ? mult : 2.8, 1.0, 4.0);
  }

  public getWalkSpeedMultiplier(): number {
    return this.walkSpeedMultiplier;
  }

  public setFacilityAlert(facilityId: CampusFacilityId, alert: boolean): void {
    const bid = canonicalCampusBuildingId(facilityId);
    const site = this.sites.find((s) => s.id === bid);
    if (!site) return;
    site.alert = alert;
    site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), performance.now(), this.dark);
  }

  private safePoint(desired: Point) {
    const p = bounds.clampPoint(desired, point(0, 0));
    for (const site of this.sites) {
      const q = site.local(p);
      if (!site.walls.some((w) => w.containsPoint(q))) continue;
      const candidates = site.walls.flatMap(({ min, max }) => [
        point(q.x, min.y - .002), point(q.x, max.y + .002),
        point(min.x - .002, q.y), point(max.x + .002, q.y),
      ]);
      const closest = candidates
        .filter((v) => !site.walls.some((w) => w.containsPoint(v)))
        .sort((a, b) => a.distanceToSquared(q) - b.distanceToSquared(q))[0];
      if (closest) return site.world(closest.x, closest.y);
    }
    return p;
  }

  private shoulder() {
    const { pos, facing } = this.player;
    return this.safePoint(point(1.12, -.55).rotateAround(origin, -facing).add(pos));
  }

  private updateNear() {
    const candidates = this.sites.map((site) => ({
      approach: site.door,
      target: {
        kind: "facility-entrance" as const,
        id: site.id,
        label: site.title,
        actionLabel: site.dimmed ? "巡修" : site.spec ? "進入" : "進去看",
      },
    }));
    const target = this.proximity.update(
      candidates,
      this.player.pos,
      this.player.facing,
      this.camera,
      this.objective,
      this.callbacks.onNearbyTargetChange,
    );
    const site = this.sites.find((s) => s.id === target?.id);
    this.nearBuildingId = site?.spec ? site.id : null;
    const nearCore = site ? CORE_BUILDING_TO_FACILITY[site.id] ?? null : null;
    if (nearCore !== this.near) {
      this.near = nearCore;
      this.callbacks.onNearFacilityChange?.(nearCore);
    }
  }

  public spawnOutside(facilityOrBuildingId?: string): void {
    const canonical = facilityOrBuildingId ? canonicalCampusBuildingId(facilityOrBuildingId) : undefined;
    const site = canonical ? this.sites.find((s) => s.id === canonical) : undefined;
    // Default central avenue spawn (0, 0) looks straight North at DataCenter, Lecture Hall, Physical AI & CSIE!
    const pos = site
      ? site.world(0, site.front + (site.spec ? DOOR_MAT.start + DOOR_MAT.depth + 1.4 : 2.6))
      : point(0, 1.4);
    // Exiting a building faces outward (away from the doorway toward the boulevard); initial avenue spawn faces North.
    this.teleportForTest(pos.x, pos.y, site?.yaw ?? 0, 12.4, .32, site ? site.yaw : undefined);
    if (site) this.exitGraceUntil = performance.now() + 650;
  }

  /** Deterministic hero 3/4 exterior framing for automated 5-angle screenshots (campus-shots.mjs). */
  public focusBuildingExterior(buildingId: string): boolean {
    const canonical = canonicalCampusBuildingId(buildingId);
    const site = this.buildingSites.find((s) => s.id === canonical);
    if (!site) return false;
    const pos = site.world(0, site.front + DOOR_MAT.start + DOOR_MAT.depth + 2.2);
    // Pull back generously for tall towers (>11m) with a lower pitch so crowns & spires have clean sky headroom.
    const roof = site.roof || site.height;
    const dist = roof > 11
      ? clamp(12 + roof * 1.45, 24, 46)
      : clamp(10 + roof * .95, 16, 26);
    const pitch = roof > 11
      ? clamp(.25 - (roof - 11) * .004, .2, .25)
      : clamp(.26 + roof * .003, .26, .3);
    this.teleportForTest(pos.x, pos.y, 0, dist, pitch);
    return true;
  }

  public teleportForTest(x: number, z: number, yaw = 0, distance = 12.4, pitch = .32, facing?: number): void {
    this.cancelInput();
    this.entered = undefined;
    this.entering = undefined;
    this.exitGraceUntil = 0;
    this.yaw = yaw;
    this.distance = clamp(distance, 6, 110);
    this.pitch = clamp(pitch, .16, 1.15);
    this.player.pos.copy(this.safePoint(point(x, z)));
    this.player.facing = this.echo.facing = facing ?? yaw + Math.PI;
    this.echo.pos.copy(this.shoulder());
    for (const actor of [this.player, this.echo]) {
      actor.root.rotation.y = actor.facing;
      actor.pose(0, 0);
    }
    this.updateNearestPointLights();
    this.updateCamera();
    this.updateNear();
    this.emitTelemetry(true);
    this.stage.render();
  }

  public walkToFacility(facilityOrBuildingId: string): void {
    const canonical =
      facilityOrBuildingId === "template" && this.roadPlan.nextBuildingId
        ? this.roadPlan.nextBuildingId
        : canonicalCampusBuildingId(facilityOrBuildingId);
    const site = this.sites.find((s) => s.id === canonical || s.id === facilityOrBuildingId);
    if (!site) return;
    this.path = routeOnCampus(this.sites, this.player.pos, site.door, site);
  }

  private emitTelemetry(force = false) {
    if (!this.callbacks.onPlayerTelemetry) return;
    const now = performance.now();
    if (!force && now - this.lastTelemetryAt < 75) return;
    this.lastTelemetryAt = now;
    this.callbacks.onPlayerTelemetry({
      x: this.player.pos.x,
      z: this.player.pos.y,
      yaw: this.player.facing,
      nearBuildingId: this.nearBuildingId,
    });
  }

  private move(dt: number, now: number) {
    const held = (key: string) => Number(this.keys.has(key));
    this.yaw += (held("ArrowLeft") - held("ArrowRight")) * 2.2 * dt;
    this.pitch = clamp(this.pitch + (held("ArrowUp") - held("ArrowDown")) * 1.3 * dt, .16, 1.15);
    const direction = point(held("KeyD") - held("KeyA"), held("KeyS") - held("KeyW"));
    direction.normalize().rotateAround(origin, -this.yaw);
    const manual = direction.lengthSq() > 0;
    if (manual) this.path = [];
    const { pos } = this.player;
    const start = pos.clone();
    const baseSpeed = held("ShiftLeft") || held("ShiftRight") ? 13.5 : 8.6;
    let budget = baseSpeed * this.walkSpeedMultiplier * dt;
    let arrival: Site | undefined;
    do {
      const step = Math.min(budget, .16);
      if (manual) {
        pos.copy(this.safePoint(pos.clone().addScaledVector(direction, step)));
        budget -= step;
      } else if (this.path.length) {
        const target = this.path[0], dist = pos.distanceTo(target);
        if (dist <= step) {
          pos.copy(target);
          this.path.shift();
        } else {
          pos.lerp(target, step / dist);
        }
        budget -= Math.min(step, dist);
      } else {
        budget = 0;
      }
      const mat = this.sites.find((site) => site.mat.containsPoint(site.local(pos)));
      if (!mat) this.entered = undefined;
      if (mat && mat !== this.entered && now >= this.exitGraceUntil) {
        this.entered = mat;
        this.cancelInput();
        arrival = mat;
        break;
      }
    } while (budget > 0);

    const moved = start.distanceTo(pos);
    if (moved > .001) this.player.facing = Math.atan2(pos.x - start.x, pos.y - start.y);
    this.player.pose(dt, moved);
    const echo = this.echo;
    const previous = echo.pos.clone();
    const echoFollow = 10 + 3.5 * this.walkSpeedMultiplier;
    echo.pos.copy(this.safePoint(echo.pos.clone().lerp(this.shoulder(), 1 - Math.exp(-echoFollow * dt))));
    echo.facing = this.player.facing;
    echo.pose(dt, previous.distanceTo(echo.pos));
    this.updateNear();
    if (moved > .001) this.emitTelemetry(false);
    if (arrival) this.entering = { site: arrival, at: now };
  }

  private arrive({ id, spec }: Site) {
    if (id === "archive") {
      this.callbacks.onEnterArchive?.();
      return;
    }
    if (id.startsWith("frontier:")) {
      this.callbacks.onEnterStation?.(id.slice("frontier:".length));
      return;
    }
    const core = CORE_BUILDING_TO_FACILITY[id];
    if (core) {
      this.callbacks.onEnterFacility(core);
      return;
    }
    if (spec) {
      if (this.callbacks.onEnterBuilding) {
        this.callbacks.onEnterBuilding(spec.id);
      } else {
        this.callbacks.onEnterCustomFacility?.(spec.id);
      }
    } else if (isCoreFacility(id)) {
      this.callbacks.onEnterFacility(id);
    }
  }

  private updateCamera() {
    const { x, y: z } = this.player.pos;
    const camera = this.camera;
    const horizontal = Math.cos(this.pitch) * this.distance;
    const overview = smoothstep(this.distance, 6, 12.4) * smoothstep(this.pitch, .16, .32);
    const lift = 5.2 * overview;
    camera.position.set(
      x + Math.sin(this.yaw) * horizontal,
      1.65 + lift + Math.sin(this.pitch) * this.distance,
      z + Math.cos(this.yaw) * horizontal,
    );
    camera.lookAt(x, 1.65 + lift * .65, z);
    camera.updateMatrixWorld();

    // Hide any building superstructure that occludes the camera-to-player line of sight or sits right
    // against the lens, keeping only its flat 0.24m ground podium (zero purple fog, zero empty void).
    const eye = point(camera.position.x, camera.position.z);
    const nearBox = new THREE.Box2();
    const cullBox = new THREE.Box2();
    const culled = new Set<string>();
    for (const site of this.sites) {
      const a = site.local(eye);
      const top = Math.max(site.height, site.roof);
      if (site.spec && camera.position.y < top + 4.5) {
        nearBox.copy(site.body).expandByScalar(5.5);
        if (nearBox.containsPoint(a)) { site.setOccluded(true); culled.add(site.id); continue; }
      }
      cullBox.copy(site.body).expandByScalar(1.2);
      const blocks = [this.player, this.echo].some((actor) => {
        const b = site.local(actor.pos);
        // At street-level pitches cull anything standing between camera and walker (even low roofs
        // that would otherwise slice the foreground); from the overview keep the height-aware test.
        const t = this.pitch < .45 ? 1 : clamp((top + .2) / Math.max(.5, camera.position.y), 0, 1);
        return crosses(b, b.clone().lerp(a, t), cullBox);
      });
      site.setOccluded(blocks);
      if (blocks) culled.add(site.id);
    }
    this.guidance?.setCulled(culled);
  }

  private pick(e: PointerEvent) {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = point((e.clientX - rect.left) * 2 / rect.width - 1, 1 - (e.clientY - rect.top) * 2 / rect.height);
    const ray = this.raycaster;
    ray.setFromCamera(ndc, this.camera);
    const targets: THREE.Object3D[] = this.echo.handle ? [this.echoHit] : [];
    for (const site of this.sites) {
      site.root.traverseVisible((obj) => {
        if (obj instanceof THREE.Mesh) targets.push(obj);
      });
    }
    const hit = ray.intersectObjects(targets, false)[0];
    if (hit?.object === this.echoHit) return "echo";
    if (hit) {
      let cur: THREE.Object3D | null = hit.object;
      while (cur) {
        const found = this.sites.find((s) => s.root === cur);
        if (found) return found;
        cur = cur.parent;
      }
    }
    const p = ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0)), new THREE.Vector3());
    if (!p || !bounds.containsPoint(point(p.x, p.z))) return;
    const floor = this.safePoint(point(p.x, p.z));
    return this.sites.find((s) => s.mat.containsPoint(s.local(floor))) ?? floor;
  }

  private get active() {
    return this.inputEnabled && !this.paused && !this.overlaysOpen && !this.disposed;
  }

  private cancelInput() {
    this.keys.clear();
    this.path = [];
    this.drag = undefined;
    this.renderer.domElement.style.cursor = "";
  }

  private bindEvents() {
    const options = { signal: this.events.signal };
    const canvas = this.renderer.domElement;
    const movement = ["KeyW", "KeyA", "KeyS", "KeyD"];
    const controls = new Set([...movement, "ShiftLeft", "ShiftRight", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]);
    window.addEventListener("keydown", (e) => {
      if (!this.active || !controls.has(e.code) || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
      if (e.code.startsWith("Arrow")) e.preventDefault();
      this.keys.add(e.code);
      if (movement.includes(e.code)) this.path = [];
    }, options);
    window.addEventListener("keyup", (e) => this.keys.delete(e.code), options);
    window.addEventListener("blur", () => this.cancelInput(), options);
    canvas.addEventListener("pointerdown", (e) => {
      if (!this.active || e.button !== 0 || this.drag) return;
      this.drag = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
      canvas.setPointerCapture(e.pointerId);
    }, options);
    canvas.addEventListener("pointermove", (e) => {
      if (!this.active) return;
      const drag = this.drag;
      if (!drag) {
        const hit = this.pick(e);
        canvas.style.cursor = hit === "echo" || hit instanceof Site ? "pointer" : "";
        return;
      }
      if (drag.id !== e.pointerId) return;
      const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
      if (!drag.moved && Math.hypot(dx, dy) < 6) return;
      drag.moved = true;
      drag.x = e.clientX;
      drag.y = e.clientY;
      this.yaw -= dx * .0065;
      this.pitch = clamp(this.pitch + dy * .005, .16, 1.15);
      canvas.style.cursor = "grabbing";
    }, options);
    canvas.addEventListener("pointerup", (e) => {
      const drag = this.drag;
      if (!drag || drag.id !== e.pointerId) return;
      this.drag = undefined;
      canvas.style.cursor = "";
      if (!this.active || drag.moved || Math.hypot(e.clientX - drag.x, e.clientY - drag.y) >= 6) return;
      const hit = this.pick(e);
      if (hit === "echo") this.callbacks.onClickEcho();
      else if (hit instanceof Site) this.walkToFacility(hit.id);
      else if (hit) this.path = routeOnCampus(this.sites, this.player.pos, hit);
    }, options);
    canvas.addEventListener("lostpointercapture", () => { this.drag = undefined; }, options);
    canvas.addEventListener("wheel", (e) => {
      if (!this.active) return;
      e.preventDefault();
      this.distance = clamp(this.distance + e.deltaY * (e.deltaMode ? .28 : .012), 6, 42);
    }, { ...options, passive: false });
  }

  public setInputEnabled(enabled: boolean): void {
    this.inputEnabled = enabled;
    if (!enabled) this.cancelInput();
  }

  public setOverlayPaused(paused: boolean): void {
    this.paused = paused;
    if (paused) this.cancelInput();
    this.lastTime = performance.now();
  }

  public setOverlaysOpen(open: boolean): void {
    this.overlaysOpen = open;
    if (open) this.cancelInput();
  }

  public snapshot(): string {
    this.teleportForTest(0, 1.4, 0, 13, .32);
    return this.renderer.domElement.toDataURL("image/webp", .85);
  }

  public getGeometryDiagnostics(): StreetGeometryDiagnostics {
    const overlappingBuildings: Array<[string, string]> = [];
    const outOfBoundsBuildings: string[] = [];
    const boxes = this.buildingSites.map((s) => ({
      id: s.id,
      box: new THREE.Box2(
        point(s.center.x - s.width / 2, s.center.y - s.depth / 2),
        point(s.center.x + s.width / 2, s.center.y + s.depth / 2),
      ),
    }));
    for (let i = 0; i < boxes.length; i++) {
      if (!bounds.containsBox(boxes[i].box)) outOfBoundsBuildings.push(boxes[i].id);
      for (let j = i + 1; j < boxes.length; j++) {
        if (boxes[i].box.intersectsBox(boxes[j].box)) {
          overlappingBuildings.push([boxes[i].id, boxes[j].id]);
        }
      }
    }
    const avgFps = this.fpsSamples.length
      ? Math.round(this.fpsSamples.reduce((a, b) => a + b, 0) / this.fpsSamples.length)
      : 60;
    return {
      buildingCount: this.buildingSites.length,
      roadEdgeCount: CAMPUS_ROAD_GRAPH.edges.length,
      drawCalls: this.renderer.info.render.calls,
      fps: avgFps,
      overlappingBuildings,
      outOfBoundsBuildings,
      artHookBuildings: this.buildingSites.filter((s) => Boolean(s.artResult)).map((s) => s.id),
      playerInBounds: bounds.containsPoint(this.player.pos),
    };
  }

  public getDebugState() {
    const playerPos: [number, number] = [this.player.pos.x, this.player.pos.y];
    return {
      castReady: !!this.player.handle && !!this.echo.handle,
      playerPos,
      nearFacilityId: this.near,
      nearBuildingId: this.nearBuildingId,
      buildingCount: this.buildingSites.length,
      facilityCount: this.buildingSites.length,
      roadEdgeCount: CAMPUS_ROAD_GRAPH.edges.length,
      litRoadCount: this.roadPlan.orderedCourseEdgeIds.length,
      litRoadEdges: [...this.roadPlan.orderedCourseEdgeIds],
      nextBuildingId: this.roadPlan.nextBuildingId,
      frontier: this.sites.filter((s) => !s.spec).map((s) => s.id),
      cameraYaw: this.yaw,
      cameraPitch: this.pitch,
      walkSpeedMultiplier: this.walkSpeedMultiplier,
    };
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    this.raf = requestAnimationFrame(this.frame);
    const rawDt = (now - this.lastTime) / 1000;
    const dt = clamp(rawDt, 0, .15);
    this.lastTime = now;
    if (rawDt > 0.001) {
      this.fpsSamples.push(Math.min(120, 1 / rawDt));
      if (this.fpsSamples.length > 30) this.fpsSamples.shift();
    }
    if (this.paused) return;

    // Animate sequential RoadGraph centerline lighting on course switch
    if (this.roadLitProgress < this.roadPlan.orderedCourseEdgeIds.length) {
      this.roadLitProgress = Math.min(
        this.roadPlan.orderedCourseEdgeIds.length,
        this.roadLitProgress + dt * 12.0,
      );
    }
    this.updateRoadCenterColors(now / 1000);

    if (this.entering) {
      const { site, at } = this.entering;
      const room = Boolean(site.spec);
      if (!room || now - at > PUSH_MS || matchMedia("(prefers-reduced-motion: reduce)").matches) {
        this.entering = undefined;
        this.arrive(site);
      }
    } else if (this.active) {
      this.move(dt, now);
    }
    if (this.disposed) return;

    this.updateNearestPointLights();
    for (const site of this.sites) {
      site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), now, this.dark);
    }
    const destination = this.sites.find((site) => site.entrance.visible);
    this.guidance.update(now / 1000, this.camera);
    this.plaza.update(now / 1000);
    this.updateWalkers(dt);
    this.ribbon.update(
      this.player.pos,
      destination?.door,
      (a, b) => routeOnCampus(this.sites, a, b, destination),
      now / 1000,
      () => .032,
    );
    this.updateCamera();
    if (this.entering) {
      const t = smoothstep(now - this.entering.at, 0, PUSH_MS), { site } = this.entering;
      const inside = site.world(0, site.front - 1.2);
      this.camera.position.lerp(new THREE.Vector3(inside.x, 1.9, inside.y), t * .82);
      const deep = site.world(0, -site.front);
      const from = this.camera.quaternion.clone();
      this.camera.lookAt(deep.x, 1.7, deep.y);
      this.camera.quaternion.slerpQuaternions(from, this.camera.quaternion.clone(), t);
    }
    this.stage.render();
  };

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.resize.disconnect();
    this.events.abort();
    for (const site of this.sites) {
      site.artResult?.dispose?.();
    }
    this.sharedMats.dispose();
    this.boulevard.dispose();
    this.plaza.dispose();
    this.podiumMat.dispose();
    this.podiumRimMat.dispose();
    for (const w of this.walkers) w.actor.undress();
    this.guidance.dispose();
    this.stage.dispose();
    this.horizon.dispose();
    this.player.undress();
    this.echo.undress();
    release(this.scene);
    this.environment.dispose();
    this.renderer.forceContextLoss();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
