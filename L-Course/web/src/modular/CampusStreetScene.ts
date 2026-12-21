import * as THREE from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { loadCast, type Cast, type Look } from "../arrival/cast";

export type CampusFacilityId = "datacenter" | "lecture" | "robotics" | "homebase";

export interface CampusStreetCallbacks {
  onEnterFacility: (facilityId: CampusFacilityId) => void;
  onNearFacilityChange?: (facilityId: CampusFacilityId | null) => void;
  onClickEcho: () => void;
}

const { clamp, smoothstep, radToDeg, degToRad } = THREE.MathUtils;
const point = (x: number, z: number) => new THREE.Vector2(x, z);
type Point = THREE.Vector2;
const origin = point(0, 0);
const bounds = new THREE.Box2(point(-18, -14), point(18, 14));
const font = '"PingFang TC", "Noto Sans TC", "Microsoft JhengHei", sans-serif';
const HOME_LIGHT = .78;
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
  readonly sign: THREE.Mesh<THREE.PlaneGeometry, THREE.MeshBasicMaterial>;
  readonly front: number;
  readonly door: Point;
  readonly body: THREE.Box2;
  alert = false;

  constructor(readonly id: CampusFacilityId, readonly title: string, readonly center: Point,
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
    const w = home ? 3.62 * .88 : title.length * .85 + .76;
    const h = home ? .84 * .88 : 1.06;
    this.sign = new THREE.Mesh(new THREE.PlaneGeometry(w, h), flat(0xffffff, canvasMap(Math.round(w * 256), Math.round(h * 256))));
    this.sign.name = title;
    this.sign.position.set(home ? -.35 : 0, height - h / 2 - .24, this.front + (id === "lecture" ? .51 : .225));
    this.root.add(this.sign);
  }

  local(p: Point) {
    return p.clone().sub(this.center).rotateAround(origin, this.yaw);
  }

  world(x: number, z: number) {
    return point(x, z).rotateAround(origin, -this.yaw).add(this.center);
  }

  illuminate(distance: number, now: number) {
    const approach = 1 - smoothstep(distance, 0, 3);
    const pulse = this.alert ? .08 + .06 * Math.sin(now * .005) : 0;
    this.edge.color.copy(this.tint).multiplyScalar(1 + .22 * approach + pulse);
    this.frost.emissiveIntensity = (.06 + .13 * approach + pulse * .45) * (this.id === "homebase" ? HOME_LIGHT : 1);
  }

  paintSign(dark: boolean) {
    const map = this.sign.material.map!;
    const canvas = map.image as HTMLCanvasElement;
    const ctx = canvas.getContext("2d")!;
    const { width, height } = canvas;
    ctx.fillStyle = dark ? "#11273b" : "#203448";
    ctx.fillRect(0, 0, width, height);
    ctx.fillStyle = "#f3fbff";
    ctx.font = "700 " + Math.round(height * .78) + "px " + font;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    const step = (width - height * .62) / this.title.length;
    [...this.title].forEach((char, i) => ctx.fillText(char, height * .31 + (i + .5) * step, height * .54, step));
    map.needsUpdate = true;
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

// Batch the small details by finish, including the slats, rack LEDs and gantry joints.
class Structure {
  private batches = new Map<THREE.Material, THREE.Matrix4[]>();

  box(mat: THREE.Material, w: number, h: number, d: number, x: number, y: number, z: number, tilt = 0) {
    let batch = this.batches.get(mat);
    if (!batch) this.batches.set(mat, batch = []);
    const matrix = new THREE.Matrix4().makeRotationZ(tilt);
    batch.push(matrix.scale(new THREE.Vector3(w, h, d)).setPosition(x, y, z));
  }

  mount(parent: THREE.Group) {
    const unit = new THREE.BoxGeometry();
    for (const [mat, transforms] of this.batches) {
      const mesh = new THREE.InstancedMesh(unit, mat, transforms.length);
      transforms.forEach((m, i) => mesh.setMatrixAt(i, m));
      parent.add(mesh);
    }
  }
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
function oakFinish() {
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

function brushedSill() {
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
  readonly board = canvasMap(1024, 534);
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
  readonly grid = stroke(0x5ce1ff, .14);
  readonly skyline = [.33, .22, .12].map(opacity =>
    new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false, opacity }));
  readonly horizon = [.16, .09, .04].map(opacity => stroke(0x95daff, opacity));

  theme(dark: boolean) {
    paintChalkboard(this.board, dark);
    this.honey.color.setHex(0xc48b59);
    this.stone.color.setHex(dark ? 0x627d97 : 0xdde5ee);
    this.steel.color.setHex(dark ? 0x90a8bc : 0xabbfd1);
    this.slate.color.setHex(dark ? 0x1e3043 : 0x435c74);
    this.blue.color.setHex(dark ? 0x5ce1ff : 0x247ca7);
    this.gold.color.setHex(dark ? 0xf3cc84 : 0xb98a47);
    this.grid.color.copy(this.blue.color);
    for (const mat of this.skyline) mat.color.setHex(dark ? 0x527596 : 0x94b3cf);
    for (const mat of this.horizon) mat.color.setHex(dark ? 0x95daff : 0x6788ac);
  }
}

function buildFacility(site: Site, f: Finishes) {
  const { id, root, width: w, depth: d, height: h, front, sign } = site;
  const home = id === "homebase", lecture = id === "lecture", compute = id === "datacenter";
  const warm = home || lecture;
  const light = compute ? f.ice : home ? f.lamp.clone() : f.lamp;
  if (home) light.color.multiplyScalar(HOME_LIGHT);
  const trim = flat(site.accent);
  const wire = home ? f.gold : f.blue;
  const b = new Structure();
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
  if (compute || home) outline(root, wire, span + 2 * roof, .19, d + 2 * roof, mid, h - .09, 0);
  if (id !== "robotics") outline(root, wire, span, clear, d, mid, clear / 2, 0);
  const { width, height } = sign.geometry.parameters;
  const sx = width / 2 + .082, sy = height / 2 + .075, cut = .12;
  const profile = new THREE.Shape();
  profile.moveTo(-sx + cut, -sy);
  profile.lineTo(sx - cut, -sy);
  profile.lineTo(sx, -sy + cut);
  profile.lineTo(sx, sy - cut);
  profile.lineTo(sx - cut, sy);
  profile.lineTo(-sx + cut, sy);
  profile.lineTo(-sx, sy - cut);
  profile.lineTo(-sx, -sy + cut);
  profile.closePath();
  const frame = new THREE.Mesh(new THREE.ExtrudeGeometry(profile, {
    depth: sign.position.z - front - .018, bevelThickness: .008, bevelSize: .008, bevelSegments: 1,
  }), f.bezel);
  frame.position.set(sign.position.x, sign.position.y, front);
  root.add(frame);
  b.box(f.steel, width - .1, .023, .022, sign.position.x, sign.position.y + sy - .018, sign.position.z - .007);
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
  const wash = new THREE.PointLight(site.accent, home ? 12 * HOME_LIGHT : warm ? 12 : 9, 6, 2);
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

function buildPlaza(parent: THREE.Scene, f: Finishes) {
  const base = flat(0x1e2832);
  const apron = ground(parent, base, 110, 100, -.012);
  const map = canvasMap(3072, 2560);
  ground(parent, flat(0xffffff, map), 48, 40, 0);
  const grid: number[] = [];
  for (let x = -22; x <= 22; x += 2) grid.push(x, .004, -20, x, .004, 20);
  for (let z = -18; z <= 18; z += 2) grid.push(-24, .004, z, 24, .004, z);
  lines(parent, f.grid, grid);
  const horizon = new Structure();
  const verticals: number[][] = f.skyline.map(() => []);
  for (let i = 0; i < 52; i++) {
    const a = i * Math.PI / 26;
    const r = 37 + (i * 7 % 10);
    const x = Math.sin(a) * r, z = Math.cos(a) * r;
    const h = 4 + (i * 11 % 9), w = 3 + i % 4;
    const layer = r < 40 ? 0 : r < 44 ? 1 : 2;
    horizon.box(f.skyline[layer], w, h, 4, x, h / 2, z);
    const edge = z - Math.sign(z) * 2;
    verticals[layer].push(x - w / 2, 0, edge, x - w / 2, h, edge, x - w / 2, h, edge, x + w / 2, h, edge);
  }
  const towers = new THREE.Group();
  horizon.mount(towers);
  verticals.forEach((vertices, i) => lines(towers, f.horizon[i], vertices));
  parent.add(towers);
  return { base, map, apron };
}

// Bake the soft spill and recessed luminous strips in metres. Keeping the wash
// on the paving avoids transparent planes competing with the glass and shoes.
function paintPlaza(map: THREE.CanvasTexture, sites: Site[], dark: boolean) {
  const ctx = map.image.getContext("2d")!;
  ctx.setTransform(64, 0, 0, 64, 1536, 1280);
  const stone = ctx.createRadialGradient(0, 2, 1, 0, 2, 19);
  stone.addColorStop(0, dark ? "#39536a" : "#f6f6f2");
  stone.addColorStop(1, dark ? "#1e2832" : "#d8e2eb");
  ctx.fillStyle = stone;
  ctx.fillRect(-24, -20, 48, 40);
  ctx.fillStyle = dark ? "#9ddcff0c" : "#6085a20b";
  for (let x = -22; x <= 20; x += 2) for (let z = -18; z <= 16; z += 2) {
    if ((x * 7 + z * 3) % 10 === 0) ctx.fillRect(x, z, 2, 2);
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
  for (const site of sites) {
    const { center, front, id, body } = site;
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
    inlay(color);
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
    glow.addColorStop(0, color + (dark ? "55" : "29"));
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
  private readonly camera = new THREE.PerspectiveCamera(57.5, 1, .06, 180);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly hemi = new THREE.HemisphereLight(0xdbeafe, 0x8596ab);
  private readonly key = new THREE.DirectionalLight(0xfff4df);
  private readonly finishes = new Finishes();
  private readonly plaza = buildPlaza(this.scene, this.finishes);
  private readonly sites = [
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
  private distance = 10.6;
  private pitch = .38;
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
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.domElement.style.cssText = "display:block;width:100%;height:100%;touch-action:none";
    host.appendChild(renderer.domElement);
    const generator = new THREE.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    this.environment = generator.fromScene(room, .04);
    this.scene.environment = this.environment.texture;
    room.dispose();
    generator.dispose();
    this.key.position.set(-12, 24, 16);
    this.echoHit.position.y = .97;
    this.echo.root.add(this.echoHit);
    this.scene.add(this.hemi, this.key, this.player.root, this.echo.root);
    for (const site of this.sites) {
      buildFacility(site, this.finishes);
      this.scene.add(site.root);
    }
    this.applyTheme(true);
    const fit = () => {
      const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
      const aspect = w / h;
      // Extend only the plain apron on ultrawide displays. The tiled promenade
      // and its doorway guides must stay fixed in world space.
      this.plaza.apron.scale.setScalar(Math.max(1, aspect / 2));
      this.camera.fov = radToDeg(2 * Math.atan(Math.tan(degToRad(57.5 / 2)) * Math.max(1, 1.6 / aspect)));
      // Shift the principal point to balance the western terrace against the east wing.
      this.camera.setViewOffset(w, h, -Math.min(w / 1.6, h) * .14, 0, w, h);
      renderer.setSize(w, h, false);
      this.updateCamera();
    };
    this.resize = new ResizeObserver(fit);
    this.resize.observe(host);
    fit();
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

  public applyTheme(dark: boolean): void {
    const sky = dark ? 0x172028 : 0xe6eef5;
    this.scene.background = new THREE.Color(sky);
    this.scene.fog = new THREE.Fog(sky, 33, 66);
    this.renderer.toneMapping = dark ? THREE.NoToneMapping : THREE.LinearToneMapping;
    this.renderer.toneMappingExposure = dark ? 1 : .86;
    this.scene.environmentIntensity = dark ? .45 : .51;
    this.hemi.intensity = dark ? 1.24 : 1.42;
    this.key.intensity = dark ? 1.25 : 1.49;
    this.key.color.setHex(dark ? 0xcde6ff : 0xfff1d9);
    this.finishes.theme(dark);
    this.player.shadow.opacity = this.echo.shadow.opacity = dark ? 1 : .6;
    this.plaza.base.color.setHex(dark ? 0x1e2832 : 0xd8e2eb);
    for (const site of this.sites) {
      site.paintSign(dark);
      site.tint.setHex(dark ? site.accent : daylight[site.id]);
      site.frost.color.setHex(dark ? 0x344a59 : 0xb4c4ce).lerp(site.tint, .27);
      site.frost.emissive.copy(site.tint);
      site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), performance.now());
    }
    paintPlaza(this.plaza.map, this.sites, dark);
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
    const near = this.sites.find(site => site.mat.distanceToPoint(site.local(this.player.pos)) < 1.68)?.id ?? null;
    if (near === this.near) return;
    this.near = near;
    this.callbacks.onNearFacilityChange?.(near);
  }

  public spawnOutside(facilityId?: CampusFacilityId): void {
    const site = this.sites.find(s => s.id === facilityId);
    const pos = site ? site.world(0, site.front + 2.85) : point(0, 8.8);
    this.teleportForTest(pos.x, pos.y, site?.yaw);
    if (site) this.exitGraceUntil = performance.now() + 650;
  }

  public teleportForTest(x: number, z: number, yaw = 0, distance = 10.6, pitch = .38): void {
    this.cancelInput();
    this.entered = undefined;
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
    this.updateNear();
    this.updateCamera();
    this.renderer.render(this.scene, this.camera);
  }

  public walkToFacility(facilityId: CampusFacilityId): void {
    const site = this.sites.find(s => s.id === facilityId)!;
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
    if (arrival) this.callbacks.onEnterFacility(arrival.id);
  }

  private updateCamera() {
    const { x, y: z } = this.player.pos;
    const camera = this.camera;
    const horizontal = Math.cos(this.pitch) * this.distance;
    const overview = smoothstep(this.distance, 6, 10.6) * smoothstep(this.pitch, .16, .38);
    const lift = 7.2 * overview;
    camera.position.set(x + Math.sin(this.yaw) * horizontal, 1.65 + lift + Math.sin(this.pitch) * this.distance,
      z + Math.cos(this.yaw) * horizontal);
    camera.lookAt(x, 1.65 + lift * .655, z);
    camera.updateMatrixWorld();
    // Cut away a building only when it is between the camera and a walker.
    // Test in building space so the house's rotated corners stay precise.
    const eye = point(camera.position.x, camera.position.z);
    const signs: THREE.Box2[] = [];
    const ordered = [...this.sites].sort((a, b) => eye.distanceToSquared(a.door) - eye.distanceToSquared(b.door));
    for (const site of ordered) {
      const a = site.local(eye);
      site.root.visible = ![this.player, this.echo].some(actor => {
        const b = site.local(actor.pos);
        const t = clamp((site.height + .2) / camera.position.y, 0, 1);
        return crosses(b, b.clone().lerp(a, t), site.body);
      });
      site.sign.visible = site.root.visible && a.y > site.sign.position.z;
      if (!site.sign.visible) continue;
      site.sign.updateWorldMatrix(true, false);
      const { width, height } = site.sign.geometry.parameters;
      const rect = new THREE.Box2();
      for (const u of [-.5, .5]) for (const v of [-.5, .5]) {
        const corner = new THREE.Vector3(u * width, v * height, 0).applyMatrix4(site.sign.matrixWorld).project(camera);
        rect.expandByPoint(point(corner.x, corner.y));
      }
      site.sign.visible = !signs.some(other => rect.intersectsBox(other));
      if (site.sign.visible) signs.push(rect);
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

  public getDebugState() {
    const playerPos: [number, number] = [this.player.pos.x, this.player.pos.y];
    return {
      castReady: !!this.player.handle && !!this.echo.handle,
      playerPos, nearFacilityId: this.near, facilityCount: this.sites.length,
      cameraYaw: this.yaw, cameraPitch: this.pitch,
    };
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    this.raf = requestAnimationFrame(this.frame);
    const dt = clamp((now - this.lastTime) / 1000, 0, .15);
    this.lastTime = now;
    if (this.paused) return;
    if (this.active) this.move(dt, now);
    if (this.disposed) return;
    for (const site of this.sites) {
      site.illuminate(site.mat.distanceToPoint(site.local(this.player.pos)), now);
    }
    this.updateCamera();
    this.renderer.render(this.scene, this.camera);
  };

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.resize.disconnect();
    this.events.abort();
    this.player.undress();
    this.echo.undress();
    const resources = new Set<{ dispose(): void }>();
    this.scene.traverse(obj => {
      if (obj instanceof THREE.InstancedMesh) resources.add(obj);
      if (obj instanceof THREE.Mesh || obj instanceof THREE.LineSegments) {
        resources.add(obj.geometry);
        resources.add(obj.material);
        if (obj.material.map) resources.add(obj.material.map);
      }
    });
    resources.forEach(resource => resource.dispose());
    this.scene.clear();
    this.environment.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
