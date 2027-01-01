import * as T from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";

/** Material slots; every slot maps to one globally shared material (one draw call per slot). */
export type Mat = "shell" | "ceramic" | "metal" | "glass" | "pane" | "glowA" | "glowB" | "leaf";
export type V3 = [number, number, number];
export type P2 = [number, number];

const UP = new T.Vector3(0, 1, 0);
const KEEP = new Set(["position", "normal", "uv"]);
/** Glow line thickness multiplier (keeps neon outlines legible against pearl-white by day). */
const GLOW = 1.3;
const gs = (m: Mat, r: number) => (m === "glowA" || m === "glowB" ? r * GLOW : r);

function prep(g: T.BufferGeometry, flat: boolean) {
  let n = g;
  if (g.index) {
    n = g.toNonIndexed();
    g.dispose();
  }
  for (const k of Object.keys(n.attributes)) if (!KEEP.has(k)) n.deleteAttribute(k);
  if (!n.attributes.uv)
    n.setAttribute("uv", new T.Float32BufferAttribute(new Float32Array(n.attributes.position.count * 2), 2));
  if (flat || !n.attributes.normal) n.computeVertexNormals();
  n.clearGroups();
  n.morphAttributes = {};
  return n;
}

export function roundRect(w: number, d: number, r: number, path: T.Shape | T.Path = new T.Shape()) {
  const x = w / 2,
    y = d / 2;
  r = Math.max(0.001, Math.min(r, x - 0.001, y - 0.001));
  path.moveTo(-x + r, -y);
  path.lineTo(x - r, -y);
  path.absarc(x - r, -y + r, r, -Math.PI / 2, 0, false);
  path.lineTo(x, y - r);
  path.absarc(x - r, y - r, r, 0, Math.PI / 2, false);
  path.lineTo(-x + r, y);
  path.absarc(-x + r, y - r, r, Math.PI / 2, Math.PI, false);
  path.lineTo(-x, -y + r);
  path.absarc(-x + r, -y + r, r, Math.PI, Math.PI * 1.5, false);
  return path;
}

interface Spinner {
  kit: Kit;
  axis: "x" | "y" | "z";
  speed: number;
  pivot: V3;
  tilt: V3;
  phase: number;
}

/**
 * Geometry accumulator: primitives are baked into per-material buckets and merged
 * into a single mesh per material slot. Spinners become separate slowly rotating meshes.
 */
export class Kit {
  private parts = new Map<Mat, T.BufferGeometry[]>();
  private stack: T.Matrix4[] = [];
  private spinners: Spinner[] = [];

  push(m: T.Matrix4) {
    const top = this.stack[this.stack.length - 1];
    this.stack.push(top ? top.clone().multiply(m) : m.clone());
  }
  pop() {
    this.stack.pop();
  }
  /** Run `fn` with geometry translated / rotated (YXZ) / scaled. */
  at(p: V3, r: V3, fn: () => void, s: V3 = [1, 1, 1]) {
    this.push(
      new T.Matrix4().compose(
        new T.Vector3(...p),
        new T.Quaternion().setFromEuler(new T.Euler(r[0], r[1], r[2], "YXZ")),
        new T.Vector3(...s),
      ),
    );
    fn();
    this.pop();
  }

  add(m: Mat, g: T.BufferGeometry, o: { p?: V3; r?: V3; s?: V3; order?: T.EulerOrder; flat?: boolean } = {}) {
    const mat = new T.Matrix4().compose(
      new T.Vector3(...(o.p ?? [0, 0, 0])),
      new T.Quaternion().setFromEuler(new T.Euler(...(o.r ?? [0, 0, 0]), o.order ?? "YXZ")),
      new T.Vector3(...(o.s ?? [1, 1, 1])),
    );
    const top = this.stack[this.stack.length - 1];
    if (top) mat.premultiply(top);
    g.applyMatrix4(mat);
    const list = this.parts.get(m) ?? [];
    list.push(prep(g, o.flat ?? false));
    this.parts.set(m, list);
  }

  /** Box sitting on y0. */
  box(m: Mat, w: number, h: number, d: number, x: number, y0: number, z: number, ry = 0) {
    this.add(m, new T.BoxGeometry(w, h, d), { p: [x, y0 + h / 2, z], r: [0, ry, 0] });
  }
  /** Box centred at (x,y,z) with arbitrary rotation. */
  boxC(m: Mat, w: number, h: number, d: number, p: V3, r: V3 = [0, 0, 0], order: T.EulerOrder = "YXZ") {
    this.add(m, new T.BoxGeometry(w, h, d), { p, r, order });
  }
  /** Rounded-rectangle block (vertical extrusion with soft bevel) sitting on y0. */
  rbox(m: Mat, w: number, h: number, d: number, r: number, x: number, y0: number, z: number, ry = 0, bevel = -1) {
    const b = bevel < 0 ? Math.min(0.06, h / 4, r / 2) : bevel;
    const shape = roundRect(w - 2 * b, d - 2 * b, Math.max(0.01, r - b)) as T.Shape;
    const g = new T.ExtrudeGeometry(shape, {
      depth: Math.max(0.002, h - 2 * b),
      bevelEnabled: b > 0,
      bevelThickness: b,
      bevelSize: b,
      bevelSegments: 2,
      curveSegments: 7,
    });
    g.rotateX(-Math.PI / 2);
    g.translate(0, b, 0);
    this.add(m, g, { p: [x, y0, z], r: [0, ry, 0] });
  }
  /** Rounded-rectangle outline ring (band), outer size w×d, band width t, height h. */
  rring(m: Mat, w: number, d: number, r: number, t: number, h: number, x: number, y0: number, z: number, ry = 0) {
    const shape = roundRect(w, d, r) as T.Shape;
    shape.holes.push(roundRect(w - 2 * t, d - 2 * t, Math.max(0.01, r - t), new T.Path()) as T.Path);
    const g = new T.ExtrudeGeometry(shape, { depth: h, bevelEnabled: false, curveSegments: 7 });
    g.rotateX(-Math.PI / 2);
    this.add(m, g, { p: [x, y0, z], r: [0, ry, 0] });
  }
  /** Rounded-rectangle frame standing in the XY plane (bottom at y0), extruded `depth` along Z. */
  frameXY(m: Mat, w: number, h: number, r: number, t: number, depth: number, x: number, y0: number, z: number, ry = 0) {
    const s = roundRect(w, h, r) as T.Shape;
    s.holes.push(roundRect(w - 2 * t, h - 2 * t, Math.max(0.01, r - t), new T.Path()) as T.Path);
    const g = new T.ExtrudeGeometry(s, { depth, bevelEnabled: false, curveSegments: 8 });
    g.translate(0, h / 2, -depth / 2);
    this.add(m, g, { p: [x, y0, z], r: [0, ry, 0] });
  }
  /** Glowing halo band hugging a rounded block (protrudes `out`). */
  halo(m: Mat, w: number, d: number, r: number, x: number, y0: number, z: number, ry = 0, h = 0.085, out = 0.05) {
    this.rring(m, w + 2 * out, d + 2 * out, r + out, out + 0.05, h, x, y0, z, ry);
  }
  cyl(m: Mat, r: number, h: number, x: number, y0: number, z: number, seg = 40, rTop = r, open = false, t0 = 0, tl = Math.PI * 2) {
    this.add(m, new T.CylinderGeometry(rTop, r, h, seg, 1, open, t0, tl), { p: [x, y0 + h / 2, z] });
  }
  sphere(m: Mat, r: number, x: number, y: number, z: number, seg = 32, thetaLen = Math.PI, sy = 1) {
    this.add(m, new T.SphereGeometry(r, seg, Math.max(6, Math.round(seg / 2)), 0, Math.PI * 2, 0, thetaLen), {
      p: [x, y, z],
      s: [1, sy, 1],
    });
  }
  /** Torus; default lies horizontal. `arc` < 2π gives a partial ring starting at +X going towards +Z (when horizontal). */
  torus(m: Mat, R: number, t: number, p: V3, r: V3 = [Math.PI / 2, 0, 0], arc = Math.PI * 2, ts = 72, s?: V3) {
    this.add(m, new T.TorusGeometry(R, gs(m, t), 10, ts, arc), { p, r, order: "YXZ", s });
  }
  /** Horizontal ring around a vertical axis leaving a gap of ±gap rad facing +Z. */
  ringGap(m: Mat, R: number, t: number, x: number, y: number, z: number, gap: number) {
    const g = new T.TorusGeometry(R, gs(m, t), 10, 96, Math.PI * 2 - 2 * gap);
    g.rotateX(Math.PI / 2);
    g.rotateY(-(Math.PI / 2 + gap));
    this.add(m, g, { p: [x, y, z] });
  }
  lathe(m: Mat, pts: P2[], x: number, y0: number, z: number, seg = 48, o: { flat?: boolean; phi0?: number; phiLen?: number; r?: V3; s?: V3 } = {}) {
    const g = new T.LatheGeometry(
      pts.map(([a, b]) => new T.Vector2(a, b)),
      seg,
      o.phi0 ?? 0,
      o.phiLen ?? Math.PI * 2,
    );
    this.add(m, g, { p: [x, y0, z], r: o.r, s: o.s, flat: o.flat });
  }
  /** Vertical polygon prism; pts are [x,z]. */
  prism(m: Mat, pts: P2[], h: number, x: number, y0: number, z: number, ry = 0) {
    const s = new T.Shape(pts.map(([a, b]) => new T.Vector2(a, -b)));
    const g = new T.ExtrudeGeometry(s, { depth: h, bevelEnabled: false });
    g.rotateX(-Math.PI / 2);
    this.add(m, g, { p: [x, y0, z], r: [0, ry, 0], flat: true });
  }
  /** Extrude an XY profile along Z (depth centred on z). */
  profile(m: Mat, pts: P2[], depth: number, p: V3, r: V3 = [0, 0, 0], curve = false) {
    const s = new T.Shape();
    s.moveTo(pts[0][0], pts[0][1]);
    if (curve) s.splineThru(pts.slice(1).map(([a, b]) => new T.Vector2(a, b)));
    else for (const [a, b] of pts.slice(1)) s.lineTo(a, b);
    const g = new T.ExtrudeGeometry(s, { depth, bevelEnabled: false, curveSegments: 24 });
    g.translate(0, 0, -depth / 2);
    this.add(m, g, { p, r });
  }
  /** Lofted polygon rings (flat shaded), each ring [x,z] points at height y. */
  loft(m: Mat, rings: { pts: P2[]; y: number }[], capTop = true, capBottom = false) {
    const area = (p: P2[]) => p.reduce((a, q, i) => a + q[0] * p[(i + 1) % p.length][1] - p[(i + 1) % p.length][0] * q[1], 0);
    const rs = rings.map((r) => ({ y: r.y, pts: area(r.pts) > 0 ? [...r.pts].reverse() : r.pts }));
    const pos: number[] = [];
    const tri = (a: number[], b: number[], c: number[]) => pos.push(...a, ...b, ...c);
    const n = rs[0].pts.length;
    for (let i = 0; i < rs.length - 1; i++) {
      const A = rs[i],
        B = rs[i + 1];
      for (let j = 0; j < n; j++) {
        const j2 = (j + 1) % n;
        const a = [A.pts[j][0], A.y, A.pts[j][1]],
          b = [A.pts[j2][0], A.y, A.pts[j2][1]],
          c = [B.pts[j2][0], B.y, B.pts[j2][1]],
          d = [B.pts[j][0], B.y, B.pts[j][1]];
        tri(a, b, c);
        tri(a, c, d);
      }
    }
    const cap = (ring: { pts: P2[]; y: number }, up: boolean) => {
      const idx = T.ShapeUtils.triangulateShape(
        ring.pts.map(([a, b]) => new T.Vector2(a, b)),
        [],
      );
      for (const [i, j, k] of idx) {
        const p = [i, j, k].map((q) => [ring.pts[q][0], ring.y, ring.pts[q][1]]);
        const ny = (p[1][2] - p[0][2]) * (p[2][0] - p[0][0]) - (p[1][0] - p[0][0]) * (p[2][2] - p[0][2]);
        if (ny > 0 === up) tri(p[0], p[1], p[2]);
        else tri(p[0], p[2], p[1]);
      }
    };
    if (capTop) cap(rs[rs.length - 1], true);
    if (capBottom) cap(rs[0], false);
    const g = new T.BufferGeometry();
    g.setAttribute("position", new T.Float32BufferAttribute(pos, 3));
    this.add(m, g, { flat: true });
  }
  tube(m: Mat, pts: V3[], r: number, closed = false, seg = 64, rs = 8) {
    const curve = new T.CatmullRomCurve3(
      pts.map((p) => new T.Vector3(...p)),
      closed,
      "centripetal",
    );
    this.add(m, new T.TubeGeometry(curve, seg, gs(m, r), rs, closed));
  }
  /** Cylinder between two points (radius ra at a, rb at b). */
  beam(m: Mat, a: V3, b: V3, ra: number, rb = ra, seg = 12) {
    const A = new T.Vector3(...a),
      B = new T.Vector3(...b);
    const dir = B.clone().sub(A);
    const len = dir.length();
    const g = new T.CylinderGeometry(gs(m, rb), gs(m, ra), len, seg);
    g.translate(0, len / 2, 0);
    const q = new T.Quaternion().setFromUnitVectors(UP, dir.normalize());
    g.applyQuaternion(q);
    this.add(m, g, { p: a, flat: seg <= 6 });
  }
  /** Rectangular bar between two points (width w across horizontal normal, thickness t). */
  bar(m: Mat, a: V3, b: V3, w: number, t: number) {
    const A = new T.Vector3(...a),
      B = new T.Vector3(...b);
    const len = A.distanceTo(B);
    const mid = A.clone().add(B).multiplyScalar(0.5);
    const g = new T.BoxGeometry(w, len, t);
    const yAxis = B.clone().sub(A).normalize();
    const xAxis = new T.Vector3().crossVectors(yAxis, UP);
    if (xAxis.lengthSq() < 1e-6) xAxis.set(1, 0, 0);
    xAxis.normalize();
    const zAxis = new T.Vector3().crossVectors(xAxis, yAxis).normalize();
    g.applyMatrix4(new T.Matrix4().makeBasis(xAxis, yAxis, zAxis));
    this.add(m, g, { p: [mid.x, mid.y, mid.z] });
  }
  /** Raw custom geometry. */
  raw(m: Mat, g: T.BufferGeometry, flat = false) {
    this.add(m, g, { flat });
  }

  /** Slowly rotating sub-assembly around `axis` through `pivot` (after a static tilt). */
  spin(axis: "x" | "y" | "z", speed: number, pivot: V3, build: (k: Kit) => void, tilt: V3 = [0, 0, 0], phase = 0) {
    const kit = new Kit();
    build(kit);
    this.spinners.push({ kit, axis, speed, pivot, tilt, phase });
  }

  private meshes(resolve: (m: Mat) => T.Material) {
    const out: T.Mesh[] = [];
    for (const [m, list] of this.parts) {
      if (!list.length) continue;
      const merged = list.length === 1 ? list[0] : mergeGeometries(list, false);
      if (list.length > 1) for (const g of list) g.dispose();
      if (!merged) continue;
      merged.computeBoundingSphere();
      const mesh = new T.Mesh(merged, resolve(m));
      mesh.name = `ext-${m}`;
      const solid = m !== "glass" && m !== "glowA" && m !== "glowB";
      mesh.castShadow = solid;
      mesh.receiveShadow = m !== "glowA" && m !== "glowB";
      if (m === "glass") mesh.renderOrder = 2;
      out.push(mesh);
    }
    this.parts.clear();
    return out;
  }

  /** Merge everything into `group`; returns draw-call count. */
  build(group: T.Group, resolve: (m: Mat) => T.Material) {
    let calls = 0;
    for (const mesh of this.meshes(resolve)) {
      group.add(mesh);
      calls++;
    }
    for (const sp of this.spinners) {
      const holder = new T.Group();
      holder.position.set(...sp.pivot);
      holder.rotation.set(sp.tilt[0], sp.tilt[1], sp.tilt[2], "YXZ");
      const rotor = new T.Group();
      holder.add(rotor);
      group.add(holder);
      for (const mesh of sp.kit.meshes(resolve)) {
        rotor.add(mesh);
        calls++;
        mesh.onBeforeRender = () => {
          rotor.rotation[sp.axis] = (performance.now() / 1000) * sp.speed + sp.phase;
          rotor.updateMatrixWorld(true);
        };
      }
      sp.kit.spinners.length = 0;
    }
    this.spinners.length = 0;
    return calls;
  }
}
