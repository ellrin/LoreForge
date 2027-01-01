import {
  Assembly, release, buildChassisBadge, buildCurtainWalls, buildModularSideWalls, buildSuspendedCeiling, createCampusHorizon,
  InteriorGuidance, objectiveLight, updateLabGuidance, type SceneObjectiveTarget, type SceneProximityTarget,
} from "./CampusAtmosphere";
import * as THREE from "three";
import { activeLook } from "./look";
import { Stage } from "./stage";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { loadCast, type Cast, type Look } from "../arrival/cast";
import { loadSavedAppearance, type CharacterAppearance } from "./character";

export interface DataCenterBaySpec {
  id: string;
  code: string;        // e.g. "A 區"
  title: string;       // e.g. "控制平面叢集"
  courseId: string;    // e.g. "k8s-campaign" | "kuberay-campaign"
  gridX: number;       // center cell X in [2..18]
  gridZ: number;       // center cell Z in [3..13]
  accentHex: string;
  status: "lit" | "alert" | "cleared" | "dim";
  rackStyle: "control" | "worker" | "network" | "gpu";
  masterNpcId: string;
}

export interface DataCenterNpcSpec {
  id: string;
  name: string;        // e.g. "塔台教授" | "小安 · 菜鳥工程師"
  role: "junior" | "senior" | "master";
  homeGridX: number;
  homeGridZ: number;
  bayId?: string;
  appearance: {
    age?: "Young adult" | "Adult" | "Middle-aged" | "Senior";
    jacket: "Wardrobe" | "Overcoat" | "Bomber" | "Trench" | "Cyber" | "Magic";
    trousers: "Tapered" | "Cargo" | "Wide" | "Pleated";
    hair: "Crop" | "Sweep" | "Undercut" | "Bob" | "Ponytail" | "Twintails" | "Waves" | "Shaved";
    hairColour: string;
    fabric: string;
    bottom: string;
    accent: string;
    glasses?: "None" | "Round" | "Square" | "Cat-eye" | "Tinted" | "Visor";
    bag?: "None" | "Satchel" | "Rucksack";
  };
}

export type NearbyInteractTarget = SceneProximityTarget;

export interface DataCenterCallbacks {
  onSelectBay: (bayId: string | null) => void;
  onActiveBayChange: (bayId: string | null) => void;
  onClickNpc: (npcId: string, bayId?: string) => void;
  onClickEcho: () => void;
  onMasterArrived?: (bayId: string, masterId: string) => void;
  onNearbyTargetChange?: (target: SceneProximityTarget | null) => void;
  onExitToStreet?: () => void;
}

const CELL = 2, WIDTH = 20 * CELL, DEPTH = 16 * CELL, CEILING = 7.5;
export const EXIT_Z = 30.6;
const RACK_OCCLUSION_HEIGHT = 2.9;
// The apron extends beyond the camera's orbit and the visible foreground at every zoom.
const FLOOR_SIZE = 320;
const DECK_X = 2.9, DECK_Z = 3, RACK_Z = -0.95;
const { clamp, smoothstep, degToRad, radToDeg } = THREE.MathUtils;
const OVERVIEW_FOV = 49;
const MASTER_OFFSET = new THREE.Vector2(1.65, .35);
type Handle = ReturnType<Cast["make"]>;
type Point = THREE.Vector2; // x, z on the walking plane
const point = (x: number, z: number) => new THREE.Vector2(x, z);
const cell = (x: number, z: number) => point(x * CELL, z * CELL);
const bounds = new THREE.Box2(point(.5, .5), point(WIDTH - .5, DEPTH - .5));

export const outfits: Record<string, Look> = {
  "academy-cadet": { jacket: "Cyber", trousers: "Tapered", fabric: "#24242f", bottom: "#21232c", accent: "#ffb326", bag: "None", glasses: "None" },
  "systems-architect": { jacket: "Trench", trousers: "Tapered", fabric: "#1c384a", bottom: "#151c26", accent: "#a3ff12", bag: "Satchel", glasses: "Square" },
  "ops-engineer": { jacket: "Bomber", trousers: "Cargo", fabric: "#3c5244", bottom: "#252b27", accent: "#f59e0b", bag: "Rucksack", glasses: "None" },
  "lab-researcher": { jacket: "Overcoat", trousers: "Tapered", fabric: "#d6e0eb", bottom: "#232c38", accent: "#fb923c", bag: "None", glasses: "Round" },
  "academic-scholar": { jacket: "Trench", trousers: "Pleated", fabric: "#33264d", bottom: "#1e1a2b", accent: "#c084fc", bag: "Satchel", glasses: "Round" },
  "design-craftsman": { jacket: "Bomber", trousers: "Wide", fabric: "#3a3542", bottom: "#202028", accent: "#f472b6", bag: "Satchel", glasses: "None" },
  "language-fellow": { jacket: "Overcoat", trousers: "Tapered", fabric: "#244366", bottom: "#1a2230", accent: "#60a5fa", bag: "Satchel", glasses: "None" },
};

function canvasMap(width: number, height: number) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const texture = new THREE.CanvasTexture(canvas);
  texture.colorSpace = THREE.SRGBColorSpace;
  texture.anisotropy = 8;
  return texture;
}

function flat(color: THREE.ColorRepresentation, map: THREE.Texture | null = null) {
  return new THREE.MeshBasicMaterial({ color, map, toneMapped: false });
}

function metal(color: THREE.ColorRepresentation, metalness = .56, roughness = .4) {
  return new THREE.MeshStandardMaterial({ color, metalness, roughness });
}

function panel(parent: THREE.Object3D, material: THREE.Material, w: number, h: number, x: number, y: number, z: number) {
  const mesh = new THREE.Mesh(new THREE.PlaneGeometry(w, h), material);
  mesh.position.set(x, y, z);
  parent.add(mesh);
  return mesh;
}

function chamfered(width: number, height: number, depth: number, cut: number, bevel: number) {
  const x = width / 2 - bevel, y = height / 2 - bevel;
  const shape = new THREE.Shape([
    point(-x + cut, -y), point(x - cut, -y), point(x, -y + cut), point(x, y - cut),
    point(x - cut, y), point(-x + cut, y), point(-x, y - cut), point(-x, -y + cut),
  ]);
  shape.closePath();
  return new THREE.ExtrudeGeometry(shape, {
    depth: depth - 2 * bevel, bevelSize: bevel, bevelThickness: bevel, bevelSegments: 1,
  }).center();
}

export class InteriorLinework {
  private readonly cool = new THREE.LineBasicMaterial({
    transparent: true, opacity: .46, depthWrite: false, toneMapped: false,
  });
  private readonly warm = new THREE.LineBasicMaterial({
    transparent: true, opacity: .38, depthWrite: false, toneMapped: false,
  });

  applyTheme(dark: boolean) {
    this.cool.color.setHex(dark ? 0x967245 : 0x825326);
    this.warm.color.setHex(dark ? 0x83939d : 0x53697a);
  }

  private lines(parent: THREE.Object3D, material: THREE.LineBasicMaterial, vertices: number[]) {
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.Float32BufferAttribute(vertices, 3));
    parent.add(new THREE.LineSegments(geometry, material));
  }

  deck(parent: THREE.Group, halfWidth: number, halfDepth: number) {
    const top = new THREE.PlaneGeometry(halfWidth * 2, halfDepth * 2);
    const edge = new THREE.LineSegments(new THREE.EdgesGeometry(top), this.cool);
    top.dispose();
    edge.rotation.x = -Math.PI / 2;
    edge.position.y = .094;
    parent.add(edge);
  }

  uprights(parent: THREE.Group, xs: number[], bottom: number, top: number, z: number) {
    this.lines(parent, this.warm, xs.flatMap(x => [x, bottom, z, x, top, z]));
  }
}

export class SouthExit {
  private exitArmed = false;
  private armAt = performance.now() + 900;

  constructor(readonly centerX: number, readonly threshold = EXIT_Z) {}

  reset() {
    this.exitArmed = false;
    this.armAt = performance.now() + 900;
  }

  crossed(previousZ: number, pos: Point, moving: boolean, now: number) {
    // Only a walking step across the north edge counts. Waiting on the strip,
    // sliding sideways or teleporting onto it cannot fire or re-arm the exit.
    if (previousZ < this.threshold && (moving || now >= this.armAt)) this.exitArmed = true;
    if (!this.exitArmed || !moving || pos.y <= previousZ || pos.y < this.threshold) return false;
    if (pos.x < this.centerX - 2.6 || pos.x > this.centerX + 2.6) return false;
    this.exitArmed = false;
    return true;
  }
}

function floorTexture() {
  const map = canvasMap(256, 256);
  const ctx = map.image.getContext("2d")!;
  const matte = ctx.createLinearGradient(0, 0, 256, 256);
  matte.addColorStop(0, "#f9fbfc");
  matte.addColorStop(1, "#ebeff3");
  ctx.fillStyle = matte;
  ctx.fillRect(0, 0, 256, 256);
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(2, 2, 252, 3);
  ctx.fillRect(2, 2, 3, 252);
  ctx.fillStyle = "#46536327";
  ctx.fillRect(3, 251, 250, 3);
  ctx.fillRect(251, 3, 3, 250);
  ctx.lineWidth = 4;
  ctx.strokeStyle = "rgba(18, 28, 43, .24)";
  ctx.strokeRect(0, 0, 256, 256);
  map.wrapS = map.wrapT = THREE.RepeatWrapping;
  map.repeat.set(FLOOR_SIZE / 1.25, FLOOR_SIZE / 1.25);
  return map;
}

// Artwork coordinates in the shipped bright atlas, counted from the top left.
const rackTiles = { control: [0, 0], worker: [1, 0], gpu: [3, 0], network: [0, 1] };

function telemetry(map: THREE.CanvasTexture, time: number, dark: boolean) {
  const ctx = map.image.getContext("2d")!;
  ctx.fillStyle = dark ? "#0d223a" : "#e3f0f6";
  ctx.fillRect(0, 0, 1280, 384);
  ctx.fillStyle = dark ? "#21445c" : "#bed5e4";
  for (let i = 0; i < 1280; i += 32) ctx.fillRect(i, 0, 1, 384);
  for (let i = 0; i < 384; i += 32) ctx.fillRect(0, i, 1280, 1);
  for (const side of [-1, 1]) {
    for (let i = 0; i < 24; i++) {
      const x = 640 + side * (241 + i * 15);
      const h = 110 + 57 * Math.sin(i * .35 + time * side) + 36 * Math.cos(i * 2.3 + time);
      ctx.fillStyle = dark ? "#4099c5" : "#387ba9";
      ctx.fillRect(x, 310 - h, 9, h);
      ctx.fillStyle = dark ? "#82f3e6" : "#0a988c";
      ctx.fillRect(x, 298 - h, 9, 6);
    }
  }
  // Two scrolling throughput traces between the node activity bars.
  ctx.lineWidth = 7;
  for (const lane of [0, 1]) {
    ctx.strokeStyle = lane ? (dark ? "#72f6ee" : "#05788f") : (dark ? "#69bfff" : "#387ba9");
    ctx.beginPath();
    for (let x = 422; x <= 858; x += 2) {
      const t = x * .039 + time * 2 + lane * 4;
      const y = 128 + lane * 128 + 32 * Math.sin(t) + 13 * Math.sin(t * 2.7);
      ctx.lineTo(x, y);
    }
    ctx.stroke();
  }
  map.needsUpdate = true;
}

// One blade face is shared by all the trays in a bay. Perforations, sockets
// and latch hardware stay legible up close without thousands of tiny meshes.
function bladeFace(style: DataCenterBaySpec["rackStyle"]) {
  const map = canvasMap(512, 128);
  const ctx = map.image.getContext("2d")!;
  const gradient = ctx.createLinearGradient(0, 0, 0, 128);
  for (const [index, color] of ["#9eafbe", "#455668", "#324252", "#233345", "#8192a5"].entries()) {
    gradient.addColorStop(index / 4, color);
  }
  ctx.fillStyle = gradient;
  ctx.fillRect(0, 0, 512, 128);
  ctx.fillStyle = "#0a1421";
  ctx.fillRect(40, 13, 438, 100);
  if (style === "network") {
    for (let i = 0; i < 14; i++) for (const y of [20, 68]) {
      const x = 46 + i * 31;
      ctx.fillStyle = "#93a5af";
      ctx.fillRect(x, y, 27, 39);
      ctx.fillStyle = "#060f19";
      ctx.fillRect(x + 3, y + 4, 21, 27);
      ctx.fillStyle = i % 4 ? "#6effd0" : "#fbbf4b";
      ctx.fillRect(x + 3, y + 32, 9, 5);
    }
  } else {
    for (let y = 20; y < 111; y += 9) for (let x = 46; x < 470; x += 9) {
      ctx.fillStyle = "#586e80";
      ctx.fillRect(x + (y % 2) * 4, y, 5, 5);
    }
    const drives = style === "control" ? 4 : style === "gpu" ? 1 : 2;
    for (let i = 0; i < drives; i++) {
      const x = 54 + i * 71;
      ctx.fillStyle = "#101d2c";
      ctx.fillRect(x, 14, 66, 98);
      ctx.fillStyle = "#6c7e91";
      ctx.fillRect(x + 5, 29, 56, 54);
      ctx.fillStyle = "#233344";
      ctx.fillRect(x + 11, 37, 44, 38);
      ctx.fillStyle = "#74ffbd";
      ctx.fillRect(x + 10, 90, 18, 8);
    }
  }
  for (const x of [17, 495]) {
    ctx.fillStyle = "#ccd7e1";
    ctx.fillRect(x - 5, 17, 10, 92);
    ctx.fillStyle = "#152235";
    for (const y of [20, 98]) ctx.fillRect(x - 3, y, 6, 8);
  }
  return flat(0xffffff, map);
}

function buildRacks(style: DataCenterBaySpec["rackStyle"], steel: THREE.Material, trim: THREE.Material, front: THREE.Material) {
  const row = new THREE.Group();
  row.position.z = RACK_Z;
  const parts = new Assembly();
  const chassis = metal(0x425366, .63);
  const inset = metal(0x142335, .36);
  const blade = bladeFace(style);
  const signal = flat(0x5799a1), activity = flat(0xffc673);
  const count = style === "gpu" || style === "control" ? 3 : 4;
  const trays = { gpu: 7, worker: 12, control: 10, network: 9 }[style];
  const step = 4.9 / count;
  const width = step - .14;
  for (let rack = 0; rack < count; rack++) {
    const x = (rack - (count - 1) / 2) * step;
    parts.box(chassis, width, 2.42, 1.32, x, 1.33, 0);
    parts.box(inset, width - .06, .14, 1.26, x, .15, 0);
    parts.box(steel, width + .03, .085, 1.42, x, 2.54, 0);
    parts.box(steel, width, .073, 1.4, x, .25, 0);
    // Leave the procedural trays in place behind the atlas while it loads.
    panel(row, front, width - .18, 2.02, x, 1.31, .735);
    // Slotted roof and vertical stiles on both service faces.
    for (let i = -5; i <= 5; i++) parts.box(inset, width * .69, .008, .045, x, 2.585, i * .09);
    for (const side of [-1, 1]) {
      const rail = x + side * (width / 2 - .035);
      parts.box(steel, .072, 2.24, 1.44, rail, 1.39, 0);
      parts.box(inset, .018, 2.05, 1.11, rail + side * .038, 1.4, 0);
      for (let v = -4; v <= 4; v++) {
        parts.box(chassis, .022, 1.97, .09, rail + side * .042, 1.4, v * .118);
      }
      for (const face of [-1, 1]) {
        parts.box(signal, .018, 1.88, .016, rail, 1.36, face * .728);
        parts.box(trim, .03, .17, .018, rail, 2.39, face * .728);
      }
    }
    for (const face of [-1, 1]) {
      parts.box(inset, width - .14, 2.17, .045, x, 1.38, face * .67);
      parts.box(signal, width * .35, .028, .02, x, 2.398, face * .699);
      const pitch = 1.98 / trays;
      for (let i = 0; i < trays; i++) {
        const y = .32 + (i + .5) * pitch;
        parts.box(blade, width - .247, pitch - .018, .035, x, y, face * .708);
        parts.box(steel, width - .225, .012, .05, x, y - pitch / 2, face * .705);
        parts.box((i + rack) % 5 ? signal : activity, .03, .031, .015, x + width / 2 - .098, y, face * .7);
      }
      if (style === "gpu") {
        for (const side of [-1, 1]) {
          const pipe = new THREE.Mesh(new THREE.CylinderGeometry(.039, .039, 2.12, 12), steel);
          pipe.position.set(x + side * .52, 1.36, face * .78);
          row.add(pipe);
          for (let i = 0; i < trays; i++) {
            parts.box(side > 0 ? signal : trim, .1, .049, .11, pipe.position.x, .46 + i * pitch, face * .78);
          }
        }
      }
    }
  }
  parts.mount(row);
  return row;
}

class Bay {
  readonly root = new THREE.Group();
  private readonly lines = new InteriorLinework();
  readonly steel = metal(0xa9bacc);
  readonly deck = metal(0x506782, .46, .46);
  readonly trim = flat(0xffffff);
  readonly glow = flat(0xffffff);
  readonly racks: THREE.Group;
  private readonly rails = objectiveLight();
  private readonly tracer = new THREE.Group();
  private readonly fault = flat(0xffb657);
  readonly front = flat(0xffffff, canvasMap(384, 768));
  readonly center: Point;
  readonly footprint: THREE.Box2;
  readonly obstacle: THREE.Box2;
  readonly approach: Point;

  constructor(readonly spec: DataCenterBaySpec) {
    this.center = cell(spec.gridX, spec.gridZ);
    const { x, y: z } = this.center;
    this.root.position.set(x, 0, z);
    this.root.userData.bay = spec.id;
    this.footprint = new THREE.Box2().setFromCenterAndSize(this.center, point(DECK_X * 2, DECK_Z * 2));
    // Includes clearance for shoulders, latches and coolant pipes.
    this.obstacle = new THREE.Box2().setFromCenterAndSize(point(x, z + RACK_Z), point(5.8, 2.52));
    this.approach = point(x, z + 2.55);
    const deck = new Assembly();
    const plinth = new THREE.Mesh(chamfered(DECK_X * 2, DECK_Z * 2, .08, .21, .018), this.deck);
    plinth.rotation.x = -Math.PI / 2;
    plinth.position.y = .04;
    this.root.add(plinth);
    const occlusion = canvasMap(384, 384);
    const under = occlusion.image.getContext("2d")!;
    under.filter = "blur(8px)";
    under.fillStyle = "#071421a6";
    under.fillRect(22, 22, 340, 340);
    const contact = flat(0xffffff, occlusion);
    contact.transparent = true;
    contact.depthWrite = false;
    const shadePlane = panel(this.root, contact, 6.56, 6.78, 0, .006, 0);
    shadePlane.rotation.x = -Math.PI / 2;
    shadePlane.raycast = () => {}; // Shadows outside the footprint are walkable.
    const inset = metal(0x1e3144, .38, .62);
    for (const side of [-1, 1]) {
      deck.box(inset, 5.32, .014, .082, 0, .079, side * 2.927);
      deck.box(inset, .082, .014, 5.52, side * 2.827, .079, 0);
      deck.box(this.trim, 5.26, .01, .032, 0, .085, side * 2.927);
      deck.box(this.trim, .032, .01, 5.46, side * 2.827, .085, 0);
      deck.box(this.steel, 5.4, .008, .022, 0, .083, side * 2.8);
      deck.box(this.steel, .022, .008, 5.6, side * 2.73, .083, 0);
      // Return-air grilles set flush along the rack's service aisle.
      deck.box(inset, 2.35, .008, .42, side * 1.32, .084, -2.31);
      for (let i = -12; i <= 12; i++) {
        deck.box(this.steel, .038, .006, .37, side * 1.32 + i * .09, .091, -2.31);
      }
    }
    for (let i = -2; i <= 2; i++) {
      deck.box(this.steel, 5.45, .004, .01, 0, .081, i);
      deck.box(this.steel, .01, .004, 5.6, i, .081, 0);
    }
    // Perforated return panels sit inside the structural perimeter.
    for (const side of [-1, 1]) {
      for (let row = 0; row < 5; row++) for (let column = 0; column < 23; column++) {
        deck.box(inset, .062, .006, .035, side * (.16 + column * .11), .084, 2.2 + row * .092);
      }
    }
    deck.mount(this.root);
    // Soft light on the metal immediately inside the recessed edge strips.
    const glow = canvasMap(256, 256);
    this.glow.map = glow;
    const paint = glow.image.getContext("2d")!;
    paint.strokeStyle = "#ffffff";
    for (let i = 0; i < 18; i++) {
      paint.globalAlpha = .16 * Math.exp(-i / 5);
      paint.strokeRect(i + .5, i + .5, 255 - i * 2, 255 - i * 2);
    }
    this.glow.transparent = true;
    this.glow.blending = THREE.AdditiveBlending;
    this.glow.depthWrite = false;
    panel(this.root, this.glow, 5.61, 5.81, 0, .09, 0).rotation.x = -Math.PI / 2;
    this.front.visible = false;
    this.racks = buildRacks(spec.rackStyle, this.steel, this.trim, this.front);
    this.lines.uprights(this.racks, [-2.38, 2.38], .28, 2.5, .725);
    const shadowMap = canvasMap(256, 128);
    const shade = flat(0xffffff, shadowMap);
    const ctx = shadowMap.image.getContext("2d")!;
    ctx.fillStyle = "#04112096";
    ctx.filter = "blur(9px)";
    ctx.fillRect(14, 23, 228, 82);
    shade.transparent = true;
    shade.depthWrite = false;
    panel(this.racks, shade, 5.7, 2.6, 0, .091, 0).rotation.x = -Math.PI / 2;
    const badge = buildChassisBadge(spec.code[0], spec.accentHex);
    badge.position.set(-1.95, 2.43, .751);
    this.racks.add(badge, this.tracer);
    const lights = new Assembly();
    const dot = flat(0xe8fbff);
    for (const side of [-1, 1]) {
      lights.box(this.rails, .055, 2.27, .034, side * 2.39, 1.39, .765);
      lights.box(this.fault, .18, .047, .035, side * 1.48, 2.45, .75);
      const spark = new THREE.Mesh(new THREE.SphereGeometry(.052, 10, 8), dot);
      spark.position.set(side * 2.39, 0, .79);
      this.tracer.add(spark);
    }
    lights.mount(this.racks);
    const sill = new THREE.Mesh(new THREE.BoxGeometry(5.17, .013, .054), this.rails);
    sill.position.set(0, .1, 2.927);
    this.root.add(this.racks, sill);
    this.setObjective(false, 0);
  }

  setObjective(active: boolean, time: number) {
    this.rails.visible = this.tracer.visible = active;
    if (!active) return;
    this.tracer.position.y = .32 + 2.14 * (time / 4.6 % 1);
    this.rails.opacity = .82 + .09 * Math.sin(time * Math.PI / 1.6);
  }

  updateFront(atlas: HTMLImageElement) {
    if (!atlas.complete || !atlas.naturalWidth) return;
    const [col, row] = rackTiles[this.spec.rackStyle];
    const w = atlas.naturalWidth / 4, h = atlas.naturalHeight / 4;
    const map = this.front.map!;
    const ctx = (map.image as HTMLCanvasElement).getContext("2d")!;
    // Isolate the square tile before stacking it, so mipmaps never bleed into adjacent cells.
    for (const y of [0, 384]) ctx.drawImage(atlas, col * w, row * h, w, h, 0, y, 384, 384);
    map.needsUpdate = true;
    this.front.visible = true;
  }

  refresh(dark: boolean) {
    this.lines.applyTheme(dark);
    this.deck.color.setHex(dark ? 0x52647b : 0x97aabd);
    this.steel.color.setHex(dark ? 0x9cacbe : 0xe7effa);
    const { status } = this.spec;
    this.fault.visible = status === "alert";
    this.trim.color.setHex(status === "cleared" ? 0x4e9683 : status === "dim" ? 0x455362 : 0x61798a);
    this.glow.color.copy(this.trim.color);
    this.glow.opacity = .32;
  }
}

// Test the whole segment, including the distance travelled between slow frames.
export function crosses(a: Point, b: Point, rect: THREE.Box2) {
  let enter = 0, exit = 1;
  for (const axis of ["x", "y"] as const) {
    const delta = b[axis] - a[axis];
    if (Math.abs(delta) < 1e-8) {
      if (a[axis] < rect.min[axis] || a[axis] > rect.max[axis]) return false;
    } else {
      const t0 = (rect.min[axis] - a[axis]) / delta;
      const t1 = (rect.max[axis] - a[axis]) / delta;
      enter = Math.max(enter, Math.min(t0, t1));
      exit = Math.min(exit, Math.max(t0, t1));
    }
  }
  return enter <= exit;
}

// Visibility graph over padded corners. Only the start and destination decks
// need to be traversed. Other decks route traffic out into the open aisles.
export function route(start: Point, end: Point, walls: THREE.Box2[], roomBounds = bounds): Point[] {
  const clear = (a: Point, b: Point) => !walls.some(wall => crosses(a, b, wall));
  if (clear(start, end)) return [end];
  const nodes = [start, end];
  for (const wall of walls) {
    const { min, max } = wall.clone().expandByScalar(.16);
    for (const x of [min.x, max.x]) for (const z of [min.y, max.y]) {
      const p = point(x, z);
      if (roomBounds.containsPoint(p) && !walls.some(rect => rect.containsPoint(p))) nodes.push(p);
    }
  }
  const cost = nodes.map(() => Infinity);
  const prev = nodes.map(() => -1);
  const visited = new Set<number>();
  cost[0] = 0;
  while (true) {
    let next = -1;
    for (let i = 0; i < nodes.length; i++) {
      if (!visited.has(i) && cost[i] < (next < 0 ? Infinity : cost[next])) next = i;
    }
    if (next < 0) return [];
    if (next === 1) {
      const path: Point[] = [];
      for (let i = 1; i > 0; i = prev[i]) path.unshift(nodes[i]);
      return path;
    }
    visited.add(next);
    nodes.forEach((p, i) => {
      const distance = cost[next] + nodes[next].distanceTo(p);
      if (!visited.has(i) && distance < cost[i] && clear(nodes[next], p)) {
        cost[i] = distance;
        prev[i] = next;
      }
    });
  }
}

export class Walker {
  readonly root = new THREE.Group();
  handle?: Handle;
  path: Point[] = [];
  phase = 0;
  facing = 0;
  destination?: string;
  arrived?: string;

  constructor(readonly pos: Point, name?: string, readonly spec?: DataCenterNpcSpec) {
    if (name) {
      const hit = new THREE.Mesh(new THREE.CylinderGeometry(.44, .44, 1.95, 10), new THREE.MeshBasicMaterial({ visible: false }));
      hit.position.y = .975;
      this.root.add(hit);
      this.root.userData.actor = spec?.id ?? "echo";
    }
    const map = canvasMap(128, 128);
    const ctx = map.image.getContext("2d")!;
    const grad = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
    grad.addColorStop(0, "#001226a0");
    grad.addColorStop(1, "#00122600");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 128, 128);
    const shadow = flat(0xffffff, map);
    shadow.transparent = true;
    shadow.depthWrite = false;
    panel(this.root, shadow, 1.35, 1.12, 0, .012, 0).rotation.x = -Math.PI / 2;
  }

  dress(castApi: Cast, spec: Look, companion = false) {
    const base = castApi.restore(null, false);
    const look = companion ? castApi.restore(null, true) : castApi.restore({ ...base, ...spec }, false);
    const handle = castApi.make(look, companion);
    this.undress();
    this.handle = handle;
    this.root.add(handle.root);
    handle.pose(0, false);
  }

  private undress() {
    this.handle?.root.removeFromParent();
    this.handle?.dispose();
    this.handle = undefined;
  }

  dispose() {
    this.undress();
    release(this.root);
  }

  advance(budget: number) {
    let moved = 0;
    while (this.path.length && budget > 0) {
      const target = this.path[0];
      const distance = this.pos.distanceTo(target);
      if (distance > .001) this.facing = Math.atan2(target.x - this.pos.x, target.y - this.pos.y);
      const step = Math.min(budget, distance);
      if (step === distance) {
        this.pos.copy(target);
        this.path.shift();
      } else this.pos.lerp(target, step / distance);
      moved += step;
      budget -= step;
    }
    return moved;
  }

  pose(dt: number, moving: boolean, height: number) {
    const delta = this.facing - this.root.rotation.y;
    const turn = Math.atan2(Math.sin(delta), Math.cos(delta));
    this.root.rotation.y += turn * (1 - Math.exp(-13 * dt));
    this.root.position.set(this.pos.x, height, this.pos.y);
    if (moving) {
      this.phase += dt * 10;
      this.handle?.pose(this.phase, true);
    } else this.handle?.pose(0, false);
    return Math.abs(turn);
  }
}

export class DataCenterScene {
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(OVERVIEW_FOV, 1, .08, 260);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly stage: Stage;
  private readonly ambient = new THREE.AmbientLight(0xffffff, 1.15);
  private readonly hemi = new THREE.HemisphereLight(0xdbeafe, 0x334155, .95);
  private readonly key = new THREE.DirectionalLight(0xf4faff, 1.4);
  private readonly back = new THREE.Group();
  private readonly sides = [new THREE.Group(), new THREE.Group()];
  private readonly ceiling = new THREE.Group();
  private readonly south = new THREE.Group();
  private readonly exit = new SouthExit(WIDTH / 2);
  private readonly horizon = createCampusHorizon({ originOffset: [WIDTH / 2 + 10.5, DEPTH / 2 + 7.2] });
  private readonly guidance = new InteriorGuidance(this.scene, this.south, WIDTH - this.exit.centerX,
    this.exit.centerX, this.exit.threshold);
  private readonly architectural = metal(0x64778c, .32, .63);
  // Matte anti-static access panels.
  private readonly floor = new THREE.MeshStandardMaterial({ map: floorTexture(), roughness: .84, metalness: .12 });
  private readonly conduits = new THREE.Group();
  private readonly display = canvasMap(1280, 384);
  private readonly atlas = new Image();
  private readonly bays = new Map<string, Bay>();
  private readonly residents = new Map<string, Walker>();
  private readonly player = new Walker(cell(10, 14.4));
  private readonly echo = new Walker(cell(9.465, 14.675), "共學夥伴 · Echo");
  private castApi?: Cast;
  private outfitId = "academy-cadet";
  private customAppearance: CharacterAppearance | null = loadSavedAppearance();
  private activeBayId: string | null = null;
  private selectedBayId: string | null = null;
  private dark = true;
  private yaw = 0;
  private distance = 11.2;
  private pitch = .44;
  private inputEnabled = true;
  private overlaysOpen = false;
  private paused = false;
  private disposed = false;
  private readonly keys = new Set<string>();
  private readonly events = new AbortController();
  private readonly resize: ResizeObserver;
  private readonly raycaster = new THREE.Raycaster();
  private raf = 0;
  private lastTime = performance.now();
  private lastTelemetry = 0;

  constructor(private host: HTMLElement, private callbacks: DataCenterCallbacks) {
    const renderer = this.renderer;
    this.stage = new Stage(renderer, this.scene, this.camera, { centre: [WIDTH / 2, DEPTH / 2], reach: 23, sun: this.key, indoor: true, open: [this.ceiling, this.back, this.south, ...this.sides] });
    renderer.domElement.style.cssText = "display:block;width:100%;height:100%;touch-action:none";
    host.appendChild(renderer.domElement);
    const generator = new THREE.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    this.environment = generator.fromScene(room, .04);
    this.scene.environment = this.environment.texture;
    this.scene.environmentIntensity = .48;
    room.dispose();
    generator.dispose();
    this.buildHall();
    this.applyTheme(true);
    this.player.facing = this.echo.facing = Math.PI;
    this.player.root.rotation.y = this.echo.root.rotation.y = Math.PI;
    this.scene.add(this.player.root, this.echo.root);
    this.bindEvents();
    window.addEventListener("lcourse-appearance", (e) => {
      const next = (e as CustomEvent<CharacterAppearance | null>).detail;
      if (next && typeof next === "object") this.applyAppearance(next);
    }, { signal: this.events.signal });
    const fit = () => {
      const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
      this.camera.aspect = w / h;
      // Preserve the overview's horizontal clearance on narrower windows.
      const scale = Math.max(1, 1.55 / this.camera.aspect);
      this.camera.fov = radToDeg(2 * Math.atan(Math.tan(degToRad(OVERVIEW_FOV / 2)) * scale));
      this.camera.updateProjectionMatrix();
      this.stage.setSize(w, h);
    };
    this.resize = new ResizeObserver(fit);
    this.resize.observe(host);
    fit();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then(cast => {
      if (this.disposed) return;
      this.castApi = cast;
      this.applyOutfitAccent(this.outfitId);
      this.echo.dress(cast, {}, true);
      this.residents.forEach(actor => this.dressResident(actor));
    }).catch(error => console.warn("Data center character load failed", error));
  }

  private buildHall() {
    this.key.position.set(32, 25, 31);
    this.key.target.position.set(20, 0, 16);
    this.scene.add(this.ambient, this.hemi, this.key, this.key.target, this.back, ...this.sides, this.ceiling);
    panel(this.scene, this.floor, FLOOR_SIZE, FLOOR_SIZE, WIDTH / 2, 0, 22).rotation.x = -Math.PI / 2;
    const border = new Assembly();
    const skirting = metal(0x334353, .38, .7), groove = metal(0x1e2c39);
    for (const side of [-1, 1]) {
      border.box(skirting, 1.6, .008, DEPTH, WIDTH / 2 + side * (WIDTH / 2 - .8), .004, DEPTH / 2);
      border.box(skirting, WIDTH - 3.2, .008, 1.2, WIDTH / 2, .004, DEPTH / 2 + side * (DEPTH / 2 - .6));
      for (const offset of [1.45, 1.54]) border.box(groove, .027, .008, DEPTH - 2.4, WIDTH / 2 + side * offset, .006, DEPTH / 2);
    }
    border.mount(this.scene);
    this.atlas.onload = () => this.bays.forEach(bay => bay.updateFront(this.atlas));
    this.atlas.src = "/art-assets/atlases/atlas-datacenter-bright-4x4.png";

    this.scene.add(this.horizon.group, this.south);
    buildCurtainWalls(this.back, this.south, WIDTH, DEPTH, CEILING, this.exit.centerX, this.architectural);
    buildModularSideWalls(this.sides, WIDTH, DEPTH, CEILING, "datacenter");
    this.ceiling.add(buildSuspendedCeiling(WIDTH, DEPTH, CEILING, "datacenter"));

    const monitor = new Assembly();
    const w = 11.5, h = 2.3, x = this.exit.centerX;
    monitor.box(metal(0x42566b), w + .3, h + .3, .22, x, 4.55, .28);
    monitor.box(metal(0xb5c6d6), w + .1, h + .1, .1, x, 4.55, .43);
    panel(this.back, flat(0xc8cdd0, this.display), w, h, x, 4.55, .49);
    monitor.mount(this.back);
  }

  public applyTheme(dark: boolean): void {
    this.stage.theme(dark);
    this.dark = dark;
    this.guidance.applyTheme(dark);
    this.horizon.applyTheme(dark);
    this.scene.background = new THREE.Color(dark ? 0x1c2938 : 0xdce8f4);
    this.ambient.intensity = dark ? .88 : 1.36;
    this.hemi.color.setHex(dark ? 0xdbeafe : 0xfff8ea);
    this.hemi.groundColor.setHex(dark ? 0x243040 : 0x8596ab);
    this.hemi.intensity = dark ? .85 : 1.08;
    this.key.color.setHex(dark ? 0xf4faff : 0xfff1d9);
    this.key.intensity = dark ? 1.38 : 1.7;
    this.floor.color.setHex(dark ? 0x334254 : 0xb5c4d4);
    this.architectural.color.setHex(dark ? 0x5c7086 : 0xdce5ed);
    telemetry(this.display, performance.now() / 1000, dark);
    this.bays.forEach(bay => bay.refresh(dark));
  }

  private dressResident(actor: Walker) {
    if (!this.castApi || !actor.spec) return;
    const { role, appearance } = actor.spec;
    const proportions = role === "junior" ? { height: 164, build: 93, face: "Round", expression: "Wonder" }
      : role === "senior" ? { height: 179, build: 112, shoulders: 116, face: "Angular" }
      : appearance.age === "Senior" ? { height: 173, build: 103, face: "Oval", detail: "Beard" }
      : appearance.jacket === "Trench" ? { height: 190, build: 109, shoulders: 115, detail: "Natural" }
      : { height: 184, build: 96, shoulders: 99, face: "Oval", detail: "Natural" };
    actor.dress(this.castApi, { ...proportions, ...appearance });
  }

  public applyOutfitAccent(outfitId: string): void {
    this.outfitId = outfitId;
    if (this.castApi) {
      const look: Look = this.customAppearance
        ? ({ ...this.customAppearance } as unknown as Look)
        : (outfits[outfitId] ?? outfits["academy-cadet"]);
      this.player.dress(this.castApi, look);
    }
  }

  public applyAppearance(appearance: CharacterAppearance | null): void {
    this.customAppearance = appearance;
    if (this.castApi) {
      const look: Look = appearance
        ? ({ ...appearance } as unknown as Look)
        : (outfits[this.outfitId] ?? outfits["academy-cadet"]);
      this.player.dress(this.castApi, look);
    }
  }

  private clearFacility() {
    this.selectedBayId = null;
    release(this.conduits);
    this.bays.forEach(bay => release(bay.root));
    this.residents.forEach(actor => actor.dispose());
    this.bays.clear();
    this.residents.clear();
    this.player.path = [];
    this.echo.path = [];
  }

  public loadFacility(bays: DataCenterBaySpec[], npcs: DataCenterNpcSpec[]): void {
    this.clearFacility();
    this.exit.reset();
    for (const spec of bays) {
      const bay = new Bay({ ...spec });
      bay.refresh(this.dark);
      bay.updateFront(this.atlas);
      this.bays.set(spec.id, bay);
      this.scene.add(bay.root);
    }
    this.connectBays();
    this.player.pos.copy(this.safePoint(this.player.pos));
    this.echo.pos.copy(this.shoulder());
    for (const spec of npcs) {
      const home = cell(spec.homeGridX, spec.homeGridZ);
      const bay = spec.bayId && this.bays.get(spec.bayId);
      // Keep masters by the deck corners in the aisle, clear of the next row.
      if (spec.role === "master" && bay && bay.footprint.distanceToPoint(home) < 1) {
        home.x = bay.center.x + Math.sign(home.x - bay.center.x) * (DECK_X + 1.7);
        if (bay.spec.id === "bay-e-kuberay") home.x -= .95;
      }
      const actor = new Walker(this.safePoint(home), spec.name, { ...spec });
      this.residents.set(spec.id, actor);
      this.dressResident(actor);
      this.scene.add(actor.root);
    }
    this.placeJuniors();
    this.updateActiveBay();
    this.updateActors(0, performance.now());
    this.updateCamera();
    this.updateNearbyTarget(performance.now());
  }

  private connectBays() {
    const hub = this.bays.get("bay-a-control");
    if (!hub || this.bays.size < 2) return;
    const map = canvasMap(64, 1);
    const ctx = map.image.getContext("2d")!;
    const glow = ctx.createLinearGradient(0, 0, 64, 0);
    glow.addColorStop(0, "#778d9b");
    glow.addColorStop(.08, "#293e50");
    glow.addColorStop(.29, "#122737");
    glow.addColorStop(.35, "#4187ac");
    glow.addColorStop(.5, "#79d0ec");
    glow.addColorStop(.65, "#4187ac");
    glow.addColorStop(.71, "#122737");
    glow.addColorStop(.93, "#213442");
    glow.addColorStop(1, "#61778a");
    ctx.fillStyle = glow;
    ctx.fillRect(0, 0, 64, 1);
    const fiber = flat(0xffffff, map);
    fiber.transparent = true;
    fiber.opacity = .32;
    fiber.depthWrite = false;
    // Keep the links outside the pickable bay roots and below the raised decks.
    for (const bay of this.bays.values()) {
      if (bay === hub) continue;
      const delta = bay.center.clone().sub(hub.center);
      const strip = panel(this.conduits, fiber, .105, delta.length(), hub.center.x + delta.x / 2, .015, hub.center.y + delta.y / 2);
      strip.rotation.set(-Math.PI / 2, Math.atan2(delta.x, delta.y), 0, "YXZ");
    }
    this.scene.add(this.conduits);
  }

  public updateBayStatus(bayId: string, status: DataCenterBaySpec["status"]): void {
    const bay = this.bays.get(bayId);
    if (!bay || bay.spec.status === status) return;
    bay.spec.status = status;
    bay.refresh(this.dark);
    bay.updateFront(this.atlas);
    this.placeJuniors();
  }

  /** The bay came back to life: light runs out across the floor from it. */
  public celebrate(bayId: string): void {
    const bay = this.bays.get(bayId);
    if (bay) this.stage.pulse(bay.center.x, bay.center.y, activeLook().accent, 14);
  }

  private placeJuniors() {
    const alert = [...this.bays.values()].find(bay => bay.spec.status === "alert");
    for (const actor of this.residents.values()) {
      const spec = actor.spec!;
      if (spec.role !== "junior" || !alert) continue;
      spec.bayId = alert.spec.id;
      actor.pos.copy(this.safePoint(alert.center.clone().add(point(-2.21, 2.28))));
    }
  }

  private safePoint(desired: Point) {
    const p = bounds.clampPoint(desired, point(0, 0));
    for (const { obstacle: box } of this.bays.values()) {
      if (!box.containsPoint(p)) continue;
      const candidates = [point(p.x, box.max.y + .04), point(p.x, box.min.y - .04),
        point(box.min.x - .04, p.y), point(box.max.x + .04, p.y)];
      return candidates.filter(q => bounds.containsPoint(q)).sort((a, b) => a.distanceTo(p) - b.distanceTo(p))[0];
    }
    return p;
  }

  private path(start: Point, end: Point, aisles = true): Point[] {
    const walls = [...this.bays.values()].map(bay => {
      const deck = bay.footprint.clone().expandByScalar(.37);
      return aisles && !deck.containsPoint(start) && !deck.containsPoint(end) ? deck : bay.obstacle;
    });
    const waypoints = route(start, end, walls);
    return waypoints.length || !aisles ? waypoints : this.path(start, end, false);
  }

  private height(pos: Point) {
    for (const bay of this.bays.values()) {
      const edge = Math.min(DECK_X - Math.abs(pos.x - bay.center.x), DECK_Z - Math.abs(pos.y - bay.center.y));
      if (edge > -.2) return .08 * smoothstep(edge, -.2, 0);
    }
    return 0;
  }

  private updateActiveBay() {
    let nearest: string | null = null;
    let distance = 1.55;
    for (const bay of this.bays.values()) {
      const d = bay.footprint.distanceToPoint(this.player.pos);
      if (d < distance) {
        nearest = bay.spec.id;
        distance = d;
      }
    }
    if (nearest !== this.activeBayId) {
      this.activeBayId = nearest;
      this.callbacks.onActiveBayChange(nearest);
    }
  }

  public walkToBay(bayId: string): void {
    const bay = this.bays.get(bayId);
    if (bay) this.player.path = this.path(this.player.pos, bay.approach);
  }

  private meetingPoint(bay: Bay, master: Walker) {
    const anchor = this.activeBayId === bay.spec.id && this.player.path.at(-1) !== bay.approach
      ? this.player.pos : bay.approach;
    const others = [this.echo.pos, this.player.pos];
    for (const actor of this.residents.values()) {
      if (actor !== master) others.push(actor.path.at(-1) ?? actor.pos);
    }
    // Prefer the player's right, away from Echo. Keep both people on the
    // same side of the rack even if the caller is standing against it.
    for (const offset of [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6]) {
      const angle = this.yaw + offset * Math.PI / 6;
      const p = MASTER_OFFSET.clone().rotateAround(point(0, 0), -angle).add(anchor);
      if (!bounds.containsPoint(p) || others.some(pos => pos.distanceTo(p) < 1)) continue;
      if (![...this.bays.values()].some(b => crosses(anchor, p, b.obstacle))) return p;
    }
    return this.safePoint(bay.approach);
  }

  public callMasterToBay(bayId: string, masterId?: string): boolean {
    const bay = this.bays.get(bayId);
    if (!bay) return false;
    const master = this.residents.get(masterId ?? bay.spec.masterNpcId);
    if (!master || master.spec?.role !== "master") return false;
    // A drawer can be opened from across the hall. Bring both walkers to
    // the front aisle so the conversation is visible from the follow camera.
    if (this.drawerOpen && this.player.pos.distanceTo(bay.approach) > .5) {
      this.walkToBay(bayId);
    }
    const path = this.path(master.pos, this.meetingPoint(bay, master));
    if (!path.length) return false;
    master.path = path;
    master.destination = bayId;
    master.arrived = undefined;
    return true;
  }

  private shoulder() {
    const yaw = this.player.facing;
    const forward = point(Math.sin(yaw), Math.cos(yaw));
    const left = point(forward.y, -forward.x);
    const p = this.player.pos.clone().addScaledVector(left, 1.07).addScaledVector(forward, -.55);
    const target = this.safePoint(p);
    if (target.distanceTo(this.player.pos) > .7) return target;
    return this.safePoint(this.player.pos.clone().addScaledVector(forward, -1));
  }

  private movePlayer(dt: number) {
    const held = (key: string) => Number(this.keys.has(key));
    this.yaw += (held("ArrowLeft") - held("ArrowRight")) * dt * 2.1;
    this.pitch = clamp(this.pitch + (held("ArrowUp") - held("ArrowDown")) * dt * 1.2, .13, 1.18);
    const direction = point(held("KeyD") - held("KeyA"), held("KeyS") - held("KeyW"));
    let mult = 2.8;
    try {
      const raw = localStorage.getItem("lcourse.walkSpeed.v1") ?? localStorage.getItem("lcourse.walkSpeed");
      const n = Number(raw);
      if (Number.isFinite(n) && n >= 1 && n <= 4) mult = n;
    } catch { /* ignore */ }
    const step = (held("ShiftLeft") || held("ShiftRight") ? 14 : 9.8) * mult * dt;
    const player = this.player;
    if (!direction.lengthSq()) return player.advance(step) > .001;
    player.path = [];
    direction.normalize().rotateAround(point(0, 0), -this.yaw);
    const before = player.pos.clone();
    const next = player.pos.clone().addScaledVector(direction, step);
    bounds.clampPoint(next, next);
    for (const axis of ["x", "y"] as const) {
      const trial = player.pos.clone();
      trial[axis] = next[axis];
      if (![...this.bays.values()].some(b => crosses(player.pos, trial, b.obstacle))) player.pos.copy(trial);
    }
    player.facing = Math.atan2(direction.x, direction.y);
    return before.distanceTo(player.pos) > .001;
  }

  private updateActors(dt: number, now: number) {
    const player = this.player, echo = this.echo;
    const goal = player.path.at(-1);
    const previousZ = player.pos.y;
    const moving = this.inputEnabled && this.movePlayer(dt);
    if (this.exit.crossed(previousZ, player.pos, moving, now)) this.callbacks.onExitToStreet?.();
    if (goal && !player.path.length && player.pos.equals(goal) &&
        [...this.bays.values()].some(bay => bay.approach === goal)) {
      player.facing = Math.PI;
    }
    player.pose(dt, moving, this.height(player.pos));
    this.updateActiveBay();
    const shoulder = this.shoulder();
    const gap = echo.pos.distanceTo(shoulder);
    if (gap > .035 && (!echo.path.length || echo.path.at(-1)!.distanceTo(shoulder) > .16)) {
      echo.path = this.path(echo.pos, shoulder, false);
    }
    const following = echo.advance(Math.min(44 * dt, gap * (1 - Math.exp(-13 * dt)))) > .005;
    if (!following || gap < 1.55) echo.facing = player.facing;
    echo.pose(dt, following, this.height(echo.pos));
    for (const actor of this.residents.values()) {
      const spec = actor.spec!;
      const destination = actor.destination;
      const bay = destination && this.bays.get(destination);
      if (bay && this.activeBayId === destination && actor.path.length) {
        const gap = player.pos.distanceTo(actor.path.at(-1)!);
        if (player.path.at(-1) !== bay.approach && Math.abs(gap - MASTER_OFFSET.length()) > .45) {
          actor.path = this.path(actor.pos, this.meetingPoint(bay, actor));
        }
      }
      const walking = !!actor.handle && actor.advance(5.4 * dt) > 0;
      if (spec.role === "junior") actor.facing = -.55 + .45 * Math.sin(now * .0021) + .12 * Math.sin(now * .0048);
      if ((destination || actor.arrived) && !actor.path.length) {
        actor.facing = Math.atan2(player.pos.x - actor.pos.x, player.pos.y - actor.pos.y);
      }
      const turn = actor.pose(dt, walking, this.height(actor.pos));
      if (destination && actor.handle && !actor.path.length && !walking && turn < .065) {
        actor.destination = undefined;
        actor.arrived = destination;
        this.callbacks.onMasterArrived?.(destination, spec.id);
      }
    }
  }

  public setActiveObjective(target: SceneObjectiveTarget | null) {
    this.guidance.setActiveObjective(target);
    this.updateNearbyTarget(performance.now());
  }

  public pingGuidance() {
    this.guidance.ribbon.ping();
  }

  private updateNearbyTarget(now: number) {
    updateLabGuidance(this.guidance, now / 1000, this.player, this.camera, this.residents, this.bays,
      (a, b) => this.path(a, b), p => this.height(p), this.callbacks.onNearbyTargetChange);
  }

  private get drawerOpen() {
    return this.overlaysOpen && this.inputEnabled && !this.paused;
  }

  private updateCamera() {
    const { x, y: z } = this.player.pos;
    const camera = this.camera;
    const drawer = this.drawerOpen;
    const distance = drawer ? Math.max(9.5, this.distance) : this.distance;
    const horizontal = Math.cos(this.pitch) * distance;
    // Lift the overview above the front gantries without cropping the telemetry
    // or Echo. Ease back to shoulder height for close and low-angle views.
    const lift = 3.25 * smoothstep(distance, 6, 11.2) * smoothstep(this.pitch, .13, .44);
    camera.position.set(x + Math.sin(this.yaw) * horizontal, 1.65 + lift + Math.sin(this.pitch) * distance,
      z + Math.cos(this.yaw) * horizontal);
    // Frame the sill below the player without losing the telemetry above the bays.
    const entranceView = smoothstep(z, 24, 28.8) * smoothstep(Math.cos(this.yaw), .6, 1);
    camera.lookAt(x, 2.35 + lift * (.78 - .25 * entranceView), z);
    // Shift the projection without rotating the walk controls or the picking ray.
    const w = this.host.clientWidth, h = this.host.clientHeight;
    if (drawer && w && h) {
      const offset = Math.min(484, w * .45) / 2;
      if (!camera.view?.enabled || camera.view.offsetX !== offset || camera.view.fullWidth !== w || camera.view.fullHeight !== h) {
        camera.setViewOffset(w, h, offset, 0, w, h);
      }
    } else if (camera.view?.enabled) camera.clearViewOffset();
    camera.updateMatrixWorld();
    this.back.visible = camera.position.z > .6;
    this.south.visible = camera.position.z < DEPTH - .2;
    this.sides[0].visible = camera.position.x > .2;
    this.sides[1].visible = camera.position.x < WIDTH - .2;
    this.ceiling.visible = camera.position.y < CEILING - .75;

    // Cut away only equipment between the camera and the player's silhouette.
    const sight = new THREE.Ray(camera.position.clone());
    const hit = new THREE.Vector3();
    const blocks = (box: THREE.Box3) => {
      for (const height of [.12, 1, 2]) {
        sight.direction.set(x, height, z).sub(camera.position);
        const length = sight.direction.length();
        sight.direction.normalize();
        if (box.containsPoint(camera.position) ||
          (sight.intersectBox(box, hit) && hit.distanceTo(camera.position) < length)) return true;
      }
      return false;
    };
    for (const bay of this.bays.values()) {
      const { x: bx, y: bz } = bay.center;
      const top = RACK_OCCLUSION_HEIGHT;
      const box = new THREE.Box3().setFromCenterAndSize(
        new THREE.Vector3(bx, top / 2, bz + RACK_Z), new THREE.Vector3(5.65, top, 1.87));
      bay.racks.visible = !blocks(box);
    }
  }

  private pick(e: PointerEvent) {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = point((e.clientX - rect.left) / rect.width * 2 - 1, 1 - (e.clientY - rect.top) / rect.height * 2);
    this.raycaster.setFromCamera(ndc, this.camera);
    const targets: THREE.Object3D[] = [];
    const collect = (obj: THREE.Object3D) => {
      if (obj instanceof THREE.Mesh) targets.push(obj);
    };
    this.bays.forEach(bay => bay.root.traverseVisible(collect));
    for (const actor of [this.echo, ...this.residents.values()]) {
      if (actor.handle) actor.root.children.forEach(child => {
        if (child instanceof THREE.Mesh && !child.material.visible) targets.push(child);
      });
    }
    const hit = this.raycaster.intersectObjects(targets, false)[0];
    for (let obj: THREE.Object3D | null = hit?.object; obj; obj = obj.parent) {
      if (obj.userData.actor) return { actor: obj.userData.actor as string };
      if (obj.userData.bay) return { bay: obj.userData.bay as string };
    }
    const floor = this.raycaster.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0)), new THREE.Vector3());
    if (floor && floor.x >= 0 && floor.x <= WIDTH && floor.z >= 0 && floor.z <= DEPTH) {
      return { floor: this.safePoint(point(floor.x, floor.z)) };
    }
    return {};
  }

  private click(e: PointerEvent) {
    const hit = this.pick(e);
    if (hit.actor === "echo") this.callbacks.onClickEcho();
    else if (hit.actor) {
      const npc = this.residents.get(hit.actor)!;
      const bayId = npc.arrived ?? npc.spec?.bayId;
      this.selectedBayId = bayId ?? null;
      this.callbacks.onClickNpc(hit.actor, bayId);
    } else if (hit.bay) {
      this.selectedBayId = hit.bay;
      this.callbacks.onSelectBay(hit.bay);
    } else if (hit.floor) {
      this.selectedBayId = null;
      this.player.path = this.path(this.player.pos, hit.floor);
      this.callbacks.onSelectBay(null);
    }
  }

  private drag?: { pointerId: number; x: number; y: number; moved: boolean };

  private cancelInput() {
    this.keys.clear();
    this.drag = undefined;
    this.renderer.domElement.style.cursor = "";
  }

  private bindEvents() {
    const options = { signal: this.events.signal };
    const canvas = this.renderer.domElement;
    const moveKeys = ["KeyW", "KeyA", "KeyS", "KeyD"];
    const controls = new Set([...moveKeys, "ShiftLeft", "ShiftRight", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]);
    window.addEventListener("keydown", e => {
      if (!this.inputEnabled || !controls.has(e.code) || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
      if (e.code.startsWith("Arrow")) e.preventDefault();
      this.keys.add(e.code);
      if (moveKeys.includes(e.code)) this.player.path = [];
    }, options);
    window.addEventListener("keyup", e => this.keys.delete(e.code), options);
    window.addEventListener("blur", () => this.cancelInput(), options);
    canvas.addEventListener("pointerdown", e => {
      if (!this.inputEnabled || e.button !== 0 || this.drag) return;
      this.drag = { pointerId: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
      canvas.setPointerCapture(e.pointerId);
    }, options);
    canvas.addEventListener("pointermove", e => {
      if (!this.inputEnabled) return;
      const drag = this.drag;
      if (drag) {
        if (drag.pointerId !== e.pointerId) return;
        const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
        if (!drag.moved && Math.hypot(dx, dy) < 6) return;
        drag.moved = true;
        this.yaw -= dx * .0065;
        this.pitch = clamp(this.pitch + dy * .005, .13, 1.18);
        drag.x = e.clientX;
        drag.y = e.clientY;
        canvas.style.cursor = "grabbing";
      } else {
        const hit = this.pick(e);
        canvas.style.cursor = hit.actor || hit.bay ? "pointer" : "";
      }
    }, options);
    canvas.addEventListener("pointerup", e => {
      const drag = this.drag;
      if (!drag || drag.pointerId !== e.pointerId) return;
      this.drag = undefined;
      canvas.style.cursor = "";
      if (this.inputEnabled && !drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 6) this.click(e);
    }, options);
    canvas.addEventListener("lostpointercapture", () => { this.drag = undefined; }, options);
    canvas.addEventListener("wheel", e => {
      if (!this.inputEnabled) return;
      e.preventDefault();
      this.distance = clamp(this.distance + e.deltaY * (e.deltaMode ? .28 : .012), 6, 22);
    }, { ...options, passive: false });
  }

  public setInputEnabled(enabled: boolean): void {
    this.inputEnabled = enabled;
    if (!enabled) this.cancelInput();
  }

  public setOverlayPaused(paused: boolean): void {
    this.paused = paused;
  }

  public setOverlaysOpen(open: boolean): void {
    this.overlaysOpen = open;
    if (!open) this.selectedBayId = null;
    this.updateCamera();
    this.stage.render();
  }

  public teleportForTest(gx: number, gz: number, yaw = 0, distance = 10, pitch = .36): void {
    this.cancelInput();
    this.exit.reset();
    this.player.path = [];
    this.echo.path = [];
    this.player.pos.copy(this.safePoint(cell(gx, gz)));
    this.yaw = yaw;
    this.distance = clamp(distance, 6, 22);
    this.pitch = clamp(pitch, .13, 1.18);
    this.player.facing = this.echo.facing = yaw + Math.PI;
    this.player.root.rotation.y = this.echo.root.rotation.y = this.player.facing;
    this.echo.pos.copy(this.shoulder());
    this.updateActors(0, performance.now());
    this.updateCamera();
    this.updateNearbyTarget(performance.now());
    this.stage.render();
  }

  public getDebugState() {
    const npcPositions: Record<string, [number, number]> = {};
    const walkingMasters: string[] = [];
    for (const [id, actor] of this.residents) {
      npcPositions[id] = [actor.pos.x, actor.pos.y];
      if (actor.destination) walkingMasters.push(id);
    }
    const playerCell: [number, number] = [Math.round(this.player.pos.x / CELL), Math.round(this.player.pos.y / CELL)];
    const castReady = !!this.player.handle && !!this.echo.handle && [...this.residents.values()].every(actor => actor.handle);
    const snapshot = { castReady, playerCell, activeBayId: this.activeBayId, bayCount: this.bays.size, npcPositions, walkingMasters };
    // In-page tests can query a master directly. Serialized snapshots retain
    // the six data fields, with continuous world coordinates in metres.
    const getMasterPosition = (masterId: string) =>
      this.residents.get(masterId)?.spec?.role === "master" ? npcPositions[masterId] : undefined;
    return Object.defineProperty(snapshot, "getMasterPosition", { value: getMasterPosition }) as
      typeof snapshot & { getMasterPosition: typeof getMasterPosition };
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    this.raf = requestAnimationFrame(this.frame);
    if (this.paused && now - this.lastTime < 250) return;
    const dt = clamp((now - this.lastTime) / 1000, 0, .3);
    this.lastTime = now;
    this.updateActors(dt, now);
    if (now - this.lastTelemetry > 80) {
      telemetry(this.display, now / 1000, this.dark);
      this.lastTelemetry = now;
    }
    this.updateCamera();
    this.updateNearbyTarget(now);
    this.stage.render(this.paused);
  };

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.events.abort();
    this.resize.disconnect();
    this.atlas.onload = null;
    this.clearFacility();
    this.player.dispose();
    this.echo.dispose();
    this.horizon.dispose();
    release(this.scene);
    this.stage.dispose();
    this.environment.dispose();
    this.renderer.forceContextLoss();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
