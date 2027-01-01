import * as T from "three";
import type { CampusBuildingSpec, ArtThemeContext } from "../../../../contracts/types";
import { Assembly } from "../CampusAtmosphere";
import { skin, type SkinName } from "../skins";

const finishes = {
  accent: [0x788590, 0x788590, null, 0.63, 0.14],
  smoked: [0x51453e, 0x716055, "wood", 0.92, 0],
  espresso: [0x49312a, 0x654337, "wood", 0.78, 0],
  limestone: [0x948d80, 0xd4c9b7, "tiles", 0.83, 0],
  sage: [0x324940, 0x405e52, null, 0.98, 0],
  cotton: [0xbcb6a9, 0xf8f1e0, null, 0.99, 0],
  twilight: [0x28415a, 0x587a95, null, 0.98, 0],
  limewash: [0xb5aa98, 0xede4d4, null, 1, 0],
  brass: [0xb78e4a, 0xe7bd78, null, 0.38, 0.55],
  paving: [0x79736a, 0xbfb4a0, "tiles", 0.94, 0],
  slate: [0x22364a, 0x475e71, "panel", 0.67, 0.12],
  stone: [0x536b80, 0xd1dae0, "stone", 0.68, 0.04],
  brushed: [0x44505a, 0x525f68, "metal", 0.52, 0.59],
  steel: [0x90a8bc, 0xabbfd1, "metal", 0.47, 0.61],
  oak: [0xc58c5e, 0xdcb88c, "wood", 0.59, 0.03],
  glass: [0x699dc4, 0x87b5ce, "glass", 0.45, 0.18],
  desk: [0x283541, 0x394956, "panel", 0.75, 0.1],
  floor: [0x303e4b, 0x536676, "stone", 0.91, 0.02],
  birch: [0xc1a482, 0xe9cd9e, "wood", 0.86, 0],
  walnut: [0x794c36, 0x976244, "wood", 0.75, 0],
  linen: [0xc2ae97, 0xe4d1b5, null, 0.98, 0],
  apricot: [0xb28f72, 0xdabb99, null, 0.98, 0],
  denim: [0x46647c, 0x688ca6, null, 0.98, 0],
  enamel: [0xb94530, 0xcd4933, null, 0.48, 0.23],
  amber: [0xe5a32a, 0xffbc24, null, 0.5, 0.17],
  orange: [0xd46d27, 0xeb802d, null, 0.51, 0.19],
  oakTrim: [0xad967e, 0xd0bc9e, null, 0.91, 0],
  plaster: [0xa49f96, 0xd5cfc1, "stone", 0.94, 0],
  felt: [0x706c68, 0x988f84, "panel", 0.98, 0],
  blue: [0x407ba5, 0x5185a9, "metal", 0.58, 0.16],
  clay: [0xb56545, 0xc67952, "wood", 0.63, 0.02],
  mirror: [0x364d5a, 0x62818b, "glass", 0.17, 0.76],
  frost: [0x9aafba, 0xcdd9de, "stone", 0.94, 0],
  leafLight: [0x739779, 0x7ca284, "wood", 0.82, 0],
  leaf: [0x508578, 0x548670, "wood", 0.8, 0],
  // College-specific architectural finishes (authentic campus materiality)
  mahogany: [0x3d1c16, 0x5e2a20, "wood", 0.52, 0.06],
  burgundy: [0x5e1e28, 0x822a36, "panel", 0.88, 0],
  goldLeaf: [0xcfa044, 0xebbf5e, "metal", 0.28, 0.72],
  parchment: [0xb09d82, 0xf0e4ca, "stone", 0.92, 0],
  terrazzo: [0x465460, 0xd8dfe4, "tiles", 0.44, 0.05],
  concrete: [0x4c5864, 0xc3ccd4, "stone", 0.84, 0.02],
  chalkSlate: [0x162a26, 0x1e3832, "panel", 0.86, 0.02],
  cedar: [0x8c5632, 0xba7848, "wood", 0.62, 0.02],
  terracotta: [0x9c4c34, 0xc9684a, "stone", 0.78, 0],
  sageStone: [0x3a5247, 0xa8bfb0, "tiles", 0.76, 0.02],
  clinicalWhite: [0x8fa6b0, 0xf0f6f8, "panel", 0.42, 0.04],
  clinicalTeal: [0x1b7c7a, 0x26a69a, "panel", 0.46, 0.12],
  travertine: [0x7b7264, 0xdfd6c5, "stone", 0.68, 0.02],
  bankerGreen: [0x185c3a, 0x1f7a4c, "glass", 0.25, 0.15],
  darkTruss: [0x1c2530, 0x2c3846, "metal", 0.48, 0.62],
} satisfies Record<string, [number, number, SkinName | null, number, number]>;
export type Finish =
  | keyof typeof finishes
  | "aluminium"
  | "softWhite"
  | "diffuser"
  | "acoustic"
  | "recess"
  | "warm"
  | "ice"
  | "inlay"
  | "sunShaft"
  | "skyGlass";
const pool = new Map<string, T.Material>();
const keys = new WeakMap<T.Material, Finish>();

// Limit highlights after lighting (including environment reflections), before bloom.
export function limitHighlights(mat: T.Material) {
  const compile = mat.onBeforeCompile.bind(mat);
  const key = mat.customProgramCacheKey();
  mat.onBeforeCompile = (shader, renderer) => {
    compile(shader, renderer);
    shader.fragmentShader = shader.fragmentShader.replace(
      "#include <opaque_fragment>",
      `
      float peak = max(max(outgoingLight.r, outgoingLight.g), outgoingLight.b);
      outgoingLight *= 0.78 / max(0.78, peak);
      #include <opaque_fragment>`,
    );
  };
  mat.customProgramCacheKey = () => key + "-campus-matte";
}

function finish(name: Finish, dark: boolean, spec: CampusBuildingSpec) {
  const { colorTempK, accentHex } = spec.visualDiff;
  const tuned = ["accent", "diffuser", "softWhite", "warm", "ice", "plaster", "limewash", "stone", "slate"].includes(
    name,
  );
  const id = name + Number(dark) + (tuned ? colorTempK + accentHex + spec.college : "");
  const existing = pool.get(id);
  if (existing) return existing;
  let mat: T.Material;
  if (name === "acoustic" || name === "recess") {
    const tile = canvasMap(512, 512, (c) => {
      c.fillStyle = "#fafaf9";
      c.fillRect(0, 0, 512, 512);
      let seed = 73;
      const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
      c.fillStyle = "#817d742e";
      for (let i = 0; i < 18000; i++) c.fillRect(random() * 512, random() * 512, 1 + random() * 3, 2);
    });
    tile.wrapS = tile.wrapT = T.RepeatWrapping;
    tile.repeat.set(9, name === "recess" ? 0.32 : 1.35);
    mat = new T.MeshStandardMaterial({
      color: dark ? 0x888783 : 0xaaa9a4,
      roughness: 1,
      map: tile,
      emissive: dark ? 0xaaa9a3 : 0xc6c5bf,
      emissiveMap: tile,
      emissiveIntensity: name === "recess" ? 0.92 : 1,
    });
    limitHighlights(mat);
  } else if (name === "aluminium") {
    mat = new T.MeshStandardMaterial({
      color: 0xbbc6ce,
      metalness: 0.52,
      roughness: 0.55,
      emissive: dark ? 0x77818a : 0x909ba3,
    });
    limitHighlights(mat);
  } else if (name === "softWhite") {
    mat = new T.MeshBasicMaterial();
    limitHighlights(mat);
  } else if (name === "diffuser") {
    mat = new T.MeshBasicMaterial({ color: dark ? 0xdcdedb : 0xe4e4df });
    limitHighlights(mat);
  } else if (name === "sunShaft") {
    const shaftTex = canvasMap(128, 256, (c) => {
      const g = c.createLinearGradient(0, 0, 128, 0);
      g.addColorStop(0, "rgba(255,232,168,0)");
      g.addColorStop(0.35, "rgba(255,232,168,0.65)");
      g.addColorStop(0.5, "rgba(255,242,196,1)");
      g.addColorStop(0.65, "rgba(255,232,168,0.65)");
      g.addColorStop(1, "rgba(255,232,168,0)");
      c.fillStyle = g;
      c.fillRect(0, 0, 128, 256);
      c.globalCompositeOperation = "destination-in";
      const v = c.createLinearGradient(0, 0, 0, 256);
      v.addColorStop(0, "rgba(255,255,255,0)");
      v.addColorStop(0.2, "rgba(255,255,255,0.95)");
      v.addColorStop(0.75, "rgba(255,255,255,0.6)");
      v.addColorStop(1, "rgba(255,255,255,0)");
      c.fillStyle = v;
      c.fillRect(0, 0, 128, 256);
    });
    mat = new T.MeshBasicMaterial({
      color: dark ? 0xffcb78 : 0xffe8a8,
      map: shaftTex,
      transparent: true,
      opacity: dark ? 0.14 : 0.22,
      depthWrite: false,
      side: T.DoubleSide,
    });
  } else if (name === "skyGlass") {
    mat = new T.MeshStandardMaterial({
      color: dark ? 0x3b687c : 0xbceaf2,
      roughness: 0.2,
      metalness: 0.1,
      transparent: true,
      opacity: dark ? 0.32 : 0.42,
      depthWrite: false,
      emissive: dark ? 0x1d3b4a : 0x9de0ec,
      emissiveIntensity: dark ? 0.42 : 0.48,
    });
    limitHighlights(mat);
  } else if (name === "warm" || name === "ice" || name === "inlay") {
    const color = name === "warm" ? 0xffd7a6 : name === "ice" ? 0xd6efff : dark ? 0x556d7e : 0x8096a2;
    const light = new T.MeshBasicMaterial({ color });
    limitHighlights(light);
    mat = light;
  } else {
    const [night, day, texture, roughness, metalness] = finishes[name];
    const glass = name === "glass" || name === "frost" || name === "mirror";
    const surface = new T.MeshStandardMaterial({
      color: dark ? night : day,
      roughness,
      metalness,
      transparent: glass,
      opacity: name === "mirror" ? 0.56 : name === "frost" ? 0.72 : glass ? (dark ? 0.19 : 0.23) : 1,
      depthWrite: !glass,
    });
    mat = texture ? skin(surface, texture, glass ? 0.18 : 0.42) : surface;
    if (name === "twilight" || name === "limewash") {
      surface.emissive.copy(surface.color);
      surface.emissiveIntensity = name === "twilight" ? 0.63 : 0.39;
    }
    if (name === "plaster") surface.emissive.setHex(dark ? 0x514d47 : 0x66635e);
    if (name === "parchment") surface.emissive.setHex(dark ? 0x544432 : 0x807058);
    if (name === "clinicalWhite") surface.emissive.setHex(dark ? 0x4b6068 : 0x849aa2);
    if (name === "travertine") surface.emissive.setHex(dark ? 0x3b352e : 0x6a6155);
    if (name === "concrete") surface.emissive.setHex(dark ? 0x26313a : 0x5a6872);
    if (name === "bankerGreen") {
      surface.emissive.setHex(0x1e8f55);
      surface.emissiveIntensity = dark ? 0.65 : 0.35;
    }
    limitHighlights(mat);
  }
  if (tuned) {
    const surface = mat as T.MeshStandardMaterial;
    const tint = new T.Color(0xffd49f).lerp(new T.Color(0xcde6ff), (colorTempK - 3200) / 3300);
    const accent = new T.Color(accentHex);
    if (name === "accent") surface.color.lerp(accent, 0.81);
    else if (name === "slate" || name === "stone") {
      const warm = ["humanities", "social-science", "shared"].includes(spec.college);
      surface.color.lerp(new T.Color(warm ? 0xb99a77 : 0x7395aa), 0.15).lerp(accent, name === "slate" ? 0.13 : 0.08);
    } else if (surface.emissive) {
      surface.color.lerp(tint.clone().multiplyScalar(dark ? 0.48 : 0.84), 0.24);
      surface.emissive.multiply(tint);
    } else {
      if (name === "warm" || name === "ice") surface.color.lerp(tint, 0.62);
      else surface.color.copy(tint);
      surface.color.multiplyScalar(dark ? 0.55 : 0.75);
    }
  }
  keys.set(mat, name);
  pool.set(id, mat);
  return mat;
}

export function canvasMap(w: number, h: number, draw: (c: CanvasRenderingContext2D) => void) {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  draw(canvas.getContext("2d")!);
  const texture = new T.CanvasTexture(canvas);
  texture.colorSpace = T.SRGBColorSpace;
  texture.anisotropy = 4;
  return texture;
}

export function artAssembly({ dark }: ArtThemeContext, spec: CampusBuildingSpec) {
  const group = new T.Group();
  let parts = new Assembly();
  const m = (name: Finish) => finish(name, dark, spec);
  const box = (name: Finish, ...args: [number, number, number, number, number, number, number?]) =>
    parts.box(m(name), ...args);
  // One visual slab across the room and threshold, above the host reflection plane.
  function floorSlab(name: Finish, width: number, depth: number, mid: number) {
    const slab = new T.BoxGeometry(width, 0.006, depth).translate(mid, 0.005, depth / 2);
    const floor = new T.Mesh(slab, m(name));
    floor.name = "floor-slab";
    group.add(floor);
  }
  const motion: ((time: number) => void)[] = [];
  const shapes = new Map<
    string,
    {
      geometry: T.BufferGeometry;
      material: T.Material;
      matrices: T.Matrix4[];
      animations: Map<number, (t: number, m: T.Matrix4) => void>;
    }
  >();
  function shape(
    kind: "round" | "oval" | "beam",
    name: Finish,
    w: number,
    h: number,
    d: number,
    x: number,
    y: number,
    z: number,
    yaw = 0,
    pitch = 0,
    roll = 0,
    animate?: (t: number, m: T.Matrix4) => void,
  ) {
    const id = kind + name;
    let batch = shapes.get(id);
    if (!batch) {
      const geometry =
        kind === "round"
          ? new T.CylinderGeometry(0.5, 0.5, 1, 24)
          : kind === "oval"
            ? new T.SphereGeometry(0.5, 12, 8)
            : new T.BoxGeometry();
      batch = { geometry, material: m(name), matrices: [], animations: new Map() };
      shapes.set(id, batch);
    }
    if (animate) batch.animations.set(batch.matrices.length, animate);
    batch.matrices.push(
      new T.Matrix4()
        .makeRotationFromEuler(new T.Euler(pitch, yaw, roll, "YXZ"))
        .scale(new T.Vector3(w, h, d))
        .setPosition(x, y, z),
    );
  }
  const plane = new T.PlaneGeometry();
  const prints = new Map<string, T.MeshBasicMaterial>();
  function panel(id: string, map: () => T.Texture, w: number, h: number, x: number, y: number, z: number, yaw = 0) {
    let mat = prints.get(id);
    if (!mat) {
      mat = new T.MeshBasicMaterial({ map: map() });
      limitHighlights(mat);
      prints.set(id, mat);
    }
    const mesh = new T.Mesh(plane, mat);
    mesh.name = id;
    mesh.position.set(x, y, z);
    mesh.scale.set(w, h, 1);
    mesh.rotation.y = yaw;
    group.add(mesh);
    return mesh;
  }
  function shadow(x: number, z: number, w: number, d: number) {
    const mesh = panel(
      "contact",
      () =>
        canvasMap(256, 256, (c) => {
          const g = c.createRadialGradient(128, 128, 0, 128, 128, 128);
          g.addColorStop(0, "#050d19bb");
          g.addColorStop(0.57, "#050d1980");
          g.addColorStop(1, "#050d1900");
          c.fillStyle = g;
          c.fillRect(0, 0, 256, 256);
        }),
      w,
      d,
      x,
      0.016,
      z,
    );
    mesh.rotation.x = -Math.PI / 2;
    mesh.material.transparent = true;
    mesh.material.depthWrite = false;
  }
  function applyTheme(ctx: ArtThemeContext) {
    dark = ctx.dark;
    for (const mesh of group.children) {
      if (!(mesh instanceof T.Mesh)) continue;
      const key = keys.get(mesh.material);
      if (key) mesh.material = m(key);
    }
    prints.forEach((mat, id) => {
      if (id === "contact") mat.opacity = dark ? 0.74 : 0.48;
      else if (id === "glass-skybridge" || id === group.userData.windowView) mat.color.setScalar(dark ? 0.41 : 0.69);
      else
        mat.color.setScalar(
          id === "slab-name" || id === "distributed-dag-topology" || id === group.userData.chart
            ? 1
            : dark
              ? 0.72
              : 0.78,
        );
    });
  }
  // Flush each cutaway face separately. The host camera can orbit outside the
  // building, so suppress its near face just for that draw, including shadows.
  function mount(hide?: (camera: T.Vector3) => boolean) {
    const first = group.children.length;
    parts.mount(group);
    shapes.forEach(({ geometry, material, matrices, animations }) => {
      const mesh = new T.InstancedMesh(geometry, material, matrices.length);
      matrices.forEach((matrix, i) => mesh.setMatrixAt(i, matrix));
      if (animations.size) {
        mesh.frustumCulled = false;
        motion.push((t) => {
          animations.forEach((pose, i) => {
            pose(t, matrices[i]);
            mesh.setMatrixAt(i, matrices[i]);
          });
          mesh.instanceMatrix.needsUpdate = true;
        });
      }
      group.add(mesh);
    });
    parts = new Assembly();
    shapes.clear();
    if (hide)
      for (const mesh of group.children.slice(first)) {
        if (!(mesh instanceof T.InstancedMesh)) continue;
        const count = mesh.count;
        mesh.onBeforeRender = (_, __, camera) => {
          mesh.count = hide(camera.position) ? 0 : count;
        };
        mesh.onBeforeShadow = () => {
          mesh.count = 0;
        };
        mesh.onAfterRender = mesh.onAfterShadow = () => {
          mesh.count = count;
        };
      }
    applyTheme({ dark });
  }
  function dispose() {
    const geometries = new Set<T.BufferGeometry>([plane]);
    for (const mesh of group.children) {
      if (mesh instanceof T.InstancedMesh) mesh.dispose();
      if (mesh instanceof T.Mesh) geometries.add(mesh.geometry);
    }
    geometries.forEach((g) => g.dispose());
    prints.forEach((mat) => {
      mat.map?.dispose();
      mat.dispose();
    });
    prints.clear();
    group.removeFromParent();
    group.clear();
  }
  return { motion, group, box, floorSlab, shape, panel, shadow, mount, applyTheme, dispose };
}

export function label(c: CanvasRenderingContext2D, text: string, x: number, y: number, size: number, color: string) {
  c.font = `600 ${size}px "PingFang TC","Microsoft JhengHei",sans-serif`;
  c.fillStyle = color;
  c.textAlign = "center";
  c.textBaseline = "middle";
  c.fillText(text, x, y);
}

export function nameplate(title: string, accent: string) {
  return canvasMap(1024, 256, (c) => {
    c.fillStyle = "#122435";
    c.fillRect(0, 0, 1024, 256);
    c.fillStyle = accent;
    c.fillRect(38, 46, 10, 164);
    label(c, title, 532, 133, Math.min(166, 882 / [...title].length), "#edf4f5");
  });
}

export function topology() {
  return canvasMap(2048, 768, (c) => {
    const bg = c.createLinearGradient(0, 0, 2048, 768);
    bg.addColorStop(0, "#112339");
    bg.addColorStop(1, "#164154");
    c.fillStyle = bg;
    c.fillRect(0, 0, 2048, 768);
    c.fillStyle = "#6896aa44";
    for (let i = 32; i < 2048; i += 32) for (let j = 32; j < 768; j += 32) c.fillRect(i, j, 3, 3);
    label(c, "分散式叢集拓撲圖", 495, 106, 98, "#e5f6ff");
    c.fillStyle = "#87b6c4";
    c.fillRect(84, 192, 1880, 3);
    function node(x: number, y: number, text: string, tint: string) {
      c.fillStyle = "#102234";
      c.fillRect(x, y - 63, 446, 126);
      c.strokeStyle = tint;
      c.lineWidth = 4;
      c.strokeRect(x, y - 63, 446, 126);
      label(c, text, x + 223, y + 3, 63, tint);
    }
    function flow(x: number, end: number, y: number) {
      c.beginPath();
      c.moveTo(x, 478);
      c.bezierCurveTo(x + 160, 478, end - 160, y, end - 20, y);
      c.strokeStyle = "#63aecb";
      c.lineWidth = 6;
      c.stroke();
      c.setLineDash([23, 95]);
      c.strokeStyle = "#c3ecff";
      c.stroke();
      c.setLineDash([]);
      c.fillStyle = "#c3ecff";
      c.beginPath();
      c.moveTo(end, y);
      c.lineTo(end - 28, y - 15);
      c.lineTo(end - 28, y + 15);
      c.fill();
    }
    node(84, 478, "控制平面", "#f8d7a7");
    flow(530, 764, 478);
    node(764, 478, "排程協調", "#abdeff");
    for (const y of [296, 478, 660]) {
      flow(1210, 1518, y);
      node(1518, y, "GPU 運算節點", "#aeead1");
    }
  });
}

export function sketch() {
  return canvasMap(1536, 768, (c) => {
    c.fillStyle = "#dee4dd";
    c.fillRect(0, 0, 1536, 768);
    const ink = "#284663",
      marker = "#377669";
    c.lineWidth = 6;
    c.lineCap = "round";
    label(c, "系統架構與請求分流", 485, 87, 73, ink);
    function block(x: number, y: number, title: string, tilt: number) {
      c.save();
      c.translate(x, y);
      c.rotate(tilt);
      c.strokeStyle = ink;
      c.beginPath();
      c.moveTo(-164, -67);
      c.quadraticCurveTo(0, -74, 159, -66);
      c.lineTo(163, 67);
      c.lineTo(-159, 71);
      c.lineTo(-161, -72);
      c.stroke();
      label(c, title, 0, 0, 52, ink);
      c.restore();
    }
    function arrow(x: number, y: number, end: number, to: number) {
      c.strokeStyle = marker;
      c.beginPath();
      c.moveTo(x, y);
      c.bezierCurveTo(x + 100, y - 5, end - 100, to, end, to);
      c.lineTo(end - 29, to - 14);
      c.moveTo(end, to);
      c.lineTo(end - 25, to + 17);
      c.stroke();
    }
    block(231, 373, "用戶端", -0.029);
    arrow(417, 373, 562, 373);
    block(748, 373, "負載平衡", 0.019);
    for (const y of [213, 515]) {
      arrow(925, 373, 1110, y);
      block(1295, y, "應用服務", -0.02);
    }
    block(748, 633, "共用快取", -0.017);
    c.strokeStyle = marker;
    c.beginPath();
    c.moveTo(1295, 285);
    c.lineTo(1295, 437);
    c.moveTo(1295, 592);
    c.lineTo(1295, 636);
    c.lineTo(923, 636);
    c.stroke();
  });
}

export function terminal() {
  return canvasMap(768, 432, (c) => {
    c.fillStyle = "#0a1928";
    c.fillRect(0, 0, 768, 432);
    c.textBaseline = "middle";
    c.font = "30px monospace";
    [
      "from concurrent.futures import Executor",
      "",
      "def submit_batch(pool: Executor, jobs):",
      "    tasks = [pool.submit(run, job)",
      "             for job in jobs]",
      "    return [t.result() for t in tasks]",
    ].forEach((line, i) => {
      c.fillStyle = i === 2 ? "#ebcaa6" : "#90c5cf";
      c.fillText(line, 27, 55 + i * 58, 712);
    });
  });
}

const topics: Record<string, string[]> = {
  "dept-che": ["相平衡", "熱質傳", "分離程序", "蒸餾塔", "回流與再沸"],
  "dept-mse": ["晶體結構", "相變化", "金相分析", "合金試片", "繞射峰辨識"],
  "dept-phys": ["波動光學", "電磁學", "干涉現象", "光程差", "條紋位移"],
  "dept-chem": ["原子結構", "化學鍵", "分子軌域", "滴定曲線", "當量點判讀"],
  "dept-ls": ["遺傳學", "細胞生物學", "分子訊號", "螢光顯微鏡", "細胞影像"],
  "dept-med": ["醫學影像", "解剖學", "流行病學", "影像切片", "軸向定位"],
  "dept-agri": ["作物生理", "生物環境", "感測技術", "水耕栽培", "光照與株高"],
  "dept-photonics-semi": ["半導體物理", "光學", "微影製程", "光罩圖案", "晶圓檢測"],
  "supercompute-datacenter": ["叢集拓撲", "平行運算", "分散式訓練", "液冷機櫃", "運算節點"],
};
export function poster(project: boolean, spec: CampusBuildingSpec) {
  return canvasMap(512, 704, (c) => {
    c.fillStyle = project ? "#204958" : "#dcd5bc";
    c.fillRect(0, 0, 512, 704);
    const ink = project ? "#c1e4dc" : "#253d51";
    label(c, project ? "專題展覽" : "課程公告", 256, 92, 68, ink);
    c.fillStyle = ink;
    c.fillRect(48, 163, 416, 4);
    const topic = topics[spec.id];
    if (topic) {
      const lines = project ? topic.slice(3) : topic.slice(0, 3);
      lines.forEach((v, i) => label(c, v, 256, 273 + 126 * i, 54, ink));
      if (project)
        label(c, spec.visualDiff.npcRoleLabel, 256, 587, Math.min(42, 440 / spec.visualDiff.npcRoleLabel.length), ink);
    } else if (project) {
      label(c, "平行矩陣乘法", 256, 244, 48, ink);
      for (let i = 0; i < 64; i++) {
        c.fillStyle = ["#9cc5bd", "#e5bd84", "#5f8f94", "#81adbc"][(i % 8 < 4 ? 0 : 1) + (i < 32 ? 0 : 2)];
        c.fillRect(96 + (i % 8) * 41, 316 + Math.floor(i / 8) * 41, 35, 35);
      }
    } else {
      ["資料結構", "作業系統", "電腦網路", "分散式系統"].forEach((line, i) =>
        label(c, line, 256, 253 + i * 112, 49, ink),
      );
    }
  });
}

// A distant elevation behind the real glazing. Keep its contrast below the teaching wall.
export function skybridge() {
  return canvasMap(2048, 512, (c) => {
    const sky = c.createLinearGradient(0, 0, 0, 512);
    sky.addColorStop(0, "#678598");
    sky.addColorStop(0.65, "#a5b8bf");
    sky.addColorStop(1, "#708a94");
    c.fillStyle = sky;
    c.fillRect(0, 0, 2048, 512);
    for (let i = 0; i < 24; i++) {
      const y = 164 + ((i * 107) % 170);
      c.fillStyle = i % 2 ? "#7e99a6" : "#87a0ac";
      c.fillRect(i * 89, y, 84, 512 - y);
      c.fillStyle = "#98aeb7";
      for (let j = y + 11; j < 512; j += 23) c.fillRect(i * 89, j, 84, 6);
    }
    // Hazy tree canopy and two landing buildings behind the cable stays.
    c.filter = "blur(6px)";
    for (let i = 0; i < 170; i++) {
      c.fillStyle = ["#64867b", "#759584", "#89a595"][i % 3];
      c.beginPath();
      c.arc((i * 137) % 2048, 388 + 53 * Math.sin(i * 7) + i * 0.65, 56, 0, 2 * Math.PI);
      c.fill();
    }
    c.filter = "none";
    for (const x of [0, 1640]) {
      c.fillStyle = "#566f7d";
      c.fillRect(x, 58, 408, 454);
      for (let i = 0; i < 6; i++) {
        c.fillStyle = "#849da3";
        c.fillRect(x, 78 + i * 76, 408, 49);
      }
    }
    c.fillStyle = "#48718bda";
    c.fillRect(408, 200, 1232, 128);
    c.fillStyle = "#4e6a7a";
    for (let i = 408; i < 1640; i += 77) c.fillRect(i, 200, 6, 128);
    c.fillRect(408, 278, 1232, 5);
    c.fillStyle = "#a9bdc2";
    for (let i = 408; i < 1640; i += 77) c.fillRect(i + 7, 212, 57, 6);
    c.fillStyle = "#364e60";
    for (const y of [193, 323]) c.fillRect(374, y, 1300, 14);
    c.lineWidth = 5;
    c.strokeStyle = "#405a69";
    for (const s of [-1, 1]) {
      const x = 1024 + s * 444;
      c.fillRect(x - 8, 48, 16, 280);
      for (let j = 1; j <= 4; j++) {
        c.beginPath();
        c.moveTo(x, 49);
        c.lineTo(x - s * 108 * j, 197);
        c.stroke();
      }
    }
  });
}

export function waveform() {
  return canvasMap(640, 320, (c) => {
    c.fillStyle = "#112738";
    c.fillRect(0, 0, 640, 320);
    c.strokeStyle = "#385264";
    for (let x = 0; x < 640; x += 40) for (let y = 0; y < 320; y += 40) c.strokeRect(x, y, 40, 40);
    c.strokeStyle = "#9cd6cf";
    c.lineWidth = 5;
    c.beginPath();
    for (let x = 0; x < 640; x++) c.lineTo(x, 160 + 92 * Math.tanh(4 * Math.sin(x / 31)) + 6 * Math.sin(x / 4));
    c.stroke();
  });
}
