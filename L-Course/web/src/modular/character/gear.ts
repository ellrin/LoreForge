import * as T from "three";
import type { Appearance } from "./types";
import { Sculpt, tint } from "./sculpt";

const gold = "#ffcb75",
  ink = "#202035",
  ivory = "#fff1d9",
  steel = "#a6b6d0";

export function headwear(b: Sculpt, a: Appearance, skull: T.Group) {
  const c = a.accent,
    h = a.fabric;
  if (a.hat === "Beret") {
    b.loft(
      tint(h, 0.68),
      [
        [1.682, 0.194, 0.224, -0.01],
        [1.716, 0.204, 0.234, -0.008],
      ],
      36,
    );
    b.smooth(
      h,
      [
        [1.706, 0.202, 0.232, -0.008],
        [1.742, 0.222, 0.248, -0.004, 0.008],
        [1.798, 0.252, 0.264, 0.002, 0.014],
        [1.854, 0.212, 0.228, 0.004, 0.012],
        [1.888, 0.128, 0.142, 0.002, 0.008],
        [1.9, 0.024, 0.026, 0, 0.006],
      ],
      36,
    );
    b.line(tint(h, 0.62), 0.008, [0.006, 1.894, 0], [0.011, 1.922, -0.006]);
    b.oval(c, 0.138, 1.762, 0.198, 0.028, 0.028, 0.009, 0, 14);
    b.oval(gold, 0.138, 1.762, 0.205, 0.014, 0.014, 0.005, 0, 10);
  } else if (a.hat === "Beanie") {
    const cuff = tint(h, 0.8);
    b.loft(
      cuff,
      [
        [1.682, 0.196, 0.222, -0.01],
        [1.724, 0.212, 0.238, -0.01],
        [1.768, 0.208, 0.234, -0.012],
      ],
      36,
    );
    b.loft(
      c,
      [
        [1.724, 0.214, 0.24, -0.01],
        [1.734, 0.214, 0.24, -0.01],
      ],
      36,
    );
    for (let i = 0; i < 20; i++) {
      const ang = (i * Math.PI) / 10;
      b.line(
        tint(h, 0.62),
        0.0028,
        [0.198 * Math.sin(ang), 1.686, -0.01 + 0.224 * Math.cos(ang)],
        [0.214 * Math.sin(ang), 1.724, -0.01 + 0.24 * Math.cos(ang)],
        [0.21 * Math.sin(ang), 1.764, -0.012 + 0.236 * Math.cos(ang)],
      );
    }
    b.smooth(
      h,
      [
        [1.758, 0.198, 0.224, -0.01],
        [1.815, 0.19, 0.224, -0.002],
        [1.868, 0.15, 0.194, 0.002],
        [1.898, 0.076, 0.098, 0],
        [1.912, 0.02, 0.026, -0.004],
      ],
      36,
    );
    b.oval(ivory, -0.085, 1.718, 0.216, 0.024, 0.016, 0.008, 0, 10);
    b.oval(ink, -0.085, 1.718, 0.221, 0.016, 0.008, 0.004, 0, 8);
    b.oval(c, 0, 1.934, -0.014, 0.056, 0.054, 0.056, 0, 18);
    for (let i = 0; i < 6; i++) {
      const ang = (i * Math.PI) / 3;
      b.oval(
        i % 2 ? c : tint(c, 1.18),
        0.032 * Math.sin(ang),
        1.938 + 0.014 * Math.cos(i * 2),
        -0.014 + 0.032 * Math.cos(ang),
        0.031,
        0.029,
        0.031,
        0,
        10,
      );
    }
  } else if (a.hat === "Witch") {
    b.loft(
      h,
      [
        [1.702, 0.208, 0.228, -0.012],
        [1.724, 0.394, 0.394, -0.01],
        [1.739, 0.402, 0.402, -0.01],
        [1.755, 0.388, 0.388, -0.01],
        [1.782, 0.208, 0.224, -0.012],
        [1.845, 0.182, 0.204, -0.01],
        [1.875, 0.168, 0.19, -0.012],
        [1.92, 0.136, 0.15, -0.024],
        [1.995, 0.084, 0.092, -0.055],
        [2.065, 0.044, 0.048, -0.125],
        [2.095, 0.01, 0.01, -0.205, 0.018],
      ],
      40,
    );
    b.line(
      c,
      0.008,
      ...Array.from({ length: 41 }, (_, i): [number, number, number] => {
        const ang = (i * Math.PI * 2) / 40;
        return [0.402 * Math.sin(ang), 1.739, -0.01 + 0.402 * Math.cos(ang)];
      }),
    );
    b.loft(
      c,
      [
        [1.78, 0.212, 0.228, -0.012],
        [1.832, 0.188, 0.204, -0.015],
      ],
      36,
    );
    const ang = 0.42;
    const bx = 0.202 * Math.sin(ang),
      bz = -0.013 + 0.218 * Math.cos(ang);
    const tx = Math.cos(ang),
      tz = -Math.sin(ang);
    const nx = Math.sin(ang),
      nz = Math.cos(ang);
    const bw = 0.032,
      bh = 0.026;
    const corner = (sx: number, sy: number): [number, number, number] => [
      bx + sx * bw * tx + nx * 0.007,
      1.806 + sy * bh,
      bz + sx * bw * tz + nz * 0.007,
    ];
    b.line(gold, 0.006, corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1), corner(-1, -1));
    b.line(gold, 0.004, [bx + nx * 0.008, 1.806, bz + nz * 0.008], corner(1, 0));
  } else if (a.hat === "FlatCap") {
    const trim = tint(h, 0.7);
    b.loft(
      trim,
      [
        [1.68, 0.2, 0.23, -0.012],
        [1.706, 0.208, 0.24, -0.009],
      ],
      36,
    );
    b.smooth(
      h,
      [
        [1.688, 0.2, 0.232, -0.012],
        [1.735, 0.218, 0.252, -0.004],
        [1.795, 0.228, 0.264, 0.008],
        [1.852, 0.206, 0.24, 0.01],
        [1.886, 0.14, 0.168, 0.006],
        [1.902, 0.026, 0.032, 0.002],
      ],
      36,
    );
    const visorTop: [number, number, number][] = [];
    for (let i = 0; i <= 12; i++) {
      const t = -1 + (2 * i) / 12;
      visorTop.push([0.174 * t, 1.682, 0.308 - 0.118 * t * t]);
    }
    for (let i = 0; i < 12; i++) {
      const t0 = -1 + (2 * i) / 12,
        t1 = -1 + (2 * (i + 1)) / 12;
      const x0 = 0.174 * t0,
        x1 = 0.174 * t1;
      const f0 = 0.308 - 0.118 * t0 * t0,
        f1 = 0.308 - 0.118 * t1 * t1;
      const m0 = 0.278 - 0.106 * t0 * t0,
        m1 = 0.278 - 0.106 * t1 * t1;
      const b0 = 0.228 - 0.106 * t0 * t0,
        b1 = 0.228 - 0.106 * t1 * t1;
      b.panel(
        h,
        [
          [1.682, x0, f0, x1, f1],
          [1.695, x0, m0, x1, m1],
          [1.707, x0, b0, x1, b1],
        ],
        1,
      );
      b.panel(
        trim,
        [
          [1.676, x0, f0 - 0.002, x1, f1 - 0.002],
          [1.689, x0, m0 - 0.002, x1, m1 - 0.002],
          [1.701, x0, b0 - 0.002, x1, b1 - 0.002],
        ],
        1,
      );
    }
    b.line(trim, 0.0065, ...visorTop);
    for (let i = 0; i < 6; i++) {
      const ang = (i * Math.PI) / 3;
      b.line(
        trim,
        0.0028,
        [0.02 * Math.sin(ang), 1.903, 0.002 + 0.024 * Math.cos(ang)],
        [0.145 * Math.sin(ang), 1.886, 0.006 + 0.172 * Math.cos(ang)],
        [0.228 * Math.sin(ang), 1.795, 0.008 + 0.264 * Math.cos(ang)],
      );
    }
    b.oval(c, 0, 1.905, 0.002, 0.02, 0.012, 0.02, 0, 12);
  }
  const eyeY = 1.601;
  if (a.glasses === "Tinted") {
    const lenses = new Sculpt();
    for (const s of [-1, 1]) {
      const x = s * 0.061;
      const rim: [number, number, number][] = [];
      for (let i = 0; i <= 32; i++) {
        const t = (Math.PI * i) / 16;
        rim.push([x + 0.041 * Math.cos(t), eyeY + 0.036 * Math.sin(t), 0.164]);
      }
      b.line(ink, 0.004, ...rim);
      lenses.oval(a.lens ?? "#b02238", x, eyeY, 0.164, 0.041, 0.036, 0.008, 0, 24);
      b.line("#ffd8b9", 0.0013, [x - 0.029, eyeY + 0.007, 0.171], [x - 0.021, eyeY + 0.019, 0.171]);
      b.oval(gold, s * 0.104, eyeY, 0.165, 0.006, 0.004, 0.004);
      b.line(ink, 0.005, [s * 0.104, eyeY, 0.162], [s * 0.146, 1.61, 0.002]);
    }
    const glass = lenses.attach(skull);
    if (glass) {
      glass.transparent = true;
      glass.opacity = 0.64;
      glass.depthWrite = false;
      if (glass instanceof T.MeshStandardMaterial) glass.roughness = 0.25;
    }
    b.line(ink, 0.005, [-0.019, eyeY, 0.164], [0, eyeY + 0.008, 0.17], [0.019, eyeY, 0.164]);
  } else if (a.glasses === "Round" || a.glasses === "Square" || a.glasses === "Cat-eye") {
    const square = a.glasses === "Square";
    const cat = a.glasses === "Cat-eye";
    const curve = (v: number) => (square ? Math.sign(v) * Math.abs(v) ** 0.47 : v);
    for (const s of [-1, 1]) {
      const arc: [number, number, number][] = [];
      for (let i = 0; i <= 32; i++) {
        const t = (i * Math.PI) / 16;
        const u = curve(Math.cos(t)),
          v = curve(Math.sin(t));
        const wing = cat ? Math.max(0, u) ** 3 : 0;
        const x = 0.063 + 0.054 * u + 0.009 * wing;
        const y = eyeY + (square ? 0.036 : cat ? 0.041 : 0.054) * v + 0.031 * wing;
        arc.push([x * s, y, 0.181 - 0.28 * x]);
      }
      b.line(ink, square ? 0.0045 : 0.004, ...arc);
      if (cat)
        b.line(
          c,
          0.0026,
          ...arc.slice(0, 10).map(([x, y, z]): [number, number, number] => [x, y + 0.003, z + 0.003]),
        );
      b.line(gold, 0.004, arc[0], [s * 0.149, 1.618, 0.004]);
      if (cat || square) b.oval(gold, arc[0][0], arc[0][1], arc[0][2] + 0.003, 0.005, 0.004, 0.003);
    }
    b.line(ink, 0.004, [-0.014, eyeY + 0.008, 0.178], [0.014, eyeY + 0.008, 0.178]);
  } else if (a.glasses === "Visor") {
    b.loft(
      ink,
      [
        [1.56, 0.149, 0.157, 0.015],
        [1.59, 0.173, 0.169, 0.022],
        [1.638, 0.171, 0.176, 0.021],
      ],
      36,
    );
    b.loft(
      c,
      [
        [1.59, 0.176, 0.173, 0.023],
        [1.598, 0.177, 0.174, 0.023],
      ],
      36,
    );
    b.loft(
      steel,
      [
        [1.634, 0.172, 0.178, 0.021],
        [1.641, 0.17, 0.175, 0.021],
      ],
      36,
    );
  }
}

export function handheld(b: Sculpt, a: Appearance, x: number) {
  const c = a.accent;
  if (a.hand === "Coffee") {
    const cz = 0.114;
    b.loft(
      "#e8dac2",
      [
        [0.742, 0.034, 0.034, cz, x],
        [0.75, 0.035, 0.035, cz, x],
      ],
      24,
    );
    b.loft(
      "#fff4e4",
      [
        [0.748, 0.034, 0.034, cz, x],
        [0.908, 0.049, 0.049, cz, x],
      ],
      24,
    );
    b.loft(
      "#94643f",
      [
        [0.788, 0.04, 0.04, cz, x],
        [0.864, 0.0475, 0.0475, cz, x],
      ],
      28,
    );
    b.loft(
      "#b58156",
      [
        [0.793, 0.041, 0.041, cz, x],
        [0.859, 0.048, 0.048, cz, x],
      ],
      28,
    );
    for (let i = 0; i < 16; i++) {
      const ang = (i * Math.PI) / 8;
      b.line(
        "#996944",
        0.0018,
        [x + 0.0415 * Math.sin(ang), 0.794, cz + 0.0415 * Math.cos(ang)],
        [x + 0.0483 * Math.sin(ang), 0.858, cz + 0.0483 * Math.cos(ang)],
      );
    }
    b.oval(c, x, 0.826, cz + 0.045, 0.015, 0.015, 0.005, 0, 12);
    b.oval("#fff4e4", x, 0.826, cz + 0.049, 0.007, 0.009, 0.003, 0, 10);
    b.loft(
      "#e8d7be",
      [
        [0.905, 0.051, 0.051, cz, x],
        [0.912, 0.051, 0.051, cz, x],
      ],
      24,
    );
    b.loft(
      "#292538",
      [
        [0.907, 0.0545, 0.0545, cz, x],
        [0.918, 0.0535, 0.0535, cz, x],
        [0.92, 0.0485, 0.0485, cz, x],
        [0.931, 0.046, 0.046, cz, x],
        [0.934, 0.041, 0.041, cz, x],
      ],
      28,
    );
    b.loft(
      "#3f3952",
      [
        [0.931, 0.0455, 0.0455, cz, x],
        [0.936, 0.0435, 0.0435, cz, x],
      ],
      28,
    );
    b.oval("#171522", x, 0.935, cz + 0.029, 0.01, 0.004, 0.006, 0, 10);
    b.line(c, 0.0035, [x, 0.933, cz + 0.029], [x + 0.006, 0.958, cz + 0.032]);
    b.oval(c, x + 0.007, 0.96, cz + 0.032, 0.008, 0.006, 0.004, 0, 8);
  } else if (a.hand === "Suitcase") {
    const cz = 0.08;
    for (const s of [-1, 1]) {
      for (const k of [-1, 1]) {
        const wx = x + k * 0.078,
          wz = s * 0.125 + cz;
        b.loft(
          "#3a384f",
          [
            [0.034, 0.018, 0.02, wz, wx],
            [0.068, 0.022, 0.024, wz, wx],
          ],
          10,
        );
        b.oval(ink, wx, 0.028, wz, 0.015, 0.028, 0.028, 0, 14);
        b.oval(steel, wx + k * 0.012, 0.028, wz, 0.006, 0.014, 0.014, 0, 10);
      }
      b.line(steel, 0.01, [x, 0.515, s * 0.092 + cz], [x, 0.675, s * 0.092 + cz]);
      b.line(ink, 0.0085, [x, 0.665, s * 0.092 + cz], [x, 0.808, s * 0.092 + cz]);
      b.oval(steel, x, 0.672, s * 0.092 + cz, 0.013, 0.01, 0.013, 0, 10);
    }
    b.line(ink, 0.014, [x, 0.81, -0.092 + cz], [x, 0.816, cz], [x, 0.81, 0.092 + cz]);
    b.oval(steel, x, 0.822, cz, 0.008, 0.005, 0.022, 0, 8);
    b.loft(
      a.fabric,
      [
        [0.056, 0.096, 0.148, cz, x],
        [0.082, 0.115, 0.172, cz, x],
        [0.502, 0.115, 0.172, cz, x],
        [0.526, 0.096, 0.148, cz, x],
      ],
      28,
      0,
      0.3,
    );
    b.loft(
      steel,
      [
        [0.06, 0.012, 0.152, cz, x],
        [0.082, 0.014, 0.176, cz, x],
        [0.502, 0.014, 0.176, cz, x],
        [0.526, 0.012, 0.152, cz, x],
      ],
      16,
      0,
      0.4,
    );
    b.loft(
      c,
      [
        [0.376, 0.117, 0.174, cz, x],
        [0.41, 0.117, 0.174, cz, x],
      ],
      28,
      0,
      0.3,
    );
    b.oval(gold, x + 0.118, 0.393, cz, 0.006, 0.022, 0.024, 0, 8);
    b.oval(steel, x, 0.529, cz + 0.048, 0.026, 0.008, 0.018, 0, 8);
    for (const s of [-1, 1]) {
      for (const h of [0.092, 0.49]) {
        b.oval(ink, x + 0.095, h, cz + s * 0.145, 0.028, 0.032, 0.032, 0, 10);
      }
      b.line(tint(a.fabric, 0.65), 0.008, [x, 0.524, cz - 0.055], [x, 0.548, cz], [x, 0.524, cz + 0.055]);
    }
    for (const side of [-1, 1]) {
      for (let j = -2; j <= 2; j++) {
        const z = j * 0.048 + cz;
        b.line(tint(a.fabric, 1.4), 0.006, [x + side * 0.115, 0.112, z], [x + side * 0.115, 0.352, z]);
        b.line(tint(a.fabric, 0.72), 0.0028, [x + side * 0.114, 0.112, z + 0.01], [x + side * 0.114, 0.352, z + 0.01]);
      }
    }
    b.line("#7b412a", 0.003, [x + 0.038, 0.52, cz + 0.09], [x + 0.072, 0.48, cz + 0.112]);
    b.oval("#924c33", x + 0.078, 0.456, cz + 0.116, 0.008, 0.024, 0.015, 0, 8);
    b.oval(ivory, x + 0.083, 0.456, cz + 0.116, 0.004, 0.014, 0.01, 0, 8);
    b.oval(ivory, x + 0.117, 0.28, cz + 0.07, 0.004, 0.024, 0.024, 0, 12);
    b.oval(c, x + 0.119, 0.28, cz + 0.07, 0.003, 0.014, 0.014, 0, 12);
  } else if (a.hand === "Umbrella") {
    const lift = (a.headSize - 100) * 0.0042 + (a.hat === "Witch" ? 0.42 : a.hat === "Beanie" ? 0.09 : 0);
    const grip = x + 0.051,
      centre = Math.max(grip, (0.22 * a.headSize) / a.build);
    const gripY = 0.948,
      gripZ = 0.335,
      apexY = 2.195 + lift,
      apexZ = 0.203;
    const shaftAt = (y: number): [number, number, number] => {
      const t = Math.max(0, Math.min(1, (y - 1.04) / (apexY - 1.04)));
      return [grip + (centre - grip) * t, y, gripZ + (apexZ - gripZ) * t];
    };
    const jPts: [number, number, number][] = [];
    for (let i = 0; i <= 14; i++) {
      const ang = Math.PI * (i / 14);
      jPts.push([grip - 0.044 + 0.044 * Math.cos(ang), gripY - 0.105 - 0.044 * Math.sin(ang), gripZ]);
    }
    b.line(
      "#7d4527",
      0.016,
      [grip, 1.048, gripZ],
      [grip, gripY - 0.105, gripZ],
      ...jPts.slice(1),
      [grip - 0.088, gripY - 0.075, gripZ],
    );
    b.oval("#562c18", grip - 0.088, gripY - 0.072, gripZ, 0.018, 0.018, 0.018, 0, 12);
    b.loft(
      "#562c18",
      [
        [gripY - 0.04, 0.0175, 0.0175, gripZ, grip],
        [gripY - 0.025, 0.0175, 0.0175, gripZ, grip],
      ],
      12,
    );
    b.loft(
      gold,
      [
        [1.032, 0.02, 0.02, gripZ, grip],
        [1.055, 0.021, 0.021, gripZ, grip],
        [1.076, 0.016, 0.016, gripZ, grip],
      ],
      14,
    );
    b.oval(ink, grip + 0.018, 1.062, gripZ, 0.005, 0.007, 0.006, 0, 8);
    b.line("#cfb176", 0.0115, shaftAt(1.068), shaftAt(1.62), shaftAt(apexY));
    const runY = 1.885 + lift;
    const [rx, ry, rz] = shaftAt(runY);
    b.loft(
      ink,
      [
        [ry - 0.028, 0.021, 0.021, rz, rx],
        [ry + 0.024, 0.02, 0.02, rz, rx],
      ],
      14,
    );
    b.loft(
      gold,
      [
        [ry + 0.014, 0.028, 0.028, rz, rx],
        [ry + 0.026, 0.028, 0.028, rz, rx],
      ],
      14,
    );
    const domeSteps = 6,
      hSteps = 4,
      sJoin = 0.9,
      yTip = apexY - 0.278;
    const domePt = (angle: number, s: number, u: number): [number, number, number] => {
      const theta = s * Math.PI * 0.48;
      const tension = 1 - 0.032 * Math.sin(u * Math.PI) * s ** 1.4;
      const r = 0.695 * Math.sin(theta) * tension;
      const y = apexY - 0.285 * (1 - Math.cos(theta));
      return [centre + r * Math.sin(angle), y, apexZ + r * Math.cos(angle)];
    };
    const yJoin = domePt(0, sJoin, 0)[1];
    const scallopPt = (t0: number, t1: number, u: number, f: number): [number, number, number] => {
      const s = 1 - f * (1 - sJoin);
      const theta = s * Math.PI * 0.48;
      const tension = 1 - 0.032 * Math.sin(u * Math.PI) * s ** 1.4;
      const r = 0.695 * Math.sin(theta) * tension;
      const ang = t0 + (t1 - t0) * u;
      return [centre + r * Math.sin(ang), yTip + (yJoin - yTip) * f, apexZ + r * Math.cos(ang)];
    };
    const rimBorder: [number, number, number][] = [];
    for (let i = 0; i < 10; i++) {
      const t0 = (i * Math.PI) / 5,
        t1 = t0 + Math.PI / 5;
      const panelCol = i % 2 ? a.fabric : tint(a.fabric, 1.3);
      for (let h = 0; h < hSteps; h++) {
        const u0 = h / hSteps,
          u1 = (h + 1) / hSteps;
        const a0 = t0 + (t1 - t0) * u0,
          a1 = t0 + (t1 - t0) * u1;
        const rows: [number, number, number, number, number][] = [];
        for (let v = domeSteps; v >= 0; v--) {
          const s = (v / domeSteps) * sJoin;
          const [x0, y0, z0] = domePt(a0, s, u0);
          const [x1, , z1] = domePt(a1, s, u1);
          rows.push([y0, x0, z0, x1, z1]);
        }
        b.panel(panelCol, rows, 1);
      }
      const fVals = [0, 0.25, 0.5, 0.72, 0.88, 0.96, 1];
      const leftWing: [number, number, number, number, number][] = [];
      const rightWing: [number, number, number, number, number][] = [];
      for (const f of fVals) {
        const uCut = 0.5 * (1 - Math.sqrt(Math.max(0, 1 - f * f)));
        const [lx0, ly, lz0] = scallopPt(t0, t1, 0, f);
        const [lx1, , lz1] = scallopPt(t0, t1, uCut, f);
        leftWing.push([ly, lx0, lz0, lx1, lz1]);
        const [rx0, , rz0] = scallopPt(t0, t1, 1 - uCut, f);
        const [rx1, , rz1] = scallopPt(t0, t1, 1, f);
        rightWing.push([ly, rx0, rz0, rx1, rz1]);
      }
      b.panel(panelCol, leftWing, 1);
      b.panel(panelCol, rightWing, 1);
      for (let k = 0; k <= 8; k++) {
        const u = k / 8;
        const f = Math.sqrt(Math.max(0, 1 - (1 - 2 * u) ** 2));
        rimBorder.push(scallopPt(t0, t1, u, f));
      }
      const ribPts: [number, number, number][] = [];
      for (let v = 0; v <= domeSteps; v++) ribPts.push(domePt(t0, (v / domeSteps) * sJoin, 0));
      ribPts.push(scallopPt(t0, t1, 0, 0));
      b.line(ink, 0.0042, ...ribPts);
      const tip = scallopPt(t0, t1, 0, 0);
      b.oval(gold, tip[0], tip[1] - 0.005, tip[2], 0.011, 0.013, 0.011, 0, 8);
      b.line(steel, 0.0048, [rx, ry + 0.02, rz], domePt(t0, 0.6, 0));
    }
    b.line(c, 0.0062, ...rimBorder);
    b.loft(
      gold,
      [
        [apexY - 0.008, 0.056, 0.056, apexZ, centre],
        [apexY + 0.012, 0.032, 0.032, apexZ, centre],
        [apexY + 0.038, 0.017, 0.017, apexZ, centre],
      ],
      16,
    );
    b.loft(
      "#562c18",
      [
        [apexY + 0.034, 0.016, 0.016, apexZ, centre],
        [apexY + 0.095, 0.01, 0.01, apexZ, centre],
        [apexY + 0.118, 0.003, 0.003, apexZ, centre],
      ],
      12,
    );
    b.oval(gold, centre, apexY + 0.118, apexZ, 0.009, 0.01, 0.009, 0, 8);
  }
}

function surfaceZ(x: number, halfW: number, halfD: number) {
  const ratio = Math.min(0.94, Math.abs(x) / Math.max(0.1, halfW));
  return halfD * Math.sqrt(Math.max(0.08, 1 - ratio * ratio));
}

export function pack(b: Sculpt, a: Appearance) {
  if (a.bag === "None") return;
  const small = a.bag === "Satchel";
  const base = small ? "#914b32" : a.bottom;
  const trim = small ? "#552a1c" : "#8d4930";
  const stitch = small ? "#e7c99d" : tint(base, 1.42);
  const topY = small ? 1.235 : 1.335;
  const cz = small ? -0.194 : -0.205;
  const bodyW = small ? 0.158 : 0.162;
  const bodyD = small ? 0.062 : 0.09;
  b.loft(
    base,
    [
      [0.946, bodyW * 0.86, bodyD * 0.72, cz],
      [0.985, bodyW, bodyD, cz],
      [topY - 0.036, bodyW * 0.96, bodyD * 0.96, cz],
      [topY, bodyW * 0.72, bodyD * 0.62, cz],
    ],
    24,
    0,
    0.46,
  );
  if (b.simple) return;

  b.loft(
    trim,
    [
      [0.944, bodyW * 0.88, bodyD * 0.76, cz],
      [0.982, bodyW * 1.01, bodyD * 1.01, cz],
    ],
    24,
    0,
    0.46,
  );
  b.line(
    trim,
    0.011,
    [-0.048, topY - 0.01, cz],
    [-0.036, topY + 0.036, cz],
    [0.036, topY + 0.036, cz],
    [0.048, topY - 0.01, cz],
  );

  const flapLow = small ? 1.085 : 1.2;
  const flapZ = cz - bodyD * 0.82;
  b.loft(
    tint(base, 1.18),
    [
      [flapLow, bodyW * 0.89, 0.028, flapZ - 0.008],
      [flapLow + 0.024, bodyW * 0.95, 0.034, flapZ - 0.006],
      [topY - 0.022, bodyW * 0.98, 0.036, cz - bodyD * 0.52],
      [topY + 0.003, bodyW * 0.74, 0.028, cz],
    ],
    20,
    0,
    0.44,
  );
  b.line(
    stitch,
    0.0028,
    [-bodyW * 0.8, flapLow + 0.016, flapZ - 0.038],
    [0, flapLow + 0.01, flapZ - 0.044],
    [bodyW * 0.8, flapLow + 0.016, flapZ - 0.038],
  );

  const pocketZ = cz - bodyD - 0.012;
  if (small) {
    b.loft(
      tint(base, 0.88),
      [
        [0.985, 0.122, 0.02, pocketZ + 0.014],
        [1.088, 0.126, 0.021, pocketZ + 0.014],
      ],
      16,
      0,
      0.42,
    );
  } else {
    b.loft(
      tint(base, 1.12),
      [
        [0.972, 0.128, 0.028, pocketZ + 0.004],
        [1.11, 0.126, 0.028, pocketZ + 0.004],
      ],
      18,
      0,
      0.4,
    );
    b.line(trim, 0.006, [-0.114, 1.086, pocketZ - 0.026], [0.114, 1.086, pocketZ - 0.026]);
    b.oval(gold, 0.045, 1.078, pocketZ - 0.03, 0.008, 0.014, 0.005, 0, 8);
    b.oval(trim, 0, topY - 0.068, flapZ - 0.039, 0.022, 0.022, 0.007, 0, 8);
    b.line(ivory, 0.0024, [-0.009, topY - 0.077, flapZ - 0.046], [-0.009, topY - 0.059, flapZ - 0.046]);
    b.line(ivory, 0.0024, [0.009, topY - 0.077, flapZ - 0.046], [0.009, topY - 0.059, flapZ - 0.046]);
    for (const s of [-1, 1]) {
      b.loft(
        tint(base, 0.88),
        [
          [0.97, 0.028, 0.058, cz, s * (bodyW + 0.002)],
          [1.125, 0.028, 0.058, cz, s * (bodyW + 0.002)],
        ],
        12,
        0,
        0.46,
      );
      b.line(trim, 0.0045, [s * (bodyW + 0.028), 1.124, cz - 0.048], [s * (bodyW + 0.028), 1.124, cz + 0.048]);
    }
  }

  for (const s of [-1, 1]) {
    const sx = s * 0.088;
    const strapZ = flapZ - 0.041;
    b.line(
      trim,
      0.011,
      [sx, topY - 0.022, cz - bodyD * 0.54],
      [sx, flapLow + 0.018, strapZ],
      [sx, 0.992, cz - bodyD - 0.012],
    );
    const by = flapLow + 0.006,
      bz = strapZ - 0.008;
    b.line(
      gold,
      0.0042,
      [sx - 0.016, by - 0.018, bz],
      [sx + 0.016, by - 0.018, bz],
      [sx + 0.016, by + 0.018, bz],
      [sx - 0.016, by + 0.018, bz],
      [sx - 0.016, by - 0.018, bz],
    );
    b.line(gold, 0.003, [sx, by - 0.016, bz], [sx, by + 0.004, bz - 0.002]);
    b.oval(gold, s * 0.048, topY - 0.012, cz - 0.02, 0.009, 0.009, 0.006, 0, 8);
  }

  const w = ((a.gender === "Man" ? 0.215 : a.gender === "Woman" ? 0.182 : 0.199) * a.shoulders) / 100;
  const bulky = a.jacket === "Bomber" || a.jacket === "Hoodie";
  const coat = a.jacket === "Trench" || a.jacket === "Overcoat";
  const slim = a.jacket === "TShirt";
  const chestW = slim ? w * 0.5 + 0.098 : bulky ? w * 0.48 + 0.132 : w * 0.48 + 0.11;
  const chestD = slim ? 0.162 : bulky ? 0.188 : coat ? 0.178 : 0.17;
  const upperW = Math.min(chestW, w * 0.94);
  const shoulderX = Math.min(0.15, Math.max(0.116, w * 0.72));
  const frontX = Math.min(0.158, Math.max(0.122, chestW * 0.74));
  const sideX = Math.min(0.194, chestW * 0.88);
  const chestZ = surfaceZ(frontX, chestW, chestD) + 0.009;
  const collarZ = surfaceZ(shoulderX, upperW, 0.128) + 0.008;
  const backZ = -(surfaceZ(shoulderX, upperW, 0.132) + 0.006);
  const ribZ = surfaceZ(sideX, chestW * 0.94, 0.152) + 0.006;
  for (const s of [-1, 1]) {
    b.line(
      base,
      small ? 0.017 : 0.022,
      [s * 0.118, topY - 0.032, cz + bodyD * 0.55],
      [s * shoulderX * 0.95, 1.374, backZ],
      [s * shoulderX, 1.404, 0.004],
      [s * shoulderX * 1.02, 1.356, collarZ],
      [s * frontX, 1.235, chestZ],
      [s * sideX * 0.94, 1.115, ribZ * 0.72],
      [s * sideX * 0.96, 1.032, -0.02],
      [s * 0.14, 0.985, cz + bodyD * 0.72],
    );
    b.oval(gold, s * frontX, 1.21, chestZ + 0.014, 0.016, 0.018, 0.008, 0, 8);
    b.oval(trim, s * frontX, 1.21, chestZ + 0.018, 0.009, 0.01, 0.005, 0, 8);
  }
}

export function mount(a: Appearance, body: T.Group) {
  const vehicle = new T.Group(),
    exhaust = new T.Group();
  body.add(vehicle, exhaust);
  if (a.ride === "None") return { vehicle, exhaust };
  const pole = new Sculpt(),
    light = new Sculpt();
  if (a.ride === "Broom") {
    pole.loft(
      "#6e3b23",
      [
        [-0.72, 0.044, 0.044],
        [-0.58, 0.032, 0.032],
        [-0.4, 0.03, 0.03],
        [0.136, 0.026, 0.026],
        [0.202, 0.027, 0.027, -0.033],
        [0.26, 0.027, 0.027, -0.091],
        [0.36, 0.026, 0.026, -0.118],
        [0.438, 0.025, 0.025, -0.116],
        [0.725, 0.02, 0.02, -0.098],
        [0.79, 0.028, 0.028, -0.098],
      ],
      20,
    );
    pole.loft(
      "#3f2334",
      [
        [0.262, 0.031, 0.031, -0.091],
        [0.358, 0.031, 0.031, -0.118],
        [0.394, 0.03, 0.03, -0.118],
      ],
      16,
    );
    for (let i = 0; i < 4; i++) {
      const y = 0.278 + i * 0.026;
      const z = y < 0.36 ? -0.091 - ((y - 0.26) / 0.1) * 0.027 : -0.118;
      pole.loft(
        gold,
        [
          [y, 0.0325, 0.0325, z],
          [y + 0.005, 0.0325, 0.0325, z],
        ],
        14,
      );
    }
    for (const [y, z, r] of [
      [-0.715, 0, 0.114],
      [-0.66, 0, 0.102],
      [-0.605, 0, 0.088],
      [0.244, -0.079, 0.035],
      [0.396, -0.118, 0.035],
      [0.59, -0.106, 0.031],
      [0.758, -0.098, 0.033],
      [0.79, -0.098, 0.038],
    ]) {
      pole.loft(
        gold,
        [
          [y, r, r, z],
          [y + 0.017, r, r, z],
        ],
        18,
      );
    }
    pole.loft(
      "#4a2819",
      [
        [-0.698, 0.108, 0.108],
        [-0.622, 0.092, 0.092],
      ],
      20,
    );
    pole.oval(a.accent, 0, 0.848, -0.098, 0.038, 0.068, 0.038, 0, 14);
    pole.oval(ivory, -0.012, 0.865, -0.074, 0.01, 0.018, 0.008, 0, 8);
    pole.loft(
      "#7a3e21",
      [
        [-1.06, 0.118, 0.12],
        [-0.9, 0.148, 0.144],
        [-0.64, 0.088, 0.09],
        [-0.56, 0.036, 0.036],
      ],
      32,
      10,
    );
    pole.loft(
      "#b5642e",
      [
        [-1.092, 0.136, 0.138],
        [-0.905, 0.165, 0.158],
        [-0.625, 0.092, 0.094],
        [-0.575, 0.044, 0.044],
      ],
      40,
      16,
    );
    const twigPalette = ["#d48136", "#ea9e44", "#f3c56b", "#9b5026"];
    for (let i = 0; i < 24; i++) {
      const t = (i * Math.PI * 2) / 24,
        x = Math.sin(t),
        z = Math.cos(t);
      const len = 1.06 + 0.09 * Math.abs(Math.sin(i * 3.7));
      pole.line(
        twigPalette[i % twigPalette.length],
        i % 3 === 0 ? 0.0085 : 0.0068,
        [x * 0.088, -0.63, z * 0.088],
        [x * 0.148, -0.84, z * 0.144],
        [x * 0.172, -0.97, z * 0.168],
        [x * (0.165 + 0.015 * Math.cos(i * 5)), -len, z * (0.165 + 0.015 * Math.sin(i * 5))],
      );
    }
    pole.line(a.accent, 0.007, [0.105, -0.67, 0.03], [0.145, -0.78, 0.04], [0.16, -0.91, 0.025]);
    pole.attach(vehicle);
    vehicle.position.y = 0.729;
    vehicle.rotation.x = Math.PI / 2 - 0.253;
    vehicle.add(exhaust);
    exhaust.position.y = -1.06;
    light.loft(
      "#ff542d",
      [
        [-0.78, 0.001, 0.001],
        [-0.33, 0.092, 0.096],
        [-0.07, 0.132, 0.134],
        [0, 0.122, 0.12],
      ],
      20,
      5,
    );
    for (let i = -1; i <= 1; i++)
      light.loft("#ffda65", [
        [-0.51 + 0.11 * i, 0.001, 0.001, 0.088, i * 0.056],
        [-0.12, 0.054, 0.05, 0.092, i * 0.067],
        [0, 0.044, 0.038, 0.071, i * 0.055],
      ]);
    light.loft(
      "#fff7d1",
      [
        [-0.24, 0.001, 0.001],
        [-0.04, 0.052, 0.052],
        [0, 0.042, 0.042],
      ],
      14,
    );
  } else {
    const shell = "#48506d",
      chassis = "#1b1f33";
    pole.loft(
      chassis,
      [
        [-0.078, 0.145, 0.275, 0.038],
        [-0.044, 0.198, 0.358, 0.05],
        [-0.022, 0.21, 0.382, 0.056],
      ],
      28,
      0,
      0.54,
    );
    pole.loft(
      shell,
      [
        [-0.024, 0.208, 0.38, 0.056],
        [-0.004, 0.196, 0.352, 0.052],
        [0.004, 0.178, 0.312, 0.046],
      ],
      28,
      0,
      0.54,
    );
    pole.loft(
      a.accent,
      [
        [-0.036, 0.212, 0.384, 0.056],
        [-0.024, 0.214, 0.386, 0.056],
      ],
      28,
      0,
      0.54,
    );
    pole.line(a.accent, 0.007, [0, 0.006, -0.24], [0, 0.008, 0.18], [0, 0.003, 0.385]);
    pole.line(steel, 0.008, [-0.075, -0.002, 0.39], [0, 0.008, 0.435], [0.075, -0.002, 0.39]);
    for (const s of [-1, 1]) {
      const x = s * 0.216;
      pole.loft(
        chassis,
        [
          [-0.048, 0.068, 0.165, 0.02, s * 0.155],
          [-0.012, 0.068, 0.165, 0.02, s * 0.155],
        ],
        10,
        0,
        0.4,
      );
      pole.loft(
        shell,
        [
          [-0.095, 0.054, 0.195, -0.05, x],
          [-0.028, 0.076, 0.305, 0.01, x],
          [0.032, 0.056, 0.27, 0.02, x],
          [0.048, 0.044, 0.16, -0.03, x],
        ],
        16,
        0,
        0.48,
      );
      pole.oval(steel, x, -0.018, 0.312, 0.052, 0.042, 0.016, 0, 14);
      pole.oval("#14182a", x, -0.018, 0.322, 0.038, 0.03, 0.01, 0, 12);
      pole.oval(a.accent, x, -0.018, 0.325, 0.024, 0.019, 0.006, 0, 10);
      const padX = s * 0.099;
      pole.loft(
        "#15192e",
        [
          [0.002, 0.088, 0.162, 0.04, padX],
          [0.01, 0.084, 0.156, 0.04, padX],
        ],
        16,
        0,
        0.42,
      );
      for (let g = -2; g <= 2; g++) {
        pole.line(
          "#2d3658",
          0.0032,
          [padX - 0.068, 0.012, 0.04 + g * 0.054],
          [padX + 0.068, 0.012, 0.04 + g * 0.054],
        );
      }
      pole.line(
        a.accent,
        0.007,
        [x, 0.028, -0.24],
        [x, 0.052, -0.17],
        [x, 0.052, 0.115],
        [s * 0.15, 0.018, 0.315],
        [0, 0.01, 0.42],
      );
      for (const z of [-0.175, 0.118]) {
        pole.loft(
          ink,
          [
            [-0.15, 0.066, 0.075, z, x],
            [-0.116, 0.054, 0.062, z, x],
            [-0.052, 0.074, 0.092, z, x],
          ],
          16,
        );
        pole.loft(
          steel,
          [
            [-0.136, 0.068, 0.077, z, x],
            [-0.12, 0.064, 0.073, z, x],
          ],
          16,
        );
        pole.loft(
          a.accent,
          [
            [-0.154, 0.062, 0.072, z, x],
            [-0.144, 0.069, 0.077, z, x],
          ],
          16,
        );
        light.loft(
          a.accent,
          [
            [-0.242, 0.001, 0.002, z - 0.11, x],
            [-0.092, 0.042, 0.048, z - 0.028, x],
            [0, 0.056, 0.061, z, x],
          ],
          14,
        );
        light.loft(
          "#efffff",
          [
            [-0.165, 0.001, 0.001, z - 0.08, x],
            [0, 0.032, 0.035, z - 0.04, x],
          ],
          12,
        );
      }
      for (let i = 0; i < 4; i++) {
        const z = -0.148 + 0.066 * i;
        pole.line(steel, 0.007, [s * 0.278, 0.012, z], [s * 0.292, -0.032, z + 0.034]);
      }
    }
    pole.attach(vehicle);
    vehicle.add(exhaust);
    exhaust.position.y = -0.15;
  }
  light.attach(exhaust, undefined, true);
  vehicle.visible = exhaust.visible = false;
  return { vehicle, exhaust };
}

export function overcoat(b: Sculpt, a: Appearance, w: number) {
  const trim = a.accent,
    cloth = a.fabric,
    shadow = tint(cloth, 0.52),
    lining = tint(cloth, 0.78);
  const skirt = a.trousers === "Pleated" || a.trousers === "LongSkirt";
  const wide = skirt ? 0.388 : 0.292;
  const back = skirt ? -0.334 : -0.26;
  const frontZ = skirt ? 0.294 : 0.246;
  b.loft(
    "#28263b",
    [
      [0.905, 0.188, 0.146],
      [1.058, 0.171, 0.129],
      [1.276, w - 0.026, 0.15],
      [1.401, 0.128, 0.102],
      [1.462, 0.078, 0.084, -0.008],
    ],
    24,
  );
  b.loft(
    ink,
    [
      [0.917, skirt ? 0.205 : 0.191, skirt ? 0.16 : 0.141],
      [0.969, skirt ? 0.2 : 0.186, skirt ? 0.155 : 0.137],
    ],
    20,
    0,
    1,
  );
  for (const s of [-1, 1]) {
    const sections = [
      [0.408, 0.193, frontZ, wide + 0.046, -0.06, back],
      [0.705, 0.151, skirt ? 0.274 : 0.223, wide, -0.032, skirt ? -0.312 : -0.232],
      [0.989, 0.105, 0.21, 0.238, -0.012, -0.184],
      [1.133, 0.096, 0.192, w + 0.03, 0, -0.176],
      [1.319, 0.093, 0.181, w + 0.051, 0.035, -0.174],
      [1.393, 0.112, 0.112, w - 0.018, 0.018, -0.136],
      [1.428, 0.102, 0.105, 0.115, 0.014, -0.128],
    ];
    for (let i = 0; i < 4; i++) {
      const u0 = i / 4,
        u1 = (i + 1) / 4;
      const arc = (t: number, x0: number, z0: number, x1: number, z1: number): [number, number] => [
        x0 + (x1 - x0) * Math.sin(t * Math.PI * 0.5),
        z1 + (z0 - z1) * Math.cos(t * Math.PI * 0.5),
      ];
      b.panel(
        i === 0 ? cloth : tint(cloth, 0.96 - i * 0.03),
        sections.map(([y, x, z, u, v]) => {
          const [ax, az] = arc(u0, x, z, u, v);
          const [bx, bz] = arc(u1, x, z, u, v);
          return [y, ax, az, bx, bz];
        }),
        s,
      );
    }
    for (let i = 0; i < 6; i++) {
      const t = (i * Math.PI) / 12,
        next = ((i + 1) * Math.PI) / 12;
      b.panel(
        i === 0 ? shadow : lining,
        sections.map(([y, , , u, v, z]) => [
          y,
          u * Math.cos(t),
          v + (z - v) * Math.sin(t),
          u * Math.cos(next),
          v + (z - v) * Math.sin(next),
        ]),
        s,
      );
    }
    b.line(ink, 0.0068, ...sections.map(([y, x, z]): [number, number, number] => [s * x, y, z]));
    b.line(
      trim,
      0.0046,
      [s * 0.202, 0.414, frontZ - 0.008],
      [s * 0.157, 0.706, skirt ? 0.266 : 0.214],
      [s * 0.113, 0.989, 0.202],
    );
    b.line(
      ink,
      0.005,
      ...Array.from({ length: 7 }, (_, i): [number, number, number] => {
        const t = i / 6;
        return [
          s * (0.193 + (wide + 0.046 - 0.193) * Math.sin(t * Math.PI * 0.5)),
          0.413,
          -0.06 + (frontZ + 0.06) * Math.cos(t * Math.PI * 0.5),
        ];
      }),
      [s * (wide + 0.046) * 0.707, 0.413, -0.06 + (back + 0.06) * 0.71],
      [0, 0.413, back],
    );
    b.line(
      ink,
      0.0065,
      [s * 0.226, 0.63, skirt ? 0.228 : 0.172],
      [s * 0.252, 0.74, skirt ? 0.182 : 0.132],
      [s * 0.242, 0.818, skirt ? 0.156 : 0.114],
    );
    b.oval(gold, s * 0.25, 0.735, skirt ? 0.19 : 0.14, 0.008, 0.008, 0.005, 0, 8);
    b.line(ink, 0.004, [s * 0.109, 1.194, 0.126], [s * 0.044, 1.126, 0.162], [0, 1.126, 0.158]);
    b.line("#746b63", 0.003, [s * 0.114, 1.365, 0.109], [s * 0.074, 1.208, 0.153], [0, 1.165, 0.161]);
    b.line(trim, 0.009, [s * 0.155, 1.302, -0.137], [s * 0.088, 1.252, -0.17], [0, 1.192, -0.182]);
    b.panel(
      shadow,
      [
        [1.301, 0.118, 0.148, 0.156, 0.115],
        [1.428, 0.095, 0.122, 0.204, 0.066],
        [1.528, 0.108, 0.072, 0.208, 0.046],
      ],
      s,
    );
    b.panel(
      trim,
      [
        [1.315, 0.121, 0.151, 0.142, 0.126],
        [1.418, 0.098, 0.127, 0.194, 0.074],
        [1.518, 0.112, 0.082, 0.198, 0.056],
      ],
      s,
    );
    b.panel(
      cloth,
      [
        [1.392, 0.191, 0.054, 0, -0.141],
        [1.524, 0.21, 0.044, 0, -0.174],
      ],
      s,
    );
    b.line(ink, 0.0075, [s * 0.112, 1.526, 0.079], [s * 0.208, 1.531, 0.05], [0, 1.532, -0.174]);
    b.oval(a.glove ?? ink, s * 0.168, 1.478, 0.084, 0.018, 0.021, 0.007, 0, 10);
    b.line(shadow, 0.009, [s * 0.126, 1.039, 0.179], [s * 0.204, 1.093, 0.097]);
    b.line(
      ink,
      0.0085,
      [s * 0.06, 0.412, back],
      [s * 0.032, 0.705, skirt ? -0.304 : -0.232],
      [s * 0.01, 0.989, -0.184],
      [s * 0.01, 1.172, -0.18],
    );
  }
  b.oval(gold, 0, 1.161, 0.166, 0.012, 0.019, 0.005, 0, 10);
}

export function flightJacket(a: Appearance, b: Sculpt, shoulder: number) {
  const shell = tint(a.fabric, 1.65),
    piping = tint(a.fabric, 0.46),
    trim = a.accent,
    skirt = a.trousers === "Pleated" || a.trousers === "LongSkirt";
  b.loft("#171a29", [
    [1.323, 0.138, 0.129],
    [1.431, 0.081, 0.085],
  ]);
  for (const side of [-1, 1]) {
    const x = shoulder;
    b.panel(
      shell,
      [
        [1.106, 0.028, 0.153, 0.143, 0.077],
        [1.245, 0.053, 0.184, x - 0.026, 0.097],
        [1.347, 0.101, 0.152, x + 0.022, 0.071],
        [1.396, 0.116, 0.064, x - 0.025, 0.016],
      ],
      side,
    );
    b.panel(
      tint(a.fabric, 2.3),
      [
        [1.241, 0.058, 0.189, 0.098, 0.182],
        [1.351, 0.071, 0.16, 0.146, 0.126],
        [1.466, 0.108, 0.117, 0.175, 0.059],
      ],
      side,
    );
    b.panel(
      a.fabric,
      [
        [1.318, 0.145, 0.116, 0, -0.149],
        [1.469, 0.179, 0.054, 0, -0.175],
      ],
      side,
    );
    b.line(
      piping,
      0.009,
      [side * 0.057, 1.241, 0.191],
      [side * 0.069, 1.347, 0.165],
      [side * 0.105, 1.466, 0.119],
      [side * 0.175, 1.47, 0.059],
      [0, 1.47, -0.177],
    );
    b.line(
      trim,
      0.0045,
      [side * 0.062, 1.256, 0.201],
      [side * 0.081, 1.361, 0.17],
      [side * 0.116, 1.457, 0.124],
      [side * 0.169, 1.461, 0.07],
    );
    b.line(trim, 0.004, [side * 0.064, 1.172, 0.158], [side * 0.123, 1.243, 0.157], [side * 0.166, 1.267, 0.112]);
    b.line("#716b82", 0.002, [side * 0.091, 1.13, 0.133], [side * 0.143, 1.193, 0.121]);
    for (let i = 0; i < 3; i++) {
      const dx = 0.119 + 0.012 * i;
      b.line(
        i === 0 ? trim : "#a9abc1",
        0.003,
        [side * dx, 1.41, 0.136 - 0.011 * i],
        [side * (dx + 0.008), 1.43, 0.131 - 0.011 * i],
      );
    }
    b.line(trim, 0.006, [side * 0.154, 1.272, -0.112], [side * 0.079, 1.169, -0.141], [0, 1.149, -0.155]);
    b.line(piping, 0.013, [side * 0.072, 0.999, 0.129], [side * 0.13, 1.086, 0.092]);
    b.line(trim, 0.003, [side * 0.072, 0.999, 0.143], [side * 0.13, 1.086, 0.106]);
  }
  const zip: [number, number, number][] = [
    [0, 0.975, 0.154],
    [0, 1.051, 0.132],
    [0, 1.212, 0.168],
    [0, 1.284, 0.157],
  ];
  b.line(ink, 0.013, ...zip);
  for (let i = 0; i < 23; i++) {
    const y = 0.989 + i * 0.012;
    let z = 0.154;
    if (y < 1.051) z = 0.154 + ((y - 0.975) / 0.076) * (0.132 - 0.154);
    else if (y < 1.212) z = 0.132 + ((y - 1.051) / 0.161) * (0.168 - 0.132);
    else z = 0.168 + ((y - 1.212) / 0.072) * (0.157 - 0.168);
    b.line("#9c98ac", 0.002, [-0.007, y, z + 0.012], [0.007, y, z + 0.012]);
  }
  b.oval("#a7a5b8", 0, 1.229, 0.184, 0.011, 0.02, 0.006, 0, 8);
  b.line(trim, 0.006, [0, 1.225, 0.187], [0, 1.18, 0.186]);
  b.loft(
    piping,
    [
      [0.928, skirt ? 0.222 : 0.209, skirt ? 0.178 : 0.172],
      [0.992, skirt ? 0.206 : 0.193, skirt ? 0.16 : 0.15],
    ],
    24,
  );
  b.loft(
    trim,
    [
      [0.948, skirt ? 0.224 : 0.21, skirt ? 0.179 : 0.173],
      [0.955, skirt ? 0.222 : 0.208, skirt ? 0.177 : 0.171],
    ],
    24,
  );
}

export function shoulderPad(a: Appearance, b: Sculpt, s: number) {
  const panel = tint(a.fabric, 1.9);
  b.loft(
    panel,
    [
      [-0.112, 0.079, 0.091, 0, s * 0.042],
      [-0.062, 0.095, 0.101, 0, s * 0.028],
      [0.041, 0.087, 0.092, 0, s * 0.013],
      [0.075, 0.067, 0.076, 0, s * 0.003],
      [0.086, 0.035, 0.053],
    ],
    12,
    0,
    0.68,
  );
  b.line(
    ink,
    0.005,
    [s * 0.091, -0.097, 0.074],
    [s * 0.07, -0.059, 0.095],
    [s * 0.064, 0.024, 0.088],
    [s * 0.034, 0.077, 0.071],
  );
  b.panel(
    ink,
    [
      [-0.075, 0.006, 0.101, 0.061, 0.101],
      [-0.039, -0.008, 0.105, 0.076, 0.105],
      [0.018, -0.009, 0.102, 0.066, 0.102],
    ],
    s,
  );
  b.line(a.accent, 0.005, [s * 0.009, -0.049, 0.109], [s * 0.037, -0.026, 0.109], [s * 0.056, -0.045, 0.109]);
  b.line(a.accent, 0.003, [s * 0.009, -0.033, 0.109], [s * 0.037, -0.01, 0.109], [s * 0.056, -0.029, 0.109]);
  b.loft(ink, [
    [-0.168, 0.078, 0.089, 0, s * 0.044],
    [-0.126, 0.079, 0.09, 0, s * 0.042],
  ]);
  for (let i = 0; i < 3; i++) {
    const y = -0.157 + i * 0.013;
    b.line(a.accent, 0.002, [s * 0.013, y, 0.087], [s * 0.062, y, 0.093], [s * 0.097, y, 0.069]);
  }
}
