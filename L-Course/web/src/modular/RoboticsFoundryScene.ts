import * as THREE from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { loadCast, type Cast, type Look } from "../arrival/cast";
import {
  InteriorHeader, InteriorLinework, SouthExit,
  type DataCenterBaySpec, type DataCenterCallbacks, type DataCenterNpcSpec, type NearbyInteractTarget,
} from "./DataCenterScene";

export type { DataCenterBaySpec, DataCenterCallbacks, DataCenterNpcSpec } from "./DataCenterScene";

const CELL = 2, WIDTH = 20 * CELL, DEPTH = 16 * CELL, CEILING = 7.5;
const DECK_X = 3.45, DECK_Z = 3, MACHINE_Z = -.92;
const AISLE_X = 8 * CELL;
const FLOOR_SIZE = 320;
const SIGN_WIDTH = 3.55, SIGN_HEIGHT = .64, SIGN_Y = 3.18;
const { clamp, smoothstep } = THREE.MathUtils;
const font = '"PingFang TC", "Noto Sans TC", "Microsoft JhengHei", sans-serif';
type Handle = ReturnType<Cast["make"]>;
type Point = THREE.Vector2; // x, z on the walking plane
const point = (x: number, z: number) => new THREE.Vector2(x, z);
const cell = (x: number, z: number) => point(x * CELL, z * CELL);
const bounds = new THREE.Box2(point(.5, .5), point(WIDTH - .5, DEPTH - .5));

const outfits: Record<string, Look> = {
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

// Keep the fine mechanical details in a single draw per finish.
class Parts {
  private batches = new Map<THREE.Material, THREE.Matrix4[]>();
  box(material: THREE.Material, w: number, h: number, d: number, x: number, y: number, z: number) {
    this.add(material, new THREE.Matrix4().makeScale(w, h, d).setPosition(x, y, z));
  }
  add(material: THREE.Material, matrix: THREE.Matrix4) {
    let batch = this.batches.get(material);
    if (!batch) this.batches.set(material, batch = []);
    batch.push(matrix);
  }
  mount(parent: THREE.Object3D) {
    const unit = new THREE.BoxGeometry();
    for (const [material, matrices] of this.batches) {
      const mesh = new THREE.InstancedMesh(unit, material, matrices.length);
      matrices.forEach((matrix, i) => mesh.setMatrixAt(i, matrix));
      parent.add(mesh);
    }
  }
}

// Each removable group owns its geometry and materials. Cast roots are detached
// first because their provider owns their disposal.
function release(group: THREE.Object3D) {
  const resources = new Set<{ dispose(): void }>();
  group.traverse(obj => {
    if (obj instanceof THREE.InstancedMesh) resources.add(obj);
    if (obj instanceof THREE.Mesh || obj instanceof THREE.LineSegments) resources.add(obj.geometry);
    if (obj instanceof THREE.Mesh || obj instanceof THREE.LineSegments || obj instanceof THREE.Sprite) {
      const material = obj.material;
      resources.add(material);
      if (material.map && !material.map.userData.sharedAtlas) resources.add(material.map);
    }
  });
  resources.forEach(resource => resource.dispose());
  group.removeFromParent();
  group.clear();
}

// Copy the inset UV rectangle into its own mip chain. Repeating the floor or
// shrinking a distant panel can never pull pixels from a neighbouring cell.
class FoundryAtlas {
  private readonly image = new Image();
  private readonly tiles = new Map<number, THREE.CanvasTexture>();

  constructor() {
    this.image.onload = () => this.tiles.forEach((map, index) => this.paint(map, index));
    this.image.src = "/art-assets/atlases/atlas-robotics-foundry-4x4.png";
  }

  private paint(map: THREE.CanvasTexture, index: number) {
    const inset = .004;
    const u = (index % 4) * .25 + inset;
    const v = 1 - (Math.floor(index / 4) + 1) * .25 + inset;
    const span = .25 - 2 * inset;
    const { naturalWidth: w, naturalHeight: h } = this.image;
    const ctx = map.image.getContext("2d")!;
    ctx.drawImage(this.image, u * w, (1 - v - span) * h, span * w, span * h, 0, 0, 256, 256);
    if (index === 13) {
      // Compress only the painted corner bands, preserving the brushed centre and bolts.
      for (const sx of [-1, 1]) for (const sy of [-1, 1]) {
        ctx.save();
        ctx.translate(sx < 0 ? 256 : 0, sy < 0 ? 256 : 0);
        ctx.scale(sx, sy);
        ctx.beginPath();
        ctx.moveTo(10, 32);
        ctx.lineTo(32, 10);
        ctx.lineTo(63, 10);
        ctx.lineTo(10, 63);
        ctx.closePath();
        ctx.clip();
        ctx.drawImage(map.image, 75, 75, 64, 64, 0, 0, 64, 64);
        ctx.strokeStyle = "#c4994e";
        ctx.lineWidth = 7;
        ctx.beginPath();
        ctx.moveTo(9, 47);
        ctx.lineTo(47, 9);
        ctx.stroke();
        ctx.restore();
      }
    }
    map.needsUpdate = true;
  }

  tile(col: number, row: number) {
    const index = row * 4 + col;
    let map = this.tiles.get(index);
    if (!map) {
      map = canvasMap(256, 256);
      map.userData.sharedAtlas = true;
      map.image.getContext("2d")!.fillStyle = "#d2dce5";
      map.image.getContext("2d")!.fillRect(0, 0, 256, 256);
      this.tiles.set(index, map);
      if (this.image.naturalWidth) this.paint(map, index);
    }
    return map;
  }

  finish(col: number, row: number) {
    return new THREE.MeshStandardMaterial({ map: this.tile(col, row), metalness: .32, roughness: .43 });
  }

  dispose() {
    this.image.onload = null;
    this.tiles.forEach(map => map.dispose());
    this.tiles.clear();
  }
}

function mount<T extends THREE.Object3D>(parent: THREE.Object3D, object: T, x: number, y: number, z: number) {
  object.position.set(x, y, z);
  parent.add(object);
  return object;
}

function pivot(parent: THREE.Object3D, x: number, y: number, z: number) {
  return mount(parent, new THREE.Group(), x, y, z);
}

function box(parent: THREE.Object3D, mat: THREE.Material, w: number, h: number, d: number,
  x: number, y: number, z: number) {
  return mount(parent, new THREE.Mesh(new THREE.BoxGeometry(w, h, d), mat), x, y, z);
}

function drum(parent: THREE.Object3D, mat: THREE.Material, radius: number, length: number,
  x: number, y: number, z: number, front = false) {
  const mesh = mount(parent, new THREE.Mesh(new THREE.CylinderGeometry(radius, radius, length, 32), mat), x, y, z);
  if (front) mesh.rotation.x = Math.PI / 2;
  return mesh;
}

function badge(parent: THREE.Object3D, mat: THREE.Material, radius: number, x: number, y: number, z: number) {
  return mount(parent, new THREE.Mesh(new THREE.CircleGeometry(radius, 48), mat), x, y, z);
}

function cable(parent: THREE.Object3D, mat: THREE.Material, radius: number, path: number[][]) {
  const curve = new THREE.CatmullRomCurve3(path.map(([x, y, z]) => new THREE.Vector3(x, y, z)));
  parent.add(new THREE.Mesh(new THREE.TubeGeometry(curve, 32, radius, 10), mat));
}

function shadow(parent: THREE.Object3D, width: number, depth: number, x: number, y: number, z: number) {
  const map = canvasMap(256, 128);
  const ctx = map.image.getContext("2d")!;
  ctx.fillStyle = "#081829ac";
  ctx.filter = "blur(10px)";
  ctx.fillRect(21, 22, 214, 84);
  const shade = flat(0xffffff, map);
  shade.transparent = true;
  shade.depthWrite = false;
  panel(parent, shade, width, depth, x, y, z).rotation.x = -Math.PI / 2;
}

class Workstation {
  readonly root = new THREE.Group();
  private readonly steel = metal(0xc3d0db);
  private readonly enamel = metal(0xe9f1f5, .21, .35);
  private readonly graphite = metal(0x273b4c, .41);
  private readonly signal = flat(0x51f4fb);
  private readonly amber = metal(0xf0952b, .24);
  readonly animate: (t: number) => void;

  constructor(private atlas: FoundryAtlas, id: string, private lines: InteriorLinework) {
    switch (id) {
      case "bay-r2-heart": this.animate = this.dyno(); break;
      case "bay-r3-joints": this.animate = this.arm(); break;
      case "bay-r4-locomotion": this.animate = this.quadruped(); break;
      case "bay-r1-brain":
      default: this.animate = this.compute();
    }
  }

  // Local origin is the machine centre. Bench height is measured from the deck.
  private bench(width: number, top: THREE.Material, x = 0, height = .88) {
    const parts = new Parts();
    this.lines.uprights(this.root, [x - width / 2 + .135, x + width / 2 - .135], .11, height - .12, .72);
    for (const side of [-1, 1]) {
      const leg = x + side * (width / 2 - .24);
      parts.box(this.graphite, .34, .11, 1.62, leg, .055, 0);
      for (const z of [-.61, .61]) parts.box(this.steel, .21, height - .12, .21, leg, height / 2, z);
    }
    parts.box(this.graphite, width - .16, .14, 1.48, x, height - .17, 0);
    parts.box(top, width, .12, 1.74, x, height - .06, 0);
    parts.box(this.signal, width * .56, .026, .03, x, height - .17, .75);
    parts.mount(this.root);
    shadow(this.root, width * 1.19, 2.4, x, .01, 0);
  }

  private compute() {
    const { root, atlas, graphite, signal, steel } = this;
    this.bench(3.26, steel);
    const racks = new Parts();
    const vents = atlas.finish(2, 0), gpu = atlas.finish(0, 0), coolant = atlas.finish(1, 0);
    const screen = flat(0xffffff, atlas.tile(3, 0));
    for (const side of [-1, 1]) {
      const x = side * 2.18;
      racks.box(vents, .98, 2.64, 1.31, x, 1.36, -.21);
      for (const face of [-1, 1]) {
        for (let i = 0; i < 3; i++) {
          racks.box((i === 1) === (face === 1) ? coolant : gpu, .91, .82, .055, x, .52 + i * .84, -.21 + face * .68);
        }
        racks.box(graphite, .09, 2.7, 1.46, x + face * .48, 1.36, -.21);
        racks.box(signal, .018, 2.38, .018, x + face * .48, 1.4, .53);
      }
      racks.box(steel, 1.09, .09, 1.48, x, 2.72, -.21);
      cable(root, steel, .055, [[x, 2.76, -.4], [x, 2.97, -.4], [side * 1.5, 2.97, -.4], [side * 1.43, .9, -.4]]);
      const display = pivot(root, side * .77, 1.86, -.35);
      display.rotation.y = -side * .24;
      box(display, graphite, .11, .9, .12, 0, -.55, -.16);
      // Bend both the bezel and the active surface toward the operator.
      for (const bezel of [true, false]) {
        const geo = new THREE.PlaneGeometry(bezel ? 1.57 : 1.47, bezel ? 1.31 : 1.21, 24, 1);
        const v = geo.attributes.position;
        for (let i = 0; i < v.count; i++) v.setZ(i, v.getX(i) ** 2 * .17);
        geo.computeVertexNormals();
        const mat = bezel ? graphite : screen;
        mat.side = THREE.DoubleSide;
        mount(display, new THREE.Mesh(geo, mat), 0, 0, bezel ? -.02 : 0);
      }
    }
    racks.mount(root);
    this.lines.uprights(root, [-2.705, 2.705], .04, 2.67, .525);
    drum(root, graphite, .62, .09, 0, .93, .42);
    drum(root, signal, .52, .016, 0, .983, .42);
    drum(root, graphite, .47, .02, 0, .99, .42);
    const cart = pivot(root, 0, 1.2, .67);
    const wire = flat(0x52fffd);
    wire.wireframe = true;
    box(cart, wire, .58, .19, .31, 0, 0, 0);
    const pole = pivot(cart, 0, .095, 0);
    drum(pole, signal, .022, .84, 0, .42, 0);
    mount(pole, new THREE.Mesh(new THREE.IcosahedronGeometry(.18, 1), wire), 0, .84, 0);
    return (t: number) => {
      cart.position.x = .45 * Math.sin(t * 1.6);
      cart.position.y = 1.2 + .035 * Math.sin(t * 3.2);
      pole.rotation.z = .51 * Math.sin(t * 1.6 - .65);
    };
  }

  private dyno() {
    const { root, atlas, graphite, steel, amber } = this;
    const plate = atlas.finish(2, 1);
    this.bench(3.76, plate, -.76, .68);
    const cabinet = atlas.finish(1, 1);
    box(root, atlas.finish(2, 0), 1.27, 2.36, 1.38, 2, 1.2, -.18);
    box(root, cabinet, 1.24, 1.35, .06, 2, 1.66, .54);
    box(root, atlas.finish(3, 1), 1.24, .9, .06, 2, .51, .54);
    box(root, amber, 1.34, .09, 1.48, 2, 2.42, -.18);
    const copper = metal(0xd9753b, .69, .29);
    const jacket = metal(0xf56621, .12);
    for (let i = 0; i < 3; i++) {
      const y = .32 + i * .21;
      cable(root, i === 1 ? graphite : jacket, .074, [[1.97, y, .57], [1.88, y, .91],
        [.92, y + .12, .98], [.64, 1.37 + y * .6, .83], [.09, 1.37 + y * .6, .11]]);
    }
    const motor = pivot(root, -1.06, 1.72, 0);
    for (const side of [-1, 1]) {
      box(motor, graphite, .28, .48, .71, side * .56, -.8, -.29);
      box(motor, steel, .46, .075, .91, side * .56, -1, -.29);
    }
    drum(motor, graphite, .83, .68, 0, 0, -.51, true);
    drum(motor, steel, .96, .45, 0, 0, -.03, true);
    badge(motor, atlas.finish(0, 1), .95, 0, 0, .201);
    const rotor = pivot(motor, 0, 0, .24);
    const coil = new Parts();
    for (let i = 0; i < 20; i++) {
      const angle = i * Math.PI / 10;
      const winding = new THREE.Matrix4().makeRotationZ(angle);
      winding.scale(new THREE.Vector3(.159, .28, .135));
      winding.setPosition(-.66 * Math.sin(angle), .66 * Math.cos(angle), 0);
      coil.add(copper, winding);
    }
    coil.mount(rotor);
    drum(rotor, copper, .46, .2, 0, 0, .03, true);
    badge(rotor, plate, .43, 0, 0, .135);
    box(rotor, amber, .23, .055, .024, .31, 0, .15);
    drum(motor, steel, .16, .46, 0, 0, .53, true);
    box(motor, graphite, .54, 1.07, .15, 0, -.5, .72);
    drum(motor, steel, .25, .23, 0, 0, .72, true);
    drum(motor, graphite, .14, .24, 0, 0, .73, true);
    return (t: number) => { rotor.rotation.z = -t * 2.35; };
  }

  private arm() {
    const { root, atlas, graphite, steel, amber } = this;
    this.bench(5, atlas.finish(3, 3), 0, .72);
    const gears = atlas.finish(0, 2);
    const bearing = metal(0xd3dce3, .82, .26);
    const jointShell = metal(0x233141, .18, .78);
    const aluminum = metal(0xbac8d3, .66, .39);
    const grain = canvasMap(256, 256);
    const ctx = grain.image.getContext("2d")!;
    ctx.fillStyle = "#f8f9fa";
    ctx.fillRect(0, 0, 256, 256);
    for (let i = 0; i < 256; i++) {
      ctx.fillStyle = i % 3 ? "#ffffff56" : "#667b901a";
      ctx.fillRect(0, i, 256, 1);
    }
    aluminum.map = grain;
    shadow(root, 1.67, 1.58, -.93, .726, 0);
    drum(root, graphite, .62, .16, -.93, .8, 0);
    drum(root, amber, .51, .16, -.93, .96, 0);
    const swivel = pivot(root, -.93, 1.05, 0);
    drum(swivel, steel, .43, .33, 0, .15, 0);
    const joint = (parent: THREE.Group, x: number, y: number, radius: number) => {
      const hub = pivot(parent, x, y, 0);
      drum(hub, jointShell, radius, .54, 0, 0, 0, true);
      for (const side of [-1, 1]) {
        mount(hub, new THREE.Mesh(new THREE.TorusGeometry(radius * .78, radius * .075, 8, 36), bearing),
          0, 0, side * .276);
        badge(hub, gears, radius * .70, 0, 0, side * .274).rotation.y = side < 0 ? Math.PI : 0;
      }
      return hub;
    };
    const shoulder = joint(swivel, 0, .33, .36);
    box(shoulder, aluminum, .43, 1.4, .39, 0, .7, 0);
    box(shoulder, amber, .075, 1.18, .42, -.23, .7, 0);
    const elbow = joint(shoulder, 0, 1.4, .31);
    box(elbow, aluminum, 1.72, .32, .35, .86, 0, 0);
    box(elbow, jointShell, 1.25, .09, .38, .87, .17, 0);
    const wrist = joint(elbow, 1.72, 0, .22);
    drum(wrist, steel, .14, .37, 0, -.27, 0);
    box(wrist, graphite, .52, .14, .25, 0, -.48, 0);
    for (const s of [-1, 1]) {
      box(wrist, amber, .076, .32, .17, s * .21, -.69, 0);
      box(wrist, graphite, .13, .08, .18, s * .182, -.85, 0);
    }
    // Telescoping cylinder between fixed pins on the two moving links.
    const piston = pivot(shoulder, .1, .47, .31);
    drum(piston, atlas.finish(2, 2), .088, .57, 0, .285, 0);
    const rod = drum(piston, steel, .044, 1, 0, 0, 0);
    return (t: number) => {
      swivel.rotation.y = .36 * Math.sin(t * .63);
      shoulder.rotation.z = .42 + .17 * Math.sin(t * .84);
      elbow.rotation.z = -.22 - .17 * Math.cos(t * .84) - shoulder.rotation.z;
      wrist.rotation.z = -shoulder.rotation.z - elbow.rotation.z;
      const dx = .79 * Math.cos(elbow.rotation.z) - .1, dy = .93 + .79 * Math.sin(elbow.rotation.z);
      piston.rotation.z = -Math.atan2(dx, dy);
      rod.scale.y = Math.hypot(dx, dy) - .53;
      rod.position.y = .53 + rod.scale.y / 2;
    };
  }

  private quadruped() {
    const { root, atlas, graphite, enamel, steel, amber, signal } = this;
    const gantry = metal(0x64788b, .33, .66);
    const carbon = atlas.finish(1, 2), lens = atlas.finish(3, 2);
    const deck = new Parts();
    deck.box(graphite, 5.48, .26, 2.3, 0, .13, 0);
    deck.box(atlas.finish(1, 3), 5.44, .085, 2.26, 0, .3, 0);
    for (const s of [-1, 1]) {
      deck.box(amber, 5.4, .054, .07, 0, .33, s * 1.11);
      deck.box(gantry, .14, 2.49, .18, s * 2.52, 1.56, -.85);
      deck.box(graphite, .32, .38, .41, s * 2.52, .53, -.85);
      deck.box(graphite, .028, 1.82, .02, s * 2.52, 1.72, -.75);
    }
    deck.box(gantry, 5.24, .15, .22, 0, 2.87, -.85);
    deck.box(carbon, .24, .17, 1.47, 0, 2.86, -.17);
    deck.box(graphite, .45, .4, .46, 0, 2.63, .35);
    deck.box(lens, .38, .38, .04, 0, 2.63, .6);
    deck.box(signal, .36, .03, .4, 0, 2.42, .35);
    // The free end of the cantilever carries a suspended proof weight.
    deck.box(graphite, .16, 1.87, .21, -2.48, 1.26, .62);
    deck.box(carbon, 1.04, .17, .23, -2.03, 2.2, .62);
    deck.box(steel, .034, .58, .034, -1.62, 1.84, .62);
    deck.box(amber, .29, .29, .29, -1.62, 1.54, .62);
    for (let i = 0; i < 3; i++) {
      const h = .12 * (i + 1);
      deck.box(graphite, .32, h, 1.42, 1.77 + i * .33, .343 + h / 2, .13);
      deck.box(amber, .045, .018, 1.42, 1.64 + i * .33, .344 + h, .13);
    }
    deck.mount(root);
    shadow(root, 5.95, 3.05, 0, .008, 0);
    shadow(root, 3.24, 1.72, 0, .352, 0);
    const body = pivot(root, 0, 1.38, 0);
    box(body, carbon, 1.94, .43, .7, 0, 0, 0);
    const shell = metal(0xdce6ec, .17, .56);
    box(body, shell, 1.82, .16, .78, 0, .23, 0);
    box(body, amber, 1.22, .085, .735, 0, -.16, 0);
    box(body, graphite, .42, .47, .59, 1.05, .12, 0).rotation.z = -.21;
    box(body, lens, .39, .39, .06, 1.08, .14, .29);
    box(body, signal, .06, .065, .45, 1.272, .13, 0);
    const legs: { hip: THREE.Group; knee: THREE.Group; side: number }[] = [];
    const link = .61;
    const pawMap = canvasMap(96, 96);
    const ctx = pawMap.image.getContext("2d")!;
    const falloff = ctx.createRadialGradient(48, 48, 0, 48, 48, 48);
    falloff.addColorStop(0, "#020916f5");
    falloff.addColorStop(.4, "#041025cc");
    falloff.addColorStop(1, "#04102500");
    ctx.fillStyle = falloff;
    ctx.fillRect(0, 0, 96, 96);
    const contact = flat(0xffffff, pawMap);
    contact.transparent = true;
    contact.depthWrite = false;
    for (const side of [-1, 1]) for (const face of [-1, 1]) {
      const hip = pivot(body, side * .76, 0, face * .48);
      panel(root, contact, .42, .36, hip.position.x, .356, hip.position.z).rotation.x = -Math.PI / 2;
      drum(hip, steel, .205, .26, 0, 0, 0, true);
      drum(hip, graphite, .142, .28, 0, 0, 0, true);
      box(hip, enamel, .205, link, .17, 0, -link / 2, 0);
      const knee = pivot(hip, 0, -link, 0);
      drum(knee, amber, .13, .21, 0, 0, 0, true);
      box(knee, carbon, .12, link, .13, 0, -link / 2, 0);
      mount(knee, new THREE.Mesh(new THREE.SphereGeometry(.103, 16, 10), graphite), 0, -link, 0);
      legs.push({ hip, knee, side });
    }
    return (t: number) => {
      body.position.y = 1.4 + .042 * Math.sin(t * 2.4);
      // Equal-length links with opposite inclinations keep each paw planted.
      const angle = Math.acos((body.position.y - .446) / (2 * link));
      for (const { hip, knee, side } of legs) {
        hip.rotation.z = -side * angle;
        knee.rotation.z = side * 2 * angle;
      }
    };
  }
}

function skyline(map: THREE.CanvasTexture, dark: boolean) {
  const ctx = map.image.getContext("2d")!;
  const sky = ctx.createLinearGradient(0, 0, 0, 512);
  sky.addColorStop(0, dark ? "#254469" : "#9fc9ed");
  sky.addColorStop(.74, dark ? "#8bc7e0" : "#fff6dd");
  sky.addColorStop(1, dark ? "#658aaf" : "#d5ecf6");
  ctx.fillStyle = sky;
  ctx.fillRect(0, 0, 3072, 512);
  for (let layer = 0; layer < 3; layer++) {
    for (let x = 0; x < 3072;) {
      const w = 32 + Math.random() * 110;
      const top = 350 + layer * 51 - Math.random() ** 2 * 246;
      ctx.fillStyle = (dark ? ["#6997b6", "#527da1", "#3f658b"] : ["#c4d9e7", "#b5ccdf", "#a2bed4"])[layer];
      ctx.fillRect(x, top, w, 512);
      ctx.fillStyle = dark ? "#d5fcff80" : "#f6fdff88";
      ctx.fillRect(x, top, w, 2);
      for (let y = top + 10; y < 512; y += 12) {
        for (let i = x + 6; i < x + w - 6; i += 10) {
          if (Math.random() < .34) ctx.fillRect(i, y, 5, 3);
        }
      }
      x += w + 3;
    }
  }
  map.needsUpdate = true;
}

function telemetry(map: THREE.CanvasTexture, time: number, dark: boolean) {
  const ctx = map.image.getContext("2d")!;
  ctx.fillStyle = dark ? "#0d223a" : "#e3f0f6";
  ctx.fillRect(0, 0, 1280, 384);
  ctx.fillStyle = dark ? "#21445c" : "#bed5e4";
  for (let i = 0; i < 1280; i += 32) ctx.fillRect(i, 0, 1, 384);
  for (let i = 0; i < 384; i += 32) ctx.fillRect(0, i, 1280, 1);
  // Shoulder travel, drive torque and alternating diagonal gait contacts.
  const colors = dark ? ["#79cfff", "#edb46c", "#65dbcc"] : ["#2b6793", "#995618", "#147769"];
  ctx.lineWidth = 6;
  ctx.lineJoin = "round";
  for (let lane = 0; lane < 3; lane++) {
    const center = 64 + lane * 128;
    ctx.fillStyle = dark ? "#416076" : "#9fb6c5";
    ctx.fillRect(26, center, 1228, 2);
    ctx.strokeStyle = colors[lane];
    ctx.beginPath();
    for (let x = 26; x <= 1254; x += 2) {
      const phase = x * .016 + time * .84;
      const angle = Math.sin(phase);
      const torque = .63 * Math.cos(phase) + .26 * Math.sin(phase * 3) - .13 * Math.cos(phase * 6);
      const gait = .72 * Math.tanh(6 * Math.sin(phase * 2.4 / .84));
      const value = lane === 0 ? angle : lane === 1 ? torque : gait;
      ctx.lineTo(x, center - 44 * value);
    }
    ctx.globalAlpha = .75;
    ctx.stroke();
    ctx.globalAlpha = 1;
  }
  map.needsUpdate = true;
}

function makeTag(name: string) {
  const map = canvasMap(768, 112);
  const ctx = map.image.getContext("2d")!;
  const grad = ctx.createLinearGradient(0, 0, 768, 0);
  grad.addColorStop(0, "#07132300");
  grad.addColorStop(.17, "#071323bf");
  grad.addColorStop(.83, "#071323bf");
  grad.addColorStop(1, "#07132300");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 8, 768, 96);
  ctx.fillStyle = "#f8fafc";
  ctx.font = "600 59px " + font;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(name, 384, 58, 650);
  const tag = new THREE.Sprite(new THREE.SpriteMaterial({
    map, transparent: true, depthWrite: false, depthTest: true, toneMapped: false,
  }));
  tag.scale.set(2.65, .39, 1);
  tag.position.y = 2.19;
  tag.visible = false;
  return tag;
}

class Bay {
  readonly root = new THREE.Group();
  private readonly lines = new InteriorLinework();
  readonly machine: Workstation;
  readonly sign: InteriorHeader;
  readonly trim = flat(0xffffff);
  readonly center: Point;
  readonly footprint: THREE.Box2;
  readonly obstacle: THREE.Box2;
  readonly approach: Point;
  readonly housing: THREE.Box3;

  constructor(readonly spec: DataCenterBaySpec, atlas: FoundryAtlas) {
    this.center = cell(spec.gridX, spec.gridZ);
    const { x, y: z } = this.center;
    this.root.position.set(x, 0, z);
    this.root.userData.bay = spec.id;
    this.footprint = new THREE.Box2().setFromCenterAndSize(this.center, point(DECK_X * 2, DECK_Z * 2));
    this.approach = point(x, z + 2.2);
    const deck = new Parts();
    const steel = metal(0x9daebe), amber = flat(0xd89e49);
    deck.box(atlas.finish(1, 3), DECK_X * 2, .08, DECK_Z * 2, 0, .04, 0);
    for (const side of [-1, 1]) {
      deck.box(amber, 6.86, .015, .031, 0, .081, side * 2.93);
      deck.box(amber, .031, .015, 5.9, side * 3.38, .081, 0);
      deck.box(this.trim, 3.52, .019, .067, 0, .086, side * 2.92);
      deck.box(steel, 6.24, .008, .025, 0, .083, side * 2.68);
    }
    deck.mount(this.root);
    this.lines.deck(this.root, DECK_X, DECK_Z);
    this.machine = new Workstation(atlas, spec.id, this.lines);
    this.machine.animate(0);
    mount(this.root, this.machine.root, 0, .08, MACHINE_Z);
    const depth = spec.id === "bay-r4-locomotion" ? 2.32 : 2;
    const width = spec.id === "bay-r3-joints" ? 5 : 5.52;
    this.housing = new THREE.Box3().setFromCenterAndSize(
      new THREE.Vector3(x, 1.6, z + MACHINE_Z), new THREE.Vector3(width, 3.2, depth));
    this.obstacle = new THREE.Box2().setFromCenterAndSize(point(x, z + MACHINE_Z),
      point(width + .84, depth + .84));

    // Flank the aisle display and leave a gap above each machine in the opening view.
    const rear = z < DEPTH / 2;
    const scale = rear ? 1.92 : 1.08;
    this.sign = new InteriorHeader(SIGN_WIDTH * scale, SIGN_HEIGHT * scale, this.trim);
    const offset = Math.sign(x - AISLE_X) * (rear ? 4.35 : 2.6);
    mount(this.root, this.sign, offset, SIGN_Y + (rear ? .44 : 0), rear ? -6.6 : -4.4);
  }

  refresh(dark: boolean) {
    this.lines.applyTheme(dark);
    const { status, code, title } = this.spec;
    const led = { lit: "#17cdfa", cleared: "#13d995", alert: "#ff6531", dim: "#8696a8" }[status];
    this.trim.color.set(led);
    this.sign.paint(code, title, dark, this.center.y < DEPTH / 2 ? 1.22 : 1);
  }
}

// Test the whole segment, including the distance travelled between slow frames.
function crosses(a: Point, b: Point, rect: THREE.Box2) {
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
function route(start: Point, end: Point, walls: THREE.Box2[]): Point[] {
  const clear = (a: Point, b: Point) => !walls.some(wall => crosses(a, b, wall));
  if (clear(start, end)) return [end];
  const nodes = [start, end];
  for (const wall of walls) {
    const { min, max } = wall.clone().expandByScalar(.16);
    for (const x of [min.x, max.x]) for (const z of [min.y, max.y]) {
      const p = point(x, z);
      if (bounds.containsPoint(p) && !walls.some(rect => rect.containsPoint(p))) nodes.push(p);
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

class Walker {
  readonly root = new THREE.Group();
  readonly tag?: THREE.Sprite;
  handle?: Handle;
  path: Point[] = [];
  phase = 0;
  facing = 0;
  destination?: string;
  arrived?: string;
  tagUntil = 0;

  constructor(readonly pos: Point, name?: string, readonly spec?: DataCenterNpcSpec) {
    if (name) {
      this.tag = makeTag(name);
      this.root.add(this.tag);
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

export class RoboticsFoundryScene {
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(58, 1, .08, 110);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly ambient = new THREE.AmbientLight(0xffffff, 1.15);
  private readonly hemi = new THREE.HemisphereLight(0xdbeafe, 0x334155, .95);
  private readonly key = new THREE.DirectionalLight(0xf4faff, 1.4);
  private readonly lights: THREE.PointLight[] = [];
  private readonly back = new THREE.Group();
  private readonly sides = [new THREE.Group(), new THREE.Group()];
  private readonly ceiling = new THREE.Group();
  private readonly south = new THREE.Group();
  private readonly lines = new InteriorLinework();
  private readonly exit = new SouthExit(AISLE_X);
  private readonly architectural = metal(0x64778c, .35);
  private readonly leds = flat(0xe5f8ff);
  private readonly diffuser = flat(0xe5f8ff);
  private readonly floor = metal(0x8ea5bf, .28, .53);
  private readonly sky = canvasMap(3072, 512);
  private readonly display = canvasMap(1280, 384);
  private readonly atlas = new FoundryAtlas();
  private readonly bays = new Map<string, Bay>();
  private readonly residents = new Map<string, Walker>();
  private readonly player = new Walker(cell(8, 14.4));
  private readonly echo = new Walker(cell(7.45, 14.68), "共學夥伴 · Echo");
  private castApi?: Cast;
  private outfitId = "academy-cadet";
  private accentHex = "";
  private activeBayId: string | null = null;
  private nearbyTargetKey: string | null = null;
  private dark = true;
  private yaw = 0;
  private distance = 11.3;
  private pitch = .48;
  private inputEnabled = true;
  private overlaysOpen = false;
  private paused = false;
  private disposed = false;
  private readonly keys = new Set<string>();
  private readonly events = new AbortController();
  private readonly resize: ResizeObserver;
  private readonly raycaster = new THREE.Raycaster();
  private hover?: string;
  private raf = 0;
  private lastTime = performance.now();
  private lastTelemetry = 0;

  constructor(host: HTMLElement, private callbacks: DataCenterCallbacks) {
    const renderer = this.renderer;
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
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
    this.updateCamera();
    this.player.facing = this.echo.facing = Math.PI;
    this.player.root.rotation.y = this.echo.root.rotation.y = Math.PI;
    this.scene.add(this.player.root, this.echo.root);
    this.bindEvents();
    const fit = () => {
      const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
      this.camera.aspect = w / h;
      this.updateCamera();
      this.camera.updateProjectionMatrix();
      renderer.setSize(w, h, false);
    };
    this.resize = new ResizeObserver(fit);
    this.resize.observe(host);
    fit();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then(cast => {
      if (this.disposed) return;
      this.castApi = cast;
      this.applyOutfitAccent(this.outfitId, this.accentHex);
      this.echo.dress(cast, {}, true);
      this.residents.forEach(actor => this.dressResident(actor));
    }).catch(error => console.warn("Robotics foundry character load failed", error));
  }

  private buildHall() {
    this.key.position.set(32, 25, 31);
    this.key.target.position.set(20, 0, 16);
    this.scene.add(this.ambient, this.hemi, this.key, this.key.target, this.back, ...this.sides, this.ceiling);
    const floor = this.atlas.tile(0, 3);
    floor.wrapS = floor.wrapT = THREE.RepeatWrapping;
    floor.repeat.set(FLOOR_SIZE / CELL, FLOOR_SIZE / CELL);
    this.floor.map = floor;
    panel(this.scene, this.floor, FLOOR_SIZE, FLOOR_SIZE, 20, 0, 16).rotation.x = -Math.PI / 2;

    const rim = metal(0xb5c6d6);
    const seam = metal(0x42566b);
    const glazing = new Parts();
    panel(this.back, flat(0xffffff, this.sky), 40, 6, 20, 4, 0);
    glazing.box(this.architectural, 40, 1, .14, 20, .5, 0);
    glazing.box(this.architectural, 40, .5, .14, 20, 7.25, 0);
    for (let x = 0; x <= 40; x += 4) glazing.box(rim, .085, 6, .12, x, 4, .06);
    for (const y of [1, 7]) glazing.box(this.leds, 40, .045, .06, 20, y, .12);
    const monitorWidth = 12 * .84, monitorHeight = 3.6 * .84;
    glazing.box(seam, monitorWidth + .25, monitorHeight + .27, .22, AISLE_X, 4, .28);
    glazing.box(rim, monitorWidth + .1, monitorHeight + .12, .1, AISLE_X, 4, .43);
    panel(this.back, flat(0xffffff, this.display), monitorWidth, monitorHeight, AISLE_X, 4, .49);
    glazing.mount(this.back);
    this.lines.sideWalls(this.sides, this.architectural, true);
    const south = this.south;
    south.position.set(WIDTH, 0, DEPTH);
    this.scene.add(south);
    south.rotation.y = Math.PI;
    const facade = new Parts();
    const portalLocalX = WIDTH - this.exit.centerX;
    panel(south, flat(0xffffff, this.sky), WIDTH, 5.8, 20, 4.1, 0);
    facade.box(this.architectural, Math.max(1, portalLocalX - 2.6), 1.2, .12, (portalLocalX - 2.6) / 2, .6, 0);
    const rightSpan = Math.max(1, WIDTH - (portalLocalX + 2.6));
    facade.box(this.architectural, rightSpan, 1.2, .12, portalLocalX + 2.6 + rightSpan / 2, .6, 0);
    facade.box(this.architectural, WIDTH, .5, .12, 20, 7.25, 0);
    for (let x = 0; x <= WIDTH; x += 4) {
      if (Math.abs(x - portalLocalX) < 2.2) continue;
      facade.box(rim, .11, 5.8, .16, x, 4.1, .05);
    }
    facade.box(this.leds, Math.max(1, portalLocalX - 2.7), .05, .08, (portalLocalX - 2.7) / 2, 1.2, .12);
    facade.box(this.leds, Math.max(1, rightSpan - .1), .05, .08, portalLocalX + 2.65 + rightSpan / 2, 1.2, .12);
    facade.mount(south);
    this.lines.exitPortal(south, portalLocalX);

    const overhead = new Parts();
    const module = this.atlas.tile(2, 3);
    module.wrapT = THREE.RepeatWrapping;
    module.repeat.y = DEPTH / CELL;
    const housing = metal(0x63788d, .34, .58);
    housing.map = module;
    panel(this.ceiling, this.architectural, WIDTH, DEPTH, 20, CEILING, 16).rotation.x = Math.PI / 2;
    for (let z = 0; z <= 32; z += 4) overhead.box(seam, 40, .085, .11, 20, 7.45, z);
    for (const x of [4, 10, 16, 22, 28, 34]) {
      const light = new THREE.PointLight(0xe7f6ff, 28, 22, 2);
      light.position.set(x, 7.1, 16);
      this.scene.add(light);
      this.lights.push(light);
      for (const offset of [-.42, .42]) {
        const center = x + offset;
        overhead.box(housing, .72, .094, DEPTH, center, 7.36, 16);
        for (const side of [-1, 1]) {
          overhead.box(seam, .054, .065, DEPTH, center + side * .188, 7.29, 16);
        }
        for (let z = 2; z < DEPTH; z += 4) overhead.box(this.diffuser, .32, .028, 3.78, center, 7.302, z);
      }
    }
    overhead.mount(this.ceiling);
    this.lines.hall(this.back, this.sides, this.ceiling, south, portalLocalX);
    this.lines.threshold(this.scene, this.exit.centerX);
  }

  public applyTheme(dark: boolean): void {
    this.dark = dark;
    this.lines.applyTheme(dark);
    this.scene.background = new THREE.Color(dark ? 0x7492ab : 0xcfe4f3);
    this.ambient.intensity = dark ? 1.15 : 1.38;
    this.hemi.color.setHex(dark ? 0xdbeafe : 0xfff8ea);
    this.hemi.groundColor.setHex(dark ? 0x334155 : 0x8596ab);
    this.hemi.intensity = dark ? .95 : 1.08;
    this.key.color.setHex(dark ? 0xf4faff : 0xfff1d9);
    this.key.intensity = dark ? 1.45 : 1.7;
    this.lights.forEach(light => light.color.setHex(dark ? 0xe7f6ff : 0xfff6e8));
    this.leds.color.setHex(dark ? 0xe5f8ff : 0xfffdf5);
    this.diffuser.color.copy(this.leds.color).multiplyScalar(.57);
    this.floor.color.setHex(dark ? 0x3a4a5e : 0xdce4ee);
    this.architectural.color.setHex(dark ? 0x8da7c0 : 0xdce5ed);
    skyline(this.sky, dark);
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

  public applyOutfitAccent(outfitId: string, accentHex = ""): void {
    this.outfitId = outfitId;
    this.accentHex = accentHex;
    if (!this.castApi) return;
    const look = outfits[outfitId] ?? outfits["academy-cadet"];
    this.player.dress(this.castApi, /^#[0-9a-f]{6}$/i.test(accentHex) ? { ...look, accent: accentHex } : look);
  }

  private clearFacility() {
    this.bays.forEach(bay => release(bay.root));
    this.residents.forEach(actor => actor.dispose());
    this.bays.clear();
    this.residents.clear();
    this.player.path = [];
    this.echo.path = [];
    this.hover = undefined;
  }

  public loadFacility(bays: DataCenterBaySpec[], npcs: DataCenterNpcSpec[]): void {
    this.clearFacility();
    this.exit.reset();
    for (const spec of bays) {
      const bay = new Bay({ ...spec }, this.atlas);
      bay.refresh(this.dark);
      this.bays.set(spec.id, bay);
      this.scene.add(bay.root);
    }
    this.player.pos.copy(this.safePoint(this.player.pos));
    this.echo.pos.copy(this.shoulder());
    this.echo.tagUntil = performance.now() + 2400;
    for (const spec of npcs) {
      const home = this.safePoint(cell(spec.homeGridX, spec.homeGridZ));
      const actor = new Walker(home, spec.name, { ...spec });
      this.residents.set(spec.id, actor);
      this.dressResident(actor);
      this.scene.add(actor.root);
    }
    this.placeJuniors();
    this.updateActiveBay();
    this.updateActors(0, performance.now());
    this.updateCamera();
  }

  public updateBayStatus(bayId: string, status: DataCenterBaySpec["status"]): void {
    const bay = this.bays.get(bayId);
    if (!bay || bay.spec.status === status) return;
    bay.spec.status = status;
    bay.refresh(this.dark);
    this.placeJuniors();
  }

  private placeJuniors() {
    const alert = [...this.bays.values()].find(bay => bay.spec.status === "alert");
    for (const actor of this.residents.values()) {
      const spec = actor.spec!;
      if (spec.role !== "junior" || !alert) continue;
      const home = cell(spec.homeGridX, spec.homeGridZ);
      spec.bayId = alert.spec.id;
      const station = alert.footprint.distanceToPoint(home) < .8
        ? home : alert.center.clone().add(point(2.8, 2.8));
      actor.pos.copy(this.safePoint(station));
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
    if (!waypoints.length && aisles) return this.path(start, end, false);
    // Round the turns only where every chord still clears the padded deck.
    const path: Point[] = [];
    for (let i = 0; i < waypoints.length; i++) {
      const corner = waypoints[i], next = waypoints[i + 1];
      if (!next) {
        path.push(corner);
        break;
      }
      const toward = (p: Point) => corner.clone().lerp(p, Math.min(.4, .78 / corner.distanceTo(p)));
      const curve = new THREE.QuadraticBezierCurve(toward(waypoints[i - 1] ?? start), corner, toward(next));
      const arc = curve.getPoints(6);
      if (arc.some((p, j) => j && walls.some(w => crosses(arc[j - 1], p, w)))) path.push(corner);
      else path.push(...arc);
    }
    return path;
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
    const anchor = this.activeBayId === bay.spec.id ? this.player.pos : bay.approach;
    const others = [this.echo.pos, this.player.pos];
    for (const actor of this.residents.values()) {
      if (actor !== master) others.push(actor.path.at(-1) ?? actor.pos);
    }
    // Prefer the player's right, away from Echo. Keep both people on the
    // same side of the workbench even if the caller is standing against it.
    for (const offset of [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6]) {
      const angle = this.yaw + offset * Math.PI / 6;
      const p = anchor.clone().add(point(1.6 * Math.cos(angle), -1.6 * Math.sin(angle)));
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
    const path = this.path(master.pos, this.meetingPoint(bay, master));
    if (!path.length) return false;
    master.path = path;
    master.destination = bayId;
    master.arrived = undefined;
    master.tagUntil = 0;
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
    const step = (held("ShiftLeft") || held("ShiftRight") ? 14 : 9.8) * dt;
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
    const previousZ = player.pos.y;
    const moving = this.inputEnabled && this.movePlayer(dt);
    if (this.exit.crossed(previousZ, player.pos, moving, now)) this.callbacks.onExitToStreet?.();
    this.lines.updateThreshold(player.pos);
    player.pose(dt, moving, this.height(player.pos));
    this.updateActiveBay();
    const shoulder = this.shoulder();
    const gap = echo.pos.distanceTo(shoulder);
    if (gap > .035 && (!echo.path.length || echo.path.at(-1)!.distanceTo(shoulder) > .16)) {
      echo.path = this.path(echo.pos, shoulder, false);
    }
    const following = echo.advance(Math.min(18 * dt, gap * (1 - Math.exp(-10 * dt)))) > .005;
    if (!following || gap < 1.55) echo.facing = player.facing;
    echo.pose(dt, following, this.height(echo.pos));
    for (const actor of this.residents.values()) {
      const spec = actor.spec!;
      const destination = actor.destination;
      const bay = destination && this.bays.get(destination);
      if (bay && this.activeBayId === destination && actor.path.length) {
        const gap = player.pos.distanceTo(actor.path.at(-1)!);
        if (Math.abs(gap - 1.6) > .45) actor.path = this.path(actor.pos, this.meetingPoint(bay, actor));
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
        actor.tagUntil = now + 4500;
        actor.tag!.visible = !this.overlaysOpen;
        this.callbacks.onMasterArrived?.(destination, spec.id);
      }
    }
    this.updateTags(now);
    this.updateNearbyTarget();
  }

  private updateNearbyTarget() {
    let best: NearbyInteractTarget | null = null;
    let bestDist = 4.6;
    for (const actor of this.residents.values()) {
      const spec = actor.spec!;
      const d = actor.pos.distanceTo(this.player.pos);
      if (d < bestDist) {
        bestDist = d;
        best = { kind: "npc", id: spec.id, label: spec.name, bayId: spec.bayId };
      }
    }
    if (!best) {
      let bestBayDist = 5.4;
      for (const bay of this.bays.values()) {
        const d = bay.center.distanceTo(this.player.pos);
        if (d < bestBayDist) {
          bestBayDist = d;
          best = { kind: "bay", id: bay.spec.id, label: `${bay.spec.code} · ${bay.spec.title}`, bayId: bay.spec.id };
        }
      }
    }
    const key = best ? `${best.kind}:${best.id}` : null;
    if (key === this.nearbyTargetKey) return;
    this.nearbyTargetKey = key;
    this.callbacks.onNearbyTargetChange?.(best);
  }

  private updateTags(now: number) {
    this.echo.tag!.visible = !this.overlaysOpen && (this.hover === "echo" ||
      (this.echo.pos.distanceTo(this.player.pos) < 2 && now < this.echo.tagUntil));
    for (const actor of this.residents.values()) {
      actor.tag!.visible = !this.overlaysOpen && (actor.spec!.id === this.hover ||
        actor.pos.distanceTo(this.player.pos) < 3.7 || now < actor.tagUntil);
    }
  }

  private updateCamera(dt = 0) {
    const { x, y: z } = this.player.pos;
    const camera = this.camera;
    const dx = Math.sin(this.yaw), dz = Math.cos(this.yaw);
    const horizontal = Math.cos(this.pitch) * this.distance;
    // Allow the opening orbit to clear the south glazing above the apron.
    const gx = clamp(x + dx * horizontal, .48, WIDTH - .48);
    const gz = clamp(z + dz * horizontal, .82, DEPTH + 5);
    const wallLift = 3.1 * (1 - smoothstep(Math.hypot(gx - x, gz - z), 0, 4));
    const goal = new THREE.Vector3(gx,
      Math.min(CEILING - .52, 1.65 + Math.sin(this.pitch) * this.distance + wallLift), gz);
    camera.position.lerp(goal, dt ? 1 - Math.exp(-18 * dt) : 1);
    this.south.visible = camera.position.z < DEPTH - .2;
    // Continue zooming optically when the rear wall and ceiling limit travel.
    const baseFov = Math.max(58, THREE.MathUtils.radToDeg(2 * Math.atan(.88 / camera.aspect)));
    const fov = baseFov + Math.max(0, this.distance - 11.3) * 1.6;
    if (Math.abs(fov - camera.fov) > .01) {
      camera.fov = THREE.MathUtils.lerp(camera.fov, fov, dt ? 1 - Math.exp(-18 * dt) : 1);
      camera.updateProjectionMatrix();
    }
    const reach = Math.hypot(camera.position.x - x, camera.position.z - z);
    // Tilt toward the player even when both the ceiling and wall limit travel.
    const lead = Math.min(3.6, reach * .55) * (1 - smoothstep(this.pitch, .48, 1.18));
    camera.lookAt(x - dx * lead, 1.65, z - dz * lead);
    camera.updateMatrixWorld();

    // Cut away just the machinery that occludes the player, keeping the
    // marked floor and interaction area in place even from a low orbit.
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
      bay.machine.root.visible = !blocks(bay.housing);
      const signCenter = bay.root.position.clone().add(bay.sign.position);
      const facing = Math.atan2(camera.position.x - signCenter.x, camera.position.z - signCenter.z);
      // Ease the front row toward the wall axis while keeping side and reverse views readable.
      const front = bay.center.y >= DEPTH / 2;
      const angle = front ? facing - .2 * Math.sin(2 * facing) : facing;
      const elevation = Math.atan2(camera.position.y - signCenter.y,
        Math.hypot(camera.position.x - signCenter.x, camera.position.z - signCenter.z));
      bay.sign.rotation.set(-clamp(elevation, -.18, front ? .12 : .24), angle, 0, "YXZ");
      const { frameWidth, frameHeight } = bay.sign;
      const depth = .14 + frameHeight * Math.abs(Math.sin(bay.sign.rotation.x));
      const signBox = new THREE.Box3().setFromCenterAndSize(signCenter,
        new THREE.Vector3(frameWidth * Math.abs(Math.cos(angle)) + depth, frameHeight + .04,
          frameWidth * Math.abs(Math.sin(angle)) + depth));
      bay.sign.visible = !this.overlaysOpen && !blocks(signBox);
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
      this.callbacks.onClickNpc(hit.actor, npc.arrived ?? npc.spec?.bayId);
    } else if (hit.bay) this.callbacks.onSelectBay(hit.bay);
    else if (hit.floor) {
      this.player.path = this.path(this.player.pos, hit.floor);
      this.callbacks.onSelectBay(null);
    }
  }

  private drag?: { pointerId: number; x: number; y: number; moved: boolean };

  private cancelInput() {
    this.keys.clear();
    this.hover = undefined;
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
        this.hover = undefined;
        canvas.style.cursor = "grabbing";
      } else {
        const hit = this.pick(e);
        this.hover = hit.actor;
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
    canvas.addEventListener("pointerleave", () => { this.hover = undefined; }, options);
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
    this.updateTags(performance.now());
    this.updateCamera();
    this.renderer.render(this.scene, this.camera);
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
    this.renderer.render(this.scene, this.camera);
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
    this.bays.forEach(bay => bay.machine.animate(now / 1000));
    this.updateCamera(dt);
    this.renderer.render(this.scene, this.camera);
  };

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.events.abort();
    this.resize.disconnect();
    this.atlas.dispose();
    this.clearFacility();
    this.player.dispose();
    this.echo.dispose();
    release(this.scene);
    this.environment.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
