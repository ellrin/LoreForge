import type { Appearance } from "./types";
import { Sculpt, tint, type Dye } from "./sculpt";

const ivory = "#fff2dc",
  brass = "#eab86e",
  ink = "#222132",
  slate = "#514d68";
const sides = [-1, 1];
type Point = [number, number, number];
type Section = [y: number, width: number, depth: number];

// Wrap pattern pieces around the actual garment sections. Coordinates are
// elevation, angle around the body (zero at centre front), and seam allowance.
function cut(b: Sculpt, colour: Dye, rows: Section[]) {
  b.loft(colour, rows, 32);
  function point(y: number, angle: number, offset = 0.005): Point {
    const i = y >= rows[rows.length - 1][0] ? rows.length - 1 : rows.findIndex(([h]) => h >= y);
    const [h, w, d] = rows[Math.max(0, i - 1)];
    const [top, width, depth] = rows[Math.max(0, i)];
    const t = top === h ? 0 : (y - h) / (top - h);
    return [
      (w + (width - w) * t + offset) * Math.sin(angle),
      y,
      (d + (depth - d) * t + offset) * Math.cos(angle),
    ];
  }
  function patch(dye: Dye, pattern: Section[], lift = 0.006) {
    const n = Math.max(1, Math.ceil(Math.max(...pattern.map(([, l, r]) => Math.abs(r - l))) / 0.24));
    for (let i = 0; i < n; i++) {
      b.panel(
        dye,
        pattern.map(([y, l, r]) => {
          const [x, , z] = point(y, l + ((r - l) * i) / n, lift);
          const [u, , v] = point(y, l + ((r - l) * (i + 1)) / n, lift);
          return [y, x, z, u, v];
        }),
        1,
      );
    }
  }
  return { point, patch };
}

function button(b: Sculpt, [x, y, z]: Point, r: number, dye: Dye = brass) {
  const k = Math.sign(z) || 1;
  b.oval(ink, x, y, z - k * r * 0.3, r, r, r * 0.78, 0, 10);
  b.oval(dye, x, y, z + k * r * 0.34, r * 0.8, r * 0.8, r * 0.42, 0, 10);
  b.oval(tint(dye, 0.7), x, y, z + k * r * 0.62, r * 0.26, r * 0.26, r * 0.16, 0, 8);
}

function isSkirt(a: Appearance) {
  return a.trousers === "Pleated" || a.trousers === "LongSkirt";
}

function skirtProfile(a: Appearance, y: number): [number, number] {
  if (a.trousers === "Pleated") {
    const rows: [number, number, number][] = [
      [0.616, 0.316 * 1.065, 0.268 * 1.065],
      [0.669, 0.309 * 1.065, 0.259 * 1.065],
      [0.837, 0.237 * 1.065, 0.195 * 1.065],
      [0.963, 0.192 * 1.065, 0.148 * 1.065],
    ];
    const i = y >= 0.963 ? 3 : Math.max(1, rows.findIndex(([h]) => h >= y));
    const [h0, w0, d0] = rows[i - 1];
    const [h1, w1, d1] = rows[i];
    const t = Math.max(0, Math.min(1, (y - h0) / (h1 - h0)));
    return [w0 + (w1 - w0) * t, d0 + (d1 - d0) * t];
  }
  const rows: [number, number, number][] = [
    [0.24, 0.34, 0.295],
    [0.42, 0.315, 0.27],
    [0.64, 0.275, 0.232],
    [0.84, 0.228, 0.185],
    [0.96, 0.194, 0.15],
  ];
  const i = y >= 0.96 ? 4 : Math.max(1, rows.findIndex(([h]) => h >= y));
  const [h0, w0, d0] = rows[i - 1];
  const [h1, w1, d1] = rows[i];
  const t = Math.max(0, Math.min(1, (y - h0) / (h1 - h0)));
  return [w0 + (w1 - w0) * t, d0 + (d1 - d0) * t];
}

function skirtTrim(b: Sculpt, a: Appearance, showWaistband: boolean) {
  if (!isSkirt(a)) return;
  const dark = tint(a.bottom, 0.72),
    light = tint(a.bottom, 1.15);
  if (a.trousers === "LongSkirt") {
    for (let i = 0; i < 12; i++) {
      const ang = (i * Math.PI) / 6 + 0.13;
      const shade = i % 2 ? dark : light;
      const pts: Point[] = [0.272, 0.42, 0.64, 0.84, 0.935].map((y) => {
        const [sw, sd] = skirtProfile(a, y);
        return [(sw + 0.004) * Math.sin(ang), y, (sd + 0.004) * Math.cos(ang)];
      });
      b.line(shade, 0.0032, ...pts);
    }
    const [hw, hd] = skirtProfile(a, 0.272);
    b.loft(
      dark,
      [
        [0.264, hw + 0.003, hd + 0.003],
        [0.274, hw + 0.003, hd + 0.003],
      ],
      40,
    );
  }
  if (showWaistband) {
    const [sw, sd] = skirtProfile(a, 0.96);
    const wbW = sw + 0.007,
      wbD = sd + 0.007;
    b.loft(
      tint(a.bottom, 0.64),
      [
        [0.942, wbW + 0.006, wbD + 0.006],
        [0.964, wbW, wbD],
        [0.986, wbW - 0.005, wbD - 0.005],
      ],
      36,
    );
    b.loft(
      "#4f3126",
      [
        [0.955, wbW + 0.006, wbD + 0.006],
        [0.974, wbW + 0.003, wbD + 0.003],
      ],
      36,
    );
    for (const q of [-0.95, -0.35, 0.35, 0.95, Math.PI - 0.45, Math.PI + 0.45]) {
      b.line(
        tint(a.bottom, 0.56),
        0.0045,
        [(wbW + 0.008) * Math.sin(q), 0.948, (wbD + 0.008) * Math.cos(q)],
        [(wbW + 0.005) * Math.sin(q), 0.981, (wbD + 0.005) * Math.cos(q)],
      );
    }
    const bz = wbD + 0.009;
    b.line(
      brass,
      0.004,
      [-0.024, 0.951, bz],
      [0.024, 0.951, bz],
      [0.024, 0.978, bz - 0.002],
      [-0.024, 0.978, bz - 0.002],
      [-0.024, 0.951, bz],
    );
    b.line(brass, 0.003, [0, 0.964, bz], [0.028, 0.964, bz - 0.001]);
  }
}

function knit(b: Sculpt, a: Appearance, w: number) {
  const c = a.fabric,
    edge = tint(c, 0.53),
    light = tint(c, 1.28),
    skirt = isSkirt(a);
  const [hemW, hemD] = skirt ? skirtProfile(a, 0.884) : [0.21, 0.157];
  const [midW, midD] = skirt ? skirtProfile(a, 0.942) : [0.207, 0.156];
  const hw = skirt ? Math.max(0.216, hemW + 0.008) : 0.21,
    hd = skirt ? Math.max(0.163, hemD + 0.008) : 0.157;
  const mw = skirt ? Math.max(0.212, midW + 0.008) : 0.207,
    md = skirt ? Math.max(0.162, midD + 0.008) : 0.156;
  const { point, patch } = cut(b, c, [
    [0.884, hw, hd],
    [0.942, mw, md],
    [0.961, Math.max(0.218, mw + 0.006), Math.max(0.167, md + 0.006)],
    [1.005, 0.209, 0.156],
    [1.1, 0.187, 0.145],
    [1.214, w * 0.48 + 0.103, 0.165],
    [1.32, w, 0.142],
    [1.37, w * 0.89, 0.117],
    [1.412, 0.09, 0.085],
  ]);
  b.loft(
    edge,
    [
      [1.374, 0.126, 0.118, -0.006],
      [1.416, 0.101, 0.099, -0.01],
      [1.444, 0.088, 0.086, -0.012],
    ],
    28,
  );
  b.loft(
    light,
    [
      [1.393, 0.126, 0.12, -0.006],
      [1.408, 0.132, 0.119, -0.007],
      [1.448, 0.116, 0.106, -0.01],
      [1.456, 0.098, 0.089, -0.012],
    ],
    40,
    20,
  );
  b.loft(
    edge,
    [
      [0.874, hw + 0.002, hd + 0.002],
      [0.936, mw + 0.004, md + 0.004],
    ],
    32,
  );
  for (const [y, col] of [
    [0.892, a.accent],
    [0.916, ivory],
    [1.166, edge],
    [1.185, a.accent],
    [1.325, ivory],
    [1.341, edge],
  ] as const) {
    b.loft(
      col,
      [
        [y, point(y, Math.PI / 2, 0.009)[0], point(y, 0, 0.009)[2]],
        [y + 0.009, point(y + 0.009, Math.PI / 2, 0.009)[0], point(y + 0.009, 0, 0.009)[2]],
      ],
      32,
    );
  }
  for (let i = 0; i < 16; i++) {
    const t = (i * Math.PI) / 8;
    patch(i % 2 ? a.accent : ivory, [
      [1.197, t, t],
      [1.256, t - 0.182, t + 0.182],
      [1.316, t, t],
    ]);
    patch(
      edge,
      [
        [1.226, t, t],
        [1.256, t - 0.089, t + 0.089],
        [1.285, t, t],
      ],
      0.011,
    );
    patch(
      ivory,
      [
        [1.238, t + 0.196, t + 0.196],
        [1.256, t + 0.15, t + 0.242],
        [1.274, t + 0.196, t + 0.196],
      ],
      0.012,
    );
    for (const j of [-1, 1]) {
      const q = t + 0.09 * j;
      b.line(light, 0.0025, point(0.957, q), point(1.002, q), point(1.1, q), point(1.16, q));
    }
  }
  skirtTrim(b, a, false);
}

function tshirt(b: Sculpt, a: Appearance, w: number) {
  const c = a.fabric,
    edge = tint(c, 0.72),
    shadow = tint(c, 0.56),
    light = tint(c, 1.16),
    skirt = isSkirt(a);
  const rows: Section[] = skirt
    ? [
        [0.95, 0.19, 0.143],
        [1.06, 0.184, 0.141],
        [1.215, w * 0.48 + 0.096, 0.158],
        [1.33, w * 0.96, 0.136],
        [1.385, w * 0.82, 0.106],
        [1.412, 0.092, 0.087],
      ]
    : [
        [0.878, 0.218, 0.16],
        [0.935, 0.211, 0.154],
        [1.07, 0.187, 0.143],
        [1.218, w * 0.48 + 0.096, 0.16],
        [1.33, w * 0.96, 0.136],
        [1.385, w * 0.82, 0.106],
        [1.412, 0.092, 0.087],
      ];
  const { point, patch } = cut(b, c, rows);
  b.loft(
    shadow,
    [
      [1.384, 0.104, 0.096, -0.008],
      [1.422, 0.086, 0.082, -0.011],
    ],
    24,
  );
  b.loft(
    edge,
    [
      [1.382, 0.118, 0.11, -0.005],
      [1.396, 0.116, 0.107, -0.006],
      [1.414, 0.099, 0.093, -0.009],
    ],
    32,
  );
  b.line(a.accent, 0.0024, point(1.382, -0.52, 0.01), point(1.375, 0, 0.011), point(1.382, 0.52, 0.01));
  b.line(
    edge,
    0.0022,
    point(1.375, -0.14, 0.007),
    point(1.345, 0, 0.007),
    point(1.375, 0.14, 0.007),
    point(1.375, -0.14, 0.007),
  );
  for (const s of sides) {
    b.line(
      shadow,
      0.0024,
      point(1.392, s * 1.15, 0.006),
      point(1.355, s * 1.38, 0.006),
      point(1.33, s * 1.57, 0.006),
    );
    b.line(
      shadow,
      0.002,
      point(skirt ? 0.96 : 0.892, (s * Math.PI) / 2, 0.005),
      point(1.07, (s * Math.PI) / 2, 0.005),
      point(1.21, (s * Math.PI) / 2, 0.005),
    );
  }
  if (!skirt) {
    b.loft(
      edge,
      [
        [0.876, 0.22, 0.162],
        [0.898, 0.217, 0.159],
      ],
      32,
    );
    b.loft(
      light,
      [
        [0.898, 0.219, 0.161],
        [0.903, 0.218, 0.16],
      ],
      32,
    );
    for (const s of sides) {
      b.line(a.accent, 0.0032, point(0.879, (s * Math.PI) / 2, 0.008), point(0.908, (s * Math.PI) / 2, 0.008));
    }
  }
  patch(
    shadow,
    [
      [1.178, 0.42, 0.42],
      [1.198, 0.25, 0.59],
      [1.278, 0.245, 0.595],
    ],
    0.007,
  );
  patch(
    light,
    [
      [1.184, 0.42, 0.42],
      [1.202, 0.264, 0.576],
      [1.264, 0.26, 0.58],
    ],
    0.011,
  );
  patch(
    edge,
    [
      [1.263, 0.256, 0.584],
      [1.281, 0.255, 0.585],
    ],
    0.013,
  );
  b.line(a.accent, 0.003, point(1.264, 0.256, 0.014), point(1.264, 0.584, 0.014));
  b.oval(a.accent, ...point(1.272, 0.51, 0.015), 0.008, 0.005, 0.004, 0, 8);
  b.line(edge, 0.0028, point(1.312, 2.08, 0.006), point(1.312, Math.PI, 0.006), point(1.312, 4.2, 0.006));
  skirtTrim(b, a, skirt);
}

function hoodie(b: Sculpt, a: Appearance, w: number) {
  const c = a.fabric,
    edge = tint(c, 0.6),
    shadow = tint(c, 0.4),
    light = tint(c, 1.15),
    skirt = isSkirt(a),
    hasPack = a.bag === "Rucksack";
  const [hemW, hemD] = skirt ? skirtProfile(a, 0.892) : [0.222, 0.17];
  const hw = skirt ? Math.max(0.228, hemW + 0.01) : 0.222,
    hd = skirt ? Math.max(0.178, hemD + 0.01) : 0.17;
  const { point, patch } = cut(b, c, [
    [skirt ? 0.89 : 0.862, hw, hd],
    [skirt ? 0.935 : 0.916, hw + 0.008, hd + 0.008],
    [0.985, Math.max(0.23, hw + 0.006), Math.max(0.178, hd + 0.006)],
    [1.11, 0.204, 0.158],
    [1.22, w * 0.5 + 0.11, 0.175],
    [1.33, w * 1.03, 0.149],
    [1.38, w * 0.88, 0.118],
    [1.416, 0.098, 0.092],
  ]);
  const hemLo = skirt ? 0.884 : 0.856,
    hemHi = skirt ? 0.928 : 0.91;
  b.loft(
    edge,
    [
      [hemLo, hw + 0.002, hd + 0.002],
      [hemHi, hw + 0.009, hd + 0.009],
    ],
    32,
  );
  b.loft(
    shadow,
    [
      [hemHi, hw + 0.01, hd + 0.01],
      [hemHi + 0.006, hw + 0.009, hd + 0.009],
    ],
    32,
  );
  for (let i = 0; i < 16; i++) {
    const q = (i * Math.PI) / 8;
    b.line(
      shadow,
      0.0022,
      [(hw + 0.005) * Math.sin(q), hemLo + 0.004, (hd + 0.005) * Math.cos(q)],
      [(hw + 0.011) * Math.sin(q), hemHi - 0.002, (hd + 0.011) * Math.cos(q)],
    );
  }
  patch(
    shadow,
    [
      [0.94, -0.62, 0.62],
      [0.96, -0.61, 0.61],
      [1.088, -0.39, 0.39],
    ],
    0.009,
  );
  patch(
    light,
    [
      [0.945, -0.59, 0.59],
      [0.965, -0.585, 0.585],
      [1.082, -0.38, 0.38],
    ],
    0.014,
  );
  b.line(edge, 0.0032, point(1.083, -0.38, 0.016), point(1.083, 0, 0.016), point(1.083, 0.38, 0.016));
  b.line(edge, 0.0032, point(0.945, -0.59, 0.016), point(0.945, 0, 0.016), point(0.945, 0.59, 0.016));
  for (const s of sides) {
    b.line(ink, 0.0055, point(0.962, s * 0.56, 0.012), point(1.022, s * 0.47, 0.012), point(1.076, s * 0.395, 0.012));
    b.line(edge, 0.0085, point(0.96, s * 0.59, 0.016), point(1.022, s * 0.5, 0.017), point(1.08, s * 0.405, 0.016));
    b.line(
      shadow,
      0.0028,
      point(1.385, s * 0.72, 0.007),
      point(1.32, s * 1.05, 0.007),
      point(1.24, s * 1.24, 0.007),
    );
  }
  b.oval(a.accent, ...point(0.962, 0.52, 0.018), 0.011, 0.006, 0.005, 0, 8);
  b.loft(
    shadow,
    [
      [1.372, 0.108, 0.102, -0.008],
      [1.422, 0.09, 0.084, -0.012],
    ],
    24,
  );
  b.loft(
    edge,
    [
      [1.362, 0.142, 0.128, -0.008],
      [1.394, 0.132, 0.118, -0.01],
      [1.422, 0.112, 0.104, -0.014],
    ],
    32,
  );
  for (const s of sides) {
    b.line(
      light,
      0.013,
      point(1.392, s * 0.55, 0.014),
      point(1.366, s * 0.16, 0.017),
      point(1.356, -s * 0.08, 0.018),
    );
  }
  const backShift = hasPack ? 0.024 : 0;
  b.smooth(
    edge,
    [
      [1.258, 0.112, 0.044, -0.138 + backShift],
      [1.326, 0.158, 0.072, -0.142 + backShift * 0.6],
      [1.384, 0.164, 0.08, -0.124],
      [1.428, 0.128, 0.064, -0.092],
      [1.442, 0.082, 0.042, -0.074],
    ],
    28,
  );
  b.line(
    shadow,
    0.006,
    [0, 1.432, -0.136],
    [0, 1.384, -0.204],
    [0, 1.325, -0.214 + backShift * 0.6],
    [0, 1.264, -0.18 + backShift],
  );
  for (const s of sides) {
    b.line(
      light,
      0.0045,
      [s * 0.085, 1.412, -0.14],
      [s * 0.115, 1.368, -0.182],
      [s * 0.09, 1.305, -0.196 + backShift * 0.6],
    );
  }
  for (const s of sides) {
    const eye = point(1.362, s * 0.23, 0.017);
    b.oval(brass, eye[0], eye[1], eye[2], 0.009, 0.009, 0.005, 0, 10);
    b.oval(ink, eye[0], eye[1], eye[2] + 0.003, 0.005, 0.005, 0.003, 0, 8);
    const mid = point(1.272, s * 0.245, 0.009);
    const tip = point(1.186, s * 0.228, 0.009);
    b.line(ivory, 0.005, [eye[0], eye[1] - 0.003, eye[2] + 0.004], mid, tip);
    b.oval(brass, tip[0], tip[1] - 0.004, tip[2], 0.0065, 0.013, 0.0065, 0, 8);
  }
  skirtTrim(b, a, false);
}

function trench(b: Sculpt, a: Appearance, w: number) {
  const c = a.fabric,
    trim = a.accent,
    shadow = tint(c, 0.48),
    fold = tint(c, 1.32);
  const skirt = isSkirt(a);
  const pleated = a.trousers === "Pleated";
  const { point, patch } = cut(b, c, [
    [0.552, skirt ? (pleated ? 0.382 : 0.332) : 0.302, skirt ? (pleated ? 0.326 : 0.282) : 0.248],
    [0.606, skirt ? (pleated ? 0.368 : 0.322) : 0.288, skirt ? (pleated ? 0.312 : 0.272) : 0.239],
    [0.814, skirt ? 0.284 : 0.27, skirt ? 0.232 : 0.21],
    [0.925, skirt ? 0.242 : 0.23, skirt ? 0.194 : 0.18],
    [1.025, 0.18, 0.144],
    [1.104, 0.183, 0.145],
    [1.223, 0.11 + 0.41 * w, 0.173],
    [1.333, w, 0.143],
    [1.388, w * 0.85, 0.111],
    [1.421, 0.095, 0.089],
  ]);
  b.loft(
    shadow,
    [
      [1.362, 0.136, 0.125, -0.005],
      [1.442, 0.11, 0.102, -0.009],
    ],
    28,
  );
  b.line(
    shadow,
    0.0035,
    ...Array.from({ length: 25 }, (_, i) => point(0.562, (i * Math.PI * 2) / 24, 0.004)),
  );
  patch(
    ink,
    [
      [1.173, 0, 0],
      [1.223, -0.155, 0.155],
      [1.333, -0.425, 0.425],
      [1.388, -0.435, 0.435],
      [1.421, -0.5, 0.5],
    ],
    0.008,
  );
  for (const s of sides) {
    const p = (h: number, t: number, d = 0.007) => point(h, s * t, d);
    patch(
      fold,
      [
        [1.148, 0, 0],
        [1.223, s * 0.11, s * 0.44],
        [1.308, s * 0.34, s * 0.9],
        [1.34, s * 0.39, s * 0.62],
        [1.358, s * 0.42, s * 0.44],
      ],
      0.012,
    );
    patch(
      tint(c, 1.58),
      [
        [1.326, s * 0.46, s * 0.84],
        [1.364, s * 0.4, s * 0.9],
        [1.404, s * 0.48, s * 0.88],
        [1.424, s * 0.58, s * 1.02],
      ],
      0.016,
    );
    b.line(shadow, 0.0038, p(1.148, 0, 0.014), p(1.223, 0.44, 0.014), p(1.308, 0.9, 0.014), p(1.34, 0.62, 0.014));
    b.line(trim, 0.0028, p(1.152, 0, 0.016), p(1.223, 0.11, 0.016), p(1.335, 0.38, 0.018), p(1.396, 0.48, 0.019));
    patch(
      fold,
      [
        [1.368, s * 1.24, s * 1.62],
        [1.404, s * 0.92, s * 1.24],
      ],
      0.011,
    );
    button(b, p(1.388, 1.04, 0.012), 0.009);
    for (const y of [0.742, 0.858, 0.968, 1.095, 1.188]) button(b, p(y, 0.335, 0.007), 0.014);
    patch(
      shadow,
      [
        [0.78, s * 0.54, s * 0.68],
        [0.92, s * 0.955, s * 1.13],
      ],
      0.009,
    );
    b.line(fold, 0.009, p(0.78, 0.67, 0.013), p(0.854, 0.9, 0.014), p(0.92, 1.12, 0.013));
    patch(
      fold,
      [
        [1.162, s * 3.14, s * 3.14],
        [1.226, s * 3.14, s * 1.82],
        [1.332, s * 3.14, s * 1.8],
        [1.388, s * 3.14, s * 1.94],
        [1.421, s * 3.14, s * 2.04],
      ],
      0.011,
    );
    b.line(
      shadow,
      0.0045,
      p(1.162, Math.PI, 0.013),
      p(1.174, 2.86, 0.015),
      p(1.196, 2.45, 0.016),
      p(1.216, 2.04, 0.015),
      p(1.226, 1.82, 0.013),
    );
    b.line(shadow, 0.004, p(0.557, 2.9), p(0.814, 2.98), p(0.926, 3.02), p(1.04, 3.02));
    for (const q of [0.84, 2.36])
      patch(
        fold,
        [
          [0.992, s * q, s * (q + 0.1)],
          [1.025, s * q, s * (q + 0.1)],
          [1.068, s * q, s * (q + 0.1)],
        ],
        0.02,
      );
  }
  b.line(shadow, 0.0038, ...[0.553, 0.606, 0.814, 0.925, 1.025, 1.104, 1.223].map((y) => point(y, 0.466)));
  b.loft(
    shadow,
    [
      [1.002, 0.204, 0.163],
      [1.026, 0.193, 0.157],
      [1.063, 0.196, 0.157],
    ],
    32,
  );
  b.line(
    brass,
    0.0055,
    [-0.04, 1.007, 0.168],
    [0.04, 1.007, 0.168],
    [0.04, 1.057, 0.164],
    [-0.04, 1.057, 0.164],
    [-0.04, 1.007, 0.168],
  );
  b.line(brass, 0.0038, [0, 1.032, 0.168], [0.047, 1.032, 0.167]);
  b.line(fold, 0.009, [0.046, 1.032, 0.163], [0.095, 1.029, 0.15], [0.135, 1.024, 0.129]);
  button(b, point(1.201, Math.PI, 0.018), 0.013);
}

function bomber(b: Sculpt, a: Appearance, w: number) {
  const c = a.fabric,
    edge = tint(c, 0.4),
    trim = a.accent,
    skirt = isSkirt(a);
  const hw = skirt ? 0.226 : 0.211,
    hd = skirt ? 0.184 : 0.167;
  const { point, patch } = cut(b, c, [
    [0.937, hw, hd],
    [0.993, hw - 0.002, hd - 0.004],
    [1.014, 0.238, 0.185],
    [1.064, 0.242, 0.186],
    [1.192, w * 0.43 + 0.143, 0.181],
    [1.298, w + 0.025, 0.162],
    [1.366, w * 0.98, 0.127],
    [1.408, 0.098, 0.081],
  ]);
  for (const [lo, hi, col] of [
    [0.926, 0.996, edge],
    [0.944, 0.953, ivory],
    [0.965, 0.972, trim],
    [1.359, 1.396, edge],
    [1.393, 1.404, ivory],
    [1.403, 1.416, edge],
  ] as const) {
    const rw = lo > 1.3 ? 0.137 - (lo - 1.36) : lo > 0.93 ? hw + 0.009 : hw + 0.005;
    const rd = lo > 1.3 ? (0.137 - (lo - 1.36)) * 0.84 : lo > 0.93 ? hd + 0.011 : hd + 0.007;
    b.loft(
      col,
      [
        [lo, rw, rd],
        [hi, lo > 1.3 ? rw - (hi - lo) : rw, lo > 1.3 ? rd - (hi - lo) * 0.84 : rd],
      ],
      28,
    );
  }
  const heights = [0.928, 0.994, 1.014, 1.064, 1.192, 1.298, 1.366, 1.402];
  b.line(edge, 0.015, ...heights.map((y) => point(y, 0, 0.011)));
  b.line("#e0c6a6", 0.003, ...heights.map((y) => point(y, 0, 0.027)));
  const zTop = point(1.322, 0, 0.026);
  const zTip = point(1.275, 0.035, 0.028);
  b.oval(brass, zTop[0], zTop[1], zTop[2], 0.009, 0.011, 0.006, 0, 8);
  b.line(trim, 0.0065, zTop, zTip);
  for (const s of sides) {
    const p = (h: number, t: number, d = 0.008) => point(h, t * s, d);
    b.line(edge, 0.018, p(1.027, 0.44), p(1.087, 0.674), p(1.143, 0.94));
    b.line(ivory, 0.004, p(1.027, 0.44, 0.027), p(1.087, 0.674, 0.027), p(1.143, 0.94, 0.027));
    b.line(trim, 0.006, p(1.225, 1.03), p(1.298, 0.846), p(1.363, 0.681), p(1.395, 0.65));
    for (let i = 0; i < 3; i++) {
      const y = 1.115 + i * 0.042,
        t = 3.14 - s * 0.36,
        tip = t - s * (0.15 + 0.145 * i);
      patch(
        i === 1 ? trim : ivory,
        [
          [y, t, t],
          [y + 0.025, t, tip],
          [y + 0.051, tip, tip],
        ],
        0.012,
      );
    }
  }
  b.oval(edge, 0, 1.2, -0.183, 0.08, 0.08, 0.019);
  b.oval(trim, 0, 1.2, -0.192, 0.062, 0.062, 0.013);
  b.line(ivory, 0.008, [-0.066, 1.186, -0.208], [0.066, 1.186, -0.208]);
  b.line(ivory, 0.005, [-0.052, 1.163, -0.205], [0.052, 1.163, -0.205]);
  patch(
    edge,
    [
      [1.186, 0.485, 0.485],
      [1.23, 0.236, 0.767],
      [1.317, 0.252, 0.75],
    ],
    0.012,
  );
  patch(
    ivory,
    [
      [1.204, 0.485, 0.485],
      [1.238, 0.277, 0.723],
      [1.309, 0.292, 0.704],
    ],
    0.017,
  );
  b.line(edge, 0.009, point(1.29, 0.432, 0.031), point(1.241, 0.432, 0.031), point(1.241, 0.578, 0.031));
}

function ribbon(b: Sculpt, colour: Dye, y: number, z: number, width: number) {
  const k = Math.sign(z) || 1,
    dark = tint(colour, 0.5);
  for (const s of sides) {
    b.oval(colour, s * width * 0.61, y, z, width * 0.441, 0.044, 0.016, s * 0.009);
    b.panel(
      dark,
      [
        [y - 0.075, 0.096, z, width, z - 0.02 * k],
        [y - 0.015, 0, z, width + 0.007, z],
        [y + 0.047, 0.067, z, width, z - 0.01 * k],
      ],
      s,
    );
    b.panel(
      colour,
      [
        [y - 0.056, width * 0.72, z + 0.015 * k, width, z],
        [y - 0.02, 0, z + 0.023 * k, width + 0.007, z + 0.01 * k],
        [y + 0.018, 0, z + 0.022 * k, width + 0.009, z + 0.01 * k],
        [y + 0.063, width * 0.8, z + 0.016 * k, width, z],
      ],
      s,
    );
    b.line(
      dark,
      0.004,
      [0, y, z + 0.025 * k],
      [s * 0.052, y + 0.003, z + 0.022 * k],
      [s * width * 0.73, y + 0.019, z + 0.019 * k],
    );
    b.panel(
      colour,
      [
        [y - 0.182, 0.064, z - 0.029 * k, 0.067, z - 0.029 * k],
        [y - 0.151, 0.061, z - 0.021 * k, 0.119, z - 0.043 * k],
        [y - 0.079, 0.024, z - 0.008 * k, 0.085, z - 0.022 * k],
        [y, 0.004, z, 0.035, z],
      ],
      s,
    );
  }
  b.oval(dark, 0, y, z - 0.017 * k, 0.049, 0.036, 0.042);
  b.oval(brass, 0, y, z + 0.029 * k, 0.034, 0.043, 0.017);
  b.oval("#bb2d56", 0, y, z + 0.04 * k, 0.024, 0.032, 0.012);
  b.oval(ivory, -0.007, y + 0.012, z + 0.052 * k, 0.007, 0.009, 0.003, 0, 8);
}

function magic(b: Sculpt, a: Appearance, w: number) {
  const c = a.fabric,
    trim = a.accent,
    skirt = isSkirt(a);
  const hw = skirt ? 0.228 : 0.212,
    hd = skirt ? 0.179 : 0.162;
  const { point, patch } = cut(b, c, [
    [0.937, hw, hd],
    [1.012, skirt ? 0.184 : 0.171, skirt ? 0.148 : 0.137],
    [1.065, 0.159, 0.129],
    [1.126, 0.166, 0.144],
    [1.23, w * 0.4 + 0.104, 0.166],
    [1.339, w, 0.131],
    [1.398, w * 0.75, 0.092],
    [1.421, 0.081, 0.069],
  ]);
  b.loft(
    ivory,
    [
      [1.363, 0.104, 0.108],
      [1.403, 0.092, 0.083],
      [1.449, 0.074, 0.073],
    ],
    24,
  );
  b.loft(
    trim,
    [
      [1.413, 0.096, 0.091],
      [1.435, 0.087, 0.087],
    ],
    24,
  );
  b.loft(
    trim,
    [
      [0.943, hw + 0.006, hd + 0.011],
      [1.004, skirt ? 0.197 : 0.187, skirt ? 0.16 : 0.151],
    ],
    28,
  );
  for (const s of sides) {
    const p = (y: number, t: number, d = 0.012) => point(y, s * t, d);
    patch(
      ivory,
      [
        [1.192, 0, 0],
        [1.23, 0, s * 0.34],
        [1.339, 0, s * 0.82],
        [1.398, 0, s * 1.05],
        [1.421, 0, s * 1.45],
      ],
      0.01,
    );
    patch(
      tint(c, 1.67),
      [
        [1.217, 0, 0],
        [1.23, 0, s * 0.14],
        [1.339, 0, s * 0.643],
        [1.398, 0, s * 0.83],
      ],
      0.015,
    );
    b.line(brass, 0.005, p(1.191, 0), p(1.23, 0.34), p(1.339, 0.82), p(1.398, 1.05));
    patch(
      ivory,
      [
        [1.19, s * 3.14, s * 3.14],
        [1.257, s * 3.14, s * 2.28],
        [1.339, s * 3.14, s * 2.14],
        [1.398, s * 3.14, s * 2.06],
        [1.421, s * 3.14, s * 1.69],
      ],
      0.009,
    );
    b.line(
      trim,
      0.006,
      p(1.213, 3.14, 0.016),
      p(1.24, 2.805, 0.016),
      p(1.274, 2.38, 0.019),
      p(1.339, 2.26, 0.016),
      p(1.408, 2.18, 0.015),
    );
    b.line(brass, 0.004, p(0.999, 0.5, 0.019), p(1.065, 0.429), p(1.126, 0.51), p(1.23, 0.819), p(1.339, 1.08));
    b.line(brass, 0.006, p(0.944, 0, 0.017), p(0.957, 0.351, 0.021), p(0.984, 0.745, 0.021), p(1.0, 1.04, 0.025));
    for (let i = 0; i < 3; i++) button(b, p(1.03 + i * 0.049, 0.153), 0.008);
  }
  ribbon(b, trim, 1.232, 0.185, 0.128);
  ribbon(b, trim, 1.009, skirt ? -0.172 : -0.163, 0.168);
}

export function jacket(b: Sculpt, a: Appearance, w: number) {
  switch (a.jacket) {
    case "Wardrobe":
      return knit(b, a, w);
    case "TShirt":
      return tshirt(b, a, w);
    case "Hoodie":
      return hoodie(b, a, w);
    case "Trench":
      return trench(b, a, w);
    case "Magic":
      return magic(b, a, w);
    case "Bomber":
      return bomber(b, a, w);
    case "Cyber": {
      const skirt = isSkirt(a);
      const { point, patch } = cut(b, a.fabric, [
        [0.936, skirt ? 0.214 : 0.199, skirt ? 0.169 : 0.149],
        [0.993, skirt ? 0.201 : 0.19, skirt ? 0.156 : 0.145],
        [1.052, 0.165, 0.123],
        [1.112, 0.168, 0.135],
        [1.218, w * 0.5 + 0.079, 0.163],
        [1.342, w, 0.128],
        [1.396, w * 0.78, 0.091],
        [1.423, 0.079, 0.074],
      ]);
      for (const s of sides) {
        const p = (y: number, t: number, d = 0.01) => point(y, s * t, d);
        patch(ink, [
          [0.99, s * 1.12, s * 2.06],
          [1.052, s * 0.88, s * 2.27],
          [1.112, s * 0.748, s * 2.418],
          [1.218, s * 1.16, s * 1.966],
        ]);
        patch(
          tint(a.fabric, 1.93),
          [
            [1.124, s * 3.14, s * 3.14],
            [1.218, s * 3.14, s * 2.14],
            [1.342, s * 3.14, s * 1.93],
            [1.396, s * 3.14, s * 2.17],
          ],
          0.006,
        );
        for (let i = 0; i < 3; i++) {
          const y = 1.202 + 0.026 * i;
          b.line(ink, 0.007, p(y, Math.PI, 0.016), p(y + 0.015, 2.86, 0.02), p(y + 0.04, 2.51, 0.019));
        }
        b.line(a.accent, 0.003, p(0.983, 2.184), p(1.052, 2.37), p(1.108, 2.511), p(1.15, 2.83));
      }
    }
  }
}

export function sleeve(b: Sculpt, a: Appearance, s: number) {
  const c = a.fabric,
    trim = a.accent,
    dark = tint(c, 0.48);
  function band(col: Dye, lo: number, hi: number, r: number) {
    const z = (y: number) => 0.05 - (y + 0.476) * 0.34;
    b.loft(col, [
      [lo, r, r + 0.005, z(lo), s * 0.069],
      [hi, r + 0.003, r + 0.008, z(hi), s * 0.069],
    ]);
  }
  if (a.jacket === "TShirt") {
    const out = s * 0.069;
    b.loft(
      tint(c, 0.72),
      [
        [-0.202, 0.071, 0.077, -0.012, out * 0.72],
        [-0.172, 0.076, 0.082, -0.011, out * 0.69],
      ],
      18,
    );
    b.loft(
      trim,
      [
        [-0.189, 0.075, 0.081, -0.011, out * 0.71],
        [-0.181, 0.076, 0.082, -0.011, out * 0.7],
      ],
      18,
    );
    b.line(
      tint(c, 0.56),
      0.0024,
      [s * 0.032, 0.058, -0.035],
      [s * 0.062, 0.022, -0.005],
      [s * 0.079, -0.065, 0.0],
    );
    return;
  }
  if (a.jacket === "Hoodie") {
    const edge = tint(c, 0.6);
    b.loft(
      c,
      [
        [-0.415, 0.063, 0.065, 0.033, s * 0.069],
        [-0.382, 0.082, 0.086, 0.027, s * 0.07],
        [-0.335, 0.088, 0.091, 0.016, s * 0.072],
        [-0.275, 0.086, 0.09, -0.008, s * 0.064],
        [-0.125, 0.091, 0.096, 0, s * 0.039],
        [-0.035, 0.099, 0.106, 0, s * 0.024],
        [0.037, 0.086, 0.091, 0, s * 0.008],
        [0.068, 0.062, 0.067],
        [0.08, 0.028, 0.042],
      ],
      16,
    );
    band(edge, -0.476, -0.402, 0.061);
    band(dark, -0.41, -0.401, 0.064);
    for (let i = 0; i < 8; i++) {
      const ang = (i * Math.PI) / 4;
      b.line(
        dark,
        0.002,
        [s * 0.069 + 0.063 * Math.sin(ang), -0.472, 0.048 + 0.068 * Math.cos(ang)],
        [s * 0.069 + 0.066 * Math.sin(ang), -0.405, 0.026 + 0.071 * Math.cos(ang)],
      );
    }
    return;
  }
  if (a.jacket === "Bomber" || a.jacket === "Wardrobe") {
    const varsity = a.jacket === "Bomber";
    const cloth = varsity ? ivory : c;
    b.loft(
      cloth,
      [
        [-0.42, 0.062, 0.063, 0.034, s * 0.069],
        [-0.393, 0.08, 0.084, 0.029, s * 0.07],
        [-0.353, 0.085, 0.087, 0.019, s * 0.072],
        [-0.316, 0.076, 0.082, 0.003, s * 0.07],
        [-0.284, 0.086, 0.089, -0.008, s * 0.064],
        [-0.233, 0.079, 0.084, -0.012, s * 0.058],
        [-0.114, 0.088, 0.093, 0, s * 0.038],
        [-0.037, 0.096, 0.104, 0, s * 0.024],
        [0.037, 0.084, 0.089, 0, s * 0.008],
        [0.068, 0.061, 0.066],
        [0.08, 0.028, 0.042],
      ],
      16,
    );
    band(dark, -0.477, -0.402, 0.061);
    band(trim, -0.453, -0.441, 0.065);
    band(ivory, -0.432, -0.424, 0.067);
    for (const [y, dye] of [
      [-0.181, trim],
      [-0.154, varsity ? c : ivory],
    ] as const) {
      b.loft(
        dye,
        [
          [y, 0.091, 0.095, -0.005, 0.046 * s],
          [y + (varsity ? 0.023 : 0.012), 0.091, 0.096, -0.004, 0.045 * s],
        ],
        16,
      );
    }
    if (varsity) {
      b.oval(c, s * 0.11, -0.042, 0.018, 0.018, 0.058, 0.057);
      b.line(trim, 0.009, [s * 0.13, -0.008, 0.001], [s * 0.131, -0.068, 0.001], [s * 0.131, -0.068, 0.037]);
    }
  } else if (a.jacket === "Trench") {
    band(c, -0.477, -0.342, 0.071);
    band(dark, -0.426, -0.386, 0.079);
    button(b, [s * 0.097, -0.406, 0.11], 0.014);
    b.loft(
      dark,
      [
        [-0.018, 0.044, 0.096, 0, 0.01 * s],
        [0.061, 0.038, 0.083],
        [0.081, 0.029, 0.045],
      ],
      12,
    );
    button(b, [s * 0.007, 0.023, 0.095], 0.011);
  } else if (a.jacket === "Magic") {
    b.loft(
      ivory,
      [
        [-0.139, 0.072, 0.086, 0, s * 0.039],
        [-0.092, 0.095, 0.103, 0, s * 0.033],
        [-0.035, 0.101, 0.113, 0, s * 0.026],
        [0.025, 0.094, 0.103, 0, s * 0.017],
        [0.069, 0.069, 0.079],
        [0.087, 0.034, 0.04],
      ],
      32,
      8,
    );
    b.loft(trim, [
      [-0.154, 0.081, 0.089, 0, s * 0.042],
      [-0.126, 0.087, 0.099, 0, s * 0.038],
    ]);
    band(ivory, -0.479, -0.307, 0.075);
    band(trim, -0.465, -0.439, 0.074);
    band(brass, -0.345, -0.331, 0.076);
    button(b, [s * 0.077, -0.392, 0.099], 0.016, trim);
  } else if (a.jacket === "Cyber") {
    band(ink, -0.473, -0.313, 0.072);
    band(trim, -0.463, -0.45, 0.076);
    band(slate, -0.341, -0.318, 0.076);
    b.panel(
      slate,
      [
        [-0.442, 0.028, 0.098, 0.098, 0.105],
        [-0.387, 0.014, 0.077, 0.113, 0.089],
        [-0.32, 0.036, 0.077, 0.107, 0.071],
      ],
      s,
    );
    for (let i = 0; i < 3; i++) {
      const y = -0.418 + i * 0.025,
        z = 0.112 - i * 0.007;
      b.line(i === 0 ? trim : ink, 0.005, [s * 0.047, y, z], [s * 0.095, y + 0.012, z - 0.006]);
    }
    b.oval(ink, s * 0.105, -0.245, -0.049, 0.036, 0.065, 0.056);
    b.line(trim, 0.004, [s * 0.133, -0.218, -0.074], [s * 0.144, -0.247, -0.047], [s * 0.137, -0.272, -0.031]);
  }
}
