import { useEffect, useRef } from "react";
import {
  evaluateSurfaceGrid,
  sampleCurve,
  type LivingEquationLesson,
  type SurfaceGridData,
} from "./livingEquationEngine";

export type LivingPlotMode = "value" | "derivative" | "family" | "surface3d";

interface LivingEquationCanvasProps {
  lesson: LivingEquationLesson;
  params: Record<string, number>;
  referenceParams: Record<string, number>;
  showGhost: boolean;
  probeX: number;
  plotMode: LivingPlotMode;
  darkMode: boolean;
  marbleDropSeed: number;
  highlightOvershoot: boolean;
  activeParamColor?: string;
  visible?: boolean;
  showProbe?: boolean;
  onProbeXChange: (nextX: number) => void;
}

interface MarbleState {
  u: number;
  v: number;
  vu: number;
  vv: number;
  trail: Array<[number, number]>;
  slow: number;
  still: boolean;
}

function easeCubic(t: number): number {
  return t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2;
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function hexToRgb(hex: string): [number, number, number] {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return [92, 225, 255];
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function rgba(hex: string, alpha: number): string {
  const [r, g, b] = hexToRgb(hex);
  return `rgba(${r},${g},${b},${alpha})`;
}

function fmtTick(v: number): string {
  const a = Math.abs(v);
  if (a < 1e-6) return "0";
  if (a >= 100) return v.toFixed(0);
  if (a >= 10) return v.toFixed(1).replace(/\.0$/, "");
  return v.toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
}

function buildLinearTicks(lo: number, hi: number, count: number): number[] {
  if (!Number.isFinite(lo) || !Number.isFinite(hi) || hi <= lo) return [0];
  const raw = (hi - lo) / Math.max(2, count);
  const mag = Math.pow(10, Math.floor(Math.log10(raw)));
  const norm = raw / mag;
  const step = (norm <= 1.5 ? 1 : norm <= 3 ? 2 : norm <= 7 ? 5 : 10) * mag;
  const out: number[] = [];
  const start = Math.ceil(lo / step - 1e-6) * step;
  for (let v = start; v <= hi + step * 0.001; v += step) {
    out.push(Number(v.toFixed(6)));
    if (out.length > 10) break;
  }
  return out;
}

/**
 * High-DPI 60fps Lore Living Equations Canvas (inspired by LoreForge commons/ui/plot/eqlive.js):
 * - Smooth cubic-eased glowing curves with ghost comparison baseline
 * - Interactive scrubbing with crosshair, tangent slope triangle & live readout pill
 * - Authentic 3D Parametric Surface with drag-orbit, marching-squares contours & rolling −∇f marbles
 */
export function LivingEquationCanvas({
  lesson,
  params,
  referenceParams,
  showGhost,
  probeX,
  plotMode,
  darkMode,
  marbleDropSeed,
  highlightOvershoot,
  activeParamColor,
  visible = true,
  showProbe = true,
  onProbeXChange,
}: LivingEquationCanvasProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);

  // Persistent animation/orbit state across renders
  const stateRef = useRef<{
    raf: number;
    fromPts: Array<{ x: number; y: number }> | null;
    toPts: Array<{ x: number; y: number }> | null;
    curPts: Array<{ x: number; y: number }> | null;
    ghostPts: Array<{ x: number; y: number }> | null;
    familyPts: Array<{ val: number; pts: Array<{ x: number; y: number }> }>;
    yLo: number;
    yHi: number;
    t0: number;
    lessonId: string;
    plotMode: LivingPlotMode;
    yaw: number;
    pitch: number;
    grid: SurfaceGridData | null;
    marbles: MarbleState[];
    dragMode: "none" | "scrub" | "orbit";
    dragStartX: number;
    dragStartY: number;
    dragStartYaw: number;
    dragStartPitch: number;
    width: number;
    height: number;
  }>({
    raf: 0,
    fromPts: null,
    toPts: null,
    curPts: null,
    ghostPts: null,
    familyPts: [],
    yLo: lesson.yMin,
    yHi: lesson.yMax,
    t0: 0,
    lessonId: lesson.id,
    plotMode,
    yaw: -0.72,
    pitch: 0.56,
    grid: null,
    marbles: [],
    dragMode: "none",
    dragStartX: 0,
    dragStartY: 0,
    dragStartYaw: -0.72,
    dragStartPitch: 0.56,
    width: 520,
    height: 236,
  });

  // Latest props ref so RAF loop always reads fresh state without restarting
  const propsRef = useRef({
    lesson,
    params,
    referenceParams,
    showGhost,
    probeX,
    plotMode,
    darkMode,
    highlightOvershoot,
    activeParamColor,
    showProbe,
    onProbeXChange,
  });
  propsRef.current = {
    lesson,
    params,
    referenceParams,
    showGhost,
    probeX,
    plotMode,
    darkMode,
    highlightOvershoot,
    activeParamColor,
    showProbe,
    onProbeXChange,
  };

  const kickRef = useRef<() => void>(() => {});

  // Core Canvas renderer & RAF loop lifecycle
  useEffect(() => {
    const canvas = canvasRef.current;
    const host = hostRef.current;
    if (!canvas || !host) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const PAD = { l: 50, r: 18, t: 28, b: 36 };

    const syncSize = () => {
      const rect = host.getBoundingClientRect();
      if (rect.width < 40 || rect.height < 40) return null;
      const w = Math.floor(rect.width);
      const h = Math.floor(rect.height);
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      if (canvas.width !== w * dpr || canvas.height !== h * dpr) {
        canvas.width = w * dpr;
        canvas.height = h * dpr;
      }
      stateRef.current.width = w;
      stateRef.current.height = h;
      return { w, h, dpr };
    };

    const strokeGlow = (
      pts: Array<[number, number]>,
      color: string,
      width: number,
      dash: number[] | null,
      glow: number,
    ) => {
      if (pts.length < 2) return;
      ctx.save();
      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      ctx.setLineDash(dash ?? []);
      const buildPath = () => {
        ctx.beginPath();
        let on = false;
        for (const [x, y] of pts) {
          if (!Number.isFinite(x) || !Number.isFinite(y)) {
            on = false;
            continue;
          }
          if (on) ctx.lineTo(x, y);
          else {
            ctx.moveTo(x, y);
            on = true;
          }
        }
      };
      if (glow > 0) {
        buildPath();
        ctx.strokeStyle = rgba(color, 0.12 * glow);
        ctx.lineWidth = width * 4.2;
        ctx.stroke();
        buildPath();
        ctx.strokeStyle = rgba(color, 0.26 * glow);
        ctx.lineWidth = width * 2.1;
        ctx.stroke();
      }
      buildPath();
      ctx.strokeStyle = color;
      ctx.lineWidth = width;
      ctx.stroke();
      ctx.restore();
    };

    const drawDot = (x: number, y: number, color: string, bg: string, r = 5.2) => {
      ctx.fillStyle = rgba(color, 0.22);
      ctx.beginPath();
      ctx.arc(x, y, r * 2.3, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = bg;
      ctx.beginPath();
      ctx.arc(x, y, r * 0.42, 0, Math.PI * 2);
      ctx.fill();
    };

    const zAt = (grid: SurfaceGridData, u: number, v: number): number => {
      const G = grid.gridN;
      const fi = Math.max(0, Math.min(G - 1.0001, u * (G - 1)));
      const fj = Math.max(0, Math.min(G - 1.0001, v * (G - 1)));
      const i = Math.floor(fi);
      const j = Math.floor(fj);
      const a = fi - i;
      const b = fj - j;
      const z = (jj: number, ii: number) => grid.zn[jj]?.[ii] ?? 0;
      return (1 - b) * ((1 - a) * z(j, i) + a * z(j, i + 1)) + b * ((1 - a) * z(j + 1, i) + a * z(j + 1, i + 1));
    };

    const stepMarbles = (grid: SurfaceGridData): boolean => {
      const marbles = stateRef.current.marbles;
      if (!marbles.length) return false;
      let moving = false;
      const h = 1 / (grid.gridN - 1);
      for (const m of marbles) {
        if (m.still) continue;
        const gu = (zAt(grid, Math.min(1, m.u + h), m.v) - zAt(grid, Math.max(0, m.u - h), m.v)) / (2 * h);
        const gv = (zAt(grid, m.u, Math.min(1, m.v + h)) - zAt(grid, m.u, Math.max(0, m.v - h))) / (2 * h);
        m.vu = 0.86 * m.vu - 0.0026 * gu;
        m.vv = 0.86 * m.vv - 0.0026 * gv;
        m.u = Math.max(0, Math.min(1, m.u + m.vu));
        m.v = Math.max(0, Math.min(1, m.v + m.vv));
        m.trail.push([m.u, m.v]);
        if (m.trail.length > 130) m.trail.shift();
        if (Math.hypot(m.vu, m.vv) < 2.5e-5 && ++m.slow > 18) m.still = true;
        else moving = true;
      }
      return moving;
    };

    const draw2d = (w: number, h: number, pts: Array<{ x: number; y: number }>) => {
      const p = propsRef.current;
      const st = stateRef.current;
      const dark = p.darkMode;
      const bg = dark ? "#0D151F" : "#FFFFFF";
      const gridCol = dark ? "rgba(148, 178, 206, 0.11)" : "rgba(15, 23, 42, 0.08)";
      const axisCol = dark ? "rgba(148, 178, 206, 0.34)" : "rgba(15, 23, 42, 0.30)";
      const textMuted = dark ? "#9BB0C4" : "#475569";
      const textHi = dark ? "#E8F1FA" : "#172033";
      const mainColor =
        p.plotMode === "derivative"
          ? dark
            ? "#4ADE80"
            : "#047857"
          : dark
            ? "#5DDEFA"
            : "#2563EB";
      const warmCol = dark ? "#F2BE78" : "#925A16";
      const mono = "ui-monospace, SFMono-Regular, Menlo, monospace";

      // Matte slate chalkboard / crisp white textbook canvas backdrop
      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, w, h);

      // Subtle drafting dot pattern
      ctx.fillStyle = dark ? "rgba(148, 178, 206, 0.06)" : "rgba(15, 23, 42, 0.045)";
      for (let gx = PAD.l + 18; gx < w - PAD.r; gx += 26) {
        for (let gy = PAD.t + 14; gy < h - PAD.b; gy += 26) {
          ctx.fillRect(gx, gy, 1, 1);
        }
      }

      const pw = w - PAD.l - PAD.r;
      const ph = h - PAD.t - PAD.b;
      const xSpan = Math.max(1e-6, p.lesson.xMax - p.lesson.xMin);
      const ySpan = Math.max(1e-6, st.yHi - st.yLo);
      const sx = (x: number) => PAD.l + ((x - p.lesson.xMin) / xSpan) * pw;
      const sy = (y: number) => PAD.t + (1 - Math.max(-0.08, Math.min(1.08, (y - st.yLo) / ySpan))) * ph;

      // Numeric grid ticks
      ctx.font = `12px ${mono}`;
      const yTicks = buildLinearTicks(st.yLo, st.yHi, 4);
      ctx.textAlign = "right";
      ctx.textBaseline = "middle";
      for (const v of yTicks) {
        const yy = Math.round(sy(v)) + 0.5;
        if (yy < PAD.t - 1 || yy > PAD.t + ph + 1) continue;
        ctx.strokeStyle = gridCol;
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(PAD.l, yy);
        ctx.lineTo(PAD.l + pw, yy);
        ctx.stroke();
        ctx.fillStyle = textMuted;
        ctx.fillText(fmtTick(v), PAD.l - 7, yy);
      }

      const xTicks = buildLinearTicks(p.lesson.xMin, p.lesson.xMax, 5);
      ctx.textAlign = "center";
      ctx.textBaseline = "top";
      for (const v of xTicks) {
        const xx = Math.round(sx(v)) + 0.5;
        if (xx < PAD.l - 1 || xx > PAD.l + pw + 1) continue;
        ctx.strokeStyle = gridCol;
        ctx.beginPath();
        ctx.moveTo(xx, PAD.t);
        ctx.lineTo(xx, PAD.t + ph);
        ctx.stroke();
        // Avoid colliding with the Y-axis '0' right at the origin corner
        if (Math.abs(v) < 1e-6 && Math.abs(st.yLo) < 1e-6) continue;
        ctx.fillStyle = textMuted;
        ctx.fillText(fmtTick(v), xx, PAD.t + ph + 6);
      }

      // Crisp L-axes
      ctx.strokeStyle = axisCol;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(PAD.l + 0.5, PAD.t);
      ctx.lineTo(PAD.l + 0.5, PAD.t + ph + 0.5);
      ctx.lineTo(PAD.l + pw, PAD.t + ph + 0.5);
      ctx.stroke();

      // Clipped curve region
      ctx.save();
      ctx.beginPath();
      ctx.rect(PAD.l - 1, PAD.t - 2, pw + 2, ph + 4);
      ctx.clip();

      // Target engineering line (e.g. PID target q=1.0, thermal 110W)
      if (p.plotMode !== "derivative" && p.lesson.targetY) {
        const ty = sy(p.lesson.targetY.value);
        strokeGlow(
          [
            [PAD.l, ty],
            [PAD.l + pw, ty],
          ],
          warmCol,
          1.2,
          [6, 5],
          0,
        );
        ctx.fillStyle = warmCol;
        ctx.font = `600 12px -apple-system, BlinkMacSystemFont, sans-serif`;
        ctx.textAlign = "left";
        ctx.textBaseline = "bottom";
        ctx.fillText(p.lesson.targetY.label, PAD.l + 8, Math.max(PAD.t + 16, ty - 6));
      }

      // Curve family
      if (p.plotMode === "family" && st.familyPts.length > 0) {
        st.familyPts.forEach((fc, idx) => {
          const fCol = idx % 2 === 0 ? mainColor : dark ? "#4ADE80" : "#167D54";
          strokeGlow(
            fc.pts.map((pt) => [sx(pt.x), sy(pt.y)]),
            rgba(fCol, 0.34 + idx * 0.14),
            1.4,
            null,
            0,
          );
        });
      }

      // Ghost comparison baseline curve (visible when params changed or comparison locked!)
      if (p.showGhost && st.ghostPts) {
        strokeGlow(
          st.ghostPts.map((pt) => [sx(pt.x), sy(pt.y)]),
          dark ? "#7F93AA" : "#8090A3",
          1.45,
          [5, 5],
          0,
        );
      }

      // Soft area fill under active curve for depth
      if (pts.length > 2) {
        const grad = ctx.createLinearGradient(0, PAD.t, 0, PAD.t + ph);
        grad.addColorStop(0, rgba(mainColor, dark ? 0.16 : 0.11));
        grad.addColorStop(1, rgba(mainColor, 0));
        ctx.fillStyle = grad;
        ctx.beginPath();
        ctx.moveTo(sx(pts[0].x), PAD.t + ph);
        for (const pt of pts) ctx.lineTo(sx(pt.x), sy(pt.y));
        ctx.lineTo(sx(pts[pts.length - 1].x), PAD.t + ph);
        ctx.closePath();
        ctx.fill();
      }

      // Active living curve (calm Apple/Linear glow restraint)
      strokeGlow(
        pts.map((pt) => [sx(pt.x), sy(pt.y)]),
        mainColor,
        2.4,
        null,
        dark ? 0.45 : 0.14,
      );

      // Peak overshoot callout bracket when hovering overshoot metric or when target exceeded!
      if (p.plotMode === "value" && p.lesson.targetY && p.highlightOvershoot) {
        let peakPt = pts[0];
        for (const pt of pts) if (pt.y > peakPt.y) peakPt = pt;
        if (peakPt && peakPt.y > p.lesson.targetY.value + 0.02) {
          const px = sx(peakPt.x);
          const pyPeak = sy(peakPt.y);
          const pyTgt = sy(p.lesson.targetY.value);
          const rose = dark ? "#FF7183" : "#BC3851";
          strokeGlow(
            [
              [px, pyPeak],
              [px, pyTgt],
            ],
            rose,
            2,
            null,
            0.7,
          );
          drawDot(px, pyPeak, rose, bg, 4.2);
          ctx.fillStyle = rose;
          ctx.font = `600 11px ${mono}`;
          ctx.textAlign = "left";
          ctx.textBaseline = "middle";
          ctx.fillText(`峰值 ${peakPt.y.toFixed(2)}`, Math.min(PAD.l + pw - 74, px + 8), (pyPeak + pyTgt) / 2);
        }
      }

      // Operating point + tangent slope + live floating HUD pill (hidden during Beat 1 conceptual intro!)
      const eps = xSpan * 0.006;
      const probeY =
        p.plotMode === "derivative"
          ? (p.lesson.evalFn(Math.min(p.lesson.xMax, p.probeX + eps), p.params) -
              p.lesson.evalFn(Math.max(p.lesson.xMin, p.probeX - eps), p.params)) /
            Math.max(1e-6, Math.min(p.lesson.xMax, p.probeX + eps) - Math.max(p.lesson.xMin, p.probeX - eps))
          : p.lesson.evalFn(p.probeX, p.params);
      const slope =
        (p.lesson.evalFn(Math.min(p.lesson.xMax, p.probeX + eps), p.params) -
          p.lesson.evalFn(Math.max(p.lesson.xMin, p.probeX - eps), p.params)) /
        Math.max(1e-6, Math.min(p.lesson.xMax, p.probeX + eps) - Math.max(p.lesson.xMin, p.probeX - eps));

      const px = sx(p.probeX);
      const py = sy(probeY);

      if (p.showProbe) {
        // Vertical scrub guide
        ctx.strokeStyle = rgba(warmCol, 0.30);
        ctx.setLineDash([2, 4]);
        ctx.lineWidth = 1.1;
        ctx.beginPath();
        ctx.moveTo(px, PAD.t);
        ctx.lineTo(px, PAD.t + ph);
        ctx.stroke();
        ctx.setLineDash([]);

        // Tangent segment
        if (p.plotMode !== "derivative" && Number.isFinite(slope)) {
          const half = xSpan * 0.12;
          const x1 = Math.max(p.lesson.xMin, p.probeX - half);
          const x2 = Math.min(p.lesson.xMax, p.probeX + half);
          const y1 = probeY + slope * (x1 - p.probeX);
          const y2 = probeY + slope * (x2 - p.probeX);
          strokeGlow(
            [
              [sx(x1), sy(y1)],
              [sx(x2), sy(y2)],
            ],
            warmCol,
            1.6,
            null,
            dark ? 0.35 : 0.1,
          );
        }

        drawDot(px, py, p.activeParamColor ?? warmCol, bg, 4.8);
      }
      ctx.restore();

      // Axis captions (13px crisp textbook clarity)
      ctx.fillStyle = textMuted;
      ctx.font = `600 13px -apple-system, BlinkMacSystemFont, sans-serif`;
      ctx.textAlign = "left";
      ctx.textBaseline = "top";
      ctx.fillText(p.plotMode === "derivative" ? p.lesson.derivativeLabel : p.lesson.yLabel, PAD.l + 4, 4);
      ctx.textAlign = "right";
      ctx.textBaseline = "bottom";
      ctx.fillText(p.lesson.xLabel, w - PAD.r, h - 2);

      // Non-occluding readout pill: placed cleanly in open canvas space so it NEVER overlaps the curve!
      if (p.showProbe) {
        const xSym = p.lesson.id === "math-robotics-pid" ? "t" : p.lesson.id === "math-focal-loss" ? "pₜ" : "x";
        const ySym = p.lesson.id === "math-robotics-pid" ? "q" : p.lesson.id === "math-focal-loss" ? "L" : "y";
        const pillText =
          p.plotMode === "derivative"
            ? `${xSym}=${fmtTick(p.probeX)} · 斜率=${slope >= 0 ? "+" : ""}${fmtTick(slope)}`
            : `${xSym}=${fmtTick(p.probeX)} · ${ySym}=${fmtTick(probeY)} · 斜率=${slope >= 0 ? "+" : ""}${fmtTick(slope)}`;
        ctx.font = `600 12px ${mono}`;
        const tw = ctx.measureText(pillText).width + 16;
        const th = 24;
        // Anchor cleanly at bottom-right open area below curve OR top-right open area — zero curve collision!
        const candidateRightX = w - PAD.r - tw - 6;
        let curveMinY = PAD.t + ph;
        let curveMaxY = PAD.t;
        for (const pt of pts) {
          const cx = sx(pt.x);
          if (cx >= candidateRightX - 8 && cx <= candidateRightX + tw + 8) {
            const cy = sy(pt.y);
            if (cy < curveMinY) curveMinY = cy;
            if (cy > curveMaxY) curveMaxY = cy;
          }
        }
        const pillX = candidateRightX;
        const spaceBelow = PAD.t + ph - 6 - (curveMaxY + 12);
        const spaceAbove = curveMinY - 12 - (PAD.t + 4);
        const pillY =
          spaceBelow >= th
            ? PAD.t + ph - th - 8
            : spaceAbove >= th
              ? PAD.t + 4
              : Math.min(PAD.t + ph - th - 6, Math.max(PAD.t + 4, py + 24));

        ctx.fillStyle = dark ? "rgba(13, 22, 34, 0.92)" : "rgba(255, 255, 255, 0.96)";
        ctx.strokeStyle = dark ? "rgba(148, 178, 206, 0.30)" : "#CBD5E1";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.roundRect(pillX, pillY, tw, th, 6);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = textHi;
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText(pillText, pillX + 8, pillY + th / 2);
      }
    };

    const draw3d = (w: number, h: number) => {
      const p = propsRef.current;
      const st = stateRef.current;
      const grid = st.grid;
      const dark = p.darkMode;
      const bg = dark ? "#0D151F" : "#FFFFFF";
      const mainHex = dark ? "#5DDEFA" : "#2563EB";
      const warmHex = dark ? "#F2BE78" : "#925A16";
      const textMuted = dark ? "#9BB0C4" : "#475569";
      const mono = "ui-monospace, SFMono-Regular, Menlo, monospace";

      ctx.fillStyle = bg;
      ctx.fillRect(0, 0, w, h);
      if (!grid) return;

      const project = (u: number, v: number, z: number): [number, number, number] => {
        const x = u - 0.5;
        const y = v - 0.5;
        const zz = z * 0.52 - 0.22;
        const cy = Math.cos(st.yaw);
        const syw = Math.sin(st.yaw);
        const cp = Math.cos(st.pitch);
        const sp = Math.sin(st.pitch);
        const X = x * cy - y * syw;
        const Y = x * syw + y * cy;
        const depth = Y * cp + zz * sp;
        const Z = zz * cp - Y * sp;
        const scale = (Math.min(w * 0.78, h * 0.96) * 0.78) / (1 + depth * 0.34);
        return [w * 0.51 + X * scale, h * 0.57 - Z * scale, depth];
      };

      const drawAxis = (a: [number, number, number], b: [number, number, number], col: string) => {
        const pa = project(...a);
        const pb = project(...b);
        strokeGlow(
          [
            [pa[0], pa[1]],
            [pb[0], pb[1]],
          ],
          col,
          1.4,
          null,
          dark ? 0.35 : 0.1,
        );
      };
      drawAxis([0, 0, 0], [1, 0, 0], warmHex);
      drawAxis([0, 0, 0], [0, 1, 0], grid.paramColor);
      drawAxis([0, 0, 0], [0, 0, 1], mainHex);

      // Surface quads sorted back-to-front
      const G = grid.gridN;
      const lo = hexToRgb(mainHex);
      const hi = hexToRgb(dark ? "#F2FAFF" : "#0F2942");
      const quads: Array<{ pts: Array<[number, number, number]>; d: number; fill: string; edge: string }> = [];
      for (let j = 0; j < G - 1; j++) {
        for (let i = 0; i < G - 1; i++) {
          const z0 = grid.zn[j][i];
          const z1 = grid.zn[j][i + 1];
          const z2 = grid.zn[j + 1][i + 1];
          const z3 = grid.zn[j + 1][i];
          const u0 = i / (G - 1);
          const u1 = (i + 1) / (G - 1);
          const v0 = j / (G - 1);
          const v1 = (j + 1) / (G - 1);
          const P = [project(u0, v0, z0), project(u1, v0, z1), project(u1, v1, z2), project(u0, v1, z3)];
          const avgH = (z0 + z1 + z2 + z3) * 0.25;
          const nx = (z0 - z1 + z3 - z2) * 0.5 * (G - 1) * 0.48;
          const ny = (z0 - z3 + z1 - z2) * 0.5 * (G - 1) * 0.48;
          const light = 0.52 + 0.48 / Math.sqrt(1 + nx * nx + ny * ny);
          const c = lo.map((a, k) => Math.round((a + (hi[k] - a) * avgH * 0.72) * light));
          quads.push({
            pts: P,
            d: (P[0][2] + P[1][2] + P[2][2] + P[3][2]) * 0.25,
            fill: `rgba(${c[0]},${c[1]},${c[2]},${dark ? 0.36 + 0.38 * avgH : 0.28 + 0.34 * avgH})`,
            edge: `rgba(${lo[0]},${lo[1]},${lo[2]},${dark ? 0.2 + 0.22 * avgH : 0.24})`,
          });
        }
      }
      quads.sort((a, b) => b.d - a.d);
      ctx.lineWidth = 0.6;
      for (const q of quads) {
        ctx.beginPath();
        ctx.moveTo(q.pts[0][0], q.pts[0][1]);
        ctx.lineTo(q.pts[1][0], q.pts[1][1]);
        ctx.lineTo(q.pts[2][0], q.pts[2][1]);
        ctx.lineTo(q.pts[3][0], q.pts[3][1]);
        ctx.closePath();
        ctx.fillStyle = q.fill;
        ctx.fill();
        ctx.strokeStyle = q.edge;
        ctx.stroke();
      }

      // Marching-squares contour lines
      ctx.strokeStyle = rgba(warmHex, dark ? 0.52 : 0.48);
      ctx.lineWidth = 0.95;
      for (let L = 1; L < 7; L++) {
        const lv = L / 7;
        ctx.beginPath();
        for (let j = 0; j < G - 1; j++) {
          for (let i = 0; i < G - 1; i++) {
            const c = [grid.zn[j][i], grid.zn[j][i + 1], grid.zn[j + 1][i + 1], grid.zn[j + 1][i]];
            const pts: Array<[number, number]> = [];
            const edges: Array<[number, number, [number, number], [number, number]]> = [
              [0, 1, [i, j], [i + 1, j]],
              [1, 2, [i + 1, j], [i + 1, j + 1]],
              [2, 3, [i + 1, j + 1], [i, j + 1]],
              [3, 0, [i, j + 1], [i, j]],
            ];
            for (const [a, b, A, B] of edges) {
              if ((c[a] - lv) * (c[b] - lv) < 0) {
                const t = (lv - c[a]) / (c[b] - c[a]);
                pts.push([(A[0] + (B[0] - A[0]) * t) / (G - 1), (A[1] + (B[1] - A[1]) * t) / (G - 1)]);
              }
            }
            if (pts.length >= 2) {
              const pa = project(pts[0][0], pts[0][1], lv + 0.006);
              const pb = project(pts[1][0], pts[1][1], lv + 0.006);
              ctx.moveTo(pa[0], pa[1]);
              ctx.lineTo(pb[0], pb[1]);
            }
          }
        }
        ctx.stroke();
      }

      // Rolling gradient marbles along −∇f (calmer trails so marble heads read crisply!)
      const marbleCol = dark ? "#FF7183" : "#BC3851";
      for (const m of st.marbles) {
        const tr: Array<[number, number]> = m.trail.map(([u, v]) => {
          const pp = project(u, v, zAt(grid, u, v) + 0.015);
          return [pp[0], pp[1]];
        });
        strokeGlow(tr, rgba(marbleCol, 0.72), 1.45, null, dark ? 0.38 : 0.12);
        const head = project(m.u, m.v, zAt(grid, m.u, m.v) + 0.022);
        drawDot(head[0], head[1], marbleCol, bg, 4.6);
      }

      // Projected 2D outer-hull axis labels with safe margin clamping (ZERO mesh overlap & ZERO edge clip!)
      const center2d = project(0.5, 0.5, 0.35);
      const drawOuterAxisLabel = (anchor: [number, number, number], text: string, col: string) => {
        const pAnchor = project(...anchor);
        const dx = pAnchor[0] - center2d[0];
        const dy = pAnchor[1] - center2d[1];
        const len = Math.max(1, Math.hypot(dx, dy));
        const ox = pAnchor[0] + (dx / len) * 26;
        const oy = pAnchor[1] + (dy / len) * 20;
        ctx.font = `600 12px -apple-system, BlinkMacSystemFont, sans-serif`;
        const tw = ctx.measureText(text).width + 12;
        const th = 20;
        const cx = Math.max(14 + tw / 2, Math.min(w - 14 - tw / 2, ox));
        const cy = Math.max(28 + th / 2, Math.min(h - 12 - th / 2, oy));
        // Subtle short leader hairline
        ctx.strokeStyle = rgba(col, 0.55);
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(pAnchor[0], pAnchor[1]);
        ctx.lineTo(cx, cy);
        ctx.stroke();
        // Crisp dark-slate pill backing for guaranteed contrast on any orbit angle
        ctx.fillStyle = dark ? "rgba(11, 18, 28, 0.92)" : "rgba(250, 249, 245, 0.95)";
        ctx.strokeStyle = rgba(col, 0.6);
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.roundRect(cx - tw / 2, cy - th / 2, tw, th, 4);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = col;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(text, cx, cy);
      };
      drawOuterAxisLabel([1.02, 0, 0], p.lesson.xLabel.split(" ")[0], warmHex);
      drawOuterAxisLabel([0, 1.02, 0], grid.paramLabel.split(" ")[0], grid.paramColor);
      drawOuterAxisLabel([0, 0, 1.04], p.lesson.yLabel.split(" ")[0], mainHex);

      ctx.fillStyle = textMuted;
      ctx.font = `500 12px -apple-system, BlinkMacSystemFont, sans-serif`;
      ctx.textAlign = "left";
      ctx.textBaseline = "top";
      ctx.fillText("拖曳旋轉 3D 曲面 · 沿梯度下降滾落", 14, 8);
    };

    const frame = (now: number) => {
      stateRef.current.raf = 0;
      const sized = syncSize();
      if (!sized) return;
      const { w, h, dpr } = sized;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

      let needMore = false;
      const st = stateRef.current;
      const p = propsRef.current;

      if (p.plotMode === "surface3d") {
        if (st.grid) needMore = stepMarbles(st.grid) || st.dragMode === "orbit";
        draw3d(w, h);
      } else {
        const to = st.toPts ?? [];
        const from = st.fromPts;
        const elapsed = Math.min(1, (now - st.t0) / 220);
        if (from && from.length === to.length && elapsed < 1) {
          const k = easeCubic(elapsed);
          st.curPts = to.map((pt, i) => ({ x: pt.x, y: lerp(from[i].y, pt.y, k) }));
          needMore = true;
        } else {
          st.curPts = to;
        }
        draw2d(w, h, st.curPts);
      }

      if (needMore) {
        stateRef.current.raf = requestAnimationFrame(frame);
      }
    };

    const kick = () => {
      if (!stateRef.current.raf) {
        stateRef.current.raf = requestAnimationFrame(frame);
      }
    };
    kickRef.current = kick;

    const ro = new ResizeObserver(() => kick());
    ro.observe(host);
    kick();

    return () => {
      ro.disconnect();
      if (stateRef.current.raf) cancelAnimationFrame(stateRef.current.raf);
      stateRef.current.raf = 0;
    };
  }, []);

  // Recompute sampled curves / 3D surface whenever inputs change & trigger smooth eased morph
  useEffect(() => {
    const st = stateRef.current;
    const switchedLesson = st.lessonId !== lesson.id || st.plotMode !== plotMode;
    st.lessonId = lesson.id;
    st.plotMode = plotMode;

    if (plotMode === "surface3d") {
      st.grid = evaluateSurfaceGrid(lesson, params, 28);
      if (switchedLesson) st.marbles = [];
      kickRef.current();
      return;
    }

    const kind: "value" | "derivative" = plotMode === "derivative" ? "derivative" : "value";
    const nextMain = sampleCurve(lesson, params, kind, 130);
    const nextGhost = sampleCurve(lesson, referenceParams, kind, 130);
    st.ghostPts = nextGhost;
    st.familyPts =
      plotMode === "family"
        ? lesson.familyValues.map((val) => ({
            val,
            pts: sampleCurve(lesson, { ...params, [lesson.animateParamKey]: val }, "value", 96),
          }))
        : [];

    if (plotMode === "derivative") {
      const ys = [...nextMain, ...nextGhost].map((pt) => pt.y);
      const lo = Math.min(0, ...ys);
      const hi = Math.max(0.1, ...ys);
      const pad = (hi - lo) * 0.14 || 1;
      st.yLo = lo - pad;
      st.yHi = hi + pad;
    } else {
      st.yLo = lesson.yMin;
      st.yHi = lesson.yMax;
    }

    st.fromPts = switchedLesson ? null : (st.curPts ?? st.toPts);
    st.toPts = nextMain;
    st.t0 = performance.now();
    kickRef.current();
  }, [lesson, params, referenceParams, plotMode, showGhost, probeX, darkMode, highlightOvershoot, activeParamColor, visible, showProbe]);

  // Drop marbles on 3D surface whenever marbleDropSeed increments!
  useEffect(() => {
    if (marbleDropSeed <= 0 || plotMode !== "surface3d") return;
    const grid = stateRef.current.grid;
    if (!grid) return;
    const count = 6;
    const G = grid.gridN;
    stateRef.current.marbles = Array.from({ length: count }, (_, k) => {
      const v = 0.1 + (0.8 * k) / (count - 1);
      let bestU = 0.25;
      let bestZ = -1;
      for (let i = 1; i < G - 1; i++) {
        const z = grid.zn[Math.round(v * (G - 1))]?.[i] ?? 0;
        if (z < 0.96 && z > bestZ) {
          bestZ = z;
          bestU = i / (G - 1);
        }
      }
      return { u: bestU, v, vu: 0, vv: 0, trail: [[bestU, v]], slow: 0, still: false };
    });
    kickRef.current();
  }, [marbleDropSeed, plotMode]);

  const scrubFromClientX = (clientX: number) => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    const PAD_L = 48;
    const PAD_R = 18;
    const rel = clientX - rect.left;
    const u = Math.max(0.02, Math.min(0.98, (rel - PAD_L) / Math.max(10, rect.width - PAD_L - PAD_R)));
    onProbeXChange(lesson.xMin + u * (lesson.xMax - lesson.xMin));
  };

  return (
    <div ref={hostRef} className={`living-canvas-wrap${plotMode === "surface3d" ? " is-3d" : ""}`}>
      <canvas
        ref={canvasRef}
        className="living-eq-canvas"
        role="img"
        aria-label={`${lesson.title} 互動會動方程式畫布`}
        onPointerDown={(e) => {
          const st = stateRef.current;
          if (plotMode === "surface3d") {
            st.dragMode = "orbit";
            st.dragStartX = e.clientX;
            st.dragStartY = e.clientY;
            st.dragStartYaw = st.yaw;
            st.dragStartPitch = st.pitch;
            e.currentTarget.setPointerCapture(e.pointerId);
            kickRef.current();
          } else {
            st.dragMode = "scrub";
            e.currentTarget.setPointerCapture(e.pointerId);
            scrubFromClientX(e.clientX);
          }
        }}
        onPointerMove={(e) => {
          const st = stateRef.current;
          if (st.dragMode === "orbit") {
            st.yaw = st.dragStartYaw + (e.clientX - st.dragStartX) * 0.008;
            st.pitch = Math.max(0.14, Math.min(1.42, st.dragStartPitch + (e.clientY - st.dragStartY) * 0.006));
            kickRef.current();
          } else if (st.dragMode === "scrub") {
            scrubFromClientX(e.clientX);
          }
        }}
        onPointerUp={() => {
          stateRef.current.dragMode = "none";
        }}
        onPointerCancel={() => {
          stateRef.current.dragMode = "none";
        }}
      />
    </div>
  );
}
