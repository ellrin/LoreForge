import {
  Assembly, release, buildChassisBadge, createCampusHorizon, GuidancePulseRibbon, objectiveLight, ProximitySelector,
  type SceneObjectiveTarget, type SceneProximityTarget,
} from "./CampusAtmosphere";
import * as THREE from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { buildArchive, buildLandmark, buildOpenQuestions, buildPaperStation } from "./frontierRow";
import { activeLook } from "./look";
import { skin, tinted } from "./skins";
import { Stage } from "./stage";
import { loadCast, type Cast, type Look } from "../arrival/cast";

export type CampusFacilityId = "datacenter" | "lecture" | "robotics" | "homebase";

/** A paper waiting on the street. Its station is only drawn in lines until the lesson can be opened. */
export type StreetPaper = { id: string; title: string; ready: boolean; accent: string };
type SiteId = CampusFacilityId | "template" | "archive" | `frontier:${string}`;
const HALLS = new Set<string>(["datacenter", "lecture", "robotics", "homebase"]);
const isHall = (id: string): id is CampusFacilityId => HALLS.has(id);
// Seen between and above the halls from where the walk begins.
const STATION_SPOTS: [number, number, number][] = [[-7.6, -20.5, .22], [7.6, -20.5, -.22], [0, -23.5, 0]];

type CustomFacility = { id: string; title: string; accentHex: string; templateKind: string };

export interface CampusStreetCallbacks {
  onNearbyTargetChange?: (target: SceneProximityTarget | null) => void;
  onEnterCustomFacility?: (id: string) => void;
  onEnterStation?: (paperId: string) => void;
  onEnterArchive?: () => void;
  onEnterFacility: (facilityId: CampusFacilityId) => void;
  onNearFacilityChange?: (facilityId: CampusFacilityId | null) => void;
  onClickEcho: () => void;
}

const { clamp, smoothstep, radToDeg, degToRad } = THREE.MathUtils;
const point = (x: number, z: number) => new THREE.Vector2(x, z);
type Point = THREE.Vector2;
const origin = point(0, 0);
const bounds = new THREE.Box2(point(-18, -29.5), point(18, 14));
const standbyAmber = new THREE.Color(0xc99049);
const HOME_LIGHT = .78;
const PUSH_MS = 480;
const daylight: Record<CampusFacilityId, number> = {
  datacenter: 0x247ca7, lecture: 0x537bb8, robotics: 0xb56d27, homebase: 0xb98a47,
};
const outfits: Record<string, Look> = {
  "academy-cadet": { jacket: "Cyber", trousers: "Tapered", fabric: "#24242f", bottom: "#21232c", accent: "#ffb326", bag: "None", glasses: "None" },
  "systems-architect": { jacket: "Trench", trousers: "Tapered", fabric: "#1c384a", bottom: "#151c26", accent: "#a3ff12", bag: "Satchel", glasses: "Square" },
  "ops-engineer": { jacket: "Bomber", trousers: "Cargo", fabric: "#3c5244", bottom: "#252b27", accent: "#f59e0b", bag: "Rucksack", glasses: "None" },
  "lab-researcher": { jacket: "Overcoat", trousers: "Tapered", fabric: "#d6e0eb", bottom: "#232c38", accent: "#fb923c", bag: "None", glasses: "Round" },
  "academic-scholar": { jacket: "Trench", trousers: "Pleated", fabric: "#33264d", bottom: "#1e1a2b", accent: "#c084fc", bag: "Satchel", glasses: "Round" },
  "design-craftsman": { jacket: "Bomber", trousers: "Wide", fabric: "#3a3542", bottom: "#202028", accent: "#f472b6", bag: "Satchel", glasses: "None" },
  "language-fellow": { jacket: "Overcoat", trousers: "Tapered", fabric: "#244366", bottom: "#1a2230", accent: "#60a5fa", bag: "Satchel", glasses: "None" },
};

// Geometry, walking, floor artwork and picking all use the same local +Z doorway.
class Site {
  readonly root = new THREE.Group();
  readonly edge = flat(0xffffff);
  readonly frost = finish(0xffffff, .22, .39);
  readonly tint = new THREE.Color();
  readonly mat: THREE.Box2;
  readonly walls: THREE.Box2[];
  readonly entrance = objectiveLight();
  readonly front: number;
  readonly door: Point;
  readonly body: THREE.Box2;
  readonly f = new Finishes();
  /** Something learned here is due: the lights are down until it is answered. */
  dimmed = false;
  /** Everything here is learned: the roof line lights up. */
  learned = false;
  alert = false;

  constructor(readonly id: SiteId, readonly title: string, readonly center: Point,
    readonly width: number, readonly depth: number, readonly height: number,
    readonly accent: number, readonly yaw = 0) {
    this.root.name = id;
    this.root.position.set(center.x, 0, center.y);
    this.root.rotation.y = yaw;
    this.front = depth / 2;
    this.door = this.world(0, this.front + .1);
    const home = id === "homebase";
    this.body = new THREE.Box2(point(-width / 2, -this.front), point(home ? 1.59 : width / 2, this.front));
    this.mat = new THREE.Box2(point(-1.8, this.front), point(1.8, this.front + 1.8));
    // Leave the recessed doorway open between the two padded jambs.
    const side = width / 2 + .32;
    // Stop on the sill even when W is held throughout the exit grace period.
    const lip = this.front + .01;
    this.walls = [
      new THREE.Box2(point(-side, -this.front - .32), point(side, lip)),
      new THREE.Box2(point(-side, lip), point(-1.38, this.front + .32)),
      new THREE.Box2(point(1.38, lip), point(side, this.front + .32)),
    ];
  }

  local(p: Point) {
    return p.clone().sub(this.center).rotateAround(origin, this.yaw);
  }

  world(x: number, z: number) {
    return point(x, z).rotateAround(origin, -this.yaw).add(this.center);
  }

  illuminate(distance: number, now: number) {
    const approach = 1 - smoothstep(distance, 0, 3);
    const power = this.dimmed ? .12 : 1;
    this.edge.color.copy(this.tint).multiplyScalar((.62 + .18 * approach) * power * (this.f.dark ? 1.25 : 1));
    this.frost.emissiveIntensity = (.06 + .13 * approach) * (this.id === "homebase" ? HOME_LIGHT : 1) * power;
    this.entrance.opacity = .84 + .12 * Math.sin(now * Math.PI / 1600);
    if (this.alert && !this.entrance.visible) this.edge.color.lerp(standbyAmber, .18);
  }
}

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

function lines(parent: THREE.Object3D, material: THREE.LineBasicMaterial, points: number[]) {
  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.Float32BufferAttribute(points, 3));
  parent.add(new THREE.LineSegments(geo, material));
}

function stroke(color: number, opacity: number) {
  return new THREE.LineBasicMaterial({ color, transparent: true, opacity, depthWrite: false });
}

function outline(parent: THREE.Group, mat: THREE.LineBasicMaterial, w: number, h: number, d: number,
  x: number, y: number, z: number) {
  const box = new THREE.BoxGeometry(w, h, d);
  const wire = new THREE.LineSegments(new THREE.EdgesGeometry(box), mat);
  box.dispose();
  wire.position.set(x, y, z);
  parent.add(wire);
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

function paintChalkboard(map: THREE.CanvasTexture, dark: boolean) {
  const ctx = map.image.getContext("2d")!;
  ctx.save();
  ctx.fillStyle = dark ? "#14202b" : "#d7e5eb";
  ctx.fillRect(0, 0, 1024, 534);
  ctx.fillStyle = dark ? "#a6ccdf38" : "#49647655";
  ctx.fillRect(52, 266, 920, 2);
  ctx.fillRect(511, 44, 2, 446);
  for (const curve of [0, 1]) {
    ctx.beginPath();
    for (let x = 56; x <= 968; x += 2) {
      const t = (x - 512) / 104;
      ctx.lineTo(x, 267 - (curve ? 16 * t * t - 123 : 128 * Math.sin(t)));
    }
    ctx.lineWidth = dark ? 5 : 6;
    ctx.shadowBlur = dark ? 9 : 2;
    ctx.strokeStyle = ctx.shadowColor = curve
      ? (dark ? "#e5b36d" : "#914f1b") : (dark ? "#68cdde" : "#15668f");
    ctx.stroke();
  }
  ctx.restore();
  map.needsUpdate = true;
}

class Finishes {
  private chalkboard?: THREE.CanvasTexture;
  get board() { return this.chalkboard ??= canvasMap(1024, 534); }
  readonly sill = brushedSill();
  readonly stone = finish(0xd5e1eb);
  readonly steel = finish(0x97acbf, .64, .33);
  readonly slate = finish(0x25394b, .46);
  readonly oak = oakFinish();
  readonly honey = this.oak.clone();
  readonly bezel = finish(0x192938, .27, .68);
  readonly skylight = new THREE.MeshStandardMaterial({
    color: 0x83afc3, transparent: true, opacity: .48, depthWrite: false, metalness: .22, roughness: .21,
  });
  readonly birch = finish(0xe6ba82, .04);
  readonly glass = new THREE.MeshStandardMaterial({
    color: 0x8fd7f1, transparent: true, opacity: .19, depthWrite: false, metalness: .4, roughness: .16,
  });
  readonly ice = flat(0x9ceaff);
  readonly lamp = flat(0xffdf9d);
  readonly blue = stroke(0x5ce1ff, .72);
  readonly gold = stroke(0xfcd34d, .79);
  readonly crown = flat(0xffffff);
  dark = true;
  theme(dark: boolean, dimmed = false, learned = false, tint = new THREE.Color(0x9ceaff)) {
    this.dark = dark;
    if (this.chalkboard) paintChalkboard(this.chalkboard, dark);
    const { facade } = activeLook(), day = dimmed ? .3 : 1, lamp = dimmed ? .02 : dark ? 1.35 : 1;
    this.honey.color.setHex(0xc48b59).multiplyScalar(day);
    this.oak.color.setHex(0xd69b64).multiplyScalar(day);
    this.birch.color.setHex(0xdcb88c).multiplyScalar(day);
    this.stone.color.setHex(dark ? 0x4d6479 : 0xdde5ee).multiplyScalar(dimmed ? .55 : 1);
    this.glass.color.setHex(0x8fd7f1).multiplyScalar(dimmed ? .12 : 1);
    this.steel.color.setHex(dark ? 0x90a8bc : 0xabbfd1).multiplyScalar(day);
    this.slate.color.copy(tinted(dark ? 0x22364a : 0x5a738b, facade, dark));
    this.ice.color.setHex(0x9ceaff).multiplyScalar(lamp);
    this.lamp.color.setHex(0xffdf9d).multiplyScalar(lamp);
    this.blue.color.setHex(dark ? 0x5ce1ff : 0x247ca7);
    this.gold.color.setHex(dark ? 0xf3cc84 : 0xb98a47);
    this.blue.opacity = dimmed ? .08 : .72;
    this.gold.opacity = dimmed ? .08 : .79;
    // The roof line is dark until everything here is learned.
    this.crown.color.copy(tint).multiplyScalar(dimmed || !learned ? .12 : dark ? 1.9 : 1);
    skin(this.slate, facade);
    skin(this.stone, "panel", .8);
    skin(this.birch, "wood", .45);
  }
}

function buildFacility(site: Site, f: Finishes) {
  const { id, root, width: w, depth: d, height: h, front } = site;
  const home = id === "homebase", lecture = id === "lecture", compute = id === "datacenter";
  const warm = home || lecture;
  const light = compute ? f.ice : f.lamp;
  const trim = flat(site.accent);
  const wire = home ? f.gold : f.blue;
  const b = new Assembly();
  // The house has an asymmetric footprint. Keep the full collision envelope clear.
  const left = site.body.min.x, right = site.body.max.x;
  const span = right - left, mid = (left + right) / 2;
  const clear = h - (home ? 1.12 : 1.37);
  const roof = lecture ? .48 : home ? .08 : .14;
  b.box(f.slate, span, .11, d, mid, .055, 0);
  b.box(warm ? f.birch : f.steel, span - .08, .035, d - .08, mid, .118, 0);
  b.box(warm ? f.oak : f.slate, span, h - .2, .14, mid, h / 2, -front + .07);
  b.box(f.slate, span, h - clear - .14, d, mid, (h + clear - .14) / 2, 0);
  b.box(warm ? f.oak : f.steel, span + 2 * roof - .08, .12, d + 2 * roof - .08, mid, h - .24, 0);
  b.box(f.stone, span + 2 * roof, .18, d + 2 * roof, mid, h - .09, 0);
  for (const side of [-1, 1]) {
    b.box(f.crown, span + 2 * roof + .04, .05, .05, mid, h + .02, side * (d / 2 + roof));
    b.box(f.crown, .05, .05, d + 2 * roof + .04, mid + side * (span / 2 + roof), h + .02, 0);
  }
  if (compute || home) outline(root, wire, span + 2 * roof, .19, d + 2 * roof, mid, h - .09, 0);
  if (id !== "robotics") outline(root, wire, span, clear, d, mid, clear / 2, 0);
  const code = { datacenter: "01", lecture: "02", robotics: "03", homebase: "04" }[id as CampusFacilityId] ?? "05";
  const emblem = buildChassisBadge(code, "#" + new THREE.Color(site.accent).getHexString());
  emblem.position.set(-1.16, clear + .34, front + .017);
  emblem.scale.setScalar(1.25);
  root.add(emblem);
  b.box(site.entrance, home ? 3 : 3.56, .072, .052, 0, clear, front + .18);
  b.box(light, span - .1, .046, .09, mid, clear - .02, front - .03);
  for (const side of [-1, 1]) {
    const x = side < 0 ? left + .05 : right - .05;
    b.box(f.glass, .034, clear, d - .14, x, clear / 2, 0);
    for (let i = 0; i <= 6; i++) {
      b.box(f.steel, .105, clear, .075, x, clear / 2, (i / 6 - .5) * (d - .12));
    }
    const jamb = side * (home ? 1.49 : 1.77);
    const pane = Math.abs(x - jamb);
    if (pane > .1) {
      b.box(f.glass, pane, clear, .036, (x + jamb) / 2, clear / 2, front - .06);
      b.box(f.steel, pane, .12, .1, (x + jamb) / 2, .18, front - .05);
      // Stacked sliding glass leaves parked behind the jambs.
      b.box(f.glass, pane * .55, clear - .26, .035, jamb + side * pane * .28, clear / 2, front - .16);
      for (let i = 1; i < (compute ? 4 : 2); i++) {
        const px = jamb + (x - jamb) * i / (compute ? 4 : 2);
        b.box(f.steel, .06, clear, .14, px, clear / 2, front);
        if (compute) b.box(trim, .019, clear, .02, px, clear / 2, front + .08);
      }
    }
    b.box(f.steel, .14, clear, .3, jamb, clear / 2, front);
    b.box(site.entrance, .076, clear, .035, jamb, clear / 2, front + .2);
    b.box(site.entrance, .072, .016, 1.6, side * 1.68, .046, front + .9);
    b.box(site.edge, .043, clear, .03, jamb, clear / 2, front + .165);
    b.box(f.sill, .082, .038, 1.8, side * 1.759, .019, front + .9);
    b.box(f.sill, 3.44, .038, .082, 0, .019, front + .9 + side * .859);
    b.box(site.edge, .032, .008, 1.58, side * 1.68, .031, front + .9);
    b.box(site.edge, 3.39, .008, .032, 0, .031, front + .9 + side * .799);
    for (let i = 0; i < 3; i++) {
      b.box(light, .065, .045, d - .35, side * (.55 + i * .38), clear - .04, 0);
    }
  }
  b.box(f.bezel, 3.44, .024, 1.64, 0, .012, front + .9);
  b.box(site.frost, 3.32, .008, 1.56, 0, .027, front + .9);
  const wash = new THREE.PointLight(site.accent, home ? 6 : warm ? 6.5 : 9, 6, 2);
  wash.userData.full = wash.intensity;
  wash.position.set(0, clear * .61, front - 1.32);
  root.add(wash);

  if (compute) {
    for (const side of [-1, 1]) for (let row = 0; row < 2; row++) {
      const z = 1.31 - row * 2.18;
      for (let col = 0; col < 3; col++) {
        const x = side * (1.37 + col * .85);
        b.box(f.slate, .78, 2.55, .94, x, 1.41, z);
        b.box(f.steel, .8, .09, .99, x, 2.7, z);
        b.box(f.ice, .028, 2.3, .025, x - .33, 1.4, z + .48);
        for (let i = 0; i < 10; i++) {
          const y = .42 + i * .221;
          b.box(f.steel, .6, .04, .03, x, y, z + .48);
          b.box((i + col) % 4 ? trim : f.lamp, .16, .052, .03, x + .16, y + .085, z + .48);
        }
      }
    }
    for (const x of [-2.36, 0, 2.36]) {
      b.box(f.slate, 1.84, .26, 2.7, x, h + .13, -.38);
      for (const side of [-1, 1]) {
        b.box(f.steel, .075, .105, 2.7, x + side * .88, h + .31, -.38);
        b.box(f.steel, 1.69, .105, .075, x, h + .31, -.38 + side * 1.31);
      }
      for (let i = -7; i <= 7; i++) b.box(f.steel, 1.64, .056, .08, x, h + .295, -.38 + i * .165);
    }
  } else if (lecture) {
    for (const side of [-1, 1]) {
      for (let i = 0; i < 21; i++) b.box(i % 3 ? f.oak : f.birch, .15, clear, .09,
        side * (w / 2 - .13), clear / 2, -2.48 + i * .245);
      for (let i = 0; i < 3; i++) {
        b.box(f.oak, 1.98, .38 + i * .25, .72, side * 2.69, .32 + i * .125, -1.5 + i * 1.03);
        b.box(f.lamp, 1.95, .032, .03, side * 2.69, .44 + i * .25, -1.127 + i * 1.03);
      }
    }
    b.box(f.slate, 3.62, 1.97, .16, 0, 1.48, -.19);
    const board = new THREE.Mesh(new THREE.PlaneGeometry(3.43, 1.79), flat(0xffffff, f.board));
    board.position.set(0, 1.48, -.1);
    root.add(board);
    b.box(f.oak, 1.04, .73, .58, 0, .5, .35);
    b.box(f.birch, 1.23, .09, .68, 0, .92, .35);
    const slope = Math.atan2(.86, 4.1), run = Math.hypot(4.1, .86);
    for (const side of [-1, 1]) {
      for (const z of [-2.42, -1.21, 0, 1.21, 2.42]) {
        b.box(f.steel, run, .085, .072, side * 2.05, h + .5, z, -side * slope);
      }
      for (let i = 0; i < 4; i++) {
        b.box(f.skylight, run, .03, 1.14, side * 2.05, h + .5, -1.815 + i * 1.21, -side * slope);
      }
      b.box(f.slate, .1, .12, 4.92, side * 4.1, h + .06, 0);
    }
    b.box(f.steel, .09, .1, 4.92, 0, h + .93, 0);
  } else if (id === "robotics") {
    for (const z of [-2.54, 0, 2.54]) {
      const primary = z !== 0;
      const beam = primary ? f.steel : f.slate;
      const size = primary ? .18 : .09;
      for (const side of [-1, 1]) {
        b.box(beam, size, h, size, side * (w / 2 + .045), h / 2, z);
      }
      b.box(beam, w + .27, size, size, 0, h + size / 2, z);
    }
    for (const side of [-1, 1]) {
      b.box(f.slate, .21, 2.98, .32, side * 2.95, 1.58, 1.97);
      b.box(f.steel, .53, 1.41, .48, side * 2.48, 1.14, 1.22, side * .5);
      b.box(f.steel, .38, 1.17, .38, side * 2.35, 1.94, 1.22, -side * .92);
      b.box(f.slate, .57, .54, .56, side * 2.79, 1.74, 1.22);
      b.box(f.steel, .26, .16, .58, side * 2.79, 1.74, 1.22);
    }
    b.box(trim, 6.24, .32, .45, 0, 2.78, 1.97);
    b.box(f.steel, .78, .54, .56, .55, 2.58, 1.97);
    b.box(f.slate, .15, .97, .13, .55, 1.91, 1.97);
    b.box(f.lamp, .39, .16, .21, .55, 1.42, 1.97);
    b.box(f.slate, 5.85, .56, 1.02, 0, .45, 1.22);
    for (let i = -11; i <= 11; i++) b.box(f.steel, .19, .08, .97, i * .25, .76, 1.22);
  } else {
    for (let i = 0; i < 12; i++) {
      b.box(i % 3 ? f.oak : f.honey, .083, clear, .14, left + .075 + i * .137, clear / 2, front + .045);
    }
    for (let i = 0; i < 9; i++) b.box(i % 3 ? f.honey : f.oak, .13, .13, 3.9, -2.89 + i * .51, h + .072, 0);
    b.box(f.birch, 2.23, .51, 1, -.54, .4, -.31);
    b.box(f.oak, 2.23, .68, .23, -.54, .79, -.74);
    b.box(light, 1.12, .13, .54, -.54, 1.72, 1.74);
    b.box(f.steel, .034, .74, .034, -.54, 2.1, 1.74);
    b.box(f.birch, 1.36, .42, .69, -.54, .34, 1.07);
  }
  b.mount(root);
}

const PLAZA = { north: -36, south: 20 };
function buildPlaza(parent: THREE.Scene) {
  const base = flat(0x1e2832);
  const apron = ground(parent, base, 330, 330, -.012);
  const depth = PLAZA.south - PLAZA.north;
  const map = canvasMap(3072, depth * 64);
  const paving = flat(0xffffff, map);
  ground(parent, paving, 48, depth, 0).position.z = (PLAZA.north + PLAZA.south) / 2;
  const grid: number[] = [], rule = stroke(0x5ce1ff, .055);
  for (let x = -22; x <= 22; x += 2) grid.push(x, .004, PLAZA.north, x, .004, PLAZA.south);
  for (let z = PLAZA.north + 2; z < PLAZA.south; z += 2) grid.push(-24, .004, z, 24, .004, z);
  lines(parent, rule, grid);
  return { base, map, apron, paving, rule };
}

const pavingColor = (dark: boolean) => tinted(dark ? 0x1b2530 : 0xd8e2eb, activeLook().floor, dark).getStyle();

// Bake the soft spill and recessed luminous strips in metres. Keeping the wash
// on the paving avoids transparent planes competing with the glass and shoes.
function paintPlaza(map: THREE.CanvasTexture, sites: Site[], dark: boolean) {
  const ctx = map.image.getContext("2d")!;
  ctx.setTransform(64, 0, 0, 64, 1536, -PLAZA.north * 64);
  const edge = pavingColor(dark), depth = PLAZA.south - PLAZA.north;
  ctx.fillStyle = edge;
  ctx.fillRect(-24, PLAZA.north, 48, depth);
  const stone = ctx.createRadialGradient(0, 2, 1, 0, 2, 19);
  stone.addColorStop(0, tinted(dark ? 0x32495d : 0xf6f6f2, activeLook().floor, dark).getStyle());
  stone.addColorStop(1, edge);
  ctx.fillStyle = stone;
  ctx.fillRect(-24, -17, 48, 37);
  ctx.fillStyle = dark ? "#9ddcff0c" : "#6085a20b";
  for (let x = -22; x <= 20; x += 2) for (let z = PLAZA.north + 2; z <= 16; z += 2) {
    if (Math.abs(x * 7 + z * 3) % 10 === 0) ctx.fillRect(x, z, 2, 2);
  }
  function inlay(color: string) {
    ctx.save();
    ctx.strokeStyle = dark ? "#172638" : "#788d9f";
    ctx.lineWidth = dark ? .14 : .086;
    ctx.stroke();
    const strip = dark ? "#" + new THREE.Color(color).multiplyScalar(.75).getHexString() : "#426b87";
    ctx.shadowColor = strip;
    ctx.shadowBlur = dark ? 12 : 0;
    ctx.lineWidth = dark ? .064 : .048;
    ctx.strokeStyle = strip;
    ctx.stroke();
    ctx.restore();
  }
  // A single brushed rail meets all four conduit runs.
  const metal = ctx.createLinearGradient(-2, 0, 2, 4);
  metal.addColorStop(0, dark ? "#677f90" : "#8295a5");
  metal.addColorStop(.45, dark ? "#adc1cc" : "#c7d2da");
  metal.addColorStop(1, dark ? "#60798b" : "#8295a5");
  ctx.save();
  ctx.beginPath();
  ctx.arc(0, 2, 2.59, 0, Math.PI * 2);
  ctx.lineWidth = .092;
  ctx.strokeStyle = dark ? "#203449" : "#718698";
  ctx.stroke();
  ctx.lineWidth = .047;
  ctx.strokeStyle = metal;
  ctx.stroke();
  ctx.restore();
  for (const side of [-1, 1]) {
    ctx.beginPath();
    ctx.moveTo(side * 1.64, 15);
    ctx.lineTo(side * 1.64, 4);
    inlay(dark ? "#58d9f5" : "#247ca7");
  }
  // Past the halls the street leads on to the newest work.
  for (const side of [-1, 1]) {
    ctx.beginPath();
    ctx.moveTo(side * 5.35, -4.6);
    ctx.lineTo(side * 5.35, -12.8);
    ctx.bezierCurveTo(side * 5.35, -15.4, side * 3.1, -15.6, side * 3.1, -17.6);
    ctx.lineTo(side * 3.1, -30);
    inlay(dark ? "#58d9f5" : "#247ca7");
  }
  for (const site of sites) {
    const { center, front, id, body } = site;
    const far = !isHall(id) && id !== "template";
    const color = "#" + site.tint.getHexString();
    // End the curve outside the sill, then run straight along its local normal.
    const sill = site.world(0, front + 1.79);
    const approach = site.world(0, front + (id === "homebase" ? 2.65 : 3.1));
    const tangent = site.world(0, front + (id === "homebase" ? 4.4 : 5.1));
    ctx.beginPath();
    if (id === "lecture") {
      ctx.moveTo(0, -.59);
    } else {
      const side = Math.sign(center.x), home = id === "homebase";
      ctx.moveTo(side * (home ? 1.98 : 2.39), home ? 3.67 : 1);
      ctx.bezierCurveTo(side * 5.6, home ? 6.8 : -.36, tangent.x, tangent.y, approach.x, approach.y);
    }
    ctx.lineTo(sill.x, sill.y);
    if (!far) inlay(color);
    ctx.save();
    ctx.translate(center.x, center.y);
    ctx.rotate(-site.yaw);
    ctx.fillStyle = "#192636";
    for (const blur of [44, 12]) {
      ctx.shadowColor = dark ? "#061829cc" : "#253e5666";
      ctx.shadowBlur = blur;
      ctx.fillRect(body.min.x, -front, body.max.x - body.min.x, front * 2);
    }
    ctx.shadowBlur = 0;
    ctx.translate(0, front);
    ctx.scale(1.28, 1);
    const glow = ctx.createRadialGradient(0, 0, 0, 0, 0, 3.95);
    glow.addColorStop(0, color + (site.dimmed ? "10" : dark ? "55" : "29"));
    glow.addColorStop(1, "#fffffe00");
    ctx.fillStyle = glow;
    ctx.fillRect(-4, 0, 8, 4);
    ctx.restore();
  }
  map.needsUpdate = true;
}

// Clip a segment against the open interior so a walker can slide along a wall.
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

// Shortest visible chain of corners. Other entrances are obstacles during a
// click walk, so a shortcut across a threshold cannot send us to the wrong room.
function route(sites: Site[], start: Point, end: Point, destination?: Site): Point[] {
  const obstacles = sites.map(site => {
    const walls = [...site.walls];
    if (site !== destination && !site.mat.containsPoint(site.local(start))) walls.push(site.mat);
    return { site, walls };
  });
  const clear = (p: Point, q: Point) => obstacles.every(({ site, walls }) => {
    const a = site.local(p), b = site.local(q);
    return !walls.some(wall => crosses(a, b, wall));
  });
  if (clear(start, end)) return [end];
  const nodes = [start, end];
  for (const { site, walls } of obstacles) for (const wall of walls) {
    const { min, max } = wall.clone().expandByScalar(.04);
    for (const x of [min.x, max.x]) for (const z of [min.y, max.y]) {
      const p = site.world(x, z);
      if (bounds.containsPoint(p) && !walls.some(w => w.containsPoint(point(x, z)))) nodes.push(p);
    }
  }
  const cost = nodes.map(() => Infinity), prev = nodes.map(() => -1);
  const visited = new Set<number>();
  cost[0] = 0;
  while (true) {
    let next = -1;
    for (let i = 0; i < nodes.length; i++) {
      if (!visited.has(i) && cost[i] < (next < 0 ? Infinity : cost[next])) next = i;
    }
    if (next === -1) return [];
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
    for (const x of [52, 76]) {
      ctx.save();
      ctx.translate(x, 63);
      ctx.scale(.7, 1.45);
      const foot = ctx.createRadialGradient(0, 0, 0, 0, 0, 18);
      foot.addColorStop(0, "#040e1ecc");
      foot.addColorStop(1, "#040e1e00");
      ctx.fillStyle = foot;
      ctx.fillRect(-18, -18, 36, 36);
      ctx.restore();
    }
    this.shadow.transparent = true;
    this.shadow.depthWrite = false;
    ground(this.root, this.shadow, 1.48, 1.06, .029);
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
    this.root.position.set(this.pos.x, .012, this.pos.y);
    this.phase += moved * 1.65;
    this.handle?.pose(this.phase, moved > .001);
  }
}

export class CampusStreetScene {
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(57.5, 1, .06, 260);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly hemi = new THREE.HemisphereLight(0xdbeafe, 0x8596ab);
  private readonly key = new THREE.DirectionalLight(0xfff4df);
  private readonly plaza = buildPlaza(this.scene);
  private readonly horizon = createCampusHorizon();
  private readonly ribbon = new GuidancePulseRibbon();
  private readonly proximity = new ProximitySelector();
  private objective: SceneObjectiveTarget | null = null;
  private custom?: CustomFacility;
  private papers: [StreetPaper[], boolean] = [[], false];
  private papersKey = "";
  private end = new THREE.Group();
  private stage!: Stage;
  /** Stepping through a door: the camera follows for a moment before the room opens. */
  private entering?: { site: Site; at: number };
  private dark = true;
  private readonly sites: Site[] = [
    new Site("datacenter", "超級運算機房", point(-10.5, -7.2), 7.6, 5.4, 4.6, 0x58d9f5),
    new Site("lecture", "數位講堂", point(0, -9.2), 8.2, 5.4, 5, 0xa6c9ff),
    new Site("robotics", "機器人全端工廠", point(10.5, -7.2), 7.6, 5.4, 4.8, 0xedae5d),
    new Site("homebase", "主角的家", point(-12.8, 2.6), 6.4, 4.6, 3.6, 0xf3cc84, Math.PI * .32),
  ];
  private readonly player = new Actor();
  private readonly echo = new Actor();
  private readonly echoHit = new THREE.Mesh(new THREE.CylinderGeometry(.45, .45, 1.94, 12),
    new THREE.MeshBasicMaterial({ visible: false }));
  private cast?: Cast;
  private outfitId = "academy-cadet";
  private yaw = 0;
  private distance = 11.6;
  private pitch = .3;
  private path: Point[] = [];
  private near: CampusFacilityId | null = null;
  private entered?: Site;
  private exitGraceUntil = 0;
  private paused = false;
  private inputEnabled = true;
  private overlaysOpen = false;
  private disposed = false;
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
    this.key.position.set(-15, 26, 17);
    this.stage = new Stage(renderer, this.scene, this.camera, { centre: [0, -7], reach: 27, sun: this.key, painted: true });
    this.echoHit.position.y = .97;
    this.echo.root.add(this.echoHit);
    this.scene.add(this.horizon.group, this.ribbon, this.hemi, this.key, this.player.root, this.echo.root);
    for (const site of this.sites) {
      buildFacility(site, site.f);
      this.scene.add(site.root);
    }
    this.applyTheme(true);
    this.resize = new ResizeObserver(() => this.fit());
    this.resize.observe(host);
    this.fit();
    this.spawnOutside();
    this.bindEvents();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then(cast => {
      if (this.disposed) return;
      this.cast = cast;
      this.applyOutfitAccent(this.outfitId);
      this.echo.dress(cast);
    }).catch(error => console.warn("Campus character load failed", error));
  }

  private fit() {
    const host = this.renderer.domElement.parentElement;
    if (!host) return;
    const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
    const aspect = w / h;
    // Extend only the plain apron on ultrawide displays. The tiled promenade
    // and its doorway guides must stay fixed in world space.
    this.plaza.apron.scale.setScalar(Math.max(1, aspect / 2));
    this.camera.fov = radToDeg(2 * Math.atan(Math.tan(degToRad(57.5 / 2)) * Math.max(1, 1.6 / aspect)));
    // Shift the principal point to balance the western terrace against the east wing; a fifth hall does that itself.
    this.camera.setViewOffset(w, h, this.custom ? 0 : -Math.min(w / 1.6, h) * .14, 0, w, h);
    this.stage.setSize(w, h);
    this.updateCamera();
  }

  public applyTheme(dark: boolean): void {
    this.dark = dark;
    this.horizon.applyTheme(dark);
    this.stage.theme(dark);
    this.scene.environmentIntensity = dark ? .38 : .5;
    this.hemi.intensity = dark ? .85 : 1.2;
    this.key.intensity = dark ? 1.7 : 2.3;
    this.player.shadow.opacity = this.echo.shadow.opacity = dark ? .7 : .4;
    const { floor } = activeLook();
    // Asphalt is for the night; by day the same street is pale, clean paving.
    const paving = !dark && floor === "wet" ? "tiles" : floor;
    skin(this.plaza.paving, paving, dark ? .7 : .45);
    skin(this.plaza.base, paving, dark ? .7 : .45);
    this.plaza.base.color.setStyle(pavingColor(dark));
    this.plaza.rule.color.setHex(dark ? 0x5ce1ff : 0x247ca7);
    for (const site of this.sites) this.dressSite(site);
    this.setFrontier(...this.papers);
    paintPlaza(this.plaza.map, this.sites, dark);
    release(this.end);
    this.end = new THREE.Group();
    const site = buildOpenQuestions(dark), landmark = buildLandmark(dark);
    site.position.set(0, 0, -33.5);
    landmark.position.set(0, 0, -58);
    this.end.add(site, landmark);
    this.scene.add(this.end);
  }

  private dressSite(site: Site) {
    const { dark } = this;
    site.tint.setHex(dark || !isHall(site.id) ? site.accent : daylight[site.id]);
    site.f.theme(dark, site.dimmed, site.learned, site.tint);
    site.frost.color.setHex(dark ? 0x344a59 : 0xb4c4ce).lerp(site.tint, .27).multiplyScalar(site.dimmed ? .35 : 1);
    site.frost.emissive.copy(site.tint);
    site.root.traverse(obj => {
      if (obj instanceof THREE.PointLight && obj.userData.full) obj.intensity = obj.userData.full * (site.dimmed ? .02 : 1);
    });
    site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), performance.now());
  }

  /** The newest papers, at most three, and the archive once it holds something. */
  public setFrontier(papers: StreetPaper[], archive: boolean): void {
    const key = JSON.stringify([papers, archive, this.dark, activeLook()]);
    if (key === this.papersKey) return;
    this.papersKey = key;
    this.papers = [papers, archive];
    for (let i = this.sites.length - 1; i >= 0; i--) {
      const site = this.sites[i];
      if (isHall(site.id) || site.id === "template") continue;
      this.sites.splice(i, 1);
      release(site.root);
      if (this.entered === site) this.entered = undefined;
    }
    papers.slice(0, STATION_SPOTS.length).forEach((paper, i) => {
      const [x, z, yaw] = STATION_SPOTS[i];
      const site = new Site(`frontier:${paper.id}`, paper.title, point(x, z), 4.6, 3.6, 3.6, new THREE.Color(paper.accent).getHex(), yaw);
      buildPaperStation(site.root, site.accent, paper.ready, this.dark);
      this.addMat(site);
    });
    if (archive) {
      const site = new Site("archive", "檔案館", point(-13.6, -26), 6, 4, 3.4, 0xf3cc84, .5);
      buildArchive(site.root, this.dark, 6, 4, 3.4);
      this.addMat(site);
    }
    this.path = [];
    this.player.pos.copy(this.safePoint(this.player.pos));
    paintPlaza(this.plaza.map, this.sites, this.dark);
    this.setActiveObjective(this.objective);
  }

  private addMat(site: Site) {
    const b = new Assembly();
    b.box(site.frost, 3.32, .02, 1.56, 0, .014, site.front + .9);
    for (const side of [-1, 1]) {
      b.box(site.edge, .032, .008, 1.58, side * 1.68, .031, site.front + .9);
      b.box(site.edge, 3.39, .008, .032, 0, .031, site.front + .9 + side * .799);
      b.box(site.entrance, .072, .016, 1.6, side * 1.68, .046, site.front + .9);
      b.box(site.entrance, .076, 3, .035, side * 1.5, 1.5, site.front + .04);
    }
    b.mount(site.root);
    this.sites.push(site);
    this.scene.add(site.root);
    this.dressSite(site);
  }

  /** Halls where something is due go dark; halls learned to the end light their roof line. */
  public setHalls(dimmed: Set<string>, learned: Set<string>): void {
    let changed = false;
    for (const site of this.sites) {
      if (!isHall(site.id) && site.id !== "template") continue;
      const d = dimmed.has(site.id), l = learned.has(site.id);
      if (d === site.dimmed && l === site.learned) continue;
      if (site.dimmed && !d) this.stage.pulse(site.center.x, site.center.y, site.tint, 9);
      site.dimmed = d;
      site.learned = l;
      this.dressSite(site);
      changed = true;
    }
    if (changed) paintPlaza(this.plaza.map, this.sites, this.dark);
  }

  /** A stage was cleared: light runs out along the street from where the learner stands. */
  public celebrate(): void {
    this.stage.pulse(this.player.pos.x, this.player.pos.y, activeLook().accent, 20);
  }

  public setCustomFacility(spec: CustomFacility | null) {
    const index = this.sites.findIndex(site => site.id === "template");
    if (index !== -1) {
      const [site] = this.sites.splice(index, 1);
      release(site.root);
      if (this.entered === site) this.entered = undefined;
    }
    this.custom = spec ?? undefined;
    if (spec) {
      const site = new Site("template", spec.title, point(12.8, 2.6), 6.4, 4.6, 4.1,
        new THREE.Color(spec.accentHex).getHex(), -Math.PI * .32);
      site.root.userData.facility = spec;
      buildFacility(site, site.f);
      this.sites.push(site);
      this.scene.add(site.root);
    }
    this.path = [];
    this.fit();
    this.player.pos.copy(this.safePoint(this.player.pos));
    this.applyTheme(this.dark);
    this.setActiveObjective(this.objective);
    this.pingGuidance();
  }

  public setActiveObjective(target: SceneObjectiveTarget | null) {
    if (target?.id !== this.objective?.id || target?.kind !== this.objective?.kind) this.pingGuidance();
    this.objective = target?.kind === "facility-entrance" && this.custom?.id === target.id
      ? { ...target, id: "template" } : target;
    for (const site of this.sites) {
      site.entrance.visible = this.objective?.kind === "facility-entrance" && site.id === this.objective.id;
    }
    this.updateNear();
  }

  public pingGuidance() {
    this.ribbon.ping();
  }

  public applyOutfitAccent(outfitId: string): void {
    this.outfitId = outfitId;
    if (this.cast) this.player.dress(this.cast, outfits[outfitId] ?? outfits["academy-cadet"]);
  }

  public setFacilityAlert(facilityId: CampusFacilityId, alert: boolean): void {
    const site = this.sites.find(s => s.id === facilityId)!;
    site.alert = alert;
    site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), performance.now());
  }

  private safePoint(desired: Point) {
    const p = bounds.clampPoint(desired, point(0, 0));
    for (const site of this.sites) {
      const q = site.local(p);
      if (!site.walls.some(w => w.containsPoint(q))) continue;
      // Include the outer faces of adjoining jambs when resolving a corner.
      const candidates = site.walls.flatMap(({ min, max }) => [
        point(q.x, min.y - .001), point(q.x, max.y + .001),
        point(min.x - .001, q.y), point(max.x + .001, q.y),
      ]);
      const closest = candidates.filter(v => !site.walls.some(w => w.containsPoint(v)))
        .sort((a, b) => a.distanceToSquared(q) - b.distanceToSquared(q))[0];
      return site.world(closest.x, closest.y);
    }
    return p;
  }

  private shoulder() {
    const { pos, facing } = this.player;
    return this.safePoint(point(1.12, -.55).rotateAround(origin, -facing).add(pos));
  }

  private updateNear() {
    const candidates = this.sites.map(site => ({
      approach: site.door,
      target: { kind: "facility-entrance" as const, id: site.id, label: site.title,
        actionLabel: site.dimmed ? "巡修" : isHall(site.id) || site.id === "template" ? "進入" : "進去看" },
    }));
    const target = this.proximity.update(candidates, this.player.pos, this.player.facing, this.camera,
      this.objective, this.callbacks.onNearbyTargetChange);
    const id = this.sites.find(site => site.id === target?.id)?.id;
    const near = id && isHall(id) ? id : null;
    if (near === this.near) return;
    this.near = near;
    this.callbacks.onNearFacilityChange?.(near);
  }

  public spawnOutside(facilityId?: CampusFacilityId | "template"): void {
    const site = this.sites.find(s => s.id === facilityId);
    const pos = site ? site.world(0, site.front + 2.85) : point(0, 8.8);
    this.teleportForTest(pos.x, pos.y, site?.yaw, this.custom ? 13.4 : 11.6);
    if (site) this.exitGraceUntil = performance.now() + 650;
  }

  public teleportForTest(x: number, z: number, yaw = 0, distance = 11.6, pitch = .3): void {
    this.cancelInput();
    this.entered = undefined;
    this.entering = undefined;
    this.exitGraceUntil = 0;
    this.yaw = yaw;
    this.distance = clamp(distance, 6, 20);
    this.pitch = clamp(pitch, .16, 1.05);
    this.player.pos.copy(this.safePoint(point(x, z)));
    this.player.facing = this.echo.facing = yaw + Math.PI;
    this.echo.pos.copy(this.shoulder());
    for (const actor of [this.player, this.echo]) {
      actor.root.rotation.y = actor.facing;
      actor.pose(0, 0);
    }
    this.updateCamera();
    this.updateNear();
    this.stage.render();
  }

  public walkToFacility(facilityId: string): void {
    const site = this.sites.find(s => s.id === facilityId || (s.id === "template" && facilityId === this.custom?.id));
    if (!site) return;
    this.path = route(this.sites, this.player.pos, site.door, site);
  }

  private move(dt: number, now: number) {
    const held = (key: string) => Number(this.keys.has(key));
    this.yaw += (held("ArrowLeft") - held("ArrowRight")) * 2.2 * dt;
    this.pitch = clamp(this.pitch + (held("ArrowUp") - held("ArrowDown")) * 1.3 * dt, .16, 1.05);
    const direction = point(held("KeyD") - held("KeyA"), held("KeyS") - held("KeyW"));
    direction.normalize().rotateAround(origin, -this.yaw);
    const manual = direction.lengthSq() > 0;
    if (manual) this.path = [];
    const { pos } = this.player;
    const start = pos.clone();
    let budget = (held("ShiftLeft") || held("ShiftRight") ? 11.5 : 7.4) * dt;
    // Substeps keep sliding and mat detection reliable on slow frames, including
    // the diagonal walls of the house. Check an idle arrival after exit grace too.
    let arrival: Site | undefined;
    do {
      const step = Math.min(budget, .12);
      if (manual) {
        pos.copy(this.safePoint(pos.clone().addScaledVector(direction, step)));
        budget -= step;
      } else if (this.path.length) {
        const target = this.path[0], distance = pos.distanceTo(target);
        if (distance <= step) {
          pos.copy(target);
          this.path.shift();
        } else pos.lerp(target, step / distance);
        budget -= Math.min(step, distance);
      } else budget = 0;
      const mat = this.sites.find(site => site.mat.containsPoint(site.local(pos)));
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
    echo.pos.copy(this.safePoint(echo.pos.clone().lerp(this.shoulder(), 1 - Math.exp(-10 * dt))));
    echo.facing = this.player.facing;
    echo.pose(dt, previous.distanceTo(echo.pos));
    this.updateNear();
    if (arrival) this.entering = { site: arrival, at: now };
  }

  private arrive({ id }: Site) {
    if (id === "template") { if (this.custom) this.callbacks.onEnterCustomFacility?.(this.custom.id); }
    else if (id === "archive") this.callbacks.onEnterArchive?.();
    else if (isHall(id)) this.callbacks.onEnterFacility(id);
    else this.callbacks.onEnterStation?.(id.slice("frontier:".length));
  }

  private updateCamera() {
    const { x, y: z } = this.player.pos;
    const camera = this.camera;
    const horizontal = Math.cos(this.pitch) * this.distance;
    const overview = smoothstep(this.distance, 6, 11.6) * smoothstep(this.pitch, .16, .3);
    const lift = 5.2 * overview;
    camera.position.set(x + Math.sin(this.yaw) * horizontal, 1.65 + lift + Math.sin(this.pitch) * this.distance,
      z + Math.cos(this.yaw) * horizontal);
    camera.lookAt(x, 1.65 + lift * .655, z);
    camera.updateMatrixWorld();
    // Cut away a building only when it is between the camera and a walker.
    // Test in building space so the house's rotated corners stay precise.
    const eye = point(camera.position.x, camera.position.z);
    for (const site of this.sites) {
      const a = site.local(eye);
      site.root.visible = ![this.player, this.echo].some(actor => {
        const b = site.local(actor.pos);
        const t = clamp((site.height + .2) / camera.position.y, 0, 1);
        return crosses(b, b.clone().lerp(a, t), site.body);
      });
    }
  }

  private pick(e: PointerEvent) {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = point((e.clientX - rect.left) * 2 / rect.width - 1, 1 - (e.clientY - rect.top) * 2 / rect.height);
    const ray = this.raycaster;
    ray.setFromCamera(ndc, this.camera);
    const targets: THREE.Object3D[] = this.echo.handle ? [this.echoHit] : [];
    for (const site of this.sites) site.root.traverseVisible(obj => {
      if (obj instanceof THREE.Mesh) targets.push(obj);
    });
    const hit = ray.intersectObjects(targets, false)[0];
    if (hit?.object === this.echoHit) return "echo";
    const site = this.sites.find(s => s.root === hit?.object.parent);
    if (site) return site;
    const p = ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0)), new THREE.Vector3());
    if (!p || !bounds.containsPoint(point(p.x, p.z))) return;
    const floor = this.safePoint(point(p.x, p.z));
    return this.sites.find(s => s.mat.containsPoint(s.local(floor))) ?? floor;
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
    window.addEventListener("keydown", e => {
      if (!this.active || !controls.has(e.code) || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
      if (e.code.startsWith("Arrow")) e.preventDefault();
      this.keys.add(e.code);
      if (movement.includes(e.code)) this.path = [];
    }, options);
    window.addEventListener("keyup", e => this.keys.delete(e.code), options);
    window.addEventListener("blur", () => this.cancelInput(), options);
    canvas.addEventListener("pointerdown", e => {
      if (!this.active || e.button !== 0 || this.drag) return;
      this.drag = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
      canvas.setPointerCapture(e.pointerId);
    }, options);
    canvas.addEventListener("pointermove", e => {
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
      this.pitch = clamp(this.pitch + dy * .005, .16, 1.05);
      canvas.style.cursor = "grabbing";
    }, options);
    canvas.addEventListener("pointerup", e => {
      const drag = this.drag;
      if (!drag || drag.id !== e.pointerId) return;
      this.drag = undefined;
      canvas.style.cursor = "";
      if (!this.active || drag.moved || Math.hypot(e.clientX - drag.x, e.clientY - drag.y) >= 6) return;
      const hit = this.pick(e);
      if (hit === "echo") this.callbacks.onClickEcho();
      else if (hit instanceof Site) this.walkToFacility(hit.id);
      else if (hit) this.path = route(this.sites, this.player.pos, hit);
    }, options);
    canvas.addEventListener("lostpointercapture", () => { this.drag = undefined; }, options);
    canvas.addEventListener("wheel", e => {
      if (!this.active) return;
      e.preventDefault();
      this.distance = clamp(this.distance + e.deltaY * (e.deltaMode ? .28 : .012), 6, 20);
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

  /** A picture of the street as it looks now, for choosing between two looks. */
  public snapshot(): string {
    this.teleportForTest(0, 8.8, 0, 13, .3);
    return this.renderer.domElement.toDataURL("image/webp", .85);
  }

  public getDebugState() {
    const playerPos: [number, number] = [this.player.pos.x, this.player.pos.y];
    return {
      castReady: !!this.player.handle && !!this.echo.handle,
      playerPos, nearFacilityId: this.near, facilityCount: this.sites.filter(s => isHall(s.id) || s.id === "template").length,
      frontier: this.sites.filter(s => !isHall(s.id) && s.id !== "template").map(s => s.id),
      cameraYaw: this.yaw, cameraPitch: this.pitch,
    };
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    this.raf = requestAnimationFrame(this.frame);
    const dt = clamp((now - this.lastTime) / 1000, 0, .15);
    this.lastTime = now;
    if (this.paused) return;
    if (this.entering) {
      // Papers and the archive open as a card over the street, so they need no camera move.
      const { site, at } = this.entering;
      const room = isHall(site.id) || site.id === "template";
      if (!room || now - at > PUSH_MS || matchMedia("(prefers-reduced-motion: reduce)").matches) {
        this.entering = undefined;
        this.arrive(site);
      }
    } else if (this.active) this.move(dt, now);
    if (this.disposed) return;
    for (const site of this.sites) {
      site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), now);
    }
    const destination = this.sites.find(site => site.entrance.visible);
    this.ribbon.update(this.player.pos, destination?.door,
      (a, b) => route(this.sites, a, b, destination), now / 1000);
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
    this.stage.dispose();
    this.horizon.dispose();
    this.player.undress();
    this.echo.undress();
    release(this.scene);
    this.environment.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
