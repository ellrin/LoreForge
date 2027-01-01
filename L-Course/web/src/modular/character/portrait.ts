import * as T from "three";
import type { Appearance } from "./types";
import { Sculpt, tint } from "./sculpt";

export function hair(a: Appearance, b: Sculpt) {
  const h = a.hairColour,
    shadow = tint(h, 0.68),
    shine = new T.Color(h).lerp(new T.Color("#ffeae5"), 0.075);
  const short = a.hair === "Crop";
  if (a.hair === "Sweep") {
    b.smooth(
      tint(h, 0.72),
      [
        [1.497, 0.032, 0.032, -0.08],
        [1.545, 0.125, 0.114, -0.072],
        [1.628, 0.163, 0.149, -0.045],
        [1.74, 0.162, 0.162, -0.02],
        [1.805, 0.126, 0.136, -0.015],
        [1.84, 0.048, 0.064, -0.018],
      ],
      28,
    );
    b.smooth(
      h,
      [
        [1.635, 0.161, 0.151, -0.036],
        [1.72, 0.166, 0.168, -0.015],
        [1.78, 0.154, 0.162, -0.013],
        [1.825, 0.112, 0.122, -0.016],
        [1.852, 0.032, 0.046, -0.02],
      ],
      32,
    );
    // Soft diagonal side-part sweep across forehead and tapered crown back.
    for (let i = 0; i < 5; i++) {
      const t = i / 4;
      b.strand(
        i === 1 ? tint(h, 0.88) : h,
        0.041 - 0.01 * t,
        [
          [0.082, 1.738 + 0.016 * t, 0.088 - 0.07 * t],
          [0.044 - 0.016 * t, 1.762 + 0.052 * t, 0.155 - 0.118 * t],
          [-0.046 - 0.008 * t, 1.738 + 0.095 * t, 0.155 - 0.13 * t],
          [-0.116 + 0.016 * t, 1.712 + 0.095 * t, 0.105 - 0.165 * t],
          [-0.146 + 0.056 * t, 1.668 + 0.088 * t, 0.04 - 0.148 * t],
          [-0.126 + 0.08 * t, 1.648 + 0.068 * t, -0.03 - 0.11 * t],
        ],
        0.55,
      );
    }
    for (let i = 0; i < 3; i++) {
      const t = i / 2;
      b.strand(
        i % 2 ? h : tint(h, 0.86),
        0.031,
        [
          [0.062, 1.724 + 0.02 * t, 0.116 - 0.036 * t],
          [0.102, 1.738 + 0.046 * t, 0.125 - 0.07 * t],
          [0.136, 1.702 + 0.056 * t, 0.074 - 0.072 * t],
          [0.149, 1.668 + 0.056 * t, -0.006 - 0.058 * t],
          [0.092, 1.678 + 0.054 * t, -0.094 - 0.024 * t],
        ],
        0.46,
      );
    }
    b.strand(
      h,
      0.015,
      [
        [0.086, 1.746, 0.09],
        [0.024, 1.748, 0.162],
        [-0.08, 1.718, 0.149],
        [-0.136, 1.652, 0.072],
      ],
      0.62,
    );
    for (const side of [-1, 1]) {
      b.strand(
        shadow,
        0.018,
        [
          [side * 0.106, 1.762, 0.048],
          [side * 0.142, 1.69, 0.068],
          [side * 0.144, 1.642, 0.046],
          [side * 0.138, 1.602, 0.044],
        ],
        0.42,
      );
    }
    return;
  }
  if (a.hair === "Undercut") {
    // Tighter smooth buzz under-cap matching skull contour cleanly.
    b.smooth(
      "#2b2842",
      [
        [1.495, 0.036, 0.036, -0.075],
        [1.552, 0.136, 0.125, -0.07],
        [1.612, 0.157, 0.132, -0.056],
        [1.695, 0.158, 0.148, -0.04],
        [1.778, 0.136, 0.138, -0.02],
        [1.825, 0.055, 0.072, -0.016],
      ],
      32,
    );
    b.smooth(
      tint(h, 0.8),
      [
        [1.708, 0.14, 0.14, -0.012],
        [1.758, 0.158, 0.16, -0.008],
        [1.818, 0.124, 0.142, -0.012],
        [1.852, 0.042, 0.06, -0.024],
      ],
      32,
    );
    // Softer alternating back locks without harsh zebra contrast.
    for (let i = -5; i <= 5; i++) {
      const k = i / 5;
      b.strand(
        i % 2 ? h : tint(h, 0.86),
        0.048,
        [
          [0.03 + k * 0.03, 1.795, 0.04],
          [k * 0.105 + 0.012, 1.832 - 0.038 * k * k, -0.068],
          [k * 0.142, 1.732, -0.168 + 0.054 * k * k],
          [k * 0.132, 1.592, -0.15 + 0.05 * k * k],
        ],
        0.46,
      );
    }
    for (let i = -5; i <= 5; i++) {
      const t = i / 5,
        x = t * 0.14,
        y = 1.676 - 0.088 * ((1 - t) * 0.5) ** 2 + 0.01 * Math.sin(i * 3.8);
      const root: [number, number, number] = [0.065, 1.792, -0.068];
      b.strand(
        i === -3 || i === 2 ? a.accent : i % 3 === 0 ? tint(h, 0.85) : h,
        0.037 + Math.abs(t) * 0.005,
        [
          root,
          [0.008 + x * 0.74, 1.852 - 0.048 * t * t, 0.022],
          [0.014 + x * 0.88, 1.792 - 0.038 * t * t, 0.148 - 0.068 * t * t],
          [0.014 + x * 0.94, 1.726 - 0.058 * ((1 - t) / 2) ** 2, 0.172 - 0.065 * t * t],
          [x - 0.012, y, 0.166 - 0.064 * t * t],
        ],
        0.48,
      );
      if (i === -5 || i === 5) {
        b.strand(
          h,
          0.034,
          [
            [x * 0.45, 1.812, 0.02],
            [x * 0.92, 1.755, 0.078],
            [x * 0.99, 1.71, 0.086],
            [x * 0.91, 1.632, 0.084],
          ],
          0.4,
        );
      }
    }
    return;
  }
  if (a.hair === "Shaved") return;
  const cap = a.hat === "None";
  if (b.simple) {
    b.loft(h, [
      [1.486, 0.117, 0.078, -0.082],
      [1.644, 0.168, 0.118, -0.061],
      [1.698, 0.171, 0.184],
      [1.759, 0.148, 0.158],
      [1.807, 0.061, 0.078],
    ]);
    if (!short) b.oval(h, 0, 1.725, -0.134, 0.095, 0.094, 0.089);
    return;
  }
  if (a.hair === "Ponytail") return ponytail(a, b);
  return polishedHair(a, b, h, shadow, shine, cap);
}

// Unified plush scalp dome in a single base tone so no hairstyle ever shows
// a razor-sharp horizontal light/dark stripe across the back or sides.
function crownDome(b: Sculpt, h: string, shadow: T.Color, cap: boolean, backLen = 1.495, openFront = false) {
  b.smooth(
    h,
    [
      [backLen, 0.04, 0.036, -0.082],
      [Math.max(backLen + 0.045, 1.545), 0.128, openFront ? 0.112 : 0.12, openFront ? -0.05 : -0.062],
      [1.612, 0.155, openFront ? 0.145 : 0.15, openFront ? -0.032 : -0.04],
      [1.688, 0.163, openFront ? 0.162 : 0.16, openFront ? -0.022 : -0.024],
      [1.742, 0.164, 0.172, openFront ? -0.01 : -0.011],
      [1.792, 0.147, 0.158, -0.011],
      [cap ? 1.832 : 1.816, 0.098, 0.112, -0.014],
      [cap ? 1.852 : 1.828, 0.018, 0.024, -0.015],
    ],
    36,
  );
  // Subtle recessed nape shadow strictly tucked underneath the base of the skull.
  b.smooth(
    tint(shadow, 0.92),
    [
      [backLen + 0.004, 0.032, 0.028, -0.078],
      [Math.max(backLen + 0.04, 1.54), 0.112, 0.102, -0.058],
      [1.585, 0.132, 0.114, -0.046],
    ],
    24,
  );
}

// Smooth tapered back-layer strands anchored inside the upper crown apex so
// short and long hair always flow down seamlessly without a mid-head shelf.
function backCurtain(
  b: Sculpt,
  h: string,
  shadow: T.Color,
  opts: {
    endY: number;
    count?: number;
    span?: number;
    curveIn?: number;
    wave?: number;
    uHem?: number;
    spread?: number;
  },
) {
  const { endY, count = 13, span = 1.62, curveIn = 0, wave = 0, uHem = 0, spread = 1.0 } = opts;
  for (let i = 0; i < count; i++) {
    const t = count === 1 ? 0 : (i / (count - 1)) * 2 - 1;
    const ang = t * span;
    const sx = Math.sin(ang);
    const sz = -Math.cos(ang);
    const isDark = i % 3 === 1;
    const dye = isDark ? tint(h, 0.85) : i % 2 ? h : tint(h, 0.93);
    const tipY = endY + uHem * t * t + 0.012 * Math.cos(i * 2.1);
    const midY = (1.68 + tipY) * 0.5;
    const wWave = wave * Math.sin(i * 1.45);
    const rOuter = 0.158 * spread;
    const rTip = curveIn ? 0.132 * spread : (0.168 + 0.01 * Math.sin(i * 1.7)) * spread;
    const pts: [number, number, number][] = [
      [sx * 0.055, 1.825, sz * 0.055 - 0.016],
      [sx * 0.135, 1.765, sz * 0.132 - 0.014],
      [sx * rOuter, 1.66, sz * rOuter - 0.015],
      [sx * (rOuter + wWave * 0.6 + (curveIn ? 0.012 : 0.004)), midY, sz * (rOuter + 0.008) - 0.018 + wWave],
      [sx * rTip, tipY + (curveIn ? 0.055 : 0.06), sz * rTip - 0.02 - wWave * 0.5],
      [sx * (curveIn ? rTip - curveIn : rTip + 0.004), tipY, sz * (curveIn ? rTip - curveIn : rTip) - 0.022],
    ];
    b.strand(dye, count >= 13 ? 0.044 : 0.048, pts, 0.44);
  }
  // Subtle rounded inner volume recessed strictly inside long curtains so no gaps show from below.
  if (endY < 1.32) {
    b.smooth(
      tint(shadow, 0.88),
      [
        [endY + 0.04, 0.09, 0.045, -0.075],
        [endY + 0.2, 0.132, 0.062, -0.072],
        [1.46, 0.14, 0.088, -0.068],
        [1.62, 0.142, 0.11, -0.05],
      ],
      20,
    );
  }
}

// Cohesive curved bangs flowing directly from the upper crown apex along the
// forehead ellipse — clamped tightly inside the temples with zero floating wings.
function softFringe(
  b: Sculpt,
  h: string,
  shadow: T.Color,
  shine: T.Color,
  mode: "swept" | "layered" | "pixie" | "center",
  drop = 0,
) {
  if (mode === "center") {
    for (const s of [-1, 1]) {
      const layers = [
        { off: 0, w: 0.036, endY: 1.565 - drop, xMid: 0.088, xEnd: 0.136, zMid: 0.158, zEnd: 0.118, col: h },
        { off: 0.016, w: 0.032, endY: 1.595 - drop, xMid: 0.055, xEnd: 0.114, zMid: 0.165, zEnd: 0.134, col: shine },
        { off: -0.012, w: 0.035, endY: 1.535 - drop, xMid: 0.115, xEnd: 0.144, zMid: 0.136, zEnd: 0.092, col: tint(h, 0.88) },
      ];
      for (const l of layers) {
        b.strand(
          l.col,
          l.w,
          [
            [s * (0.01 + l.off * 0.4), 1.812, 0.022 - Math.abs(l.off) * 0.4],
            [s * l.xMid, 1.762, l.zMid],
            [s * (l.xEnd - 0.002), 1.668, l.zEnd + 0.018],
            [s * (l.xEnd + 0.004), l.endY + 0.045, l.zEnd + 0.004],
            [s * (l.xEnd - 0.01), l.endY, l.zEnd - 0.01],
          ],
          0.52,
        );
      }
      b.strand(
        shadow,
        0.028,
        [
          [s * 0.055, 1.815, 0.005],
          [s * 0.134, 1.745, 0.072],
          [s * 0.15, 1.648, 0.068],
          [s * 0.138, 1.548, 0.062],
        ],
        0.38,
      );
    }
    return;
  }

  const count = mode === "layered" ? 9 : 7;
  const maxSpan = mode === "pixie" ? 0.132 : 0.138;
  for (let i = 0; i < count; i++) {
    const k = (i / (count - 1)) * 2 - 1;
    const x = k * maxSpan;
    const zArc = 0.168 - 0.078 * k * k;
    const sweep = mode === "swept" ? (k < 0 ? 0.014 : -0.018) : mode === "pixie" ? 0.022 : 0.008 * Math.sin(i * 2.1);
    const jag =
      mode === "layered"
        ? 0.015 * Math.sin(i * 2.6) + 0.01 * Math.abs(k)
        : mode === "pixie"
          ? 0.016 - 0.016 * k
          : 0.008 * Math.cos(i * 2.4);
    const endY = (mode === "pixie" ? 1.65 : 1.635) - drop + jag - 0.018 * k * k;
    const col = i === Math.floor(count / 2) ? shine : i % 3 === 0 ? tint(h, 0.9) : h;
    const w = mode === "layered" ? 0.036 : 0.041;
    b.strand(
      col,
      w,
      [
        [x * 0.24, 1.826, -0.008],
        [x * 0.68 + sweep * 0.45, 1.78 - 0.022 * k * k, 0.138 - 0.056 * k * k],
        [Math.max(-0.145, Math.min(0.145, x * 0.94 + sweep * 0.85)), 1.706 - 0.014 * k * k, zArc + 0.005],
        [Math.max(-0.142, Math.min(0.142, x * 0.95 + sweep * 0.45)), endY, zArc - 0.006],
      ],
      0.54,
    );
  }
}

// Smooth temple/cheek-framing locks anchored inside the upper crown apex.
function cheekFraming(b: Sculpt, h: string, shadow: T.Color, endY: number, zFront = 0.098, width = 0.031, tuck = 0.012) {
  for (const s of [-1, 1]) {
    b.strand(
      h,
      width,
      [
        [s * 0.072, 1.812, 0.02],
        [s * 0.136, 1.738, zFront - 0.006],
        [s * 0.148, Math.max(endY + 0.09, 1.62), zFront],
        [s * (0.14 - tuck * 0.4), endY + 0.045, zFront - 0.004],
        [s * (0.13 - tuck), endY, zFront - 0.01],
      ],
      0.46,
    );
    b.strand(
      shadow,
      width * 0.62,
      [
        [s * 0.095, 1.792, 0.004],
        [s * 0.144, 1.705, 0.058],
        [s * 0.146, Math.max(endY + 0.06, 1.59), 0.064],
      ],
      0.32,
    );
  }
}

// Soft curved temple hairline tapers for open-forehead styles (Quiff, SlickBack, Pompadour, ManBun).
function openHairline(b: Sculpt, h: string, shadow: T.Color) {
  for (const s of [-1, 1]) {
    b.strand(
      h,
      0.03,
      [
        [s * 0.118, 1.718, 0.088],
        [s * 0.146, 1.67, 0.074],
        [s * 0.146, 1.622, 0.068],
        [s * 0.136, 1.588, 0.064],
      ],
      0.38,
    );
    b.strand(
      shadow,
      0.028,
      [
        [s * 0.065, 1.725, 0.138],
        [s * 0.118, 1.735, 0.105],
        [s * 0.15, 1.695, 0.04],
        [s * 0.138, 1.62, -0.055],
      ],
      0.36,
    );
  }
}

function polishedHair(a: Appearance, b: Sculpt, h: string, shadow: T.Color, shine: T.Color, cap: boolean) {
  if (a.hair === "Crop") {
    crownDome(b, h, shadow, cap, 1.495);
    backCurtain(b, h, shadow, { endY: 1.495, count: 11, span: 1.45, curveIn: 0.012, spread: 0.96 });
    softFringe(b, h, shadow, shine, "swept", -0.008);
    cheekFraming(b, h, shadow, 1.565, 0.095, 0.028, 0.01);
    return;
  }

  if (a.hair === "Quiff") {
    crownDome(b, h, shadow, cap, 1.505, true);
    openHairline(b, h, shadow);
    b.smooth(
      h,
      [
        [1.728, 0.112, 0.118, 0.036],
        [1.792, 0.132, 0.15, 0.048],
        [1.842, 0.115, 0.145, 0.032],
        [1.868, 0.078, 0.108, 0.006],
        [1.878, 0.024, 0.036, -0.018],
      ],
      30,
    );
    for (let i = -3; i <= 3; i++) {
      const k = i / 3;
      b.strand(
        i === 0 ? shine : i % 2 ? h : tint(h, 0.88),
        0.04 - Math.abs(k) * 0.006,
        [
          [k * 0.088, 1.722, 0.138 - Math.abs(k) * 0.034],
          [k * 0.098, 1.816 - k * k * 0.028, 0.16 - Math.abs(k) * 0.042],
          [k * 0.088, 1.862 - k * k * 0.032, 0.068 - Math.abs(k) * 0.02],
          [k * 0.078, 1.824 - k * k * 0.026, -0.068],
          [k * 0.065, 1.74, -0.145],
        ],
        0.52,
      );
    }
    return;
  }

  if (a.hair === "SlickBack") {
    crownDome(b, h, shadow, cap, 1.5, true);
    openHairline(b, h, shadow);
    for (let i = -4; i <= 4; i++) {
      const k = i / 4;
      const side = k * 0.112;
      b.strand(
        i % 3 === 0 ? shine : i % 2 ? h : tint(h, 0.87),
        0.034,
        [
          [k * 0.094, 1.73 - k * k * 0.018, 0.138 - k * k * 0.056],
          [side, 1.795 - k * k * 0.026, 0.068 - k * k * 0.035],
          [side * 1.02, 1.798 - k * k * 0.028, -0.062 + k * k * 0.016],
          [k * 0.115, 1.702 - k * k * 0.015, -0.155 + k * k * 0.05],
          [k * 0.095, 1.555, -0.142 + k * k * 0.052],
        ],
        0.52,
      );
    }
    return;
  }

  if (a.hair === "MessyFringe") {
    crownDome(b, h, shadow, cap, 1.485);
    backCurtain(b, h, shadow, { endY: 1.485, count: 11, span: 1.5, curveIn: 0.01, spread: 0.97 });
    softFringe(b, h, shadow, shine, "layered", 0.008);
    for (const [x0, x1, y1, z1] of [
      [-0.075, -0.04, 1.662, 0.172],
      [0.015, 0.042, 1.648, 0.178],
      [0.088, 0.068, 1.666, 0.165],
    ] as [number, number, number, number][]) {
      b.strand(
        shine,
        0.02,
        [
          [x0 * 0.6, 1.808, 0.06],
          [x0, 1.745, 0.155],
          [x1, y1, z1],
        ],
        0.6,
      );
    }
    cheekFraming(b, h, shadow, 1.555, 0.098, 0.03, 0.012);
    return;
  }

  if (a.hair === "Curtains") {
    crownDome(b, h, shadow, cap, 1.485);
    backCurtain(b, h, shadow, { endY: 1.475, count: 11, span: 1.5, curveIn: 0.014, spread: 0.98 });
    softFringe(b, h, shadow, shine, "center", -0.008);
    cheekFraming(b, h, shadow, 1.535, 0.092, 0.029, 0.014);
    return;
  }

  if (a.hair === "Pompadour") {
    crownDome(b, h, shadow, cap, 1.505, true);
    openHairline(b, h, shadow);
    b.smooth(
      h,
      [
        [1.73, 0.106, 0.114, 0.042],
        [1.792, 0.126, 0.148, 0.056],
        [1.848, 0.118, 0.152, 0.046],
        [1.882, 0.088, 0.124, 0.022],
        [1.894, 0.032, 0.052, -0.004],
      ],
      32,
    );
    for (let i = -3; i <= 3; i++) {
      const k = i / 3;
      b.strand(
        i === 0 ? shine : i % 2 ? h : tint(h, 0.87),
        0.04 - Math.abs(k) * 0.006,
        [
          [k * 0.084, 1.73, 0.148 - Math.abs(k) * 0.032],
          [k * 0.092, 1.845 - k * k * 0.022, 0.184 - Math.abs(k) * 0.04],
          [k * 0.084, 1.884 - k * k * 0.026, 0.085 - Math.abs(k) * 0.02],
          [k * 0.072, 1.838 - k * k * 0.022, -0.055],
          [k * 0.056, 1.745, -0.142],
        ],
        0.58,
      );
    }
    return;
  }

  if (a.hair === "ManBun") {
    crownDome(b, h, shadow, cap, 1.505, true);
    openHairline(b, h, shadow);
    for (let i = -4; i <= 4; i++) {
      const k = i / 4;
      b.strand(
        i % 3 === 0 ? shine : i % 2 ? h : tint(h, 0.86),
        0.034,
        [
          [k * 0.104, 1.724 - k * k * 0.02, 0.132 - k * k * 0.052],
          [k * 0.098, 1.808 - k * k * 0.022, 0.02],
          [k * 0.05, 1.808, -0.11],
          [k * 0.018, 1.785, -0.165],
        ],
        0.48,
      );
    }
    for (let i = -2; i <= 2; i++) {
      const k = i / 2;
      b.strand(
        i % 2 ? h : tint(h, 0.86),
        0.034,
        [
          [k * 0.082, 1.56, -0.14],
          [k * 0.068, 1.66, -0.165],
          [k * 0.025, 1.775, -0.162],
        ],
        0.36,
      );
    }
    b.oval(a.accent, 0, 1.785, -0.165, 0.058, 0.052, 0.042, 0, 22);
    b.oval(h, 0, 1.798, -0.198, 0.068, 0.064, 0.062, 0, 24);
    b.oval(tint(h, 0.82), 0.016, 1.792, -0.214, 0.04, 0.04, 0.036, 0, 16);
    b.strand(
      shine,
      0.022,
      [
        [-0.036, 1.815, -0.185],
        [0, 1.842, -0.205],
        [0.038, 1.81, -0.19],
      ],
      0.55,
    );
    return;
  }

  if (a.hair === "Pixie") {
    crownDome(b, h, shadow, cap, 1.485);
    backCurtain(b, h, shadow, { endY: 1.475, count: 11, span: 1.48, curveIn: 0.022, spread: 0.96 });
    softFringe(b, h, shadow, shine, "pixie", 0);
    cheekFraming(b, h, shadow, 1.54, 0.088, 0.028, 0.014);
    return;
  }

  if (a.hair === "Bob") {
    crownDome(b, h, shadow, cap, 1.49);
    backCurtain(b, h, shadow, { endY: 1.425, count: 15, span: 1.72, curveIn: 0.032, uHem: 0.015, spread: 1.01 });
    softFringe(b, h, shadow, shine, "swept", 0);
    cheekFraming(b, h, shadow, 1.415, 0.1, 0.034, 0.022);
    return;
  }

  if (a.hair === "Twintails") {
    crownDome(b, h, shadow, cap, 1.495);
    backCurtain(b, h, shadow, { endY: 1.49, count: 11, span: 1.42, curveIn: 0.012, spread: 0.96 });
    softFringe(b, h, shadow, shine, "swept", 0.004);
    cheekFraming(b, h, shadow, 1.5, 0.102, 0.028, 0.012);
    for (const s of [-1, 1]) {
      const x = s * 0.184;
      b.oval(a.accent, x, 1.735, -0.078, 0.055, 0.056, 0.058, 0, 20);
      b.oval("#ffcc7a", x, 1.738, -0.032, 0.036, 0.044, 0.02, 0, 16);
      b.oval(a.eyes, x, 1.738, -0.016, 0.025, 0.032, 0.014, 0, 14);
      b.oval("#fff2ce", x - 0.006, 1.749, -0.003, 0.006, 0.009, 0.003, 0, 8);
      if (cap) {
        b.oval(a.accent, s * 0.205, 1.782, -0.076, 0.03, 0.049, 0.026, s * 0.02, 16);
        b.oval(a.accent, s * 0.236, 1.738, -0.076, 0.025, 0.03, 0.025, -s * 0.01, 16);
      }
      for (let i = 0; i < 4; i++) {
        const off = (i - 1.5) * 0.024;
        const z = -0.14;
        b.smooth(i % 2 ? h : tint(h, 0.84), [
          [0.995 + Math.abs(off) * 2.8, 0.004, 0.002, z + 0.048, s * 0.194 + off],
          [1.16, 0.044, 0.038, z - 0.058 + off * 0.6, s * 0.31 + off],
          [1.38, 0.047, 0.042, z - 0.076 + off * 0.6, s * 0.278 + off],
          [1.6, 0.05, 0.05, z + 0.012 + off * 0.5, s * 0.252 + off],
          [1.72, 0.045, 0.045, z + 0.034 + off * 0.4, s * 0.228 + off],
          [1.755, 0.026, 0.026, z + 0.062, s * 0.178 + off * 0.3],
        ]);
      }
    }
    if (cap) {
      b.smooth(
        h,
        [
          [1.825, 0.01, 0.01, 0.018, 0.008],
          [1.856, 0.01, 0.007, 0.02, 0.02],
          [1.88, 0.008, 0.005, 0.02, 0.05],
          [1.89, 0.001, 0.001, 0.018, 0.088],
        ],
        10,
      );
    }
    return;
  }

  if (a.hair === "Waves") {
    crownDome(b, h, shadow, cap, 1.485);
    backCurtain(b, h, shadow, {
      endY: 1.15,
      count: 15,
      span: 1.66,
      wave: 0.026,
      uHem: 0.045,
      spread: 1.0,
    });
    softFringe(b, h, shadow, shine, "swept", 0.005);
    cheekFraming(b, h, shadow, 1.44, 0.102, 0.032, 0.014);
    return;
  }

  if (a.hair === "LongStraight") {
    crownDome(b, h, shadow, cap, 1.485);
    backCurtain(b, h, shadow, {
      endY: 1.07,
      count: 15,
      span: 1.62,
      uHem: 0.075,
      spread: 0.98,
    });
    softFringe(b, h, shadow, shine, "swept", 0.008);
    cheekFraming(b, h, shadow, 1.38, 0.104, 0.032, 0.015);
    return;
  }

  if (a.hair === "HalfUp") {
    crownDome(b, h, shadow, cap, 1.485);
    backCurtain(b, h, shadow, {
      endY: 1.16,
      count: 13,
      span: 1.64,
      wave: 0.02,
      uHem: 0.04,
      spread: 0.99,
    });
    softFringe(b, h, shadow, shine, "swept", 0.004);
    cheekFraming(b, h, shadow, 1.47, 0.102, 0.028, 0.012);
    for (const s of [-1, 1]) {
      b.strand(
        h,
        0.028,
        [
          [s * 0.115, 1.725, 0.065],
          [s * 0.15, 1.73, -0.022],
          [s * 0.116, 1.756, -0.118],
          [s * 0.025, 1.768, -0.165],
        ],
        0.48,
      );
    }
    b.oval(h, 0, 1.776, -0.168, 0.076, 0.066, 0.056, 0, 22);
    b.oval(tint(h, 0.84), 0, 1.78, -0.194, 0.046, 0.04, 0.03, 0, 16);
    b.oval(a.accent, -0.034, 1.756, -0.196, 0.033, 0.021, 0.016, -0.01, 14);
    b.oval(a.accent, 0.034, 1.756, -0.196, 0.033, 0.021, 0.016, 0.01, 14);
    b.oval("#fff1d9", 0, 1.756, -0.205, 0.016, 0.016, 0.013, 0, 12);
    return;
  }

  if (a.hair === "LowBun") {
    crownDome(b, h, shadow, cap, 1.495);
    softFringe(b, h, shadow, shine, "center", -0.01);
    cheekFraming(b, h, shadow, 1.505, 0.095, 0.022, 0.012);
    for (let i = -3; i <= 3; i++) {
      const k = i / 3;
      b.strand(
        i % 2 ? h : tint(h, 0.88),
        0.036,
        [
          [k * 0.115, 1.72, -0.06],
          [k * 0.102, 1.635, -0.148],
          [k * 0.04, 1.56, -0.165],
        ],
        0.4,
      );
    }
    b.oval(a.accent, 0, 1.555, -0.155, 0.056, 0.044, 0.034, 0, 20);
    b.oval(h, 0, 1.55, -0.19, 0.084, 0.068, 0.068, 0, 24);
    b.oval(tint(h, 0.84), 0.018, 1.54, -0.214, 0.044, 0.036, 0.034, 0, 16);
    b.line("#ffcb75", 0.0065, [-0.105, 1.585, -0.19], [0.108, 1.522, -0.19]);
    b.oval("#fff4dd", -0.108, 1.587, -0.19, 0.014, 0.014, 0.014, 0, 10);
    return;
  }

  if (a.hair === "TwinBuns") {
    crownDome(b, h, shadow, cap, 1.49);
    backCurtain(b, h, shadow, { endY: 1.49, count: 11, span: 1.45, curveIn: 0.02, spread: 0.96 });
    softFringe(b, h, shadow, shine, "swept", 0.004);
    cheekFraming(b, h, shadow, 1.495, 0.102, 0.024, 0.012);
    for (const s of [-1, 1]) {
      b.oval(a.accent, s * 0.145, 1.798, -0.048, 0.052, 0.046, 0.048, s * 0.008, 20);
      b.oval(h, s * 0.172, 1.832, -0.058, 0.074, 0.074, 0.072, 0, 24);
      b.oval(tint(h, 0.84), s * 0.188, 1.825, -0.072, 0.042, 0.042, 0.042, 0, 16);
      b.strand(
        shine,
        0.02,
        [
          [s * 0.15, 1.862, -0.02],
          [s * 0.185, 1.878, -0.058],
          [s * 0.19, 1.845, -0.098],
        ],
        0.56,
      );
    }
    return;
  }

  if (a.hair === "SideBraid") {
    crownDome(b, h, shadow, cap, 1.495);
    softFringe(b, h, shadow, shine, "swept", 0.004);
    cheekFraming(b, h, shadow, 1.52, 0.098, 0.022, 0.012);
    for (let i = 0; i < 4; i++) {
      const t = i / 3;
      b.strand(
        i % 2 ? h : tint(h, 0.88),
        0.036,
        [
          [-0.095 + t * 0.04, 1.66 - t * 0.04, -0.12 - t * 0.025],
          [0.01 + t * 0.03, 1.615 - t * 0.02, -0.165],
          [0.115, 1.595 - t * 0.012, -0.11 + t * 0.02],
          [0.132, 1.572 - t * 0.008, -0.012 + t * 0.018],
        ],
        0.4,
      );
    }
    const count = 8;
    for (let i = 0; i < count; i++) {
      const u = i / (count - 1);
      const y = 1.568 - u * 0.305;
      const z = -0.01 + u * 0.105;
      const xBase = 0.128 + Math.sin(u * Math.PI) * 0.008;
      const r = 0.036 - u * 0.009;
      for (const s of [-1, 1]) {
        const alt = (i + (s > 0 ? 0 : 1)) % 2;
        b.oval(
          alt ? h : tint(h, 0.84),
          xBase + s * r * 0.42,
          y - (s > 0 ? 0.008 : 0),
          z + s * r * 0.18,
          r * 0.72,
          r * 0.92,
          r * 0.84,
          s * -0.018,
          14,
        );
      }
    }
    b.oval(a.accent, 0.13, 1.258, 0.098, 0.028, 0.019, 0.026, 0, 14);
    b.oval(a.accent, 0.112, 1.252, 0.115, 0.016, 0.01, 0.01, -0.006, 10);
    b.oval(a.accent, 0.148, 1.252, 0.115, 0.016, 0.01, 0.01, 0.006, 10);
    b.smooth(h, [
      [1.175, 0.003, 0.003, 0.11, 0.132],
      [1.218, 0.023, 0.021, 0.104, 0.131],
      [1.258, 0.019, 0.018, 0.098, 0.13],
    ]);
  }
}

// Side part. Separate the swept fringe, temple pieces and tie so the eye
// line stays visible without flattening the silhouette in profile.
function ponytail(a: Appearance, b: Sculpt) {
  const h = a.hairColour,
    shadow = tint(h, 0.72);
  const sheen = new T.Color(h).lerp(new T.Color("#baa3ff"), 0.09);
  b.smooth(
    shadow,
    [
      [1.489, 0.024, 0.03, -0.09],
      [1.521, 0.103, 0.075, -0.085],
      [1.596, 0.157, 0.13, -0.054],
      [1.661, 0.17, 0.144, -0.045],
      [1.733, 0.159, 0.169, -0.027],
      [1.801, 0.111, 0.125, -0.014],
      [1.824, 0.04, 0.051, -0.016],
    ],
    40,
  );
  b.smooth(
    h,
    [
      [1.681, 0.149, 0.122, -0.006],
      [1.699, 0.162, 0.167, -0.006],
      [1.729, 0.172, 0.186, -0.015],
      [1.805, 0.136, 0.159, -0.024],
      [1.842, 0.067, 0.09, -0.031],
      [1.846, 0.004, 0.009, -0.03],
    ],
    48,
  );
  for (const s of [-1, 1]) {
    b.strand(
      shadow,
      0.045,
      [
        [s * 0.104, 1.703, 0.097],
        [s * 0.147, 1.651, 0.061],
        [s * 0.151, 1.638, -0.063],
        [s * 0.108, 1.671, -0.157],
        [0, 1.74, -0.186],
      ],
      0.36,
    );
    b.strand(
      h,
      0.042,
      [
        [s * 0.069, 1.751, 0.121],
        [s * 0.14, 1.706, 0.072],
        [s * 0.156, 1.694, -0.051],
        [s * 0.116, 1.72, -0.159],
        [0, 1.774, -0.177],
      ],
      0.44,
    );
    b.strand(
      h,
      0.042,
      [
        [s * 0.082, 1.731, 0.11],
        [s * 0.14, 1.692, 0.09],
        [s * 0.147, 1.615, 0.079],
        [s * 0.133, 1.554, 0.097],
        [s * 0.137, 1.496, 0.095],
      ],
      0.5,
    );
    b.strand(
      sheen,
      0.009,
      [
        [s * 0.115, 1.716, 0.101],
        [s * 0.148, 1.635, 0.104],
        [s * 0.147, 1.553, 0.102],
        [s * 0.118, 1.48, 0.11],
      ],
      0.6,
    );
  }
  b.strand(
    h,
    0.054,
    [
      [0.059, 1.773, -0.107],
      [0.071, 1.822, 0.035],
      [0.014, 1.788, 0.136],
      [-0.102, 1.721, 0.129],
      [-0.156, 1.624, 0.084],
    ],
    0.45,
  );
  b.strand(
    h,
    0.052,
    [
      [0.086, 1.796, -0.061],
      [0.056, 1.825, 0.061],
      [0.002, 1.777, 0.161],
      [-0.075, 1.695, 0.164],
      [-0.138, 1.653, 0.115],
    ],
    0.43,
  );
  b.strand(
    sheen,
    0.038,
    [
      [0.059, 1.798, 0.018],
      [0.041, 1.805, 0.14],
      [-0.001, 1.733, 0.182],
      [-0.055, 1.686, 0.17],
      [-0.106, 1.658, 0.138],
    ],
    0.38,
  );
  b.strand(
    h,
    0.022,
    [
      [0.073, 1.772, 0.1],
      [0.048, 1.748, 0.165],
      [0.018, 1.701, 0.175],
      [-0.042, 1.65, 0.169],
    ],
    0.52,
  );
  b.strand(
    h,
    0.057,
    [
      [0.04, 1.793, -0.098],
      [0.093, 1.8, 0.026],
      [0.116, 1.744, 0.109],
      [0.142, 1.684, 0.108],
      [0.148, 1.623, 0.075],
    ],
    0.58,
  );
  b.strand(
    h,
    0.028,
    [
      [0.061, 1.8, 0.066],
      [0.083, 1.766, 0.136],
      [0.096, 1.707, 0.144],
      [0.138, 1.665, 0.12],
    ],
    0.36,
  );
  b.strand(
    h,
    0.024,
    [
      [-0.014, 1.802, 0.086],
      [-0.128, 1.746, 0.125],
      [-0.166, 1.651, 0.101],
      [-0.144, 1.57, 0.099],
      [-0.15, 1.529, 0.077],
    ],
    0.52,
  );
  b.strand(
    a.accent,
    0.009,
    [
      [0.022, 1.807, 0.115],
      [-0.03, 1.769, 0.179],
      [-0.094, 1.708, 0.175],
      [-0.149, 1.664, 0.12],
    ],
    0.2,
  );
  for (let i = 0; i < 2; i++) {
    const y = 1.67 + i * 0.018;
    b.line(a.accent, 0.0038, [0.124, y, 0.157], [0.153, y + 0.015, 0.143], [0.171, y + 0.032, 0.106]);
  }
  b.strand(
    shadow,
    0.011,
    [
      [-0.063, 1.808, 0.048],
      [-0.143, 1.761, 0.094],
      [-0.179, 1.646, 0.076],
      [-0.174, 1.593, 0.084],
    ],
    0.45,
  );
  b.strand(
    h,
    0.026,
    [
      [0.052, 1.814, 0.052],
      [0.111, 1.795, 0.034],
      [0.162, 1.742, -0.029],
      [0.123, 1.735, -0.147],
      [0.041, 1.763, -0.198],
    ],
    0.34,
  );
  b.oval(shadow, 0, 1.745, -0.174, 0.077, 0.067, 0.064, 0, 24);
  b.oval(a.accent, 0, 1.763, -0.197, 0.074, 0.065, 0.045, 0, 24);
  const tied = a.bag !== "None";
  for (let i = -2; i <= 2; i++) {
    const k = i * 0.024;
    b.smooth(
      i % 2 ? h : shadow,
      [
        [(tied ? 1.345 : 1.063) + Math.abs(k) * 1.5, 0.001, 0.002, -0.294 + k, 0.083 + k],
        [tied ? 1.427 : 1.21, 0.037, 0.042, -0.358 + k, 0.071 + k],
        [tied ? 1.531 : 1.405, 0.053, 0.059, -0.324 + k, 0.005 + k],
        [1.613, 0.057, 0.062, -0.263 + k, -0.013 + k],
        [1.764, 0.056, 0.057, -0.284 + k * 0.3, 0.018 + k],
        [1.822, 0.04, 0.056, -0.235, 0.013 + k * 0.84],
        [1.789, 0.025, 0.028, -0.18, k * 0.63],
      ],
      18,
    );
  }
}
