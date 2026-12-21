import * as THREE from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { RoundedBoxGeometry } from "three/addons/geometries/RoundedBoxGeometry.js";
import { loadCast, type Cast, type Look } from "../arrival/cast";
import { InteriorLinework, SouthExit } from "./DataCenterScene";
import { DATACENTER_NPCS } from "./k8sMasteryData";
import { ROBOTICS_NPCS } from "./roboticsMasteryData";
import { LIVING_EQUATION_LESSONS, type LivingEquationLesson } from "./livingEquationEngine";
import { BUILTIN_DOC_SEMINARS, parsePackLessonsPayload, type DocSeminarLesson } from "./lectureSeminars";

export interface LectureProfessorSpec {
  id: string;
  name: string;
  role: string;
  defaultTopicId: string;
  accentHex: string;
}

export const LECTURE_PROFESSORS: LectureProfessorSpec[] = [
  { id: "ion", name: "Ion Stoica", role: "Ray 分散式系統", defaultTopicId: "doc-kuberay-01", accentHex: "#A3E635" },
  { id: "kelsey", name: "Kelsey Hightower", role: "K8s 控制平面原典", defaultTopicId: "doc-k8s-01", accentHex: "#5DDEFA" },
  { id: "tedrake", name: "Russ Tedrake", role: "機器人控制與方程式", defaultTopicId: "math-robotics-pid", accentHex: "#F2BE78" },
  { id: "karpathy", name: "Andrej Karpathy", role: "深度學習論文精讀", defaultTopicId: "math-focal-loss", accentHex: "#E9D5FF" },
  { id: "hutter", name: "Marco Hutter", role: "足式機器人動力學", defaultTopicId: "math-robotics-dynamics", accentHex: "#FDBA74" },
];

export interface LectureHallCallbacks {
  onOpenBoard: (topicId: string, professorId: string) => void;
  onNearProfessorChange?: (professorId: string | null) => void;
  onExitToStreet?: () => void;
  onSelectEcho?: () => void;
}

export interface LectureHallState {
  playerX: number;
  playerZ: number;
  cameraYaw: number;
  castReady: boolean;
  professorCount: number;
  activeProfessorId: string;
  nearProfessorId: string | null;
}

type Preview = { professorId: string; title: string; subtitle: string; mode: "doc" | "math" | "flow" };
type Point = THREE.Vector2;
const point = (x: number, z: number) => new THREE.Vector2(x, z);
const origin = point(0, 0);
const flankSlots: Point[] = [
  point(-8.2, -7.8),
  point(-4.2, -7.4),
  point(4.2, -7.4),
  point(8.2, -7.8),
];
const { clamp, smoothstep, degToRad, radToDeg } = THREE.MathUtils;
const font = '"PingFang TC", "Noto Sans TC", "Microsoft JhengHei", sans-serif';
const exitZ = 8.65;
const stageHeight = .35;
const boardZ = -11.4;
const boardY = 4.18;
const aisle = 2.8;
const front = -3.5, rear = 7.7; // Clear cross-aisles beyond the stepped platforms.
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

function flat(color: number, map: THREE.Texture | null = null) {
  return new THREE.MeshBasicMaterial({ color, map, toneMapped: false });
}

function finish(color: number, metalness = .12, roughness = .66) {
  return new THREE.MeshStandardMaterial({ color, metalness, roughness });
}

function panel(parent: THREE.Object3D, mat: THREE.Material, w: number, h: number, x: number, y: number, z: number) {
  const face = new THREE.Mesh(new THREE.PlaneGeometry(w, h), mat);
  face.position.set(x, y, z);
  parent.add(face);
  return face;
}

// Share buffers across the repeated slats, seat shells, tabletops and hardware.
class Joinery {
  private readonly unit = new THREE.BoxGeometry();
  private readonly batches = new Map<THREE.Material, Map<THREE.BufferGeometry, THREE.Matrix4[]>>();

  box(mat: THREE.Material, w: number, h: number, d: number, x: number, y: number, z: number,
    yaw = 0, tilt = 0, shape = this.unit) {
    let shapes = this.batches.get(mat);
    if (!shapes) this.batches.set(mat, shapes = new Map());
    let batch = shapes.get(shape);
    if (!batch) shapes.set(shape, batch = []);
    const matrix = new THREE.Matrix4().makeRotationFromEuler(new THREE.Euler(tilt, yaw, 0, "YXZ"));
    batch.push(matrix.scale(new THREE.Vector3(w, h, d)).setPosition(x, y, z));
  }

  mount(parent: THREE.Object3D) {
    this.batches.forEach((shapes, mat) => shapes.forEach((batch, shape) => {
      const mesh = new THREE.InstancedMesh(shape, mat, batch.length);
      batch.forEach((matrix, i) => mesh.setMatrixAt(i, matrix));
      parent.add(mesh);
    }));
  }
}

const formulae: Record<string, string> = {
  "math-robotics-pid": "u(t) = K_p e(t) + K_i ∫ e(τ) dτ + K_d e′(t)",
  "math-focal-loss": "FL(p_t) = −α_t (1 − p_t)^γ log(p_t)",
  "math-k8s-hpa": "N′ = ⌈ N × CPU / CPU_target ⌉",
  "math-llm-attention": "A = softmax( Q K^T / √d_k ) V",
  "math-robotics-dynamics": "τ = M(q) q″ + C(q, q′) q′ + g(q)",
  "math-materials-beam": "σ = M c / I",
  "math-fluid-drag": "P = ½ ρ C_D A v³",
  "math-robotics-fuzzy": "y* = ∫ y μ(y) dy / ∫ μ(y) dy",
};

function drawMathTokens(ctx: Chalk, raw: string, startX: number, baseY: number, mainSize: number) {
  let x = startX;
  const subSize = Math.round(mainSize * 0.56);
  const tokens = raw.split(/([A-Za-zα-ωΑ-Ω]+(?:_[A-Za-z0-9]+|\^[A-Za-z0-9γ]+))/g);
  for (const tok of tokens) {
    if (!tok) continue;
    const subMatch = /^([A-Za-zα-ωΑ-Ω]+)_([A-Za-z0-9]+)$/.exec(tok);
    const supMatch = /^([A-Za-zα-ωΑ-Ω]+)\^([A-Za-z0-9γ]+)$/.exec(tok);
    if (subMatch) {
      ctx.font = `italic ${mainSize}px Georgia, ${font}`;
      ctx.fillText(subMatch[1], x, baseY);
      x += ctx.measureText(subMatch[1]).width + 1;
      ctx.font = `italic ${subSize}px Georgia, ${font}`;
      ctx.fillText(subMatch[2], x, baseY + Math.round(mainSize * 0.18));
      x += ctx.measureText(subMatch[2]).width + 4;
    } else if (supMatch) {
      ctx.font = `italic ${mainSize}px Georgia, ${font}`;
      ctx.fillText(supMatch[1], x, baseY);
      x += ctx.measureText(supMatch[1]).width + 1;
      ctx.font = `italic ${subSize}px Georgia, ${font}`;
      ctx.fillText(supMatch[2], x, baseY - Math.round(mainSize * 0.36));
      x += ctx.measureText(supMatch[2]).width + 4;
    } else {
      ctx.font = `italic ${mainSize}px Georgia, ${font}`;
      ctx.fillText(tok, x, baseY);
      x += ctx.measureText(tok).width;
    }
  }
}

function lessonFor(opts: Preview, prof: LectureProfessorSpec) {
  const title = opts.title.trim();
  const lesson = LIVING_EQUATION_LESSONS.find(l => [l.id, l.title, l.shortTitle].includes(title));
  if (opts.mode === "math" && lesson) return lesson.id;
  if (opts.mode === "flow") {
    if (/DNS|Service/i.test(title)) return "flow-k8s-service-dns";
    if (/OOM|cgroup/i.test(title)) return "flow-pod-oom-cgroup";
    if (/機器人|閉迴路/.test(title) || prof.id === "tedrake") return "flow-robotics-control-loop";
    return "flow-k8s-control-plane";
  }
  return prof.defaultTopicId;
}

type Chalk = CanvasRenderingContext2D;
function stroke(ctx: Chalk, color: string, width: number, points: Point[]) {
  ctx.strokeStyle = color;
  ctx.lineWidth = width;
  ctx.beginPath();
  points.forEach(({ x, y }, i) => i ? ctx.lineTo(x, y) : ctx.moveTo(x, y));
  ctx.stroke();
}

function slate(map: THREE.CanvasTexture, label: string, heading: string, accent: string) {
  const ctx: Chalk = map.image.getContext("2d")!;
  const grad = ctx.createLinearGradient(0, 0, 220, 820);
  grad.addColorStop(0, "#213f49");
  grad.addColorStop(.42, "#132d37");
  grad.addColorStop(1, "#0d202a");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 1920, 820);
  ctx.fillStyle = "#c6f6ff23";
  for (let x = 40; x < 1920; x += 40) for (let y = 40; y < 820; y += 40) ctx.fillRect(x, y, 2, 2);
  ctx.fillStyle = accent;
  ctx.font = "600 62px " + font;
  ctx.fillText(label, 64, 100);
  ctx.fillStyle = "#f4fbff";
  ctx.font = "700 76px " + font;
  ctx.fillText(heading, 320, 102, 1520);
  stroke(ctx, "#84bbc37a", 3, [point(64, 142), point(1856, 142)]);
  ctx.lineJoin = "round";
  ctx.lineCap = "round";
  map.needsUpdate = true;
  return ctx;
}

const flowPaths: Record<string, string> = {
  "flow-k8s-control-plane": "kubectl  →  API Server  →  etcd",
  "flow-k8s-service-dns": "DNS  →  Service IP  →  Pod",
  "flow-pod-oom-cgroup": "Pod  →  cgroup  →  OOM Killer",
  "flow-robotics-control-loop": "感測器  →  控制器  →  致動器",
};

function drawNotes(map: THREE.CanvasTexture, opts: Preview, prof: LectureProfessorSpec, lesson: LivingEquationLesson,
  topic: string, doc?: DocSeminarLesson) {
  const ctx = slate(map, "主黑板", opts.title || prof.role, prof.accentHex);
  const math = opts.mode === "math";
  const beat = doc?.beats.find(b => b.heading === opts.subtitle) ?? doc?.beats[0];
  const rawHeading = math
    ? formulae[lesson.id]
    : flowPaths[topic] ?? (beat?.monitorTitle ?? prof.role).replace(/^[A-Z0-9\s-]+\s*·\s*/, "核心定義 · ");
  ctx.fillStyle = "#9df4ee";
  ctx.shadowBlur = 10;
  ctx.shadowColor = "#60efdf44";
  if (math) {
    drawMathTokens(ctx, rawHeading, 78, 290, 90);
  } else {
    ctx.font = "700 84px " + font;
    ctx.fillText(rawHeading, 78, 290, 1750);
  }
  ctx.shadowBlur = 0;
  const rawLines = math
    ? lesson.steps.map((s) => s.label.replace(/^步驟\s*\d+\s*·\s*/, ""))
    : (beat?.monitorCode.split("\n") ?? [])
        .map((l) => l.replace(/^#\s*/, "").trim())
        .filter((l) => l.length > 0 && !l.endsWith("：") && !l.endsWith(":"));
  if (!math && rawLines.length === 0 && opts.subtitle.trim()) rawLines.unshift(opts.subtitle.trim());
  rawLines.slice(0, 3).forEach((line, i) => {
    ctx.font = "600 50px " + font;
    ctx.fillStyle = prof.accentHex;
    ctx.fillText(String(i + 1).padStart(2, "0"), 80, 412 + 100 * i);
    ctx.fillStyle = "#eef6fa";
    ctx.font = "500 58px " + font;
    ctx.fillText(line, 206, 412 + 100 * i, 1620);
  });
}

function drawDocSchematicBoard(map: THREE.CanvasTexture, prof: LectureProfessorSpec, doc?: DocSeminarLesson) {
  const isKubeRay = doc?.packId === "kuberay-campaign" || prof.id === "ion";
  const heading = isKubeRay ? "KubeRay Operator 調和架構" : "Kubernetes 控制平面架構簡圖";
  const ctx = slate(map, "副黑板", heading, prof.accentHex);
  const nodes = isKubeRay
    ? [
        { x: 140, w: 360, title: "RayCluster CRD", sub: "宣告期望拓撲" },
        { x: 640, w: 420, title: "kuberay-operator", sub: "Watch → Diff → Reconcile" },
        { x: 1200, w: 540, title: "Head + GPU Workers", sub: "自動拉起與服務註冊" },
      ]
    : [
        { x: 110, w: 320, title: "kubectl", sub: "宣告期望狀態" },
        { x: 540, w: 400, title: "kube-apiserver", sub: "唯一驗證與協調入口" },
        { x: 1050, w: 300, title: "etcd", sub: "叢集真相庫" },
        { x: 1450, w: 360, title: "Worker Nodes", sub: "kubelet 啟動容器" },
      ];
  nodes.forEach((n, i) => {
    const y = 310;
    const h = 230;
    ctx.fillStyle = i === 1 ? "rgba(93, 222, 250, 0.16)" : "rgba(255, 255, 255, 0.05)";
    ctx.strokeStyle = i === 1 ? prof.accentHex : "#84bbc388";
    ctx.lineWidth = i === 1 ? 6 : 3.5;
    ctx.beginPath();
    ctx.roundRect(n.x, y, n.w, h, 24);
    ctx.fill();
    ctx.stroke();
    ctx.textAlign = "center";
    ctx.fillStyle = i === 1 ? prof.accentHex : "#f2f8fc";
    ctx.font = "700 54px " + font;
    ctx.fillText(n.title, n.x + n.w / 2, y + 98, n.w - 32);
    ctx.fillStyle = "#c8dbe8";
    ctx.font = "500 40px " + font;
    ctx.fillText(n.sub, n.x + n.w / 2, y + 174, n.w - 32);
    if (i < nodes.length - 1) {
      const next = nodes[i + 1];
      const x1 = n.x + n.w + 14;
      const x2 = next.x - 14;
      const midY = y + h / 2;
      stroke(ctx, prof.accentHex, 6, [point(x1, midY), point(x2 - 14, midY)]);
      ctx.fillStyle = prof.accentHex;
      ctx.beginPath();
      ctx.moveTo(x2, midY);
      ctx.lineTo(x2 - 26, midY - 16);
      ctx.lineTo(x2 - 26, midY + 16);
      ctx.closePath();
      ctx.fill();
    }
  });
  ctx.textAlign = "left";
  ctx.fillStyle = "#b8d0e0";
  ctx.font = "500 44px " + font;
  ctx.fillText(
    isKubeRay ? "點擊左下角「聚焦黑板上課」進入逐行原典精讀與互動提問" : "所有狀態讀寫統一經由 kube-apiserver 協調，點擊「聚焦黑板上課」開始精讀",
    110,
    672,
    1700,
  );
  map.needsUpdate = true;
  return [point(100, 400), point(200, 400)];
}

// Both plots sample the same lesson. The receding mesh sweeps one parameter
// while the illuminated point traces the default response without repainting the canvas.
function drawPlots(map: THREE.CanvasTexture, lesson: LivingEquationLesson, accent: string) {
  const ctx = slate(map, "副黑板", lesson.yLabel + "  ·  " + lesson.xLabel, accent);
  const params = Object.fromEntries(lesson.params.map(p => [p.key, p.defaultValue]));
  const sweep = lesson.params.find(p => p.key === lesson.animateParamKey) ?? lesson.params[0];
  const value = (u: number) => {
    const y = lesson.evalFn(lesson.xMin + u * (lesson.xMax - lesson.xMin), params);
    return clamp((y - lesson.yMin) / (lesson.yMax - lesson.yMin), 0, 1);
  };
  for (let i = 0; i <= 10; i++) {
    const x = 100 + i * 83;
    stroke(ctx, "#6894ad55", 2, [point(x, 185), point(x, 554)]);
  }
  for (let i = 0; i <= 5; i++) {
    const y = 554 - i * 73;
    stroke(ctx, "#6894ad55", 2, [point(100, y), point(930, y)]);
  }
  stroke(ctx, "#aecbd9", 5, [point(100, 180), point(100, 554), point(948, 554)]);
  if (lesson.targetY) {
    const y = 554 - 365 * (lesson.targetY.value - lesson.yMin) / (lesson.yMax - lesson.yMin);
    ctx.setLineDash([20, 16]);
    stroke(ctx, "#ffd48d", 4, [point(100, y), point(930, y)]);
    ctx.setLineDash([]);
  }
  const curve = Array.from({ length: 201 }, (_, i) => point(100 + 830 * i / 200, 554 - 365 * value(i / 200)));
  ctx.shadowColor = "#53efff99";
  ctx.shadowBlur = 14;
  stroke(ctx, "#70ecff", 10, curve);
  ctx.shadowBlur = 0;
  const min = Math.min(...lesson.familyValues), max = Math.max(...lesson.familyValues);
  let previous: Point[] = [];
  for (let row = 18; row >= 0; row--) {
    const v = row / 18;
    params[sweep.key] = min + (max - min) * v;
    const path = Array.from({ length: 45 }, (_, i) => {
      const u = i / 44;
      return point(1060 + u * 590 + v * 215, 505 + 94 * u - 135 * v - 198 * value(u));
    });
    if (previous.length) {
      ctx.beginPath();
      for (const p of [...path, ...previous.slice().reverse()]) ctx.lineTo(p.x, p.y);
      ctx.fillStyle = "#173944";
      ctx.fill();
      path.forEach((p, i) => stroke(ctx, "#77dae3a0", 2, [previous[i], p]));
    }
    stroke(ctx, row % 6 ? "#77dae3" : accent, row % 6 ? 3 : 5, path);
    previous = path;
  }
  return curve;
}

function grain(wood: boolean) {
  const map = canvasMap(512, 512);
  const ctx = map.image.getContext("2d")!;
  ctx.fillStyle = "#faf9f6";
  ctx.fillRect(0, 0, 512, 512);
  let seed = 13;
  const rand = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (let i = 0; i < (wood ? 1500 : 35000); i++) {
    ctx.fillStyle = wood ? "#56280812" : "#433f3510";
    ctx.fillRect(rand() * 512, rand() * 512, wood ? .9 : 2, wood ? rand() * 300 : 2);
  }
  if (!wood) {
    ctx.strokeStyle = "#58514b44";
    ctx.lineWidth = 2;
    ctx.strokeRect(0, 0, 512, 512);
  }
  map.wrapS = map.wrapT = THREE.RepeatWrapping;
  return map;
}

function softShadow() {
  const map = canvasMap(128, 128);
  const ctx = map.image.getContext("2d")!;
  const fade = ctx.createRadialGradient(64, 64, 0, 64, 64, 64);
  fade.addColorStop(0, "#071122c0");
  fade.addColorStop(.48, "#07112260");
  fade.addColorStop(1, "#07112200");
  ctx.fillStyle = fade;
  ctx.fillRect(0, 0, 128, 128);
  const mat = flat(0xffffff, map);
  mat.transparent = true;
  mat.depthWrite = false;
  return mat;
}

class Finishes {
  readonly steel = finish(0x889aab, .65, .38);
  readonly dark = finish(0x192432, .43, .46);
  readonly oak = finish(0xbe8251);
  readonly birch = finish(0xd59c65);
  readonly slate = finish(0x304153);
  readonly fabric = finish(0x365164, .02, .95);
  readonly shell = finish(0x283748);
  readonly floor = finish(0x354253, .02, .93);
  readonly riser = finish(0x354253, .04, .86);
  readonly glazing = finish(0x314c63, .32, .22);
  readonly lamp = flat(0xffdda6);
  readonly edge = flat(0xa6c9ff);
  readonly shadow = softShadow();
  readonly skylight = flat(0xffffff, canvasMap(512, 1536));

  constructor() {
    this.oak.map = this.birch.map = grain(true);
    this.floor.map = grain(false);
    this.floor.map.repeat.set(120, 120);
    // Soft pools of clerestory light taper into the shaded platform edges.
    const ctx = (this.skylight.map!.image as HTMLCanvasElement).getContext("2d")!;
    const fade = ctx.createLinearGradient(0, 0, 512, 0);
    fade.addColorStop(0, "#19233780");
    fade.addColorStop(.08, "#16233800");
    fade.addColorStop(.85, "#16233800");
    fade.addColorStop(1, "#17223785");
    ctx.fillStyle = fade;
    ctx.fillRect(0, 0, 512, 1536);
    ctx.transform(1, -.4, 0, 1, 0, 0);
    for (let i = 0; i < 6; i++) {
      const glow = ctx.createRadialGradient(220, 198 + i * 270, 0, 220, 198 + i * 270, 256);
      glow.addColorStop(0, "#fff1d6");
      glow.addColorStop(1, "#ffebc600");
      ctx.fillStyle = glow;
      ctx.fillRect(0, 94 + i * 270, 512, 208);
    }
    this.skylight.transparent = true;
    this.skylight.depthWrite = false;
  }

  theme(dark: boolean) {
    this.shell.color.setHex(dark ? 0x293749 : 0xcdcac0);
    this.floor.color.setHex(dark ? 0x384354 : 0xd3ccb9);
    this.riser.color.setHex(dark ? 0x344250 : 0xbab19d);
    this.fabric.color.setHex(dark ? 0x3a5264 : 0x5c7587);
    this.slate.color.setHex(dark ? 0x304153 : 0x4b5c6c);
    this.oak.color.setHex(dark ? 0xb67b50 : 0xba8455);
    this.birch.color.setHex(dark ? 0xd49b64 : 0xd2a472);
    this.glazing.color.setHex(dark ? 0x31495f : 0xaac8d9);
    this.glazing.emissive.setHex(dark ? 0x0d1720 : 0x2d383f);
    this.lamp.color.setHex(dark ? 0xe8c79a : 0xffebcd);
    this.edge.color.setHex(dark ? 0xa6c9ff : 0x5e89ab);
    this.shadow.opacity = dark ? 1 : .82;
    this.skylight.opacity = dark ? .025 : .04;
  }
}

function buildSide(parent: THREE.Group, side: number, f: Finishes) {
  const j = new Joinery();
  j.box(f.dark, .2, 9.5, 24, side * 14.1, 4.75, 0);
  for (let bay = 0; bay < 8; bay++) {
    const z = -10.5 + bay * 3;
    for (let i = 0; i < 12; i++) {
      j.box((i + bay) % 4 ? f.oak : f.birch, .14, 6.44, .17, side * 13.92, 3.78, z + (i - 5.5) * .236);
    }
    j.box(f.dark, .24, 8.66, .1, side * 13.88, 4.33, z - 1.5);
    j.box(f.glazing, .12, 1.42, 2.85, side * 13.93, 7.97, z);
    j.box(f.lamp, .06, .042, 2.78, side * 13.82, 7.07, z);
  }
  j.box(f.slate, .4, .52, 24, side * 13.85, .26, 0);
  j.box(f.steel, .37, .046, 24, side * 13.85, .53, 0);
  j.box(f.slate, .57, .16, 24, side * 13.8, 7.2, 0);
  j.box(f.shell, .78, .82, 24, side * 13.7, 9.09, 0);
  j.mount(parent);

  const map = canvasMap(256, 512);
  const ctx = map.image.getContext("2d")!;
  const wash = ctx.createLinearGradient(0, 0, 0, 512);
  wash.addColorStop(0, "#ffd29164");
  wash.addColorStop(.24, "#ffbf6b22");
  wash.addColorStop(1, "#ffb05300");
  ctx.fillStyle = wash;
  ctx.fillRect(0, 0, 256, 512);
  const light = flat(0xffffff, map);
  light.transparent = true;
  light.depthWrite = false;
  panel(parent, light, 24, 4, side * 13.84, 5.04, 0).rotation.y = -side * Math.PI / 2;
}

function buildEnvelope(roof: THREE.Group, south: THREE.Group, f: Finishes) {
  const ceiling = new Joinery(), doors = new Joinery();
  ceiling.box(f.shell, 28, .22, 24, 0, 9.6, 0);
  for (const side of [-1, 1]) {
    ceiling.box(f.dark, .48, .22, 24, side * 10.8, 9.37, 0);
    ceiling.box(f.glazing, 2.3, .09, 24, side * 9.2, 9.42, 0);
    for (let i = 0; i < 12; i++) {
      ceiling.box(f.slate, 13.8, .21, .1, side * 6.9, 9.23, i * 2 - 11);
    }
    doors.box(f.shell, 11, 1.1, .28, side * 8.5, .55, 12);
    for (let i = 0; i < 4; i++) {
      const x = side * (4.39 + i * 2.75);
      doors.box(f.glazing, 2.68, 7.8, .13, x, 5, 12);
      doors.box(f.dark, .1, 8.9, .31, x - side * 1.375, 4.45, 12);
      doors.box(f.oak, .17, 8.9, .16, x - side * 1.375, 4.45, 11.77);
    }
    doors.box(f.steel, .2, 4, .35, side * 3, 2, 11.86);
  }
  doors.box(f.shell, 28, .6, .32, 0, 9.2, 12);
  doors.box(f.glazing, 5.9, 4.8, .14, 0, 6.5, 12);
  doors.box(f.slate, 6.4, .25, .68, 0, 4, 11.9);
  doors.box(f.edge, 6, .03, .03, 0, 3.91, 11.54);
  doors.box(f.glazing, 6, 4, .18, 0, 2, 12.8);
  ceiling.mount(roof);
  doors.mount(south);
}

function buildSeats(parent: THREE.Group, f: Finishes, side: number) {
  const j = new Joinery();
  const top = new RoundedBoxGeometry(3.13, .105, .89, 3, .05);
  const seat = new RoundedBoxGeometry(.72, .135, .6, 2, .065);
  const back = new RoundedBoxGeometry(.73, .71, .145, 3, .072);
  for (let row = 0; row < 3; row++) {
    const z = -1.45 + row * 3.5, level = .19 + row * .36;
    j.box(f.riser, 10.45, level, 3.5, side * 8.025, level / 2, z);
    j.box(f.oak, .055, level, 3.48, side * 2.83, level / 2, z);
    j.box(f.steel, .074, .035, 3.46, side * 2.84, level, z);
    j.box(f.lamp, .012, .028, 2.9, side * 2.798, level - .065, z);
    j.box(f.dark, 10.38, .09, .032, side * 8.025, level - .05, z - 1.74);
    // Three shallow facets point each pair of writing places at the stage.
    for (let section = 0; section < 3; section++) {
      const x = side * (4.72 + section * 3.16);
      const angle = side * (.04 + section * .09);
      const deskZ = z - .28 - section * section * .115;
      const local = (dx: number, dz: number) => point(dx, dz).rotateAround(origin, -angle).add(point(x, deskZ));
      const part = (mat: THREE.Material, w: number, h: number, d: number, dx: number, dy: number, dz: number,
        tilt = 0, geometry?: THREE.BoxGeometry) => {
        const p = local(dx, dz);
        j.box(mat, w, h, d, p.x, level + dy, p.y, angle, tilt, geometry);
      };
      part(f.slate, 1, 1, 1, 0, .83, 0, 0, top);
      part(f.birch, 3.07, .07, .86, 0, .75, 0);
      part(f.oak, 3, .44, .075, 0, .5, -.335);
      part(f.dark, 2.99, .045, .07, 0, .88, -.355);
      part(f.lamp, 2.84, .014, .025, 0, .906, -.348);
      for (const s of [-1, 1]) {
        part(f.dark, .108, .74, .58, s * 1.32, .37, 0);
        part(f.steel, .16, .048, .68, s * 1.32, .024, 0);
        const dx = s * .775;
        part(f.dark, .56, .052, .5, dx, .028, .85);
        part(f.steel, .125, .44, .14, dx, .24, .85);
        part(f.fabric, 1, 1, 1, dx, .475, .85, 0, seat);
        part(f.dark, .14, .61, .107, dx, .65, 1.125);
        part(f.oak, 1, 1, 1, dx, .897, 1.147, .13, back);
        part(f.fabric, .93, .91, .88, dx, .916, 1.075, .13, back);
        part(f.dark, .62, .045, .03, dx, .793, 1.217, .13);
        part(f.shadow, 1.52, .002, 1.94, dx, .008, .49);
      }
    }
  }
  j.box(f.dark, .055, .008, 10.65, side * 2.6, .005, 2.05);
  j.box(f.steel, .014, .012, 10.65, side * 2.57, .006, 2.05);
  j.mount(parent);
}

function buildStage(parent: THREE.Group, f: Finishes) {
  const j = new Joinery();
  j.box(f.shell, 28, 9.5, .25, 0, 4.75, -12);
  j.box(f.dark, 21.6, 4.56, .25, 0, boardY, -11.77);
  for (const s of [-1, 1]) {
    for (let i = 0; i < 12; i++) {
      j.box(i % 4 ? f.oak : f.birch, .166, 8.58, .3, s * (10.95 + i * .24), 4.64, -11.68);
    }
    j.box(f.lamp, .044, 7.8, .06, s * 10.77, 4.48, -11.55);
    j.box(f.slate, .09, 9.25, .15, s * 10.63, 4.63, -11.57);
  }
  for (let i = 0; i < 7; i++) j.box(f.slate, .024, 3, .062, (i - 3) * 3, 7.72, -11.85);
  j.box(f.dark, 21.49, .26, .78, 0, boardY + 2.52, -11.54);
  j.box(f.birch, 21.5, .08, .81, 0, boardY + 2.66, -11.54);
  j.box(f.riser, 26.9, stageHeight, 5.6, 0, stageHeight / 2, -9.2);
  j.box(f.oak, 26.9, .22, .09, 0, .18, -6.435);
  j.box(f.dark, 26.9, .07, .09, 0, .315, -6.43);
  j.box(f.lamp, 26.25, .022, .03, 0, .276, -6.379);
  const desk = new RoundedBoxGeometry(2.84, .11, .57, 3, .05);
  for (const p of flankSlots) {
    const z = p.y + .54;
    j.box(f.slate, 1, 1, 1, p.x, 1.12, z, 0, 0, desk);
    j.box(f.oak, 2.63, .3, .06, p.x, .92, z + .18);
    for (const side of [-1, 1]) j.box(f.dark, .09, .76, .38, p.x + side * 1.2, .73, z);
    j.box(f.steel, 2.71, .028, .52, p.x, 1.06, z);
    // Compact seminar binder & desk tablet so every faculty seat looks lived-in
    j.box(f.dark, .52, .035, .34, p.x - .62, 1.192, z - .02);
    j.box(f.edge, .46, .012, .28, p.x - .62, 1.212, z - .02);
    j.box(f.birch, .38, .048, .28, p.x + .68, 1.198, z + .02, .12);
    j.box(f.shadow, 3.7, .002, 1.33, p.x, .358, z);
  }
  // Sleek low-profile architectural lectern (~1.16m) so active professor's torso & gestures stay commanding!
  j.box(f.dark, 1.38, .06, .74, 0, .38, -7.12);
  j.box(f.oak, .96, .74, .38, 0, .78, -7.12);
  j.box(f.slate, .66, .74, .05, 0, .79, -6.92);
  j.box(f.edge, .026, .62, .022, -.29, .79, -6.88);
  j.box(f.steel, 1.36, .058, .58, 0, 1.14, -7.14);
  j.box(f.dark, 1.42, .072, .6, 0, 1.19, -7.14);
  j.box(f.dark, .78, .05, .38, 0, 1.26, -7.16, 0, -.26);
  j.box(f.edge, .7, .01, .32, 0, 1.292, -7.17, 0, -.26);
  j.mount(parent);
}

function mountBoard(parent: THREE.Group, x: number, f: Finishes, map: THREE.CanvasTexture) {
  const frame = new THREE.Group();
  frame.position.set(x, boardY, boardZ);
  parent.add(frame);
  const w = 4.97, h = 2.22, cut = .124;
  const shape = new THREE.Shape([
    point(-w + cut, -h), point(w - cut, -h), point(w, -h + cut), point(w, h - cut),
    point(w - cut, h), point(-w + cut, h), point(-w, h - cut), point(-w, -h + cut),
  ]);
  shape.closePath();
  const surround = new THREE.Mesh(new THREE.ExtrudeGeometry(shape, {
    depth: .185, bevelSize: .026, bevelThickness: .025, bevelSegments: 2,
  }).center(), f.steel);
  surround.position.z = -.167;
  frame.add(surround);
  panel(frame, f.dark, 9.74, 4.24, 0, 0, -.04);
  panel(frame, flat(0xffffff, map), 9.6, 4.1, 0, 0, 0);
  const j = new Joinery();
  j.box(f.edge, 9.57, .023, .035, 0, 2.105, .012);
  j.box(f.dark, 9.41, .077, .3, 0, -2.11, .08);
  j.box(f.steel, 9.43, .049, .028, 0, -2.075, .22);
  j.box(f.birch, .33, .069, .15, 3.65, -2.035, .087);
  j.box(f.edge, .14, .026, .028, 3.25, -2.054, .122);
  j.mount(frame);
  return frame;
}

function paintNameplate(map: THREE.CanvasTexture, prof: LectureProfessorSpec, isActive: boolean) {
  const ctx = map.image.getContext("2d")!;
  ctx.clearRect(0, 0, 864, 218);
  ctx.fillStyle = isActive ? "#0d2236f5" : "#0b1b2beb";
  ctx.fillRect(0, 0, 864, 218);
  ctx.fillStyle = prof.accentHex;
  ctx.fillRect(0, 0, 14, 218);
  ctx.strokeStyle = isActive ? prof.accentHex + "aa" : "#88c0d048";
  ctx.lineWidth = isActive ? 6 : 4;
  ctx.strokeRect(3, 3, 858, 212);
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.font = "700 66px " + font;
  ctx.fillStyle = "#ffffff";
  ctx.fillText(prof.name, 440, 68, 784);
  ctx.font = "700 60px " + font;
  ctx.fillStyle = prof.accentHex;
  ctx.fillText(isActive ? `主講 · ${prof.role}` : prof.role, 440, 156, 784);
  map.needsUpdate = true;
}

function nameplate(prof: LectureProfessorSpec) {
  const map = canvasMap(864, 218);
  paintNameplate(map, prof, false);
  const tag = new THREE.Sprite(new THREE.SpriteMaterial({ map, depthWrite: false, toneMapped: false }));
  tag.scale.set(3.04, .76, 1);
  tag.position.y = 2.58;
  tag.renderOrder = 2;
  return tag;
}

class Actor {
  readonly root = new THREE.Group();
  readonly tag?: THREE.Sprite;
  readonly hit = new THREE.Mesh(new THREE.CylinderGeometry(.47, .47, 2.04, 12), new THREE.MeshBasicMaterial({ visible: false }));
  handle?: ReturnType<Cast["make"]>;
  private head?: THREE.Object3D;
  private arm?: THREE.Object3D;
  private phase = 0;
  facing = Math.PI;

  constructor(readonly pos: Point, shadow: THREE.Material, readonly prof?: LectureProfessorSpec) {
    panel(this.root, shadow, 1.36, 1.06, 0, .018, 0).rotation.x = -Math.PI / 2;
    this.hit.position.y = 1.02;
    this.root.add(this.hit);
    if (prof) {
      this.tag = nameplate(prof);
      this.root.add(this.tag);
    }
    this.place();
  }

  place() {
    this.root.position.set(this.pos.x, this.prof ? stageHeight : 0, this.pos.y);
    this.root.rotation.y = this.prof ? -this.pos.x * .037 : this.facing;
  }

  dress(cast: Cast, outfit?: Look) {
    const look = outfit ? cast.restore({ ...cast.restore(null, false), ...outfit }, false) : cast.restore(null, true);
    const handle = cast.make(look, !outfit);
    this.undress();
    this.handle = handle;
    if (this.prof) handle.root.scale.setScalar(1.12);
    this.root.add(handle.root);
    handle.pose(0, false);
    // The campus rig exposes pivot groups relative to its scaled body.
    // Other providers can omit either joint and retain their own idle pose.
    if (this.prof) {
      const joints = handle.root.children.find(c => c instanceof THREE.Group && c.children.length > 3)?.children ?? [];
      this.head = joints.find(c => c instanceof THREE.Group && c.position.y > 1.4 && c.position.x === 0);
      this.arm = joints.find(c => c instanceof THREE.Group && c.position.x > .1 && Math.abs(c.position.y - 1.33) < .05);
    }
  }

  teach(turn: number, reach: number, nod: number) {
    this.root.rotation.y = -this.pos.x * .037 + turn;
    if (this.head) this.head.rotation.set(.06 + nod, turn * .58, .012);
    if (this.arm) this.arm.rotation.set(.1 - reach, 0, reach * .56);
  }

  walk(dt: number, moved: number) {
    const turn = this.facing - this.root.rotation.y;
    this.root.rotation.y += Math.atan2(Math.sin(turn), Math.cos(turn)) * (1 - Math.exp(-15 * dt));
    this.root.position.set(this.pos.x, 0, this.pos.y);
    this.phase += moved * 1.65;
    this.handle?.pose(this.phase, moved > .001);
  }

  undress() {
    this.handle?.root.removeFromParent();
    this.handle?.dispose();
    this.handle = undefined;
    this.head = this.arm = undefined;
  }
}

// The two cross-aisles and the centre form an H. Keep a shoulder's clearance
// around the timber edges even when a click lands on a desk or the stage.
const clearance = aisle - .3;
function safePoint(p: Point) {
  p.y = clamp(p.y, -5.85, 11.38);
  const width = p.y > front && p.y < rear ? clearance : 13;
  p.x = clamp(p.x, -width, width);
  return p;
}

function route(start: Point, end: Point) {
  const path: Point[] = [];
  if (Math.max(start.y, end.y) > front && Math.min(start.y, end.y) < rear) {
    for (const p of [start, end]) {
      if (Math.abs(p.x) > clearance) path.push(point(Math.sign(p.x) * clearance, p.y <= front ? front : rear));
    }
  }
  path.push(end);
  return path;
}

export class LectureHallScene {
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(46.5, 1, .06, 180);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly hemi = new THREE.HemisphereLight(0xdbeafe, 0x716151);
  private readonly key = new THREE.DirectionalLight(0xffefda);
  private readonly fill = new THREE.DirectionalLight(0xc1ddff);
  private readonly stageLight = new THREE.PointLight(0xffe4c0, 22, 15);
  private readonly f = new Finishes();
  private readonly north = new THREE.Group();
  private readonly sides = [new THREE.Group(), new THREE.Group()];
  private readonly roof = new THREE.Group();
  private readonly south = new THREE.Group();
  private readonly seats = [new THREE.Group(), new THREE.Group()];
  private readonly main = canvasMap(1920, 820);
  private readonly aux = canvasMap(1920, 820);
  private readonly boards: THREE.Group[];
  private readonly probe = new THREE.Mesh(new THREE.CircleGeometry(.072, 24), flat(0xffdb8f));
  private curve: Point[] = [];
  private readonly threshold = new InteriorLinework();
  private exitMatMesh?: THREE.Mesh<THREE.PlaneGeometry, THREE.MeshBasicMaterial>;
  private readonly exit = new SouthExit(0);
  private readonly exitOffset: number;
  private graceUntil = 0;
  private exited = false;
  private readonly player = new Actor(point(0, 6.85), this.f.shadow);
  private readonly echo = new Actor(point(-1.07, 7.4), this.f.shadow);
  private readonly professors = LECTURE_PROFESSORS.map((p, i) =>
    new Actor((p.id === "tedrake" ? point(0, -7.55) : flankSlots[i % flankSlots.length]).clone(), this.f.shadow, p),
  );
  private readonly actors = [this.player, this.echo, ...this.professors];
  private cast?: Cast;
  private outfitId = "academy-cadet";
  private active = LECTURE_PROFESSORS.find((p) => p.id === "tedrake") ?? LECTURE_PROFESSORS[0];
  private topic = this.active.defaultTopicId;
  private preview?: Preview;
  private documents = BUILTIN_DOC_SEMINARS;
  private requestedPack = false;
  private near: string | null = null;
  private path: Point[] = [];
  private podium?: { open: boolean; professor?: LectureProfessorSpec };
  private yaw = 0;
  private pitch = .335;
  private distance = 9.85;
  private readonly keys = new Set<string>();
  private readonly events = new AbortController();
  private readonly resize: ResizeObserver;
  private readonly raycaster = new THREE.Raycaster();
  private drag?: { id: number; x: number; y: number; moved: boolean };
  private inputEnabled = true;
  private overlayPaused = false;
  private disposed = false;
  private raf = 0;
  private lastTime = performance.now();

  constructor(host: HTMLElement, private callbacks: LectureHallCallbacks) {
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

    this.key.position.set(-9, 15, 7);
    this.fill.position.set(12, 7, -7);
    this.stageLight.position.set(0, 5.2, -5);
    this.scene.add(this.hemi, this.key, this.fill, this.stageLight, this.north, this.south, this.roof, ...this.seats,
      ...this.sides, ...this.actors.map(a => a.root));
    panel(this.scene, this.f.floor, 360, 360, 0, 0, 0).rotation.x = -Math.PI / 2;
    const wash = panel(this.scene, this.f.skylight, 5.6, 10.5, 0, .004, 2.05);
    wash.rotation.x = -Math.PI / 2;
    wash.renderOrder = -1;
    this.sides.forEach((wall, i) => buildSide(wall, i ? 1 : -1, this.f));
    buildEnvelope(this.roof, this.south, this.f);
    this.seats.forEach((wing, i) => buildSeats(wing, this.f, i ? 1 : -1));
    buildStage(this.north, this.f);
    this.boards = [mountBoard(this.north, -5.3, this.f, this.main), mountBoard(this.north, 5.3, this.f, this.aux)];
    this.boards[1].add(this.probe);

    // Translate the shared data-centre stencil and crossing test together.
    const sill = new THREE.Scene();
    this.threshold.threshold(sill, 0);
    const mat = sill.children[0] as THREE.Mesh<THREE.PlaneGeometry, THREE.MeshBasicMaterial>;
    this.exitOffset = mat.position.z - exitZ;
    mat.position.z = exitZ;
    this.exitMatMesh = mat;
    this.scene.add(mat);
    this.resetExit();
    this.applyTheme(true);
    this.setActiveLecturePreview({ professorId: this.active.id, title: LIVING_EQUATION_LESSONS[0].title,
      subtitle: "e(t) = q* − q(t)", mode: "math" });

    const fit = () => {
      const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
      this.camera.aspect = w / h;
      this.camera.fov = radToDeg(2 * Math.atan(Math.tan(degToRad(46.5 / 2)) * Math.max(1, 1.55 / this.camera.aspect)));
      this.camera.updateProjectionMatrix();
      renderer.setSize(w, h, false);
      this.updateCamera();
    };
    this.resize = new ResizeObserver(fit);
    this.resize.observe(host);
    fit();
    this.bindEvents();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then(cast => {
      if (this.disposed) return;
      this.cast = cast;
      this.applyOutfitAccent(this.outfitId);
      this.echo.dress(cast);
      for (const actor of this.professors) {
        const prof = actor.prof!;
        const npc = [...DATACENTER_NPCS, ...ROBOTICS_NPCS].find(n => n.id === "master-" + prof.id);
        actor.dress(cast, {
          gender: "Man", height: 182, age: "Adult", jacket: "Bomber", hair: "Undercut", fabric: "#463e64",
          bag: "None", hand: "Free", ...npc?.appearance, accent: prof.accentHex,
        });
        actor.teach(0, actor.prof === this.active ? .55 : 0, 0);
      }
    }).catch(error => console.warn("Lecture hall character load failed", error));
  }

  public applyTheme(dark: boolean): void {
    this.f.theme(dark);
    this.threshold.applyTheme(dark);
    this.scene.background = new THREE.Color(dark ? 0x273747 : 0xd7e5ef);
    this.scene.environmentIntensity = dark ? .48 : .54;
    this.hemi.color.setHex(dark ? 0xd3e4ff : 0xfff8ea);
    this.hemi.groundColor.setHex(dark ? 0x716151 : 0xb6b6b3);
    this.hemi.intensity = dark ? 1.42 : 1.67;
    this.key.intensity = dark ? 1.34 : 1.68;
    this.fill.intensity = dark ? .78 : .94;
    this.stageLight.intensity = dark ? 22 : 14;
    this.renderer.toneMapping = dark ? THREE.NoToneMapping : THREE.LinearToneMapping;
    this.renderer.toneMappingExposure = dark ? 1 : .82;
    // Repaint South Exit floor stencil so Light Mode stays calm architectural mist instead of dark charcoal slab
    const map = this.exitMatMesh?.material.map as THREE.CanvasTexture | undefined;
    if (map) {
      const ctx = (map.image as HTMLCanvasElement).getContext("2d")!;
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.clearRect(0, 0, 960, 248);
      ctx.scale(4, 4);
      ctx.fillStyle = dark ? "#1c2b3b" : "#e5e0d4";
      ctx.fillRect(0, 0, 240, 62);
      ctx.strokeStyle = dark ? "#71889a" : "#7b8a97";
      ctx.lineWidth = 1.2;
      ctx.strokeRect(.6, .6, 238.8, 60.8);
      ctx.font = "600 24px " + font;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillStyle = dark ? "#d3dfe7" : "#344657";
      ctx.fillText("返回學院大道", 120, 23);
      ctx.beginPath();
      ctx.moveTo(108, 43);
      ctx.lineTo(120, 50);
      ctx.lineTo(132, 43);
      ctx.lineWidth = 2;
      ctx.strokeStyle = dark ? "#a0b7c6" : "#5a6e80";
      ctx.stroke();
      ctx.restore();
      map.needsUpdate = true;
    }
  }

  public setInputEnabled(enabled: boolean): void {
    this.inputEnabled = enabled;
    if (!enabled) this.cancelInput();
  }

  public setOverlayPaused(paused: boolean): void {
    this.overlayPaused = paused;
    if (paused) this.cancelInput();
    else this.lastTime = performance.now();
  }

  public applyOutfitAccent(outfitId: string): void {
    this.outfitId = outfitId;
    if (this.cast) this.player.dress(this.cast, outfits[outfitId] ?? outfits["academy-cadet"]);
  }

  public setActiveLecturePreview(opts: Preview): void {
    const prof = LECTURE_PROFESSORS.find(p => p.id === opts.professorId) ?? this.active;
    this.active = prof;
    this.preview = opts;
    // The board publishes titles, not IDs. Live pack lessons can have different
    // titles from the offline editions, so index the pack only if needed.
    const doc = opts.mode === "doc" ? this.documents.find(d =>
      [d.id, d.shortTitle, d.title].includes(opts.title.trim())) : undefined;
    this.topic = doc?.id ?? lessonFor(opts, prof);
    if (opts.mode === "doc" && !doc && !this.requestedPack) {
      this.requestedPack = true;
      void fetch("/api/lecture/pack-lessons", { signal: this.events.signal })
        .then(r => r.ok ? r.json() : null)
        .then(data => {
          if (this.disposed || !data) return;
          this.documents = [...parsePackLessonsPayload(data), ...BUILTIN_DOC_SEMINARS];
          if (this.preview?.mode === "doc") this.setActiveLecturePreview(this.preview);
        })
        .catch(() => { /* Retain the offline catalog and professor defaults. */ });
    }
    const lesson = LIVING_EQUATION_LESSONS.find(l => l.id === this.topic)
      ?? LIVING_EQUATION_LESSONS.find(l => l.id === (prof.id === "tedrake" ? "math-robotics-pid" : "math-k8s-hpa"))!;
    drawNotes(this.main, opts, prof, lesson, this.topic, doc);
    if (opts.mode === "math") {
      this.curve = drawPlots(this.aux, lesson, prof.accentHex);
      this.probe.visible = true;
    } else {
      this.curve = drawDocSchematicBoard(this.aux, prof, doc);
      this.probe.visible = false;
    }
    let flankIdx = 0;
    for (const actor of this.professors) {
      const pSpec = actor.prof!;
      const isActive = pSpec.id === prof.id;
      actor.pos.copy(isActive ? point(0, -7.55) : flankSlots[flankIdx++ % flankSlots.length]);
      actor.place();
      actor.teach(0, isActive ? .55 : 0, 0);
      const tagMap = actor.tag?.material.map as THREE.CanvasTexture | undefined;
      if (tagMap) paintNameplate(tagMap, pSpec, isActive);
    }
    this.updateNear();
  }

  public walkToPodium(professorId?: string): void {
    const actor = this.professors.find(a => a.prof!.id === professorId);
    this.path = route(this.player.pos, point(clamp(actor?.pos.x ?? 0, -2.2, 2.2), -4.5));
    this.podium = { open: false };
  }

  private approach(professor?: LectureProfessorSpec) {
    this.walkToPodium(professor?.id);
    this.podium = { open: true, professor };
  }

  private shoulder() {
    const { facing, pos } = this.player;
    const forward = point(Math.sin(facing), Math.cos(facing));
    const left = point(forward.y, -forward.x);
    const target = safePoint(pos.clone().addScaledVector(left, 1.07).addScaledVector(forward, -.55));
    return target.distanceTo(pos) > .7 ? target : safePoint(pos.clone().addScaledVector(left, -1.07));
  }

  private updateNear() {
    let nearest: string | null = null, distance = 4.45;
    for (const actor of this.professors) {
      const d = actor.pos.distanceTo(this.player.pos);
      if (d < distance) {
        nearest = actor.prof!.id;
        distance = d;
      }
    }
    if (nearest === this.near) return;
    this.near = nearest;
    this.callbacks.onNearProfessorChange?.(nearest);
  }

  private resetExit() {
    this.exit.reset();
    this.exited = false;
    this.graceUntil = performance.now() + 900;
  }

  private move(dt: number, now: number) {
    const held = (code: string) => Number(this.keys.has(code));
    this.yaw += (held("ArrowLeft") - held("ArrowRight")) * 2.2 * dt;
    this.pitch = clamp(this.pitch + (held("ArrowUp") - held("ArrowDown")) * 1.3 * dt, .16, 1.05);
    const direction = point(held("KeyD") - held("KeyA"), held("KeyS") - held("KeyW"));
    direction.normalize().rotateAround(origin, -this.yaw);
    const manual = direction.lengthSq() > 0;
    if (manual) {
      this.podium = undefined;
      this.path.length = 0;
    }
    const { player, echo } = this;
    const pos = player.pos, start = pos.clone();
    let budget = (held("ShiftLeft") || held("ShiftRight") ? 11.5 : 7.4) * dt;
    while (budget > 0 && (manual || this.path.length)) {
      const step = Math.min(.12, budget);
      const prevZ = pos.y;
      if (manual) {
        pos.x = clamp(pos.x + direction.x * step, -13, 13);
        const z = clamp(pos.y + direction.y * step, -5.85, 11.38);
        if (pos.y > front && pos.y < rear) pos.x = clamp(pos.x, -clearance, clearance);
        if (Math.abs(pos.x) <= clearance || z <= front || z >= rear) pos.y = z;
      } else {
        const target = this.path[0], distance = pos.distanceTo(target);
        if (distance <= step) {
          pos.copy(target);
          this.path.shift();
        } else pos.lerp(target, step / distance);
      }
      budget -= step;
      // Hold at the north edge during entry grace so a held S still crosses it.
      if (now < this.graceUntil && Math.abs(pos.x) <= 1.2 && prevZ < exitZ - .31 && pos.y >= exitZ - .31) {
        pos.y = exitZ - .315;
        if (!manual && !this.path.length) this.path.push(point(pos.x, exitZ));
        break;
      }
      if (!this.exited && now >= this.graceUntil && prevZ < exitZ - .31 && Math.abs(pos.x) <= 1.2 &&
        this.exit.crossed(prevZ + this.exitOffset, point(pos.x, pos.y + this.exitOffset), pos.y > prevZ, now)) {
        this.exited = true;
        this.cancelInput();
        this.callbacks.onExitToStreet?.();
        return;
      }
    }
    const moved = start.distanceTo(pos);
    if (moved > .001) player.facing = Math.atan2(pos.x - start.x, pos.y - start.y);
    const arrived = !this.path.length && this.podium;
    if (arrived) {
      player.facing = Math.PI;
      this.podium = undefined;
    }
    player.walk(dt, moved);
    const before = echo.pos.clone();
    const follow = route(echo.pos, this.shoulder())[0];
    echo.pos.lerp(follow, 1 - Math.exp(-10 * dt));
    if (echo.pos.distanceTo(follow) < .015) echo.pos.copy(follow);
    echo.facing = player.facing;
    echo.walk(dt, before.distanceTo(echo.pos));
    this.threshold.updateThreshold(point(pos.x, pos.y + this.exitOffset));
    this.updateNear();
    if (arrived && arrived.open && !this.disposed) {
      const prof = arrived.professor;
      this.callbacks.onOpenBoard(prof?.defaultTopicId ?? this.topic, prof?.id ?? this.active.id);
    }
  }

  private updateCamera() {
    const camera = this.camera;
    const { x, y: z } = this.player.pos;
    const horizontal = Math.cos(this.pitch) * this.distance;
    const overview = smoothstep(this.distance, 6, 9.85) * smoothstep(this.pitch, .16, .335);
    const approach = (1 - smoothstep(z, -4.5, 6)) * smoothstep(Math.cos(this.yaw), .45, 1);
    const lift = overview * (1.68 - approach * 1.34);
    camera.position.set(x + Math.sin(this.yaw) * horizontal, 1.65 + lift + Math.sin(this.pitch) * this.distance,
      z + Math.cos(this.yaw) * horizontal);
    camera.lookAt(x, 1.65 + lift + approach * 1.04, z);
    camera.updateMatrixWorld();
    this.south.visible = camera.position.z < 11.5;
    this.north.visible = camera.position.z > -11.05;
    this.sides[0].visible = camera.position.x > -13.36;
    this.sides[1].visible = camera.position.x < 13.36;
    this.roof.visible = camera.position.y < 9.1;
    // Looking across a bank from a low angle should never bury the walker.
    const eye = point(camera.position.x, camera.position.z);
    const sight = this.player.pos.clone().lerp(eye, Math.min(1, 2.22 / camera.position.y));
    this.seats.forEach((wing, i) => {
      const side = i ? 1 : -1;
      wing.visible = side * sight.x < aisle || sight.y < front || sight.y > rear;
    });

    const occupied: THREE.Box2[] = [];
    const tags = this.professors.slice().sort((a, b) => a.pos.distanceToSquared(eye) - b.pos.distanceToSquared(eye));
    for (const actor of tags) {
      const tag = actor.tag!;
      const center = actor.root.position.clone().add(tag.position).applyMatrix4(camera.matrixWorldInverse);
      const size = point(tag.scale.x * camera.projectionMatrix.elements[0], tag.scale.y * camera.projectionMatrix.elements[5]);
      size.divideScalar(Math.max(.01, -center.z));
      const inFront = center.z < -.1;
      center.applyMatrix4(camera.projectionMatrix);
      const rect = new THREE.Box2().setFromCenterAndSize(point(center.x, center.y), size);
      tag.visible = inFront && !occupied.some(other => other.intersectsBox(rect));
      if (tag.visible) occupied.push(rect);
    }
  }

  private pick(e: PointerEvent) {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = point((e.clientX - rect.left) * 2 / rect.width - 1, 1 - (e.clientY - rect.top) * 2 / rect.height);
    const ray = this.raycaster;
    ray.setFromCamera(ndc, this.camera);
    const targets: THREE.Object3D[] = [this.echo.hit];
    for (const a of this.professors) {
      targets.push(a.hit);
      if (a.tag!.visible) targets.push(a.tag!);
    }
    if (this.north.visible) targets.push(...this.boards);
    const hit = ray.intersectObjects(targets, true)[0];
    if (hit) {
      if (hit.object === this.echo.hit) return "echo";
      const actor = this.professors.find(a => a.hit === hit.object || a.tag === hit.object);
      return actor?.prof ?? "board";
    }
    const p = ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0)), new THREE.Vector3());
    if (p && Math.abs(p.x) <= 14 && Math.abs(p.z) <= 12) return safePoint(point(p.x, p.z));
  }

  private cancelInput() {
    this.keys.clear();
    this.path = [];
    this.podium = undefined;
    this.drag = undefined;
    this.renderer.domElement.style.cursor = "";
  }

  private bindEvents() {
    const options = { signal: this.events.signal };
    const canvas = this.renderer.domElement;
    const movement = ["KeyW", "KeyA", "KeyS", "KeyD"];
    const controls = new Set([...movement, "ShiftLeft", "ShiftRight", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]);
    window.addEventListener("keydown", e => {
      if (!this.inputEnabled || this.overlayPaused) return;
      if (!controls.has(e.code) || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
      if (e.code.startsWith("Arrow")) e.preventDefault();
      this.keys.add(e.code);
      if (movement.includes(e.code)) {
        this.path = [];
        this.podium = undefined;
      }
    }, options);
    window.addEventListener("keyup", e => this.keys.delete(e.code), options);
    window.addEventListener("blur", () => this.cancelInput(), options);
    canvas.addEventListener("pointerdown", e => {
      if (!this.inputEnabled || this.overlayPaused) return;
      if (e.button !== 0 || this.drag) return;
      this.drag = { id: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
      canvas.setPointerCapture(e.pointerId);
    }, options);
    canvas.addEventListener("pointermove", e => {
      if (!this.inputEnabled || this.overlayPaused) return;
      const drag = this.drag;
      if (!drag) {
        const hit = this.pick(e);
        canvas.style.cursor = hit && !(hit instanceof THREE.Vector2) ? "pointer" : "";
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
      if (!this.inputEnabled || this.overlayPaused) return;
      if (drag.moved || Math.hypot(e.clientX - drag.x, e.clientY - drag.y) >= 6) return;
      const hit = this.pick(e);
      if (hit === "echo") this.callbacks.onSelectEcho?.();
      else if (hit === "board") this.approach();
      else if (hit instanceof THREE.Vector2) {
        this.podium = undefined;
        this.path = route(this.player.pos, hit);
      } else if (hit) this.approach(hit);
    }, options);
    canvas.addEventListener("lostpointercapture", () => { this.drag = undefined; }, options);
    canvas.addEventListener("wheel", e => {
      if (!this.inputEnabled || this.overlayPaused) return;
      e.preventDefault();
      this.distance = clamp(this.distance + e.deltaY * (e.deltaMode ? .28 : .012), 6, 20);
    }, { ...options, passive: false });
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    if (this.overlayPaused) {
      this.lastTime = now;
      this.raf = requestAnimationFrame(this.frame);
      return;
    }
    const dt = clamp((now - this.lastTime) / 1000, 0, .07);
    this.lastTime = now;
    this.move(dt, now);
    if (this.disposed) return;
    const t = now / 1000;
    for (const a of this.professors) {
      if (a.prof !== this.active || !a.handle || a.prof.id === "karpathy") continue;
      const gesture = .5 + .5 * Math.sin(t * 1.14);
      a.teach(-.38 * gesture + .06 * Math.sin(t * .8), .36 + .51 * gesture, .05 * Math.sin(t * 1.8));
    }
    const p = this.curve[Math.round((.5 - .5 * Math.cos(t * .87)) * (this.curve.length - 1))];
    this.probe.position.set(p.x / 200 - 4.8, 2.05 - p.y / 200, .018);
    this.updateCamera();
    this.renderer.render(this.scene, this.camera);
    this.raf = requestAnimationFrame(this.frame);
  };

  public teleportForTest(x: number, z: number): void {
    this.cancelInput();
    this.resetExit();
    this.player.pos.copy(safePoint(point(x, z)));
    this.player.facing = this.echo.facing = this.yaw + Math.PI;
    this.echo.pos.copy(this.shoulder());
    this.player.place();
    this.echo.place();
    this.updateCamera();
    this.updateNear();
  }

  public getState(): LectureHallState {
    return {
      playerX: this.player.pos.x, playerZ: this.player.pos.y, cameraYaw: this.yaw,
      castReady: this.actors.every(a => !!a.handle), professorCount: this.professors.length,
      activeProfessorId: this.active.id, nearProfessorId: this.near,
    };
  }

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.events.abort();
    this.resize.disconnect();
    this.actors.forEach(actor => actor.undress());
    const resources = new Set<{ dispose(): void }>();
    this.scene.traverse(obj => {
      if (obj instanceof THREE.InstancedMesh) resources.add(obj);
      if (obj instanceof THREE.Mesh || obj instanceof THREE.Sprite) {
        if (obj instanceof THREE.Mesh) resources.add(obj.geometry);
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
