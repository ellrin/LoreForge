import * as T from "three";
import type { CampusBuildingSpec } from "../../../../../../contracts/types";
import { Kit, type Mat, type P2, type V3 } from "./kit";

/** Top of the stepped plinth; every massing stands on this level. */
export const G = 0.21;
const PI = Math.PI;

export interface Site {
  k: Kit;
  w: number;
  d: number;
  hx: number;
  fz: number;
  spec: CampusBuildingSpec;
}

/* ------------------------------------------------------------------ shared modules */

/** Rounded two-tier plinth with a mint light seam between the tiers (total height 0.21). */
export function plinth({ k, w, d }: Site) {
  const zc = -0.2;
  k.rbox("ceramic", w + 1.6, 0.11, d + 1.2, 0.72, 0, 0, zc, 0, 0.035);
  k.rbox("glowB", w + 1.06, 0.03, d + 0.66, 0.53, 0, 0.105, zc, 0, 0);
  k.rbox("shell", w + 1.0, 0.075, d + 0.6, 0.5, 0, 0.135, zc, 0, 0.025);
}

export type PortalStyle = "frame" | "arch" | "pod" | "chamfer" | "canopy" | "colonnade" | "wing";

/** Front elevation of a solid entry block (outer contour + doorway hole), pre-bevel. */
function portalShape(style: PortalStyle, b: number) {
  const yb = G - 0.06;
  const s = new T.Shape();
  if (style === "arch") {
    s.moveTo(-1.86, yb);
    s.lineTo(1.86, yb);
    s.lineTo(1.86, 2.9);
    s.absellipse(0, 2.9, 1.86, 1.41, 0, PI, false, 0);
    s.lineTo(-1.86, yb);
  } else if (style === "pod") {
    s.moveTo(-1.81, yb);
    s.lineTo(1.81, yb);
    s.lineTo(1.81, 2.9);
    s.absarc(0.86, 2.9, 0.95, 0, PI / 2, false);
    s.lineTo(-0.86, 3.85);
    s.absarc(-0.86, 2.9, 0.95, PI / 2, PI, false);
    s.lineTo(-1.81, yb);
  } else if (style === "chamfer") {
    for (const [i, [x, y]] of ([[-1.81, yb], [1.81, yb], [1.81, 3.1], [1.21, 3.81], [-1.21, 3.81], [-1.81, 3.1]] as P2[]).entries())
      i ? s.lineTo(x, y) : s.moveTo(x, y);
  } else {
    s.moveTo(-1.72 + b, yb);
    s.lineTo(1.72 - b, yb);
    s.lineTo(1.72 - b, 3.62 - b);
    s.lineTo(-1.72 + b, 3.62 - b);
  }
  s.closePath();
  const hole = new T.Path();
  const hx = 1.3 + b,
    ht = 2.86 + b;
  hole.moveTo(-hx, G - 0.03);
  hole.lineTo(-hx, ht);
  hole.lineTo(hx, ht);
  hole.lineTo(hx, G - 0.03);
  hole.closePath();
  s.holes.push(hole);
  return s;
}

/** Glass side fins + hanging sign fascia used by the open (canopy-type) entries. */
function vestibule(k: Kit, fz: number, depth: number, zc: number, top: number, finTop = top) {
  for (const sx of [-1, 1]) k.box("glass", 0.06, finTop - G, depth, sx * 1.33, G, zc);
  k.box("ceramic", 3.1, top - 2.91, 0.1, 0, 2.91, fz - 0.05);
  k.box("glowB", 3.1, 0.035, 0.05, 0, 2.92, fz + 0.015);
}

/**
 * Entry: clear glass doorway x∈[-1.3,1.3] (2.6 high), sign band 2.96–3.52 at z=fz, styled per hall.
 * `front0` = massing face z on the centreline, `frontEdge` = the most recessed face z at |x|=1.72.
 */
export function portal({ k, fz }: Site, front0: number, frontEdge = front0, style: PortalStyle = "frame") {
  const back = Math.min(front0, frontEdge) - 0.15;
  const depth = fz - back,
    zc = fz - depth / 2;
  const wall = Math.min(front0 + 0.05, fz - 0.2);
  const door = fz - wall >= 0.5 ? fz - 0.35 : (fz + wall) / 2;
  // Low-key interior behind the glass: dark lobby wall with a soft light cove.
  k.box("ceramic", 2.6, 2.65, 0.04, 0, G, wall);
  k.box("pane", 2.4, 0.2, 0.03, 0, 2.4, wall + 0.035);
  k.box("glass", 2.62, 2.6, 0.04, 0, G, door);
  k.box("metal", 0.06, 2.6, 0.08, 0, G, door);
  k.box("metal", 2.62, 0.05, 0.08, 0, 2.81, door);
  k.box("metal", 2.62, 0.035, 0.07, 0, G + 1.0, door);
  if (style === "canopy") {
    vestibule(k, fz, depth, zc, 3.6);
    k.rbox("shell", 4.6, 0.16, depth + 0.3, 0.3, 0, 3.62, zc + 0.15);
    k.halo("glowA", 4.6, depth + 0.3, 0.3, 0, 3.66, zc + 0.15);
    for (const sx of [-1, 1]) k.beam("metal", [sx * 2.0, 3.62, fz + 0.12], [sx * 1.85, G - 0.05, fz - 0.25], 0.045, 0.045, 8);
    return;
  }
  if (style === "colonnade") {
    vestibule(k, fz, depth, zc, 3.6);
    k.rbox("shell", 4.9, 0.22, depth + 0.2, 0.12, 0, 3.6, zc + 0.1);
    k.box("glowA", 4.9, 0.04, 0.05, 0, 3.66, fz + 0.12);
    for (const x of [-2.15, -1.55, 1.55, 2.15]) k.cyl("shell", 0.1, 3.6 - G + 0.05, x, G - 0.05, fz - 0.05, 16);
    return;
  }
  if (style === "wing") {
    vestibule(k, fz, depth, zc, 3.62, 3.88);
    for (const sx of [-1, 1]) {
      const a = sx * 0.2;
      k.boxC("shell", 2.5, 0.14, depth + 0.35, [sx * 1.2, 3.62 + 1.2 * Math.sin(Math.abs(a)) + 0.05, zc + 0.17], [0, 0, a]);
      const ex = sx * 2.42,
        ey = 3.62 + 2.42 * Math.sin(0.2) + 0.05;
      k.bar("glowA", [sx * 0.05, 3.62, fz + 0.37], [ex, ey, fz + 0.37], 0.05, 0.05);
    }
    return;
  }
  const b = 0.04;
  const g = new T.ExtrudeGeometry(portalShape(style, b), {
    depth: depth - 2 * b,
    bevelEnabled: true,
    bevelThickness: b,
    bevelSize: b,
    bevelSegments: 2,
    curveSegments: 28,
  });
  k.add("shell", g, { p: [0, 0, fz - depth + b] });
  const zf = fz - 0.03,
    o = b + 0.025;
  if (style === "frame") {
    k.box("metal", 3.62, 0.07, depth + 0.12, 0, 3.62, zc + 0.06);
    k.box("glowA", 3.5, 0.03, 0.04, 0, 3.64, fz + 0.13);
    for (const sx of [-1, 1]) k.box("glowB", 0.04, 2.5, 0.04, sx * 1.74, G + 0.2, fz - 0.15);
  } else if (style === "arch") {
    const pts: V3[] = [];
    for (let i = 0; i <= 40; i++) {
      const a = (i / 40) * PI;
      pts.push([(1.86 + o) * Math.cos(a), 2.9 + (1.41 + o) * Math.sin(a), zf]);
    }
    k.tube("glowA", pts, 0.035, false, 80, 6);
  } else if (style === "pod") {
    const pts: V3[] = [[1.81 + o, G + 0.5, zf], [1.81 + o, 2.9, zf]];
    for (let i = 1; i < 12; i++) {
      const a = (i / 12) * (PI / 2);
      pts.push([0.86 + (0.95 + o) * Math.cos(a), 2.9 + (0.95 + o) * Math.sin(a), zf]);
    }
    const half = pts.slice();
    for (let i = half.length - 1; i >= 0; i--) pts.push([-half[i][0], half[i][1], zf]);
    k.tube("glowA", pts, 0.035, false, 120, 6);
  } else if (style === "chamfer") {
    const c: P2[] = [[1.81 + o, G + 0.5], [1.81 + o, 3.1 + o * 0.4], [1.21 + o * 0.4, 3.81 + o], [-1.21 - o * 0.4, 3.81 + o], [-1.81 - o, 3.1 + o * 0.4], [-1.81 - o, G + 0.5]];
    for (let i = 0; i < c.length - 1; i++) k.beam("glowA", [c[i][0], c[i][1], zf], [c[i + 1][0], c[i + 1][1], zf], 0.035, 0.035, 6);
  }
}

/** Pane strip with silver mullions and a sill (axis = direction of the strip). */
export function glaze(k: Kit, axis: "x" | "z", len: number, h: number, cx: number, y0: number, cz: number, pitch = 0.8) {
  const n = Math.max(1, Math.round(len / pitch));
  if (axis === "x") {
    k.box("pane", len, h, 0.05, cx, y0, cz);
    k.box("metal", len + 0.04, 0.05, 0.1, cx, y0 - 0.05, cz);
    for (let i = 1; i < n; i++) k.box("metal", 0.035, h, 0.1, cx - len / 2 + (i * len) / n, y0, cz);
  } else {
    k.box("pane", 0.05, h, len, cx, y0, cz);
    k.box("metal", 0.1, 0.05, len + 0.04, cx, y0 - 0.05, cz);
    for (let i = 1; i < n; i++) k.box("metal", 0.1, h, 0.035, cx, y0, cz - len / 2 + (i * len) / n);
  }
}

/** Lit glass volume with mullion grid and floor transoms on all four faces. */
export function glassVolume(k: Kit, w: number, h: number, d: number, x: number, y0: number, z: number, pitch = 0.7, floor = 1.25) {
  k.box("pane", w, h, d, x, y0, z);
  const nx = Math.max(1, Math.round(w / pitch)),
    nz = Math.max(1, Math.round(d / pitch));
  for (const sz of [-1, 1]) for (let i = 1; i < nx; i++) k.box("metal", 0.04, h, 0.06, x - w / 2 + (i * w) / nx, y0, z + sz * (d / 2 + 0.01));
  for (const sx of [-1, 1]) for (let i = 1; i < nz; i++) k.box("metal", 0.06, h, 0.04, x + sx * (w / 2 + 0.01), y0, z - d / 2 + (i * d) / nz);
  for (let y = y0 + floor; y < y0 + h - 0.3; y += floor) k.rring("metal", w + 0.06, d + 0.06, 0.02, 0.06, 0.07, x, y, z);
}

/** Mullioned ribbon around a rectangular volume (skips the portal zone on the front if low). */
export function ribbons({ k }: Site, w: number, d: number, x: number, z: number, y0: number, h: number, r = 0.3, skipFront = true) {
  const fw = w - 2 * r - 0.3,
    sd = d - 2 * r - 0.3;
  if (fw > 0.3) {
    if (skipFront && y0 < 3.75) {
      const L = x - fw / 2,
        R = x + fw / 2;
      if (-1.85 - L > 0.3) glaze(k, "x", -1.85 - L, h, (L - 1.85) / 2, y0, z + d / 2);
      if (R - 1.85 > 0.3) glaze(k, "x", R - 1.85, h, (R + 1.85) / 2, y0, z + d / 2);
    } else glaze(k, "x", fw, h, x, y0, z + d / 2);
    glaze(k, "x", fw, h, x, y0, z - d / 2);
  }
  if (sd > 0.3) for (const sx of [-1, 1]) glaze(k, "z", sd, h, x + (sx * w) / 2, y0, z);
}

function clamp(v: number, lo: number, hi: number) {
  return Math.max(lo, Math.min(hi, v));
}

/** Twisted ribbon (Möbius band) of radius R in the XY plane. */
function mobius(R: number, wd: number, th: number, N = 220) {
  const corners: P2[] = [
    [wd / 2, th / 2],
    [-wd / 2, th / 2],
    [-wd / 2, -th / 2],
    [wd / 2, -th / 2],
  ];
  const pos: number[] = [],
    idx: number[] = [];
  for (let s = 0; s < 4; s++) {
    const c0 = corners[s],
      c1 = corners[(s + 1) % 4],
      base = pos.length / 3;
    for (let i = 0; i <= N; i++) {
      const u = (i / N) * 2 * PI,
        cu = Math.cos(u),
        su = Math.sin(u),
        h = u / 2;
      const a = [cu * Math.cos(h), su * Math.cos(h), Math.sin(h)];
      const b = [-cu * Math.sin(h), -su * Math.sin(h), Math.cos(h)];
      for (const c of [c0, c1])
        pos.push(R * cu + c[0] * a[0] + c[1] * b[0], R * su + c[0] * a[1] + c[1] * b[1], c[0] * a[2] + c[1] * b[2]);
    }
    for (let i = 0; i < N; i++) {
      const q = base + i * 2;
      idx.push(q, q + 2, q + 1, q + 1, q + 2, q + 3);
    }
  }
  const g = new T.BufferGeometry();
  g.setAttribute("position", new T.Float32BufferAttribute(pos, 3));
  g.setIndex(idx);
  g.computeVertexNormals();
  return g;
}
function mobiusEdge(R: number, off: number, N = 320): V3[] {
  const pts: V3[] = [];
  for (let i = 0; i < N; i++) {
    const u = (i / N) * 4 * PI,
      h = u / 2;
    pts.push([
      (R + off * Math.cos(h)) * Math.cos(u),
      (R + off * Math.cos(h)) * Math.sin(u),
      off * Math.sin(h),
    ]);
  }
  return pts;
}

/** Faceted crystal (hex prism + pyramid tip) with optional glowing edges. */
function crystal(k: Kit, m: Mat, r: number, hb: number, ht: number, p: V3, tilt: V3, edge?: Mat, edge2?: Mat) {
  k.at(p, tilt, () => {
    k.lathe(m, [[0, 0], [r, 0], [r, hb], [0, hb + ht]], 0, 0, 0, 6, { flat: true });
    if (!edge) return;
    for (let i = 0; i < 6; i++) {
      const a = (i * PI) / 3,
        vx = r * Math.sin(a),
        vz = r * Math.cos(a);
      k.beam(i % 2 && edge2 ? edge2 : edge, [vx, 0.9, vz], [vx, hb, vz], 0.035, 0.035, 6);
      k.beam(edge, [vx, hb, vz], [0, hb + ht, 0], 0.035, 0.035, 6);
    }
  });
}

/** Glass box floor module (bottom-centred) for stacked volumes. */
function glassBox(k: Kit, w: number, h: number, d: number, glow: Mat) {
  k.rbox("shell", w, 0.16, d, 0.14, 0, 0, 0);
  k.box("pane", w - 0.16, h - 0.32, d - 0.16, 0, 0.16, 0);
  k.rbox("shell", w, 0.16, d, 0.14, 0, h - 0.16, 0);
  k.halo(glow, w, d, 0.14, 0, h - 0.12, 0, 0, 0.04, 0.035);
  for (const sx of [-1, 1])
    for (const sz of [-1, 1]) k.box("metal", 0.1, h - 0.32, 0.1, sx * (w / 2 - 0.08), 0.16, sz * (d / 2 - 0.08));
  for (const sz of [-1, 1])
    for (const t of [-1, 1]) k.box("metal", 0.05, h - 0.32, 0.06, (t * w) / 6, 0.16, sz * (d / 2 - 0.08));
}

/** Horizontal link (sky-bridge) between two points. */
function link(k: Kit, a: V3, b: V3, w: number, h: number) {
  const dx = b[0] - a[0],
    dz = b[2] - a[2],
    len = Math.hypot(dx, dz),
    ry = Math.atan2(dx, dz);
  const mid: V3 = [(a[0] + b[0]) / 2, a[1], (a[2] + b[2]) / 2];
  k.at(mid, [0, ry, 0], () => {
    k.box("glass", w, h, len, 0, 0.08, 0);
    k.box("ceramic", w + 0.06, 0.08, len, 0, 0, 0);
    k.box("ceramic", w + 0.06, 0.06, len, 0, h + 0.08, 0);
    for (const sx of [-1, 1]) k.box("glowA", 0.04, 0.04, len, sx * (w / 2 + 0.04), 0.02, 0);
  });
}

/* ------------------------------------------------------------------ 24 halls */

type Design = (s: Site) => void;

const ce: Design = (s) => {
  const { k, hx, fz } = s;
  const bf = fz - 1.0,
    bb = -fz + 0.25,
    bz = (bf + bb) / 2,
    bd = bf - bb;
  const x0 = -hx + 1.3,
    x1 = hx - 0.25,
    bw = x1 - x0,
    bx = (x0 + x1) / 2,
    bh = 3.9;
  k.rbox("shell", bw, bh, bd, 0.35, bx, G, bz);
  ribbons(s, bw, bd, bx, bz, G + 0.75, 0.8, 0.35);
  ribbons(s, bw, bd, bx, bz, G + 2.25, 0.8, 0.35);
  portal(s, bf, bf, "chamfer");
  const dy = G + bh;
  k.rbox("ceramic", bw + 0.5, 0.24, bd + 0.4, 0.3, bx + 0.1, dy, bz);
  k.halo("glowA", bw + 0.5, bd + 0.4, 0.3, bx + 0.1, dy + 0.09, bz);
  // Cable-stayed pylon: inverted-Y legs and a leaning mast.
  const mx = -hx + 0.55,
    mz = bz;
  const knee: V3 = [mx - 0.2, 6.4, mz];
  k.beam("shell", [mx, G - 0.12, mz - 1.5], knee, 0.26, 0.2, 6);
  k.beam("shell", [mx, G - 0.12, mz + 1.5], knee, 0.26, 0.2, 6);
  const tip: V3 = [mx - 0.5, 10.6, mz];
  k.beam("shell", [knee[0], knee[1] - 0.25, mz], tip, 0.22, 0.1, 6);
  k.beam("glowB", [knee[0] + 0.05, 6.5, mz + 0.19], [tip[0] + 0.02, tip[1] - 0.3, mz + 0.09], 0.03);
  const mastX = (y: number) => knee[0] + ((tip[0] - knee[0]) * (y - knee[1])) / (tip[1] - knee[1]);
  const deckTop = dy + 0.24;
  // White sail fin between mast and deck, glowing hypotenuse.
  const A: P2 = [mastX(9.8), 9.8],
    B: P2 = [mastX(6.55), 6.55],
    C: P2 = [x0 + 1.0, deckTop - 0.02];
  k.profile("shell", [B, C, A], 0.08, [0, 0, mz]);
  k.beam("glowA", [A[0], A[1], mz], [C[0], C[1], mz], 0.04);
  // Fan of stay cables.
  const anchors = [-0.3, 0.75, 1.8, 2.85];
  anchors.forEach((ax, i) => {
    const y = 10.25 - i * 0.22;
    k.beam("metal", [mastX(y), y, mz], [ax, deckTop, mz], 0.022, 0.022, 5);
    k.box("metal", 0.16, 0.1, 0.16, ax, deckTop, mz);
  });
  for (const [ax, az] of [[-hx - 0.3, -2.9], [-hx + 0.7, -3.1]]) {
    k.box("metal", 0.34, 0.22, 0.34, ax, G, az);
    k.beam("metal", [mastX(10.1), 10.1, mz], [ax, G + 0.2, az], 0.025, 0.025, 5);
  }
  k.sphere("glowB", 0.16, tip[0], tip[1] + 0.05, mz, 16);
};

const me: Design = (s) => {
  const { k, fz } = s;
  const R = 2.75,
    ky = 1.75,
    xc = -0.45,
    bf = fz - 1.0,
    bb = -fz + 0.25,
    len = bf - bb,
    zc = (bf + bb) / 2,
    py = G + 0.6;
  k.box("ceramic", 2 * R, 0.6, len, xc, G, zc);
  for (const sx of [-1, 1]) k.box("pane", 0.05, 0.3, len - 0.8, xc + sx * R, G + 0.15, zc);
  const v = new T.CylinderGeometry(R, R, len, 64, 1, false, 0, PI);
  v.rotateY(PI / 2);
  v.rotateX(PI / 2);
  k.add("shell", v, { p: [xc, py, zc], s: [1, ky, 1] });
  for (let i = 0; i < 5; i++) {
    const z = bb + 0.45 + (i * (len - 0.9)) / 4;
    k.torus("metal", R + 0.03, 0.07, [xc, py, z], [0, 0, 0], PI, 64, [1, ky, 1]);
    if (i < 4) k.torus("glowB", R + 0.01, 0.04, [xc, py, z + (len - 0.9) / 8], [0, 0, 0], PI, 64, [1, ky, 1]);
  }
  k.torus("glowA", R + 0.01, 0.05, [xc, py, bf + 0.02], [0, 0, 0], PI, 64, [1, ky, 1]);
  // Fan window above the entry.
  k.add("pane", new T.CircleGeometry(0.62, 40, 0, PI), { p: [xc, 4.5, bf + 0.02] });
  k.torus("glowB", 0.65, 0.035, [xc, 4.5, bf + 0.03], [0, 0, 0], PI, 40);
  portal(s, bf, bf, "arch");
  // Exposed turbine with slowly turning impeller.
  const tx = 2.95,
    cy = G + 2.25,
    cz = -0.55,
    TR = 1.6;
  k.torus("metal", TR, 0.13, [tx, cy, cz], [0, PI / 2, 0]);
  k.torus("glowA", TR, 0.045, [tx + 0.14, cy, cz], [0, PI / 2, 0]);
  k.beam("metal", [2.0, cy, cz], [3.3, cy, cz], 0.42, 0.42, 32);
  k.beam("shell", [3.3, cy, cz], [3.78, cy, cz], 0.42, 0.05, 32);
  k.box("metal", 0.34, cy - 0.4 - G, 0.7, 2.55, G, cz);
  for (const sz of [-1, 1]) k.box("metal", 0.14, cy - Math.sqrt(TR * TR - 0.95 * 0.95) - G, 0.14, tx, G, cz + sz * 0.95);
  for (let i = 0; i < 3; i++) {
    const a = PI / 2 + (i * 2 * PI) / 3;
    k.beam("metal", [tx + 0.16, cy, cz], [tx + 0.16, cy + TR * Math.sin(a), cz + TR * Math.cos(a)], 0.03, 0.03, 6);
  }
  k.spin("x", 0.55, [tx, cy, cz], (b) => {
    for (let i = 0; i < 7; i++) {
      const a = (i * 2 * PI) / 7;
      b.boxC("metal", 0.045, 1.1, 0.34, [0, 0.85 * Math.cos(a), 0.85 * Math.sin(a)], [a, 0.5, 0], "XYZ");
    }
  });
  // Stack, utility box and silver pipes behind the vault.
  k.beam("metal", [-2.85, G, -2.15], [-2.85, 10.0, -2.15], 0.38, 0.3, 32);
  k.torus("glowA", 0.33, 0.04, [-2.85, 9.65, -2.15]);
  k.torus("glowB", 0.35, 0.035, [-2.85, 8.7, -2.15]);
  k.torus("metal", 0.3, 0.06, [-2.85, 10.0, -2.15]);
  k.box("metal", 0.9, 1.6, 0.8, 2.65, G, -2.75);
  for (const y of [0.63, 1.0]) k.beam("metal", [2.62, y, cz - 0.35], [2.62, y, -2.36], 0.08, 0.08, 14);
  k.tube(
    "metal",
    [
      [2.65, G + 1.55, -2.75],
      [2.65, 3.2, -2.92],
      [1.4, 5.6, -2.95],
      [-1.6, 5.6, -2.95],
      [-2.4, 4.9, -2.55],
      [-2.7, 4.4, -2.2],
    ],
    0.1,
    false,
    96,
    10,
  );
};

const che: Design = (s) => {
  const { k, hx, fz } = s;
  const cf = fz - 1.0,
    cb = -fz + 0.25,
    cz = (cf + cb) / 2,
    cd = cf - cb;
  const x0 = -hx + 0.25,
    x1 = 1.9,
    cw = x1 - x0,
    cx = (x0 + x1) / 2,
    ch = 4.6;
  k.rbox("shell", cw, ch, cd, 0.3, cx, G, cz);
  ribbons(s, cw, cd, cx, cz, G + 0.9, 0.75, 0.3);
  ribbons(s, cw, cd, cx, cz, G + 2.4, 0.75, 0.3);
  k.halo("glowA", cw, cd, 0.3, cx, G + ch - 0.35, cz);
  k.rbox("ceramic", 1.6, 0.6, 1.2, 0.15, cx - 0.8, G + ch, cz - 0.6);
  portal(s, cf, cf, "frame");
  // Twin mint glass process columns with hoops.
  const towers: [number, number, number][] = [
    [3.0, -1.5, 11.2],
    [2.25, 0.55, 9.6],
  ];
  const r = 0.75;
  for (const [x, z, top] of towers) {
    k.cyl("ceramic", r + 0.15, 0.6, x, G, z);
    k.torus("glowB", r + 0.16, 0.035, [x, G + 0.6, z]);
    k.cyl("pane", r * 0.48, top - 0.5 - (G + 0.6), x, G + 0.6, z, 24);
    k.cyl("glass", r, top - 0.5 - (G + 0.6), x, G + 0.6, z, 40, r, true);
    for (let y = G + 1.3; y < top - 0.7; y += 0.85) k.torus("metal", r + 0.02, 0.045, [x, y, z]);
    k.cyl("metal", r + 0.1, 0.45, x, top - 0.5, z);
    k.cyl("shell", r - 0.05, 0.2, x, top - 0.05, z);
    k.torus("glowA", r + 0.12, 0.045, [x, top - 0.28, z]);
  }
  k.tube("metal", [[0.8, G + ch - 0.1, -1.5], [0.8, 5.8, -1.5], [1.3, 6.3, -1.5], [2.3, 6.3, -1.5]], 0.09, false, 32);
  k.beam("metal", [2.25, 7.2, -0.2], [3.0, 7.2, -0.75], 0.07, 0.07, 10);
  k.lathe("metal", [[0, 0], [0.4, 0], [0.42, 0.1], [0.42, 0.95], [0.34, 1.2], [0.18, 1.32], [0.001, 1.36]], 2.85, G, 2.05, 32);
  k.tube("metal", [[2.85, G + 1.3, 2.05], [2.85, 1.9, 1.75], [2.6, 2.2, 1.15]], 0.07, false, 24);
  // Fan unit (nod to the reference).
  const fx = -2.65,
    fy = G + 0.675;
  k.box("shell", 1.3, 1.35, 0.9, fx, G, 1.75);
  k.beam("pane", [fx, fy, 2.19], [fx, fy, 2.21], 0.47, 0.47, 32);
  k.torus("metal", 0.5, 0.06, [fx, fy, 2.22], [0, 0, 0]);
  k.torus("glowB", 0.58, 0.03, [fx, fy, 2.23], [0, 0, 0]);
  k.spin("z", 0.8, [fx, fy, 2.25], (b) => {
    b.sphere("metal", 0.08, 0, 0, 0, 12);
    for (let i = 0; i < 5; i++) {
      const a = (i * 2 * PI) / 5;
      b.boxC("metal", 0.12, 0.36, 0.02, [-0.22 * Math.sin(a), 0.22 * Math.cos(a), 0], [0, 0.4, a], "ZYX");
    }
  });
};

const mse: Design = (s) => {
  const { k } = s;
  const pz = -0.35,
    sx = 1.12,
    sz = 0.85,
    R = 3.0,
    ph = 4.05;
  k.lathe("ceramic", [[0, 0], [R, 0], [R, ph - 0.3], [R - 0.3, ph], [0, ph]], 0, G, pz, 8, {
    flat: true,
    phi0: PI / 8,
    s: [sx, 1, sz],
  });
  for (const [y0, y1] of [[1.0, 1.75], [2.35, 3.1]])
    k.lathe("pane", [[R + 0.04, y0], [R + 0.04, y1]], 0, G, pz, 8, { flat: true, phi0: PI / 8, phiLen: (7 * PI) / 4, s: [sx, 1, sz] });
  k.lathe("glowA", [[R - 0.1, ph - 0.44], [R + 0.05, ph - 0.44], [R + 0.05, ph - 0.38], [R - 0.1, ph - 0.38], [R - 0.1, ph - 0.44]], 0, G, pz, 8, {
    flat: true,
    phi0: PI / 8,
    s: [sx, 1, sz],
  });
  const front0 = pz + R * Math.cos(PI / 8) * sz;
  const vx = R * Math.sin(PI / 8) * sx,
    nx = R * Math.cos(PI / 8) * sx,
    nz = pz + R * Math.sin(PI / 8) * sz;
  const t = (1.72 - vx) / (nx - vx);
  portal(s, front0, front0 - t * (front0 - nz), "chamfer");
  crystal(k, "shell", 1.35, 7.2, 2.2, [-0.3, G + 3.0, -0.6], [-0.05, 0.3, 0.06], "glowA", "glowB");
  crystal(k, "glass", 0.95, 4.8, 1.5, [1.6, G + 3.2, 0.15], [0, 0.5, -0.22], "glowB");
  crystal(k, "metal", 0.7, 3.2, 1.1, [-2.05, G + 3.2, 0.35], [0.1, 0, 0.25]);
  crystal(k, "pane", 0.55, 2.4, 0.9, [0.95, G + 3.2, -1.75], [0.18, 0.2, -0.1]);
};

const phys: Design = (s) => {
  const { k } = s;
  const dz = -0.55,
    R = 2.7,
    dh = 3.6,
    top = G + dh;
  k.cyl("shell", R, dh, 0, G, dz, 72);
  const gap = 0.74;
  for (const [y0, h] of [[G + 1.0, 0.75], [G + 2.2, 0.6]])
    k.cyl("pane", R + 0.03, h, 0, y0, dz, 72, R + 0.03, true, gap, 2 * PI - 2 * gap);
  k.ringGap("glowB", R + 0.02, 0.04, 0, G + 0.5, dz, 0.76);
  k.ringGap("glowA", R + 0.02, 0.045, 0, top - 0.25, dz, 0.76);
  k.cyl("metal", R + 0.06, 0.12, 0, top, dz, 72);
  portal(s, dz + R, dz + Math.sqrt(R * R - 1.72 * 1.72), "arch");
  const dy = top + 0.12;
  k.sphere("glass", 2.55, 0, dy, dz, 56, PI / 2);
  for (let i = 0; i < 6; i++) k.torus("metal", 2.56, 0.03, [0, dy, dz], [0, (i * PI) / 6, 0], PI, 56);
  k.torus("glowA", 2.6, 0.045, [0, dy + 0.03, dz]);
  // Telescope inside the dome + central spire.
  k.cyl("metal", 0.35, 0.5, -0.9, dy, dz + 0.3, 20);
  k.beam("metal", [-0.9, dy + 0.5, dz + 0.3], [-0.35, dy + 1.65, dz + 1.0], 0.24, 0.19, 20);
  k.beam("metal", [0, dy, dz], [0, 10.2, dz], 0.1, 0.05, 12);
  k.sphere("metal", 0.2, 0, 7.95, dz, 16);
  k.sphere("glowB", 0.14, 0, 10.25, dz, 16);
  // Gyroscopic orbital rings above the dome.
  k.spin("y", 0.35, [0, 7.95, dz], (b) => {
    const ring = (rx: number, ry: number, m: Mat) =>
      b.at([0, 0, 0], [rx, ry, 0], () => {
        b.torus(m, 1.9, 0.05, [0, 0, 0]);
        for (let i = 0; i < 4; i++) {
          const a = (i * PI) / 2 + 0.4;
          b.beam("metal", [0, 0, 0], [1.88 * Math.cos(a), 0, 1.88 * Math.sin(a)], 0.018, 0.018, 5);
        }
      });
    ring(0.42, 0, "glowA");
    ring(-0.42, PI / 2, "glowB");
    b.torus("metal", 1.95, 0.025, [0, 0, 0]);
  });
};

const chem: Design = (s) => {
  const { k, w, fz } = s;
  const f1 = fz - 1.0;
  const tiers = [
    { w: w - 0.6, d: 4.35, h: 3.9, f: f1, m: "shell" as Mat },
    { w: w - 2.2, d: 3.3, h: 2.7, f: f1 - 0.75, m: "ceramic" as Mat },
    { w: w - 3.8, d: 2.4, h: 2.0, f: f1 - 1.5, m: "shell" as Mat },
  ];
  let y = G;
  tiers.forEach((t, i) => {
    const z = t.f - t.d / 2;
    k.rbox(t.m, t.w, t.h, t.d, 0.45, 0, y, z);
    k.halo(i % 2 ? "glowB" : "glowA", t.w, t.d, 0.45, 0, y + t.h - 0.3, z);
    k.rring("glass", t.w - 0.1, t.d - 0.1, 0.4, 0.05, 0.5, 0, y + t.h, z);
    if (i === 0) {
      ribbons(s, t.w, t.d, 0, z, y + 0.9, 0.8, 0.45);
      ribbons(s, t.w, t.d, 0, z, y + 2.35, 0.8, 0.45);
    } else ribbons(s, t.w, t.d, 0, z, y + 0.7, t.h - 1.35, 0.45, false);
    y += t.h;
  });
  portal(s, f1, f1, "frame");
  // Molecular sculpture on a slender pedestal.
  const mz = f1 - 1.5 - 1.2;
  k.beam("metal", [0, y, mz], [0, y + 1.05, mz], 0.1, 0.08, 16);
  const cy = y + 2.2;
  k.spin("y", 0.25, [0, cy, mz], (b) => {
    b.sphere("glass", 0.5, 0, 0, 0, 28);
    b.sphere("glowA", 0.24, 0, 0, 0, 16);
    const dirs: V3[] = [[0, -1, 0]];
    for (let i = 0; i < 3; i++) {
      const a = (i * 2 * PI) / 3;
      dirs.push([0.943 * Math.cos(a), 1 / 3, 0.943 * Math.sin(a)]);
    }
    dirs.forEach((d, i) => {
      const p: V3 = [d[0] * 1.2, d[1] * 1.2, d[2] * 1.2];
      b.beam("metal", [0, 0, 0], p, 0.05, 0.05, 8);
      b.sphere("glass", 0.36, ...p, 24);
      b.sphere(i % 2 ? "glowB" : "glowA", 0.16, ...p, 12);
      if (i > 0) {
        const q: V3 = [p[0] * 1.5, p[1] + 0.55, p[2] * 1.5];
        b.beam("metal", p, q, 0.035, 0.035, 6);
        b.sphere("shell", 0.17, ...q, 14);
      }
    });
  });
};

const math: Design = (s) => {
  const { k, w, fz } = s;
  const pf = fz - 1.0,
    pd = 4.35,
    pz = pf - pd / 2,
    ph = 3.85,
    top = G + ph;
  k.rbox("shell", w - 0.4, ph, pd, 1.1, 0, G, pz);
  ribbons(s, w - 0.4, pd, 0, pz, G + 0.85, 0.8, 1.1);
  ribbons(s, w - 0.4, pd, 0, pz, G + 2.3, 0.8, 1.1);
  k.halo("glowA", w - 0.4, pd, 1.1, 0, top - 0.32, pz);
  k.rring("leaf", w - 1.2, pd - 0.8, 0.8, 0.35, 0.14, 0, top, pz);
  portal(s, pf, pf, "pod");
  const mz = pz - 0.25,
    R = 2.5,
    wd = 0.95,
    th = 0.16;
  k.rbox("metal", 0.9, 0.5, 0.6, 0.1, 0, top, mz);
  k.box("glowB", 0.94, 0.04, 0.64, 0, top + 0.36, mz);
  const cy = top + 0.45 + R + (wd / 2) * Math.SQRT1_2 + th / 2;
  k.spin("y", 0.12, [0, cy, mz], (b) => {
    b.raw("shell", mobius(R, wd, th));
    b.tube("glowA", mobiusEdge(R, wd / 2 + 0.025), 0.035, true, 400, 6);
  });
};

const photo: Design = (s) => {
  const { k, w, fz } = s;
  const pf = fz - 1.0,
    pd = 4.5,
    pz = pf - pd / 2,
    ph = 3.8,
    top = G + ph;
  k.rbox("ceramic", w - 0.4, ph, pd, 0.3, 0, G, pz);
  ribbons(s, w - 0.4, pd, 0, pz, G + 0.85, 0.8, 0.3);
  ribbons(s, w - 0.4, pd, 0, pz, G + 2.3, 0.8, 0.3);
  k.halo("glowB", w - 0.4, pd, 0.3, 0, top - 0.3, pz);
  portal(s, pf, pf, "chamfer");
  const tz = -0.6,
    ts = 2.5,
    ttop = 14.3,
    th = ttop - top;
  k.rbox("shell", ts, th, ts, 0.14, 0, top, tz, PI / 4);
  k.at([0, top, tz], [0, PI / 4, 0], () => {
    for (const o of [-0.5, 0.5]) {
      for (const sz of [-1, 1]) k.box("pane", 0.22, th - 1.2, 0.05, o, 0.6, (sz * ts) / 2);
      for (const sx of [-1, 1]) k.box("pane", 0.05, th - 1.2, 0.22, (sx * ts) / 2, 0.6, o);
    }
  });
  const c = ts / Math.SQRT2,
    fh = th - 1.0;
  for (const sz of [-1, 1]) {
    k.box("glass", 0.08, fh, 0.85, 0, top, tz + sz * (c + 0.38));
    k.box("glowA", 0.1, fh, 0.06, 0, top, tz + sz * (c + 0.81));
  }
  for (const sx of [-1, 1]) {
    k.box("glass", 0.85, fh, 0.08, sx * (c + 0.38), top, tz);
    k.box("glowB", 0.06, fh, 0.1, sx * (c + 0.81), top, tz);
  }
  k.cyl("metal", 0.6, 0.6, 0, ttop, tz, 24);
  k.spin(
    "y",
    0.18,
    [0, ttop + 0.62, tz],
    (b) => {
      b.cyl("metal", 2.2, 0.1, 0, 0, 0, 72);
      b.cyl("pane", 2.05, 0.03, 0, 0.1, 0, 72);
      b.torus("glowA", 2.22, 0.04, [0, 0.05, 0]);
      for (let x = -1.8; x <= 1.81; x += 0.45) {
        const L = 2 * Math.sqrt(2.05 * 2.05 - x * x) - 0.12;
        b.box("glowB", 0.025, 0.02, L, x, 0.13, 0);
        b.box("glowB", L, 0.02, 0.025, 0, 0.13, x);
      }
    },
    [0.2, 0, 0],
  );
};

const dc: Design = (s) => {
  const { k } = s;
  const P: P2[] = [
    [-3.5, -2.1],
    [-3.0, -2.6],
    [3.0, -2.6],
    [3.5, -2.1],
    [3.5, 1.0],
    [2.6, 1.9],
    [-2.6, 1.9],
    [-3.5, 1.0],
  ];
  const ins = (p: P2): P2 => [p[0] * 0.78, -2.6 + (p[1] + 2.6) * 0.74];
  const y1 = G + 3.6,
    y2 = G + 5.4;
  const Q = P.map(ins);
  k.loft("shell", [{ pts: P, y: G }, { pts: P, y: y1 }, { pts: Q, y: y2 }]);
  portal(s, 1.9, 1.9, "chamfer");
  // Glowing rack slits.
  for (let j = 0; j < 9; j++) {
    const z = -1.85 + j * 0.33,
      m: Mat = j % 2 ? "glowB" : "glowA";
    for (const sx of [-1, 1]) k.box(m, 0.06, 2.4, 0.05, sx * 3.51, G + 0.6, z);
  }
  for (const sx of [-1, 1]) {
    for (const t of [0.25, 0.5, 0.75]) {
      const x = sx * (2.6 + 0.9 * t) + sx * 0.007,
        z = 1.9 - 0.9 * t + 0.007;
      k.box(t === 0.5 ? "glowB" : "glowA", 0.06, 2.4, 0.05, x, G + 0.6, z, sx * (PI / 4));
    }
    for (const x of [2.0, 2.35]) k.box("glowA", 0.06, 2.4, 0.05, sx * x, G + 0.6, 1.91);
  }
  // Glowing roof ridges.
  for (const i of [4, 5, 6, 7]) k.beam("glowA", [P[i][0], y1, P[i][1]], [Q[i][0], y2, Q[i][1]], 0.035, 0.035, 6);
  for (let i = 0; i < Q.length; i++) {
    const a = Q[i],
      b = Q[(i + 1) % Q.length];
    k.beam("glowB", [a[0], y2, a[1]], [b[0], y2, b[1]], 0.03, 0.03, 6);
  }
  for (let x = -1.44; x <= 1.45; x += 0.32) k.box("metal", 0.05, 0.65, 1.6, x, y2, -0.6);
  // Exhaust towers with turning fans.
  for (const sx of [-1, 1]) {
    const x = sx * 2.0,
      z = -1.8,
      tt = 9.3;
    k.cyl("metal", 0.45, tt - y2, x, y2, z, 32);
    k.torus("glowA", 0.47, 0.04, [x, 8.4, z]);
    k.torus("glowB", 0.47, 0.035, [x, 7.6, z]);
    k.torus("metal", 0.45, 0.06, [x, tt, z]);
    k.cyl("pane", 0.4, 0.02, x, tt + 0.01, z, 24);
    k.spin("y", 0.9 * sx, [x, tt + 0.1, z], (b) => {
      b.sphere("metal", 0.07, 0, 0, 0, 10);
      for (let i = 0; i < 4; i++) {
        const a = (i * PI) / 2;
        b.boxC("metal", 0.36, 0.02, 0.1, [0.2 * Math.cos(a), 0, -0.2 * Math.sin(a)], [0.35, a, 0]);
      }
    });
  }
};

const hall: Design = (s) => {
  const { k } = s;
  const pz = -0.4,
    R = 2.85,
    ky = 1.9,
    py = G;
  k.sphere("glass", R, 0, py, pz, 64, PI / 2, ky);
  k.at(
    [0, py, pz],
    [0, 0, 0],
    () => {
      for (let i = 0; i < 12; i++) k.torus("shell", R + 0.02, 0.06, [0, 0, 0], [0, ((i + 0.5) * PI) / 12, 0], PI, 64);
    },
    [1, ky, 1],
  );
  for (const f of [0.45, 0.75]) {
    const y = py + f * R * ky,
      rr = R * Math.sqrt(1 - f * f) + 0.02;
    if (y < 3.8) k.ringGap("shell", rr, 0.05, 0, y, pz, 0.8);
    else k.torus("shell", rr, 0.05, [0, y, pz]);
  }
  k.ringGap("glowB", R + 0.03, 0.04, 0, py + 0.12, pz, 0.7);
  // Tiered seating and a glowing core visible through the glass.
  k.cyl("ceramic", 2.2, 0.4, 0, py, pz - 0.3, 48);
  k.cyl("ceramic", 1.7, 0.8, 0, py, pz - 0.3, 48);
  k.cyl("ceramic", 1.2, 1.2, 0, py, pz - 0.3, 48);
  k.cyl("pane", 0.7, 3.2, 0, py, pz - 0.3, 32);
  const yTop = py + R * ky * Math.sqrt(1 - (0.7 / R) ** 2);
  k.cyl("glass", 0.65, 0.9, 0, yTop - 0.06, pz, 32);
  k.torus("glowA", 0.68, 0.04, [0, yTop, pz]);
  k.lathe("shell", [[0.001, 0.18], [0.88, 0.1], [0.88, 0], [0.001, 0]], 0, yTop + 0.84, pz, 40);
  k.torus("glowB", 0.89, 0.03, [0, yTop + 0.89, pz]);
  k.beam("metal", [0, yTop + 1.0, pz], [0, yTop + 2.0, pz], 0.05, 0.02, 8);
  const yEdge = 2.86;
  const rho = R * Math.sqrt(1 - ((yEdge - py) / (R * ky)) ** 2);
  portal(s, pz + R + 0.05, pz + Math.sqrt(Math.max(0, rho * rho - 1.72 * 1.72)), "arch");
};

const pai: Design = (s) => {
  const { k, fz } = s;
  const hf = fz - 1.0,
    hd = 4.4,
    hz = hf - hd / 2,
    hw = 6.4,
    hh = 3.9,
    top = G + hh;
  k.rbox("shell", hw, hh, hd, 0.25, 0, G, hz);
  for (const sx of [-1, 1]) {
    glaze(k, "x", 1.3, 2.9, sx * 2.45, G + 0.45, hf, 0.33);
    for (const y of [G + 1.4, G + 2.4]) k.box("metal", 1.3, 0.04, 0.1, sx * 2.45, y, hf);
    k.box("pane", 0.05, 1.0, hd - 0.8, sx * (hw / 2), G + 2.3, hz);
  }
  k.box("pane", hw - 0.8, 1.0, 0.05, 0, G + 2.3, hz - hd / 2);
  const v = new T.CylinderGeometry(2.25, 2.25, hw - 0.2, 48, 1, false, 0, PI);
  v.rotateZ(PI / 2);
  k.add("metal", v, { p: [0, top, hz], s: [1, 0.42, 1] });
  k.box("glowB", hw - 0.8, 0.04, 0.12, 0, top + 0.925, hz);
  portal(s, hf, hf, "canopy");
  // Gantry frames.
  const gzs = [-2.05, 1.0],
    Hc = 7.8,
    gx = 3.55;
  for (const gz of gzs) {
    for (const sx of [-1, 1]) {
      k.box("metal", 0.3, Hc, 0.3, sx * gx, G, gz);
      k.box("glowB", 0.04, Hc - 0.8, 0.06, sx * (gx + 0.16), G + 0.4, gz);
      k.beam("metal", [sx * gx, G + Hc - 1.0, gz], [sx * (gx - 0.75), G + Hc - 0.45, gz], 0.06);
    }
    k.box("metal", 2 * gx + 0.3, 0.45, 0.35, 0, G + Hc - 0.45, gz);
    k.box("glowA", 2 * gx, 0.05, 0.04, 0, G + Hc - 0.25, gz + 0.19);
  }
  for (const sx of [-1, 1]) k.box("metal", 0.3, 0.3, gzs[1] - gzs[0], sx * gx, G + Hc - 0.4, (gzs[0] + gzs[1]) / 2);
  k.box("metal", 0.8, 0.4, 0.6, 1.3, G + Hc - 0.85, gzs[1]);
  k.beam("metal", [1.3, G + Hc - 0.85, gzs[1]], [1.3, 6.1, gzs[1]], 0.02);
  k.sphere("glowA", 0.1, 1.3, 6.05, gzs[1], 12);
  // Robot arm sculpture on a turntable.
  const ax = -1.5;
  k.cyl("metal", 0.55, 0.3, ax, top + 0.84, hz, 32);
  k.spin("y", 0.3, [ax, top + 1.14, hz], (b) => {
    b.cyl("shell", 0.42, 0.35, 0, 0, 0, 28);
    b.sphere("shell", 0.3, 0, 0.6, 0, 20);
    b.beam("metal", [0, 0.6, 0], [0.55, 1.9, 0], 0.14, 0.11, 16);
    b.sphere("glowA", 0.17, 0.55, 1.9, 0, 16);
    b.torus("metal", 0.2, 0.04, [0.55, 1.9, 0], [0, 0, 0], PI * 2, 24);
    b.beam("shell", [0.55, 1.9, 0], [1.6, 1.45, 0], 0.11, 0.08, 16);
    b.sphere("glowB", 0.11, 1.6, 1.45, 0, 12);
    for (const sz of [-1, 1]) b.beam("metal", [1.62, 1.42, sz * 0.06], [1.66, 1.12, sz * 0.09], 0.025, 0.02, 6);
  });
};

const csie: Design = (s) => {
  const { k, w, fz } = s;
  const pf = fz - 1.0,
    pd = 4.6,
    pz = pf - pd / 2,
    ph = 3.9,
    top = G + ph;
  k.rbox("shell", w - 0.6, ph, pd, 0.3, 0, G, pz);
  ribbons(s, w - 0.6, pd, 0, pz, G + 0.85, 0.8, 0.3);
  ribbons(s, w - 0.6, pd, 0, pz, G + 2.3, 0.8, 0.3);
  k.halo("glowA", w - 0.6, pd, 0.3, 0, top - 0.3, pz);
  portal(s, pf, pf, "canopy");
  // Cantilevered white-framed glass tubes, alternating left / right.
  const boxes: [number, number, number, number, number, number][] = [
    [4.4, 2.4, 3.2, -0.9, -0.5, 0],
    [4.2, 2.4, 2.6, 1.15, -0.7, 0.22],
    [3.8, 2.3, 3.0, -0.75, -0.6, -0.18],
    [3.2, 2.2, 2.4, 0.6, -0.8, 0.3],
  ];
  let y = top;
  boxes.forEach(([bw, bh, bd, bx, bz, ry], i) => {
    const glow: Mat = i % 2 ? "glowB" : "glowA";
    k.at([bx, y, bz], [0, ry, 0], () => {
      k.box("pane", bw - 0.3, bh - 0.3, bd - 0.2, 0, 0.15, 0);
      for (const sz of [-1, 1]) {
        k.frameXY("shell", bw, bh, 0.32, 0.17, 0.26, 0, 0, sz * (bd / 2 - 0.13));
        k.frameXY(glow, bw - 0.34, bh - 0.34, 0.16, 0.04, 0.06, 0, 0.17, sz * (bd / 2 - 0.06));
      }
      for (const sx of [-1, 1]) for (const t of [-1, 0, 1]) k.box("metal", 0.08, bh - 0.3, 0.04, sx * (bw / 2 - 0.15), 0.15, (t * (bd - 0.6)) / 3);
      for (const t of [-1, 1]) for (const sz of [-1, 1]) k.box("metal", 0.04, bh - 0.3, 0.08, (t * (bw - 0.3)) / 6, 0.15, sz * (bd / 2 - 0.1));
    });
    y += bh;
  });
  // Slim service tower at front-left, linked by a glowing sky bridge.
  const sx = -3.7,
    sz = 1.45;
  k.rbox("shell", 0.9, 10.8, 0.9, 0.2, sx, G, sz);
  k.box("pane", 0.28, 9.6, 0.05, sx, G + 0.6, sz + 0.45);
  for (const cx of [-1, 1]) k.box("glowB", 0.05, 10.2, 0.05, sx + cx * 0.46, G + 0.3, sz + 0.46);
  k.halo("glowA", 0.9, 0.9, 0.2, sx, G + 10.5, sz);
  link(k, [sx, 9.6, sz], [-1.6, 9.6, 0.0], 0.9, 0.75);
  k.bar("glowB", [sx, 9.55, sz], [-1.6, 9.55, 0.0], 0.3, 0.04);
  // Data-ring antenna (tallest hall).
  const ax = 0.6,
    az = -0.8;
  k.cyl("metal", 0.35, 0.5, ax, y, az, 20);
  k.beam("metal", [ax, y + 0.5, az], [ax, 15.82, az], 0.09, 0.04, 10);
  k.sphere("glowA", 0.12, ax, 15.85, az, 14);
  k.spin("y", 0.5, [ax, y + 0.95, az], (b) => {
    b.torus("glowA", 0.95, 0.045, [0, 0, 0]);
    b.torus("metal", 0.95, 0.02, [0, -0.08, 0]);
    for (let i = 0; i < 3; i++) {
      const a = (i * 2 * PI) / 3;
      b.beam("metal", [0, 0, 0], [0.93 * Math.cos(a), 0, 0.93 * Math.sin(a)], 0.018, 0.018, 5);
    }
  });
  k.spin(
    "y",
    -0.7,
    [ax, y + 1.7, az],
    (b) => {
      b.torus("glowB", 0.62, 0.04, [0, 0, 0]);
      for (let i = 0; i < 3; i++) {
        const a = (i * 2 * PI) / 3;
        b.beam("metal", [0, 0, 0], [0.6 * Math.cos(a), 0, 0.6 * Math.sin(a)], 0.015, 0.015, 5);
      }
    },
    [0.3, 0, 0],
  );
};

const ee: Design = (s) => {
  const { k, w, fz } = s;
  const bf = fz - 1.0,
    bd = 4.3,
    bz = bf - bd / 2,
    bh = 4.4,
    top = G + bh;
  k.rbox("shell", w - 0.6, bh, bd, 0.7, 0, G, bz);
  ribbons(s, w - 0.6, bd, 0, bz, G + 0.8, 0.8, 0.7);
  ribbons(s, w - 0.6, bd, 0, bz, G + 2.3, 0.8, 0.7);
  k.halo("glowB", w - 0.6, bd, 0.7, 0, top - 0.3, bz);
  portal(s, bf, bf, "wing");
  const cz = -0.6,
    ch = 6.3;
  k.lathe("glass", [[1.8, 0], [0.85, ch]], 0, top, cz, 48);
  k.cyl("pane", 0.5, ch, 0, top, cz, 24);
  k.cyl("ceramic", 1.95, 0.25, 0, top, cz, 48);
  for (let i = 0; i < 10; i++) {
    const y = top + 0.4 + i * 0.6,
      rc = 1.8 - ((1.8 - 0.85) * (y - top)) / ch;
    k.torus(i % 2 ? "glowA" : "shell", rc + 0.02, i % 2 ? 0.04 : 0.12, [0, y, cz]);
  }
  const ty = top + ch + 0.25;
  k.torus("metal", 0.95, 0.3, [0, ty, cz], undefined, PI * 2, 48);
  k.torus("glowB", 1.27, 0.04, [0, ty, cz]);
  k.beam("metal", [0, top + ch, cz], [0, 14.85, cz], 0.08, 0.035, 10);
  k.beam("metal", [-0.9, 13.0, cz], [0.9, 13.0, cz], 0.025, 0.025, 6);
  k.beam("metal", [0, 13.8, cz - 0.6], [0, 13.8, cz + 0.6], 0.025, 0.025, 6);
  k.sphere("glowA", 0.13, 0, 14.9, cz, 14);
  for (const [x, z, ry] of [[-2.45, bz + 1.35, 0.6], [2.45, bz + 1.35, -0.6], [-2.4, bz - 1.4, 2.5]] as V3[]) {
    k.cyl("metal", 0.06, 0.55, x, top, z, 8);
    k.at([x, top + 0.5, z], [-0.75, ry, 0], () =>
      k.lathe("metal", [[0.001, 0], [0.3, 0.04], [0.55, 0.2], [0.53, 0.23], [0.28, 0.08], [0.001, 0.04]], 0, 0, 0, 28),
    );
  }
};

const home: Design = (s) => {
  const { k, hx, fz } = s;
  const f = fz - 1.0,
    b = -fz + 0.25,
    dz = (f + b) / 2,
    dd = f - b;
  const tiers = [
    { x0: -hx + 0.2, x1: -1.15, h: 7.0, g: "glowA" as Mat },
    { x0: -1.15, x1: 1.25, h: 5.4, g: "glowB" as Mat },
    { x0: 1.25, x1: hx - 0.2, h: 3.85, g: "glowA" as Mat },
  ];
  for (const t of tiers) {
    const tw = t.x1 - t.x0,
      tx = (t.x0 + t.x1) / 2,
      top = G + t.h;
    k.rbox("shell", tw, t.h, dd, 0.25, tx, G, dz);
    k.halo(t.g, tw, dd, 0.25, tx, top - 0.25, dz);
    // Floor-to-ceiling warm glazing per storey.
    for (let y = G + 0.3; y + 0.9 < top - 0.3; y += 1.3) {
      const L = t.x0 + 0.3,
        R = t.x1 - 0.3;
      const segs: [number, number][] = y < 3.75 ? [[L, Math.min(R, -1.85)], [Math.max(L, 1.85), R]] : [[L, R]];
      for (const [a, c] of segs) if (c - a > 0.3) glaze(k, "x", c - a, 0.9, (a + c) / 2, y, f, 0.6);
      glaze(k, "x", tw - 0.6, 0.9, tx, y, b, 0.6);
    }
    // Terrace: planter + greenery + glass rail.
    if (t.h < 7) {
      k.box("glass", tw - 0.3, 0.5, 0.04, tx, top, f - 0.08);
      k.rbox("ceramic", tw - 0.4, 0.32, 0.45, 0.12, tx, top, f - 0.4);
      for (let x = t.x0 + 0.4; x < t.x1 - 0.3; x += 0.38) k.sphere("leaf", 0.21, x, top + 0.36, f - 0.4, 12, PI, 0.75);
      k.beam("metal", [tx + 0.3, top, dz - 0.6], [tx + 0.3, top + 0.9, dz - 0.6], 0.05, 0.04, 8);
      k.sphere("leaf", 0.48, tx + 0.3, top + 1.2, dz - 0.6, 16, PI, 0.85);
    }
  }
  for (const sx of [-1, 1]) k.box("pane", 0.05, 0.9, dd - 0.8, sx * (hx - 0.2), G + 1.6, dz);
  // Rounded balconies on the tall wing.
  for (const y of [4.25, 5.55]) {
    k.rbox("ceramic", 1.6, 0.12, 0.9, 0.3, -2.17, y, f + 0.3);
    k.rring("glass", 1.6, 0.9, 0.3, 0.04, 0.45, -2.17, y + 0.12, f + 0.3);
  }
  // Pergola on the top tier.
  const pt = G + 7.0,
    px0 = -hx + 0.5,
    px1 = -1.45;
  for (const x of [px0, px1]) for (const z of [f - 0.4, b + 0.4]) k.box("metal", 0.07, 1.0, 0.07, x, pt, z);
  for (let z = b + 0.4; z <= f - 0.39; z += 0.45) k.box("metal", px1 - px0 + 0.2, 0.05, 0.08, (px0 + px1) / 2, pt + 1.0, z);
  k.rbox("leaf", px1 - px0 - 0.2, 0.12, dd - 1.2, 0.2, (px0 + px1) / 2, pt, dz);
  portal(s, f, f, "pod");
};

const lib: Design = (s) => {
  const { k, fz } = s;
  const pz = -0.3,
    tz = -0.5,
    TR = 2.25,
    Ht = 12.6;
  const chord = 1.7;
  const pts: P2[] = [];
  const pr = 3.15,
    a0 = Math.acos((chord - pz) / pr);
  for (let i = 0; i <= 48; i++) {
    const a = a0 + (i / 48) * (2 * PI - 2 * a0);
    pts.push([pr * Math.sin(a), pz + pr * Math.cos(a)]);
  }
  k.prism("ceramic", pts, 0.9, 0, G, 0);
  k.cyl("pane", TR, Ht - G - 0.9, 0, G + 0.9, tz, 64);
  for (let i = 0; i < 24; i++) {
    const a = ((i + 0.5) * 2 * PI) / 24,
      x = Math.sin(a) * (TR + 0.27),
      z = tz + Math.cos(a) * (TR + 0.27);
    const y0 = Math.abs(x) < 2.0 && Math.cos(a) > 0 ? 3.75 : G + 0.9;
    k.box("shell", 0.1, Ht + 1.3 - y0, 0.55, x, y0, z, a);
  }
  for (const y of [3.75, 6.0, 8.25, 10.5]) k.cyl("shell", TR + 0.55, 0.14, 0, y, tz, 64);
  k.cyl("shell", TR + 0.1, 0.35, 0, Ht, tz, 64);
  k.torus("glowA", 2.82, 0.055, [0, Ht + 1.25, tz]);
  k.torus("glowB", 2.82, 0.04, [0, Ht + 0.7, tz]);
  k.ringGap("glowB", 3.17, 0.035, 0, G + 0.75, pz, 0.62);
  k.beam("metal", [0, Ht + 0.35, tz], [0, Ht + 1.7, tz], 0.06, 0.04, 8);
  k.spin("y", 0.3, [0, Ht + 1.05, tz], (b) => {
    b.cyl("glass", 1.5, 0.5, 0, -0.25, 0, 48, 1.5, true);
    b.torus("glowB", 1.5, 0.03, [0, 0.25, 0]);
    b.torus("glowA", 1.5, 0.03, [0, -0.25, 0]);
    for (let i = 0; i < 4; i++) {
      const a = (i * PI) / 2;
      b.beam("metal", [0, 0.25, 0], [1.5 * Math.cos(a), 0.25, 1.5 * Math.sin(a)], 0.015, 0.015, 5);
    }
  });
  portal(s, Math.min(chord, tz + TR), tz + Math.sqrt(TR * TR - 1.72 * 1.72), "colonnade");
  void fz;
};

const psy: Design = (s) => {
  const { k } = s;
  const az = -0.3,
    ar = 1.95,
    al = 3.2,
    ay = G + ar - 0.08;
  k.add("shell", new T.CapsuleGeometry(ar, al, 12, 48), { p: [0, ay, az], r: [0, 0, PI / 2] });
  // Skylight + back band along the cylindrical part.
  for (const [t0, tl] of [[PI / 2 - 0.3, 0.6], [PI - 0.4, 0.8]])
    k.add("pane", new T.CylinderGeometry(ar + 0.03, ar + 0.03, al - 0.2, 48, 1, true, t0, tl), { p: [0, ay, az], r: [0, 0, PI / 2] });
  for (const sx of [-1, 1]) {
    k.add("pane", new T.SphereGeometry(ar + 0.025, 32, 8, 0, PI * 2, 0, 0.55), {
      p: [(sx * al) / 2, ay, az],
      r: [0, 0, -sx * (PI / 2)],
    });
    k.torus("glowA", ar + 0.03, 0.04, [(sx * al) / 2, ay, az], [0, PI / 2, 0]);
  }
  // Vertical capsule.
  const bx = -2.3,
    bz = -1.4,
    br = 1.15,
    bl = 5.0,
    by = -0.25 + br + bl / 2;
  k.add("ceramic", new T.CapsuleGeometry(br, bl, 12, 40), { p: [bx, by, bz] });
  k.cyl("pane", br + 0.03, 0.7, bx, 4.7, bz, 40, br + 0.03, true);
  for (const y of [2.2, 4.35, 5.6, 6.5]) k.torus("glowB", br + 0.03, 0.04, [bx, y, bz]);
  k.torus("glowB", ar + 0.03, 0.035, [0, ay, az], [0, PI / 2, 0], PI, 48);
  // Tilted capsule resting on the main pod, small pod at the back.
  k.add("shell", new T.CapsuleGeometry(0.85, 1.8, 10, 32), { p: [1.5, 4.4, -0.75], r: [0, 0, -1.0] });
  k.at([1.5, 4.4, -0.75], [0, 0, -1.0], () => k.torus("glowA", 0.88, 0.035, [0, 0, 0]));
  k.add("ceramic", new T.CapsuleGeometry(0.75, 1.5, 10, 32), { p: [2.6, 1.25, -1.9] });
  k.torus("glowB", 0.78, 0.035, [2.6, 1.7, -1.9]);
  const dy = G - ay;
  portal(s, az + ar, az + Math.sqrt(ar * ar - dy * dy), "pod");
};

const ls: Design = (s) => {
  const { k, w, fz } = s;
  const pf = fz - 1.0,
    pd = 4.3,
    pz = pf - pd / 2,
    ph = 3.9,
    top = G + ph;
  k.rbox("shell", w - 0.6, ph, pd, 0.5, 0, G, pz);
  ribbons(s, w - 0.6, pd, 0, pz, G + 0.85, 0.8, 0.5);
  ribbons(s, w - 0.6, pd, 0, pz, G + 2.3, 0.8, 0.5);
  k.halo("glowA", w - 0.6, pd, 0.5, 0, top - 0.3, pz);
  portal(s, pf, pf, "pod");
  // Greenhouse.
  const gx = -1.35,
    gz = -0.45,
    gl = 3.2,
    gd = 2.6;
  k.at([gx, top, gz], [0, PI / 2, 0], () => {
    const prof: P2[] = [[-gd / 2, 0], [gd / 2, 0], [gd / 2, 1.1], [0, 1.9], [-gd / 2, 1.1]];
    k.profile("glass", prof, gl, [0, 0, 0]);
    for (let t = -gl / 2 + 0.02; t <= gl / 2; t += gl / 4 - 0.01) {
      const p = prof.map(([x, y]) => [x, y, t] as V3);
      for (let i = 1; i < p.length; i++) k.beam("metal", p[i], p[(i + 1) % p.length], 0.025, 0.025, 5);
    }
    k.beam("metal", [0, 1.9, -gl / 2], [0, 1.9, gl / 2], 0.03, 0.03, 6);
    k.box("ceramic", gd - 0.5, 0.3, gl - 0.5, 0, 0, 0);
    for (let t = -1.1; t <= 1.1; t += 0.55) for (const x of [-0.6, 0, 0.6]) k.sphere("leaf", 0.26, x, 0.42, t, 12, PI, 0.8);
  });
  // DNA tower.
  const dx = 1.95,
    dz = -1.0,
    dTop = 13.0;
  k.cyl("glass", 0.8, dTop - top, dx, top, dz, 40, 0.8, true);
  k.cyl("pane", 0.32, dTop - top, dx, top, dz, 20);
  k.cyl("metal", 0.95, 0.3, dx, dTop, dz, 40);
  k.torus("glowA", 0.97, 0.04, [dx, dTop + 0.15, dz]);
  k.cyl("ceramic", 1.0, 0.18, dx, top, dz, 40);
  for (const x of [-2.6, 2.0]) {
    k.rbox("ceramic", 0.9, 0.3, 0.45, 0.12, x, top, pf - 0.4);
    for (const o of [-0.25, 0.05, 0.3]) k.sphere("leaf", 0.2, x + o, top + 0.34, pf - 0.4, 10, PI, 0.75);
  }
  k.spin("y", 0.3, [dx, top, dz], (b) => {
    const H = dTop - top - 0.15,
      turns = 2.75,
      RH = 1.22,
      N = 260;
    for (const ph of [0, PI]) {
      const pts: V3[] = [];
      for (let i = 0; i <= N; i++) {
        const t = i / N,
          a = t * turns * 2 * PI + ph;
        pts.push([RH * Math.cos(a), t * H + 0.1, RH * Math.sin(a)]);
      }
      b.tube("shell", pts, 0.1, false, 320, 8);
    }
    const rungs = 22;
    for (let j = 0; j < rungs; j++) {
      const t = (j + 0.5) / rungs;
      for (const ph of [0, PI]) {
        const a = t * turns * 2 * PI + ph;
        b.beam(j % 2 ? "glowA" : "glowB", [1.14 * Math.cos(a), t * H + 0.1, 1.14 * Math.sin(a)], [0.82 * Math.cos(a), t * H + 0.1, 0.82 * Math.sin(a)], 0.035, 0.035, 6);
      }
    }
  });
};

const med: Design = (s) => {
  const { k } = s;
  const cz = -0.5,
    a = 1.15,
    ex = 2.9,
    ez = 2.3,
    Ht = 14.0;
  const P: P2[] = (
    [
      [-a, ez], [a, ez], [a, a], [ex, a], [ex, -a], [a, -a],
      [a, -ez], [-a, -ez], [-a, -a], [-ex, -a], [-ex, a], [-a, a],
    ] as P2[]
  ).map(([x, z]) => [x, z + cz]);
  k.loft("shell", [{ pts: P, y: G }, { pts: P, y: Ht }]);
  portal(s, cz + ez, cz + a, "colonnade");
  for (const sx of [-1, 1])
    for (const sz of [-1, 1]) {
      const y0 = sz > 0 ? 3.8 : G + 0.3;
      k.box("pane", 0.34, Ht - 0.3 - y0, 0.34, sx * a, y0, cz + sz * a);
    }
  for (const sx of [-1, 1]) k.box("pane", 0.05, Ht - 1.6, 1.2, sx * (ex + 0.0), G + 0.8, cz);
  k.box("pane", 1.2, Ht - 1.6, 0.05, 0, G + 0.8, cz - ez);
  k.box("pane", 1.2, Ht - 4.6, 0.05, 0, 3.9, cz + ez);
  const outer: P2[] = [[a, ez], [-a, ez], [a, -ez], [-a, -ez], [ex, a], [ex, -a], [-ex, a], [-ex, -a]];
  for (const [x, z] of outer) {
    const y0 = z > 0 && Math.abs(x) < 2 ? 3.8 : G + 0.3;
    k.box("glowA", 0.06, Ht - 0.2 - y0, 0.06, x + Math.sign(x) * 0.012, y0, cz + z + Math.sign(z) * 0.012);
  }
  for (let i = 0; i < P.length; i++) {
    const p = P[i],
      q = P[(i + 1) % P.length];
    k.beam("glowB", [p[0], Ht, p[1]], [q[0], Ht, q[1]], 0.035, 0.035, 6);
  }
  k.cyl("metal", 1.0, 0.5, 0, Ht, cz, 32);
  k.cyl("metal", 2.7, 0.14, 0, Ht + 0.5, cz, 72);
  k.cyl("pane", 2.5, 0.02, 0, Ht + 0.64, cz, 72);
  k.torus("glowA", 2.72, 0.045, [0, Ht + 0.57, cz]);
  for (const sx of [-1, 1]) k.box("glowB", 0.2, 0.03, 1.4, sx * 0.45, Ht + 0.66, cz);
  k.box("glowB", 0.7, 0.03, 0.2, 0, Ht + 0.66, cz);
};

const lang: Design = (s) => {
  const { k, fz } = s;
  const cf = fz - 1.0,
    cb = -2.4,
    cz = (cf + cb) / 2,
    cd = cf - cb,
    ch = 3.85;
  k.rbox("ceramic", 6.4, ch, cd, 0.2, 0, G, cz);
  for (const sx of [-1, 1]) glaze(k, "x", 1.2, ch - 0.6, sx * 2.5, G + 0.3, cf, 0.4);
  k.box("pane", 0.05, ch - 1.2, cd - 0.8, 3.2, G + 0.6, cz);
  k.box("pane", 0.05, ch - 1.2, cd - 0.8, -3.2, G + 0.6, cz);
  k.box("pane", 5.6, ch - 1.2, 0.05, 0, G + 0.6, cb);
  portal(s, cf, cf, "arch");
  const yt = (x: number) => 5.5 + 1.0 * Math.sin((2 * PI * x) / 3.4 + 0.5);
  const th = 0.28,
    X = 4.0,
    N = 48;
  const pts: P2[] = [];
  for (let i = 0; i <= N; i++) {
    const x = -X + (2 * X * i) / N;
    pts.push([x, yt(x) - th]);
  }
  for (let i = N; i >= 0; i--) {
    const x = -X + (2 * X * i) / N;
    pts.push([x, yt(x)]);
  }
  const rz0 = -2.75,
    rz1 = 2.65;
  k.profile("shell", pts, rz1 - rz0, [0, 0, (rz0 + rz1) / 2]);
  const edge = (z: number, off: number): V3[] => {
    const e: V3[] = [];
    for (let i = 0; i <= N; i++) {
      const x = -X + (2 * X * i) / N;
      e.push([x, yt(x) + off, z]);
    }
    return e;
  };
  k.tube("glowA", edge(rz1 + 0.025, -0.02), 0.035, false, 160, 6);
  k.tube("glowB", edge(rz1 + 0.025, -th + 0.02), 0.03, false, 160, 6);
  k.tube("glowB", edge(rz0 - 0.025, -0.02), 0.035, false, 160, 6);
  const cols = (z: number, xs: number[]) => {
    for (const x of xs) {
      const y1 = yt(x) - th + 0.05;
      k.cyl("shell", 0.09, y1 - G, x, G, z, 14);
    }
  };
  cols(2.35, [-3.75, -2.85, -1.95, 1.95, 2.85, 3.75]);
  cols(-2.5, [-3.75, -2.5, -1.25, 0, 1.25, 2.5, 3.75]);
};

const phil: Design = (s) => {
  const { k } = s;
  const hz = -0.15,
    HR = 2.5,
    hh = 4.3,
    top = G + hh;
  k.cyl("pane", HR, hh, 0, G, hz, 72);
  for (let i = 0; i < 28; i++) {
    const a = (i * 2 * PI) / 28,
      x = (HR + 0.02) * Math.sin(a),
      z = hz + (HR + 0.02) * Math.cos(a);
    if (Math.abs(x) < 1.85 && Math.cos(a) > 0) continue;
    k.box("metal", 0.05, hh, 0.08, x, G, z, a);
  }
  k.lathe("shell", [[0.001, 0], [3.65, 0], [3.75, 0.1], [3.7, 0.22], [3.3, 0.36], [0.001, 0.44]], 0, top, hz, 72);
  k.torus("glowA", 3.75, 0.035, [0, top + 0.1, hz]);
  for (let i = 0; i < 14; i++) {
    const a = (i * 2 * PI) / 14,
      x = 3.05 * Math.sin(a),
      z = hz + 3.05 * Math.cos(a);
    if (Math.abs(x) < 2.0 && Math.cos(a) > 0) continue;
    k.cyl("metal", 0.07, hh, x, G, z, 10);
  }
  const t2 = top + 0.44;
  k.cyl("metal", 0.35, 0.86, 0, t2, hz, 20);
  for (let i = 0; i < 6; i++) {
    const a = (i * PI) / 3;
    k.beam("metal", [1.2 * Math.cos(a), t2, hz + 1.2 * Math.sin(a)], [1.2 * Math.cos(a), t2 + 0.86, hz + 1.2 * Math.sin(a)], 0.03, 0.03, 6);
  }
  const d2 = t2 + 0.86;
  k.lathe("shell", [[0.001, 0], [1.95, 0], [2.0, 0.08], [1.9, 0.2], [0.001, 0.28]], 0, d2, hz, 56);
  k.torus("glowB", 2.0, 0.03, [0, d2 + 0.08, hz]);
  k.cyl("metal", 0.2, 0.62, 0, d2 + 0.28, hz, 16);
  const d3 = d2 + 0.9;
  k.lathe("shell", [[0.001, 0], [0.98, 0], [1.0, 0.06], [0.9, 0.16], [0.001, 0.2]], 0, d3, hz, 40);
  k.torus("glowA", 1.0, 0.025, [0, d3 + 0.06, hz]);
  k.beam("metal", [0, d3 + 0.2, hz], [0, d3 + 1.0, hz], 0.04, 0.015, 8);
  // Stele.
  k.box("shell", 0.75, 5.0, 0.3, -3.55, G, 2.35);
  k.box("glowA", 0.05, 3.6, 0.04, -3.55, G + 0.8, 2.51);
  k.box("ceramic", 1.0, 0.18, 0.55, -3.55, G, 2.35);
  portal(s, hz + HR, hz + Math.sqrt(HR * HR - 1.72 * 1.72), "pod");
};

const law: Design = (s) => {
  const { k, fz } = s;
  const cf = 1.55,
    cb = -2.45,
    cz = (cf + cb) / 2,
    cd = cf - cb,
    ch = 5.3;
  k.rbox("ceramic", 6.2, ch, cd, 0.2, 0, G, cz);
  for (const sx of [-1, 1]) glaze(k, "x", 1.1, ch - 0.4, sx * 2.45, G + 0.2, cf, 0.37);
  glaze(k, "x", 3.7, ch - 3.9, 0, 3.9, cf, 0.62);
  for (const sx of [-1, 1]) k.box("pane", 0.05, ch - 1.4, cd - 0.8, sx * 3.1, G + 0.6, cz);
  portal(s, cf, cf, "colonnade");
  for (const x of [-3.25, -2.6, -1.95, 1.95, 2.6, 3.25]) {
    k.box("shell", 0.16, ch, 0.9, x, G, 2.3);
    k.box("glowA", 0.06, ch - 0.6, 0.04, x, G + 0.3, 2.76);
  }
  const s1 = G + ch;
  k.rbox("glowB", 6.9, 0.1, 5.3, 0.15, 0, s1, 0, 0, 0);
  k.rbox("shell", 7.4, 0.45, 5.6, 0.18, 0, s1 + 0.1, 0);
  const u = s1 + 0.55,
    uh = 2.8;
  glassVolume(k, 4.2, uh, 2.8, 0, u, -0.6, 0.6, 1.4);
  for (const sx of [-1, 1]) for (const sz of [-1, 1]) k.box("metal", 0.1, uh, 0.1, sx * 2.1, u, -0.6 + sz * 1.4);
  k.rbox("glowA", 5.4, 0.1, 3.8, 0.15, 0, u + uh, -0.5, 0.06, 0);
  k.rbox("shell", 6.0, 0.4, 4.3, 0.18, 0, u + uh + 0.1, -0.5, 0.06);
  void fz;
};

const mgmt: Design = (s) => {
  const { k, w, fz } = s;
  const pf = fz - 1.0,
    pd = 4.6,
    pz = pf - pd / 2,
    ph = 3.9,
    top = G + ph;
  k.rbox("ceramic", w - 0.6, ph, pd, 0.4, 0, G, pz);
  ribbons(s, w - 0.6, pd, 0, pz, G + 0.85, 0.8, 0.4);
  ribbons(s, w - 0.6, pd, 0, pz, G + 2.3, 0.8, 0.4);
  k.halo("glowB", w - 0.6, pd, 0.4, 0, top - 0.3, pz);
  portal(s, pf, pf, "canopy");
  const tz = -0.6,
    n = 9,
    fh = 1.2;
  let y = top;
  for (let i = 0; i < n; i++) {
    k.at([0, y, tz], [0, i * 0.13, 0], () => {
      k.rbox("pane", 3.0, fh - 0.16, 3.0, 0.55, 0, 0, 0);
      k.rbox("shell", 3.5, 0.16, 3.5, 0.75, 0, fh - 0.16, 0);
      k.halo(i % 2 ? "glowA" : "glowB", 3.5, 3.5, 0.75, 0, fh - 0.12, 0, 0, 0.04, 0.035);
      for (const sx of [-1, 1]) for (const sz of [-1, 1]) k.box("metal", 0.08, fh - 0.16, 0.08, sx * 1.36, 0, sz * 1.36);
    });
    y += fh;
  }
  k.at([0, y, tz], [0, n * 0.13, 0], () => {
    for (const sx of [-1, 1]) {
      k.box("glass", 0.06, 1.3, 2.0, sx * 0.5, 0, 0);
      k.box("glowA", 0.08, 0.05, 2.0, sx * 0.5, 1.3, 0);
    }
    k.beam("metal", [0, 0, 0], [0, 1.1, 0], 0.05, 0.02, 8);
  });
};

const econ: Design = (s) => {
  const { k } = s;
  const bars: [number, number, number][] = [
    [-2.7, 4.3, 1.4],
    [-1.35, 5.6, 1.8],
    [0, 7.0, 1.8],
    [1.35, 9.2, 1.8],
    [2.7, 11.6, 1.95],
  ];
  const zb = -2.4;
  bars.forEach(([x, h, zf], i) => {
    const zc = (zf + zb) / 2,
      dd = zf - zb;
    k.rbox(i % 2 ? "ceramic" : "shell", 1.3, h, dd, 0.12, x, G, zc);
    k.halo(i % 2 ? "glowB" : "glowA", 1.3, dd, 0.12, x, G + h - 0.3, zc);
    const y0 = Math.abs(x) < 1.85 ? 3.9 : G + 0.6;
    if (G + h - 0.5 - y0 > 0.4) k.box("pane", 0.5, G + h - 0.5 - y0, 0.05, x, y0, zf);
    k.box("pane", 0.5, h - 1.1, 0.05, x, G + 0.6, zb);
    if (i < bars.length - 1) k.box("pane", 0.06, Math.min(h, bars[i + 1][1]) - 0.4, 3.6, x + 0.675, G + 0.2, -0.3);
  });
  for (const sx of [-1, 1]) k.box("pane", 0.05, 3.0, 3.0, sx * 3.35, G + 0.6, -0.5);
  portal(s, 1.8, 1.8, "wing");
  const pts: V3[] = bars.map(([x, h, zf]) => [x, G + h + 0.55, zf - 0.4]);
  bars.forEach(([x, h, zf]) => k.beam("metal", [x, G + h, zf - 0.4], [x, G + h + 0.55, zf - 0.4], 0.03, 0.03, 6));
  const last = pts[pts.length - 1];
  const tipBase: V3 = [last[0] + 0.45, last[1] + 0.85, last[2]];
  k.tube("glowB", [...pts, tipBase], 0.05, false, 120, 8);
  k.beam("glowB", tipBase, [tipBase[0] + 0.2, tipBase[1] + 0.38, tipBase[2]], 0.16, 0.001, 12);
};

const agri: Design = (s) => {
  const { k } = s;
  const x0 = -3.45,
    x1 = 2.0,
    L = x1 - x0,
    xc = (x0 + x1) / 2;
  const steps = [
    { zf: 1.8, zb: 0.7, h: 3.9 },
    { zf: 0.7, zb: -0.4, h: 4.75 },
    { zf: -0.4, zb: -1.5, h: 5.6 },
    { zf: -1.5, zb: -2.55, h: 6.45 },
  ];
  steps.forEach((st, i) => {
    const zc = (st.zf + st.zb) / 2,
      dd = st.zf - st.zb;
    k.box("shell", L, st.h, dd, xc, G, zc);
    k.box("leaf", L - 0.3, 0.14, dd - 0.3, xc, G + st.h, zc - 0.05);
    k.box(i % 2 ? "glowB" : "glowA", L, 0.05, 0.05, xc, G + st.h - 0.14, st.zf + 0.012);
    if (i > 0) {
      const hp = steps[i - 1].h;
      k.box("pane", L - 0.6, st.h - hp - 0.3, 0.05, xc, G + hp + 0.15, st.zf);
    }
    k.box("pane", 0.05, Math.min(st.h - 1.0, 2.6), dd - 0.3, x0, G + 0.6, zc);
  });
  for (const y of [G + 0.8, G + 2.2]) {
    k.box("pane", -1.85 - (x0 + 0.3), 0.8, 0.05, (x0 + 0.3 - 1.85) / 2, y, 1.8);
  }
  portal(s, 1.8, 1.8, "wing");
  // Vertical farm column.
  const fx = 2.85,
    fzc = -0.6,
    ft = 10.4;
  k.cyl("ceramic", 1.0, 0.5, fx, G, fzc, 40);
  k.cyl("glass", 0.85, ft - G - 0.5, fx, G + 0.5, fzc, 40, 0.85, true);
  k.cyl("metal", 0.12, ft - G - 0.5, fx, G + 0.5, fzc, 12);
  for (let y = G + 1.0; y < ft - 0.4; y += 0.55) {
    k.cyl("metal", 0.72, 0.03, fx, y - 0.03, fzc, 28);
    k.cyl("leaf", 0.7, 0.1, fx, y, fzc, 28);
  }
  k.cyl("metal", 0.95, 0.35, fx, ft, fzc, 40);
  k.torus("glowA", 0.97, 0.04, [fx, ft + 0.18, fzc]);
  for (const y of [3.4, 6.6]) k.torus("glowB", 0.87, 0.03, [fx, y, fzc]);
  // Wind turbines.
  const turbine = (x: number, base: number, hub: number, R: number, dir: number) => {
    const z = -2.0;
    k.beam("metal", [x, base - 0.05, z], [x, hub, z], 0.12, 0.07, 14);
    k.box("metal", 0.3, 0.3, 0.7, x, hub - 0.15, z + 0.1);
    k.spin("z", 0.6 * dir, [x, hub, z + 0.5], (b) => {
      b.sphere("shell", 0.14, 0, 0, 0, 14);
      for (let i = 0; i < 3; i++) {
        const a = (i * 2 * PI) / 3;
        b.boxC("shell", 0.14, R - 0.08, 0.04, [(-Math.sin(a) * (R + 0.08)) / 2, (Math.cos(a) * (R + 0.08)) / 2, 0], [0, 0.25, a], "ZYX");
      }
    });
  };
  turbine(-2.6, G + 6.45, 10.45, 1.6, 1);
  turbine(0.8, G + 6.45, 9.45, 1.25, -1);
};

/** Fallback: rounded tower for unknown ids. */
const generic: Design = (s) => {
  const { k, w, fz, spec } = s;
  const pf = fz - 1.0,
    pd = 4.4,
    pz = pf - pd / 2,
    h = clamp(spec.height * 1.4, 5, 12);
  k.rbox("shell", w - 0.6, h, pd, 0.5, 0, G, pz);
  ribbons(s, w - 0.6, pd, 0, pz, G + 0.85, 0.8, 0.5);
  k.halo("glowA", w - 0.6, pd, 0.5, 0, G + h - 0.3, pz);
  portal(s, pf);
};

export const DESIGNS: Record<string, Design> = {
  "dept-ce": ce,
  "dept-me": me,
  "dept-che": che,
  "dept-mse": mse,
  "dept-phys": phys,
  "dept-chem": chem,
  "dept-math": math,
  "dept-photonics-semi": photo,
  "supercompute-datacenter": dc,
  "digital-lecture-hall": hall,
  "robotics-foundry": pai,
  "dept-csie": csie,
  "dept-ee": ee,
  "home-base": home,
  "central-library": lib,
  "dept-psy": psy,
  "dept-ls": ls,
  "dept-med": med,
  "dept-lang": lang,
  "dept-phil": phil,
  "dept-law": law,
  "dept-mgmt": mgmt,
  "dept-econ": econ,
  "dept-agri": agri,
};
export const FALLBACK = generic;
