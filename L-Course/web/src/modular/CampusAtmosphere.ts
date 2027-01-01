import * as THREE from "three";
import { skyOf, activeLook } from "./look";
import { skin } from "./skins";

export type SceneObjectiveTarget = {
  kind: "npc" | "bay" | "portal" | "facility-entrance" | "professor" | "station";
  id: string;
  bayId?: string;
};
export interface SceneProximityTarget extends SceneObjectiveTarget {
  label: string;
  subtitle?: string;
  actionLabel: string;
  isObjective?: boolean;
}

type Point = THREE.Vector2;
type Variant = "datacenter" | "foundry" | "salon";
const { smoothstep, clamp } = THREE.MathUtils;
const ice = 0x8debff;
const tau = 2 * Math.PI;
const breathe = (seconds: number) => 1 + .1 * Math.sin(tau * seconds / 3.2);

export function objectiveLight() {
  return new THREE.MeshBasicMaterial({
    color: ice, transparent: true, depthWrite: false, toneMapped: false, visible: false,
  });
}

function alloy(color: number, metalness = .54, roughness = .46) {
  return new THREE.MeshStandardMaterial({ color, metalness, roughness });
}

// A draw call per finish, even for the narrowest mullions and ventilation slots.
export class Assembly {
  private batches = new Map<THREE.Material, THREE.Matrix4[]>();
  box(mat: THREE.Material, w: number, h: number, d: number, x: number, y: number, z: number, tilt = 0) {
    const matrix = tilt
      ? new THREE.Matrix4().makeRotationZ(tilt).scale(new THREE.Vector3(w, h, d))
      : new THREE.Matrix4().makeScale(w, h, d);
    this.add(mat, matrix.setPosition(x, y, z));
  }
  add(mat: THREE.Material, matrix: THREE.Matrix4) {
    let batch = this.batches.get(mat);
    if (!batch) this.batches.set(mat, batch = []);
    batch.push(matrix);
  }
  mount(parent: THREE.Object3D) {
    const unit = new THREE.BoxGeometry();
    this.batches.forEach((batch, mat) => {
      const mesh = new THREE.InstancedMesh(unit, mat, batch.length);
      batch.forEach((matrix, i) => mesh.setMatrixAt(i, matrix));
      parent.add(mesh);
    });
  }
}

// Detach cast handles first. The foundry atlas owns the shared tile textures.
export function release(group: THREE.Object3D) {
  const resources = new Set<{ dispose(): void }>();
  group.traverse(obj => {
    if (obj instanceof THREE.InstancedMesh) resources.add(obj);
    if (!(obj instanceof THREE.Mesh || obj instanceof THREE.LineSegments)) return;
    resources.add(obj.geometry);
    for (const mat of Array.isArray(obj.material) ? obj.material : [obj.material]) {
      resources.add(mat);
      if (mat.map && !mat.map.userData.sharedAtlas) resources.add(mat.map);
    }
  });
  resources.forEach(item => item.dispose());
  group.removeFromParent();
  group.clear();
}

function mulberry32(seed: number) {
  return () => {
    let t = seed += 0x6d2b79f5;
    t = Math.imul(t ^ t >>> 15, t | 1);
    t ^= t + Math.imul(t ^ t >>> 7, t | 61);
    return ((t ^ t >>> 14) >>> 0) / 4294967296;
  };
}

export function createCampusHorizon(options: { originOffset?: [number, number]; radiusScale?: number; campus?: boolean } = {}) {
  const group = new THREE.Group();
  const [x, z] = options.originOffset ?? [0, 0];
  group.position.set(x, 0, z);
  const random = mulberry32(20261222);
  const city = new THREE.Group();
  city.scale.setScalar(options.radiusScale ?? 1);
  group.add(city);
  const skyRadius = options.campus ? 400 : 190;
  const heaven = new THREE.ShaderMaterial({
    side: THREE.BackSide, depthWrite: false,
    uniforms: { map: { value: null as THREE.Texture | null }, ready: { value: 0 }, haze: { value: new THREE.Color() }, level: { value: 1 } },
    vertexShader: `varying vec2 vUv; varying float vY; void main() { vUv = uv; vY = position.y / ${skyRadius.toFixed(1)}; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }`,
    fragmentShader: `uniform sampler2D map; uniform vec3 haze; uniform float ready; uniform float level; varying vec2 vUv; varying float vY;
void main() {
  vec3 c = mix(haze, texture2D(map, vUv).rgb * level, ready * smoothstep(-.01, .16, vY));
  gl_FragColor = vec4(c, 1.);
  #include <tonemapping_fragment>
  #include <colorspace_fragment>
}`,
  });
  const sky = new THREE.Mesh(new THREE.SphereGeometry(skyRadius, 40, 32), heaven);
  sky.renderOrder = -100;
  group.add(sky);
  let skyUrl = "";

  const finishes = [0, 1, 2, 3, 4].map(() => new THREE.MeshBasicMaterial());
  const [near, middle, far, coping, horizonBelt] = finishes;
  if (options.campus) {
    // Campus skyline: clean vertical futurist towers (drums, stepped octagonal towers, slender setback
    // spires, stepped slabs) emerging from a continuous low parkland/city horizon belt — zero warped cones.
    const unit = new THREE.BoxGeometry(1, 1, 1).translate(0, .5, 0);
    const drum = new THREE.CylinderGeometry(1, 1, 1, 28).translate(0, .5, 0);
    const prism = new THREE.CylinderGeometry(1, 1, 1, 8).translate(0, .5, 0);
    const halo = new THREE.TorusGeometry(1, .035, 6, 40).rotateX(Math.PI / 2);
    const lists = new Map<string, { geo: THREE.BufferGeometry; mat: THREE.Material; m: THREE.Matrix4[] }>();
    const put = (key: string, geo: THREE.BufferGeometry, mat: THREE.Material, m: THREE.Matrix4) => {
      let l = lists.get(key);
      if (!l) lists.set(key, l = { geo, mat, m: [] });
      l.m.push(m);
    };
    const tm = (x: number, y: number, z: number, sx: number, sy: number, sz: number, yaw = 0) =>
      new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(0, 1, 0), yaw), new THREE.Vector3(sx, sy, sz));
    const scale = options.radiusScale ?? 1;
    // Continuous low horizon parkland/podium belt so distant skyscrapers sit grounded in a cityscape.
    for (let i = 0; i < 64; i++) {
      const a = (i + .25 * random()) * tau / 64;
      const r = (52 + random() * 8) * scale;
      const bw = 20 + random() * 14, bd = 12 + random() * 8, bh = 3.2 + random() * 5.2;
      put("belt", unit, horizonBelt, tm(Math.cos(a) * r, -1.2, Math.sin(a) * r, bw, bh, bd, a));
    }
    for (const layer of [0, 1, 2]) {
      const body = [near, middle, far][layer];
      const count = [22, 34, 46][layer];
      for (let i = 0; i < count; i++) {
        const angle = (i + .4 * random()) * tau / count;
        const r = ([58, 88, 118][layer] + random() * 10) * scale;
        const cx = Math.cos(angle) * r, cz = Math.sin(angle) * r;
        const h = (16 + random() ** 1.4 * [30, 55, 80][layer]);
        const kind = Math.floor(random() * 4);
        const w = 7 + random() * 7;
        if (kind === 0) {
          put(`drum${layer}`, drum, body, tm(cx, -1.5, cz, w * .6, h, w * .6));
          put(`drum${layer}`, drum, body, tm(cx, -1.5, cz, w * .82, h * .24, w * .82));
          put("halo", halo, coping, tm(cx, h - 1.5, cz, w * .66, 1, w * .66));
          put("halo", halo, coping, tm(cx, h * .62, cz, w * .64, 1, w * .64));
        } else if (kind === 1) {
          // Stepped octagonal tower (pure vertical faces -> zero diagonal UV warping)
          put(`prism${layer}`, prism, body, tm(cx, -1.5, cz, w * .66, h * .68, w * .66, angle));
          put(`prism${layer}`, prism, body, tm(cx, -1.5, cz, w * .46, h * 1.12, w * .46, angle));
          put("halo", halo, coping, tm(cx, h * 1.12 - 1.9, cz, w * .50, 1, w * .50));
          put("halo", halo, coping, tm(cx, h * .68 - 1.5, cz, w * .70, 1, w * .70));
        } else if (kind === 2) {
          // Slender setback cylindrical spire with grounded podium
          put(`drum${layer}`, drum, body, tm(cx, -1.5, cz, w * .76, h * .30, w * .76));
          put(`drum${layer}`, drum, body, tm(cx, -1.5, cz, w * .42, h * .92, w * .42));
          put(`drum${layer}`, drum, body, tm(cx, -1.5, cz, w * .22, h * 1.28, w * .22));
          put("halo", halo, coping, tm(cx, h * .30 - 1.5, cz, w * .80, 1, w * .80));
          put("halo", halo, coping, tm(cx, h * .92 - 1.5, cz, w * .46, 1, w * .46));
        } else {
          // stepped slab pair
          put(`slab${layer}`, unit, body, tm(cx, -1.5, cz, w, h, w * .55, angle));
          put(`slab${layer}`, unit, body, tm(cx, -1.5, cz, w * .62, h * 1.32, w * .38, angle));
          put("cap", unit, coping, tm(cx, h * 1.32 - 1.5, cz, w * .64, .5, w * .4, angle));
        }
      }
    }
    lists.forEach(({ geo, mat, m }) => {
      const mesh = new THREE.InstancedMesh(geo, mat, m.length);
      m.forEach((x, i) => mesh.setMatrixAt(i, x));
      group.add(mesh);
    });
  }
  for (const layer of options.campus ? [] : [0, 1, 2]) {
    const batch = new Assembly();
    const count = [18, 35, 50][layer];
    for (let i = 0; i < count; i++) {
      const angle = (i + .38 * random()) * tau / count;
      const r = [55, 86, 117][layer] + random() * 10;
      const cx = Math.cos(angle) * r, cz = Math.sin(angle) * r;
      const w = 6 + random() * 6, d = 5 + random() * 5;
      const h = 4 + random() ** 1.6 * [9, 22, 32][layer];
      const body = [near, middle, far][layer];
      batch.box(body, w, h + 2, d, cx, h / 2 - 1, cz);
      batch.box(coping, w + .35, .24, d + .35, cx, h, cz);
      batch.box(body, w * .46, 1.15, d * .5, cx, h + .57, cz);
    }
    batch.mount(city);
  }

  const wire = new THREE.LineBasicMaterial({ transparent: true, opacity: .55, depthWrite: false });
  const segments: number[] = [];
  for (const side of [-1, 1]) {
    // Ruled hyperboloid and a ribbed observatory, both deliberately open to the sky.
    for (const dome of [false, true]) {
      const sample = (a: number, t: number, twist = 1) => {
        const cap = Math.max(0, (t - .8) * 2.5 * Math.PI);
        const radius = dome ? 9 * Math.cos(cap) : Math.hypot(3.8, (t - .58) * 14);
        const angle = dome ? a : a + twist * Math.atan((t - .58) * 14 / 3.8);
        return [(dome ? 57 : -40) * side + radius * Math.cos(angle),
          dome ? Math.min(.8, t) * 49 + Math.sin(cap) * 9 : 60 * t,
          side * 139 + radius * Math.sin(angle)];
      };
      for (let i = 0; i < 24; i++) for (let j = 0; j < 32; j++) {
        const a = i * tau / 24, t = j / 32;
        segments.push(...sample(a, t), ...sample(a, t + 1 / 32));
        if (!dome && j === 0) segments.push(...sample(a, 0, -1), ...sample(a, 1, -1));
        if (j % 3 === 0 || j === 31) segments.push(...sample(a, t), ...sample(a + tau / 24, t));
      }
    }
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.Float32BufferAttribute(segments, 3));
  city.add(new THREE.LineSegments(geometry, wire));
  const scale = options.radiusScale ?? 1;
  const fog = new THREE.Fog(0, 35 * scale, 205 * scale);
  group.addEventListener("added", () => {
    if (group.parent instanceof THREE.Scene) group.parent.fog = fog;
  });
  function applyTheme(dark: boolean) {
    const { url, haze } = skyOf(dark);
    const mist = activeLook().weather === "mist" || activeLook().weather === "snow";
    // Campus street: porcelain/mint daylight haze; deep violet cyberpunk night haze.
    fog.color.setHex(options.campus ? (dark ? 0x1b1640 : 0xc7e3f3) : haze);
    fog.near = (mist ? 16 : 38) * scale;
    fog.far = (mist ? 110 : 195) * scale;
    // Campus boulevards: keep the active campus crisp while softening the distant skyline with aerial haze.
    if (options.campus && !mist) {
      fog.near = dark ? 140 : 125;
      fog.far = dark ? 520 : 440;
    }
    heaven.uniforms.haze.value.copy(fog.color);
    heaven.uniforms.level.value = dark ? 1.5 : 1;
    if (url !== skyUrl) {
      skyUrl = url;
      heaven.uniforms.ready.value = 0;
      new THREE.TextureLoader().load(url, (map) => {
        if (url !== skyUrl) return map.dispose();
        map.colorSpace = THREE.SRGBColorSpace;
        heaven.uniforms.map.value?.dispose();
        heaven.uniforms.map.value = map;
        heaven.uniforms.ready.value = 1;
      }, undefined, () => { /* the plain haze stays */ });
    }
    for (const mat of [near, middle, far]) {
      // Campus daylight uses clean atmospheric pearl silhouettes (skinMix=0) so no ivy/window texture
      // bleeds across distant towers; night mode keeps crisp cyber windows on vertical tower faces.
      skin(mat, dark ? "windows" : "daywindows", options.campus && !dark ? 0 : 1);
      mat.color.setHex(dark ? 0xc4d8ea : 0xaec4d2);
    }
    coping.color.setHex(dark ? 0x16222e : 0xd3e0e8);
    wire.color.setHex(dark ? 0xa4d9e7 : 0x537797);
    if (options.campus) {
      near.color.setHex(dark ? 0xc4a8ff : 0xdae9f1);
      middle.color.setHex(dark ? 0x9fdcff : 0xd0e2ed);
      far.color.setHex(dark ? 0xffd98a : 0xc6dce9);
      horizonBelt.color.setHex(dark ? 0x201c46 : 0xc9e3df);
      coping.color.setHex(dark ? 0xc084fc : 0x7fd8c7);
      if (dark) coping.color.multiplyScalar(1.25);
      wire.color.setHex(dark ? 0xc084fc : 0x8fd9c8);
    }
  }
  applyTheme(true);
  function dispose() {
    skyUrl = "";
    heaven.uniforms.map.value?.dispose();
    if (group.parent instanceof THREE.Scene && group.parent.fog === fog) group.parent.fog = null;
    release(group);
  }
  return { group, applyTheme, dispose };
}

export function buildSuspendedCeiling(width: number, depth: number, ceilingY: number, variant: Variant) {
  const group = new THREE.Group(), parts = new Assembly();
  const shell = alloy(0x202a35, .25, .78), steel = alloy(0x526273), tray = alloy(0x334150);
  const industrial = variant === "foundry";
  const light = new THREE.MeshBasicMaterial({ color: industrial ? 0xd7bc93 : 0xa6c1cf });
  const accent = alloy(industrial ? 0xb37b39 : 0x647f91);
  const mid = industrial ? width / 3 : width / 2;
  parts.box(shell, width, .14, depth, width / 2, ceilingY + .07, depth / 2);
  for (let x = 2; x < width; x += 4) {
    parts.box(tray, .56, .15, depth, x, ceilingY - .17, depth / 2);
    for (const s of [-1, 1]) parts.box(accent, .055, .18, depth, x + s * .28, ceilingY - .18, depth / 2);
    for (let z = 1; z < depth; z += 2) parts.box(steel, .68, .055, .08, x, ceilingY - .29, z);
  }
  for (let z = .5; z < depth; z += 1) {
    const beam = (z - .5) % 4 === 0;
    parts.box(beam ? steel : tray, width, beam ? .21 : .11, beam ? .13 : .055, width / 2, ceilingY - .44, z);
    if (beam) for (let x = 2; x < width; x += 4) parts.box(steel, .05, .38, .05, x, ceilingY - .19, z);
  }
  for (const x of [mid - 1.45, mid + 1.45, 3, width - 3]) {
    parts.box(shell, .32, .12, depth, x, ceilingY - .55, depth / 2);
    for (let z = 2; z < depth; z += 4) parts.box(light, .135, .025, 3.68, x, ceilingY - .614, z);
  }
  parts.mount(group);
  return group;
}

export function buildModularSideWalls(sides: THREE.Group[], width: number, depth: number, ceilingY: number, variant: Variant) {
  const face = alloy(variant === "salon" ? 0x78695b : 0x526477, .29, .75);
  const post = alloy(0x8897a6), shadow = alloy(0x25313d), blade = alloy(0x485360);
  const wash = new THREE.MeshBasicMaterial({ color: variant === "foundry" ? 0xcb9457 : 0x869faa });
  sides.forEach((wall, i) => {
    wall.position.x = i ? width : 0;
    const s = i ? -1 : 1, parts = new Assembly();
    parts.box(shadow, .12, ceilingY, depth, -.26 * s, ceilingY / 2, depth / 2);
    for (let z = 0; z <= depth; z += 4) {
      parts.box(post, .4, ceilingY, .24, 0, ceilingY / 2, z);
      if (z === depth) break;
      parts.box(face, .05, ceilingY - 2.3, 3.69, -.175 * s, (ceilingY - 1.1) / 2, z + 2);
      parts.box(blade, .27, .55, 3.76, -.065 * s, .275, z + 2);
      for (let j = 0; j < 8; j++) parts.box(blade, .16, .047, 3.65, -.11 * s, ceilingY - 1.55 + .09 * j, z + 2);
      parts.box(wash, .045, .035, 3.62, -.03 * s, ceilingY - .79, z + 2);
      parts.box(post, .22, .08, 3.76, -.07 * s, ceilingY - .85, z + 2);
    }
    parts.mount(wall);
  });
}

export function buildDiegeticExitPortal(southWall: THREE.Group, localX: number, opts: { signOnly?: boolean } = {}) {
  const parts = new Assembly();
  const aluminium = alloy(0xb1bfca, .72, .4);
  if (!opts.signOnly) {
    const grain = document.createElement("canvas");
    grain.width = 32;
    grain.height = 256;
    const brush = grain.getContext("2d")!;
    for (let y = 0; y < grain.height; y++) {
      const level = Math.round(230 + 14 * Math.sin(y * 2.7) + 10 * Math.cos(y * .37));
      brush.fillStyle = `rgb(${level},${level},${level})`;
      brush.fillRect(0, y, grain.width, 1);
    }
    aluminium.map = new THREE.CanvasTexture(grain);
    aluminium.map.colorSpace = THREE.SRGBColorSpace;
  }
  const light = objectiveLight();
  light.visible = true;
  light.opacity = .45;
  const span = opts.signOnly ? 2.95 : 2.5;
  for (const s of [-1, 1]) {
    if (!opts.signOnly) {
      const glass = alloy(0x7497a7, .18, .23);
      glass.transparent = true;
      glass.opacity = .38;
      glass.depthWrite = false;
      parts.box(glass, 2.42, 3.78, .055, localX + s * 1.22, 1.89, .11);
      parts.box(aluminium, .055, 3.78, .09, localX + s * .04, 1.89, .15);
      parts.box(aluminium, .22, 3.9, .41, localX + s * span, 1.95, .1);
    }
    parts.box(light, .056, 3.62, .026, localX + s * span, 1.92, .32);
  }
  if (!opts.signOnly) parts.box(aluminium, 5.22, .22, .41, localX, 3.87, .1);
  parts.box(light, span * 2, .033, .035, localX, 3.81, .32);
  parts.mount(southWall);
  const scan = new THREE.Mesh(new THREE.BoxGeometry(.56, .05, .045), new THREE.MeshBasicMaterial({ color: 0xd4faff }));
  southWall.add(scan);
  let active = false, dark = true;
  scan.visible = false;
  return {
    setObjectiveActive(value: boolean) { active = scan.visible = value; },
    applyTheme(value: boolean) { dark = value; },
    update(time: number) {
      light.color.setHex(active ? ice : dark ? 0x8eaaba : 0x507383);
      light.opacity = active ? .9 * breathe(time) : .5;
      scan.position.set(localX + (span - .35) * Math.sin(time * 1.4), 3.81, .35);
    },
  };
}

export function buildExitFloorChevrons(parent: THREE.Object3D, x: number, z: number) {
  const mat = objectiveLight();
  mat.visible = true;
  for (const dz of [-.27, .27]) for (const s of [-1, 1]) {
    const arm = new THREE.Mesh(new THREE.BoxGeometry(.92, .012, .072), mat);
    arm.rotation.y = s * .48;
    arm.position.set(x + s * .398, .024, z + dz);
    parent.add(arm);
  }
  let dark = true;
  return {
    applyTheme(value: boolean) { dark = value; },
    update(pos: Point, isObjective: boolean, time: number) {
      mat.color.setHex(isObjective ? ice : dark ? 0x91a9ba : 0x567382);
      mat.opacity = isObjective ? .88 * breathe(time) : .14 + .27 * (1 - smoothstep(Math.hypot(pos.x - x, pos.y - z), 1, 4));
    },
  };
}

export function buildChassisBadge(code: string, accentHex: string) {
  const canvas = document.createElement("canvas");
  canvas.width = 256;
  canvas.height = 128;
  const ctx = canvas.getContext("2d")!;
  for (let y = 0; y < 128; y++) {
    const c = Math.round(166 + 18 * Math.cos(y / 27) + 6 * Math.sin(y * 7));
    ctx.fillStyle = `rgb(${c},${c + 9},${c + 15})`;
    ctx.fillRect(0, y, 256, 1);
  }
  ctx.fillStyle = accentHex;
  ctx.fillRect(9, 9, 9, 110);
  ctx.font = "bold 92px monospace";
  ctx.textAlign = "center";
  ctx.fillStyle = "#dce7ed";
  ctx.fillText(code, 132, 99);
  ctx.fillStyle = "#324150";
  ctx.fillText(code, 132, 97);
  const mat = alloy(0xffffff, .44, .47);
  mat.map = new THREE.CanvasTexture(canvas);
  mat.map.colorSpace = THREE.SRGBColorSpace;
  return new THREE.Mesh(new THREE.BoxGeometry(.48, .24, .025), mat);
}

export class NpcObjectiveHalo extends THREE.Group {
  private readonly arc = objectiveLight();
  private readonly spill = objectiveLight();
  constructor() {
    super();
    this.visible = false;
    this.arc.visible = this.spill.visible = true;
    for (const angle of [.31, Math.PI + .31]) {
      const arc = new THREE.Mesh(new THREE.RingGeometry(.605, .635, 54, 1, angle, 2.49), this.arc);
      arc.rotation.x = -Math.PI / 2;
      this.add(arc);
    }
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 128;
    const ctx = canvas.getContext("2d")!;
    const gradient = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
    gradient.addColorStop(0, "#ffffff00");
    gradient.addColorStop(.62, "#ffffffcc");
    gradient.addColorStop(1, "#ffffff00");
    ctx.fillStyle = gradient;
    ctx.fillRect(0, 0, 128, 128);
    this.spill.map = new THREE.CanvasTexture(canvas);
    const floor = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), this.spill);
    floor.rotation.x = -Math.PI / 2;
    this.add(floor);
  }

  update(pos: Point | undefined, height: number, player: Point, time: number) {
    this.visible = !!pos;
    if (!pos) return;
    this.position.set(pos.x, height + .028, pos.y);
    const distance = smoothstep(pos.distanceTo(player), .4, 2.4);
    this.scale.setScalar(.86 + .14 * distance);
    this.arc.opacity = (.54 + .35 * distance) * breathe(time);
    this.spill.opacity = this.arc.opacity * .22;
  }
}

// Cache the navigation graph result between steps. The moving origin still follows
// the walker every frame, including on raised decks and around aisle corners.
export class GuidancePulseRibbon extends THREE.Group {
  private readonly mat = objectiveLight();
  private readonly strip = new THREE.Mesh(new THREE.PlaneGeometry(1, 1, 2, 32), this.mat);
  private readonly start = new THREE.Vector2(Infinity, Infinity);
  private readonly end = new THREE.Vector2(Infinity, Infinity);
  private path: Point[] = [];
  private epoch = 0;
  constructor() {
    super();
    this.mat.visible = true;
    this.mat.side = THREE.DoubleSide;
    this.strip.frustumCulled = false;
    const position = this.strip.geometry.getAttribute("position");
    if (position instanceof THREE.BufferAttribute) position.setUsage(THREE.DynamicDrawUsage);
    const canvas = document.createElement("canvas");
    canvas.width = 64;
    canvas.height = 256;
    const ctx = canvas.getContext("2d")!;
    const gradient = ctx.createLinearGradient(0, 0, 64, 0);
    for (const [x, a] of [[0, 0], [.34, .24], [.46, 1], [.54, 1], [.66, .24], [1, 0]]) {
      gradient.addColorStop(x, `rgba(255,255,255,${a})`);
    }
    ctx.fillStyle = gradient;
    for (let y = 0; y < 256; y++) {
      ctx.globalAlpha = Math.sin(Math.PI * y / 256) ** .7;
      ctx.fillRect(0, y, 64, 1);
    }
    this.mat.map = new THREE.CanvasTexture(canvas);
    this.visible = false;
    this.add(this.strip);
  }
  ping() {
    this.epoch = performance.now() / 1000;
    this.start.set(Infinity, Infinity);
  }
  setColor(color: THREE.ColorRepresentation) {
    this.mat.color.set(color);
  }
  update(player: Point, destination: Point | undefined, route: (a: Point, b: Point) => Point[],
    time: number, height: (p: Point) => number = () => 0) {
    this.visible = false;
    if (!destination) return;
    if (this.start.distanceTo(player) > .18 || !this.end.equals(destination)) {
      this.start.copy(player);
      this.end.copy(destination);
      this.path = route(player, destination);
    }
    if (!this.path.length) return;
    let length = 0, last = player;
    for (const p of this.path) {
      length += last.distanceTo(p);
      last = p;
    }
    const head = Math.max(0, time - this.epoch) % 3.6 * 4.3;
    const limit = Math.min(11.6, length);
    if (head - 1.8 >= limit || length < 1.35) return;
    this.visible = true;
    this.mat.opacity = smoothstep(length, 1.35, 3.6) * (1 - smoothstep(head, limit, limit + 1.8));
    const vertices = this.strip.geometry.attributes.position;
    const p = new THREE.Vector2(), tangent = new THREE.Vector2();
    let index = 0, from = player, offset = 0;
    for (let i = 0; i <= 32; i++) {
      const distance = clamp(head - 1.8 + 1.8 * i / 32, 0, limit);
      while (index < this.path.length - 1 && distance > offset + from.distanceTo(this.path[index])) {
        offset += from.distanceTo(this.path[index]);
        from = this.path[index++];
      }
      tangent.subVectors(this.path[index], from).normalize();
      p.copy(from).addScaledVector(tangent, distance - offset);
      const y = height(p) + .044;
      for (let j = 0; j < 3; j++) {
        const width = (j - 1) * .24;
        vertices.setXYZ(i * 3 + j, p.x + width * tangent.y, y, p.y - width * tangent.x);
      }
    }
    vertices.needsUpdate = true;
  }
}

export type ProximityCandidate = {
  target: SceneProximityTarget;
  approach: Point;
  focus?: Point;
};

const ranges = {
  npc: [2.3, 2.8], professor: [2.8, 3.4], bay: [2.6, 3.2], station: [2.6, 3.2],
  portal: [2.8, 3.4], "facility-entrance": [4.2, 4.9],
};

// The approach point controls reach. Facing and screen position use the actual
// object, so a walker standing directly on a bay's approach can still aim at it.
export class ProximitySelector {
  private current: SceneProximityTarget | null = null;
  update(candidates: ProximityCandidate[], player: Point, facing: number, camera: THREE.Camera,
    objective: SceneObjectiveTarget | null, notify?: (target: SceneProximityTarget | null) => void) {
    let best: SceneProximityTarget | null = null, score = -Infinity;
    for (const { target, approach, focus = approach } of candidates) {
      const d = approach.distanceTo(player);
      const held = target.id === this.current?.id && target.kind === this.current.kind;
      const [enter, leave] = ranges[target.kind];
      if (d > (held ? leave : enter)) continue;
      const delta = focus.clone().sub(player);
      const front = delta.length() < .35 ? 1 : .5 + .5 * Math.cos(Math.atan2(delta.x, delta.y) - facing);
      const projected = new THREE.Vector3(focus.x, 1.2, focus.y).project(camera);
      const central = Number.isFinite(projected.z) && Math.abs(projected.z) <= 1
        ? clamp(1 - Math.hypot(projected.x, projected.y), 0, 1) : 0;
      const isObjective = target.kind === objective?.kind && target.id === objective.id;
      const value = .35 * front + .30 * (1 - d / leave) + .20 * Number(isObjective) + .15 * central;
      if (value > score) {
        best = { ...target, isObjective };
        score = value;
      }
    }
    if (best?.id !== this.current?.id || best?.kind !== this.current?.kind ||
        best?.isObjective !== this.current?.isObjective || best?.bayId !== this.current?.bayId ||
        best?.label !== this.current?.label) {
      this.current = best;
      notify?.(best);
    }
    return best;
  }
}

export function exitCandidate(approach: Point): ProximityCandidate {
  return { approach, target: { kind: "portal", id: "south-exit", label: "返回學院大道", actionLabel: "離開" } };
}

export class InteriorGuidance {
  readonly halo = new NpcObjectiveHalo();
  readonly ribbon = new GuidancePulseRibbon();
  readonly proximity = new ProximitySelector();
  readonly door: Point;
  readonly exit: ProximityCandidate;
  private readonly portal: ReturnType<typeof buildDiegeticExitPortal>;
  private readonly arrows: ReturnType<typeof buildExitFloorChevrons>;
  target: SceneObjectiveTarget | null = null;

  constructor(scene: THREE.Scene, wall: THREE.Group, localX: number, x: number, z: number, signOnly = false) {
    this.door = new THREE.Vector2(x, z);
    // Measure reach from the jambs, independently of the walk-through trigger.
    this.exit = exitCandidate(new THREE.Vector2(x, z + 1.25));
    this.portal = buildDiegeticExitPortal(wall, localX, { signOnly });
    this.arrows = buildExitFloorChevrons(scene, x, z);
    scene.add(this.halo, this.ribbon);
  }
  setActiveObjective(target: SceneObjectiveTarget | null) {
    if (target?.id !== this.target?.id || target?.kind !== this.target?.kind) this.ribbon.ping();
    this.target = target;
    this.portal.setObjectiveActive(target?.kind === "portal");
  }
  applyTheme(dark: boolean) {
    this.portal.applyTheme(dark);
    this.arrows.applyTheme(dark);
  }
  update(time: number, player: Point, person: Point | undefined, approach: Point | undefined,
    route: (a: Point, b: Point) => Point[], height: (p: Point) => number, stageY?: number) {
    const portal = this.target?.kind === "portal";
    this.portal.update(time);
    this.arrows.update(player, portal, time);
    this.halo.update(person, person ? stageY ?? height(person) : 0, player, time);
    this.ribbon.update(player, portal ? this.door : approach ?? person, route, time, height);
  }
}

export function buildCurtainWalls(back: THREE.Group, south: THREE.Group, width: number, depth: number,
  height: number, doorX: number, frame: THREE.Material) {
  south.position.set(width, 0, depth);
  south.rotation.y = Math.PI;
  const rim = alloy(0x98acbb), trim = alloy(0x435568);
  const glass = alloy(0x82adc3, .1, .29);
  glass.transparent = true;
  glass.opacity = .105;
  glass.depthWrite = false;
  for (const wall of [back, south]) {
    const parts = new Assembly(), top = height - .5;
    const center = width - doorX;
    const span = (a: number, b: number) => {
      const mid = (a + b) / 2;
      parts.box(frame, b - a, 1, .16, mid, .5, 0);
      parts.box(trim, b - a, .09, .33, mid, 1, .06);
      parts.box(glass, b - a, top - 1, .04, mid, (top + 1) / 2, 0);
    };
    if (wall === south) {
      span(0, center - 2.6);
      span(center + 2.6, width);
      parts.box(glass, 5.2, top - 4, .04, center, (top + 4) / 2, 0);
    } else span(0, width);
    parts.box(frame, width, .5, .2, width / 2, height - .25, 0);
    for (let x = 0; x <= width; x += 4) {
      if (wall === south && Math.abs(x - center) < 2.6) continue;
      parts.box(rim, .092, top - 1, .17, x, (top + 1) / 2, .06);
    }
    parts.mount(wall);
  }
}

// Both labs expose the same walking and operation surfaces, independently of
// whether they contain a rack or articulated machinery.
export function updateLabGuidance(
  guidance: InteriorGuidance, time: number, player: { pos: Point; facing: number }, camera: THREE.Camera,
  residents: ReadonlyMap<string, { pos: Point; spec?: { name: string; bayId?: string }; arrived?: string }>,
  bays: ReadonlyMap<string, { approach: Point; center: Point; spec: { code: string; title: string };
    setObjective(active: boolean, time: number): void }>,
  route: (start: Point, end: Point) => Point[], height: (p: Point) => number,
  notify?: (target: SceneProximityTarget | null) => void,
) {
  const target = guidance.target;
  const npc = target?.kind === "npc" ? residents.get(target.id) : undefined;
  const machine = target?.kind === "bay" ? bays.get(target.id) : undefined;
  const candidates = [guidance.exit];
  residents.forEach(({ pos, spec, arrived }, id) => {
    if (!spec) return;
    const [label, subtitle] = spec.name.split(" · ");
    candidates.push({ approach: pos, target: { kind: "npc", id, label, subtitle,
      bayId: arrived ?? spec.bayId, actionLabel: "對話" } });
  });
  bays.forEach((bay, id) => {
    bay.setObjective(bay === machine, time);
    candidates.push({ approach: bay.approach, focus: bay.center, target: { kind: "bay", id, bayId: id,
      label: bay.spec.code, subtitle: bay.spec.title, actionLabel: "檢查" } });
  });
  guidance.update(time, player.pos, npc?.pos, machine?.approach, route, height);
  guidance.proximity.update(candidates, player.pos, player.facing, camera, target, notify);
}
