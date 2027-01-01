import { Vector3 } from "three";
import { canvasMap, waveform } from "../materials";
import { slice } from "./charts";
import type { Room } from "./studios";

type Finish = Parameters<Room["box"]>[0];
type Point = [number, number, number];
const q = Math.PI / 2;
const colors = ["blue", "enamel", "leaf", "orange", "accent"] as const;

// Tall instruments sit west of the sight line to the board. The adjacent
// laboratory benches are kept low enough to see across from the entrance.
export function laboratory(r: Room) {
  const { box, shape, table, footprint, monitor, chair, person, sides, plant, books } = r;
  const id = r.spec.id;
  const bioAgri = id === "dept-agri" || id === "dept-ls";
  const med = id === "dept-med";
  instrument(r, 14.64, 12.15);
  for (const s of sides) {
    const x = 18 + s * 15.9;
    for (const z of [6, 14, 21]) {
      footprint(x, z, 1.21, 5.4);
      if (bioAgri) {
        // Warm cedar botanical specimen cabinets & terracotta herbarium shelves (zero steel bottle racks!)
        box("cedar", 1.16, 1.0, 5.4, x, 0.5, z);
        box("terracotta", 1.21, 0.09, 5.4, x, 1.045, z);
        for (const h of [1.1, 1.88, 2.66, 3.38]) {
          box("cedar", 1.12, 0.07, 5.4, x, h, z);
          if (h < 3.2)
            for (let j = 0; j < 7; j++) {
              const v = z - 2.25 + j * 0.75;
              if (j % 2 === 0) {
                shape("round", "terracotta", 0.36, 0.3, 0.36, x, h + 0.18, v);
                shape("oval", (j + Math.round(h)) % 2 ? "leaf" : "leafLight", 0.44, 0.38, 0.44, x, h + 0.46, v);
              } else {
                box("parchment", 0.62, 0.46, 0.44, x, h + 0.26, v);
                box("sage", 0.64, 0.06, 0.46, x, h + 0.26, v);
              }
            }
        }
        for (const t of sides) box("cedar", 1.14, 2.34, 0.1, x, 2.18, z + t * 2.65);
        box("glass", 0.04, 2.18, 5.2, x - s * 0.57, 2.2, z);
      } else if (med) {
        // Spotless clinical white-and-teal medical supply cabinets & sterile diagnostic bays
        box("clinicalWhite", 1.16, 1.02, 5.4, x, 0.51, z);
        box("clinicalTeal", 1.22, 0.08, 5.4, x, 1.06, z);
        for (let j = -2; j <= 2; j++) box("clinicalTeal", 0.06, 0.05, 0.68, x - s * 0.59, 0.72, z + j * 1.02);
        box("clinicalWhite", 1.08, 2.12, 5.36, x + s * 0.04, 2.24, z);
        for (const h of [1.72, 2.48, 3.24]) box("clinicalTeal", 1.12, 0.045, 5.38, x, h, z);
        for (let j = -2; j <= 2; j++) {
          const v = z + j * 1.04;
          box("frost", 0.04, 1.96, 0.92, x - s * 0.54, 2.24, v);
          box("steel", 0.05, 0.34, 0.04, x - s * 0.57, 2.12, v + 0.32);
        }
      } else {
        box("slate", 1.16, 1, 5.4, x, 0.5, z);
        box("stone", 1.21, 0.1, 5.4, x, 1.05, z);
        for (const h of [1.1, 1.82, 2.54, 3.26]) {
          box("steel", 1.13, 0.06, 5.4, x, h, z);
          if (h < 3)
            for (let j = 0; j < 13; j++) {
              const v = z - 2.4 + j * 0.4;
              shape("round", j % 3 ? "frost" : "clay", 0.31, 0.44, 0.31, x, h + 0.25, v);
              shape("round", j % 2 ? "slate" : "accent", 0.2, 0.087, 0.2, x, h + 0.514, v);
            }
        }
        for (const t of sides) box("steel", 1.13, 2.26, 0.08, x, 2.13, z + t * 2.66);
        box("glass", 0.04, 2.16, 5.23, x - s * 0.57, 2.18, z);
      }
    }
    for (const z of [7.2, 16.5]) {
      const u = 18 + s * 10.1;
      if (bioAgri) {
        // Warm cedar horticultural propagation & botanical sorting bench (zero oscilloscopes!)
        footprint(u, z, 2, 6);
        box("cedar", 2.0, 0.09, 6.0, u, 0.76, z);
        for (const a of sides)
          for (const b of sides) box("cedar", 0.1, 0.72, 0.1, u + a * 0.85, 0.36, z + b * 2.75);
        for (const j of [-2, -1, 0, 1, 2]) {
          const vz = z + j * 1.12;
          box("terracotta", 1.24, 0.16, 0.86, u, 0.88, vz);
          box("espresso", 1.12, 0.04, 0.74, u, 0.96, vz);
          for (const dx of [-0.28, 0.28])
            for (let k = 0; k < 5; k++) {
              const a = k * 1.26 + j;
              shape(
                "oval",
                k % 2 ? "leaf" : "leafLight",
                0.2,
                0.08,
                0.44,
                u + dx + 0.1 * Math.sin(a),
                1.12,
                vz + 0.1 * Math.cos(a),
                a,
                -0.68,
              );
            }
        }
        books(u - s * 0.55, 0.805, z + 2.45);
        chair(u - s * 1.58, z - 1.5, s * q);
      } else if (med) {
        // Spotless clinical white-stone diagnostic & binocular microscope console
        footprint(u, z, 2, 6);
        box("clinicalWhite", 2.0, 0.1, 6.0, u, 0.76, z);
        box("clinicalTeal", 1.92, 0.06, 5.92, u, 0.69, z);
        for (const a of sides)
          for (const b of sides) box("steel", 0.09, 0.68, 0.09, u + a * 0.85, 0.34, z + b * 2.75);
        for (const j of sides) {
          // Compact clinical microscope & sterile specimen tray
          box("clinicalWhite", 0.54, 0.08, 0.58, u, 0.85, z + j * 1.65);
          box("clinicalTeal", 0.14, 0.52, 0.14, u + s * 0.14, 1.12, z + j * 1.65);
          shape("round", "steel", 0.12, 0.36, 0.12, u - s * 0.06, 1.32, z + j * 1.65, 0, 0.42);
          chair(u - s * 1.58, z + j * 1.65, s * q);
        }
        box("clinicalWhite", 0.92, 0.54, 1.24, u, 1.08, z);
        box("clinicalTeal", 0.06, 0.38, 0.96, u - s * 0.47, 1.1, z);
      } else {
        table(u, z, 2, 6);
        for (const j of sides) {
          monitor(u, z + j * 1.7, 0.76, -s * q, waveform);
          chair(u - s * 1.58, z + j * 1.7, s * q);
        }
        box("stone", 1.48, 0.53, 1.47, u, 1.025, z);
        box("desk", 0.06, 0.35, 1.21, u - s * 0.75, 1.042, z);
        for (let j = -3; j <= 3; j++)
          box(j === 3 ? "accent" : "steel", 0.07, 0.18, 0.11, u - s * 0.79, 1.03, z + j * 0.14);
      }
    }
    plant(18 + s * 12.5, 2.35, bioAgri ? 1.68 : 1.38);
  }
  for (const z of [7, 12.55]) {
    table(22.9, z, 4.28, 1.69);
    for (let j = -2; j <= 2; j++) {
      const x = 22.9 + j * 0.8;
      box("slate", 0.74, 0.1, 1.28, x, 0.81, z);
      if (id === "dept-agri") {
        for (let i = 0; i < 8; i++) {
          const a = i * 2.4;
          shape(
            "oval",
            i % 2 ? "leaf" : "accent",
            0.27,
            0.12,
            0.62,
            x + 0.1 * Math.sin(a),
            1.08,
            z + 0.1 * Math.cos(a),
            a,
            -0.83,
          );
        }
      } else if (id === "dept-med") {
        box("stone", 0.68, 0.45, 1.08, x, 1.085, z);
        box("desk", 0.52, 0.28, 0.035, x, 1.1, z + 0.55);
        for (let i = 0; i < 6; i++)
          box("ice", 0.044, 0.09 + 0.076 * Math.cos(i), 0.04, x - 0.187 + i * 0.073, 1.11, z + 0.56);
      } else if (id === "dept-phys") {
        shape("round", "steel", 0.09, 0.43, 0.09, x, 1.07, z);
        shape("round", "desk", 0.51, 0.18, 0.51, x, 1.26, z, j * 0.27, q);
        shape("round", "mirror", 0.42, 0.19, 0.42, x, 1.26, z, j * 0.27, q);
      } else if (id === "dept-mse") {
        for (let i = -2; i <= 2; i++)
          box(i % 2 ? "brass" : "steel", 0.114, 0.27 + 0.06 * i, 0.91, x + i * 0.133, 0.995 + 0.03 * i, z);
      } else if (id === "dept-chem" || id === "dept-che") {
        shape("oval", id === "dept-chem" ? colors[j + 2] : "glass", 0.52, 0.51, 0.52, x, 1.11, z);
        shape("round", "glass", 0.18, 0.29, 0.18, x, 1.37, z);
      } else {
        shape("round", "steel", 0.58, 0.25, 0.58, 22.9 + j * 0.8, 0.985, z);
        shape("round", "glass", 0.56, 0.37, 0.56, 22.9 + j * 0.8, 1.295, z);
        shape("round", "accent", 0.53, 0.046, 0.53, 22.9 + j * 0.8, 1.5, z);
      }
    }
  }
  if (bioAgri) {
    person("faculty", r.spec.visualDiff.npcRoleLabel, 11.4, 15.2, -1.8, "professor");
    person("sample", "品萱", 10.4, 11.2, 1.1, "student", "fieldnotes");
    person("log", "承翰", 25.8, 11.5, -1.2, "student", "linen");
    person("west", "生態研究員", 5.8, 16.4, 0.8, "mentor");
    person("record", "思妤", 6.2, 12.2, -2.2, "student", "eecs-birch");
    person("analysis", "奕辰", 30.2, 15.8, -q, "student", "fieldnotes");
    person("test", "沛晴", 23.6, 14.8, 2.7, "student", "linen");
  } else if (med) {
    person("faculty", r.spec.visualDiff.npcRoleLabel, 12.4, 14.8, -2.1, "professor");
    person("sample", "品萱", 10.9, 13.4, 1.6, "student", "indigo");
    person("log", "承翰", 25.2, 9.8, -0.7, "student");
    person("west", "臨床技師", 5.6, 14.2, 1.2, "engineer");
    person("record", "思妤", 6.0, 19.6, -2.4, "student", "linen");
    person("analysis", "奕辰", 30.5, 11.8, -1.7);
    person("research", "住院研究員", 31.0, 16.4, -2.5, "mentor");
  } else {
    person("faculty", r.spec.visualDiff.npcRoleLabel, 11.96, 14.23, -2.4, "professor");
    person("sample", "品萱", 10.82, 12.75, 1.39, "student", "eecs-birch");
    person("log", "承翰", 25.34, 10.65, -0.86);
    person("west", "儀器技師", 5.36, 18.02, 1, "engineer");
    person("record", "思妤", 5.84, 20.29, -2.67, "student", "indigo");
    person("analysis", "奕辰", 30.45, 14.11, -q);
    person("research", "研究助理", 31.2, 15.55, -2.23, "mentor");
    person("test", "沛晴", 23.75, 14.22, 3, "student", "linen");
  }
}

export function instrument(r: Room, x: number, z: number, base = 0) {
  const { shape, footprint, panel, sides } = r,
    key = r.spec.visualDiff.centerpieceProp;
  const box = (m: Finish, w: number, h: number, d: number, u: number, y: number, v = 0, a = 0) =>
    r.box(m, w, h, d, x + u, base + y, z + v, a);
  const cylinder = (m: Finish, w: number, h: number, u: number, y: number, v = 0, pitch = 0) =>
    shape("round", m, w, h, w, x + u, base + y, z + v, 0, pitch);
  const ball = (m: Finish, w: number, u: number, y: number, v = 0) => shape("oval", m, w, w, w, x + u, base + y, z + v);
  function rod(m: Finish, w: number, [a, b, c]: Point, [d, e, f]: Point) {
    const dx = d - a,
      dy = e - b,
      dz = f - c;
    shape(
      "round",
      m,
      w,
      Math.hypot(dx, dy, dz),
      w,
      x + (a + d) / 2,
      base + (b + e) / 2,
      z + (c + f) / 2,
      Math.atan2(dx, dz),
      Math.atan2(Math.hypot(dx, dz), dy),
    );
  }
  function bench(m: Finish = "stone", w = 4) {
    box("desk", w - 0.24, 0.14, 1.74, 0, 0.07);
    box(m, w - 0.1, 0.72, 1.9, 0, 0.5);
    box("accent", w, 0.053, 2, 0, 0.882);
    box("slate", w, 0.092, 2, 0, 0.954);
    for (let i = -1; i <= 1; i++) {
      box("brushed", w * 0.299, 0.56, 0.04, i * w * 0.32, 0.49, 0.956);
      box("steel", 0.51, 0.042, 0.08, i * w * 0.32, 0.65, 0.994);
    }
  }
  function scope(u: number) {
    box("stone", 1.13, 0.14, 1.16, u, 1.07);
    box("slate", 0.21, 1.35, 0.22, u, 1.8, -0.39);
    box("stone", 0.63, 0.29, 0.88, u, 2.36);
    box("desk", 0.9, 0.085, 0.84, u, 1.59, 0.13);
    cylinder("accent", 0.43, 0.056, u, 1.66, 0.16);
    cylinder("steel", 0.41, 0.21, u, 2.15, 0.16);
    for (const s of sides) {
      cylinder("desk", 0.14, 0.32, u + s * 0.13, 1.91, 0.16);
      cylinder("slate", 0.16, 0.59, u + s * 0.14, 2.73, 0.27, 0.54);
      cylinder("steel", 0.2, 0.096, u + s * 0.14, 2.99, 0.427, 0.54);
    }
  }
  if (key === "oscilloscope-power-bench") {
    electronicsBench(r, x, z, 5.6, false, true);
    return;
  }
  if (!base) footprint(x, z, 4.16, 2.16);
  switch (key) {
    case "suspension-bridge-rig":
      box("slate", 4.12, 0.34, 2, 0, 0.17);
      box("steel", 4.06, 0.12, 1.45, 0, 1.28);
      for (const s of sides) {
        box("desk", 0.47, 0.91, 1.7, s * 1.41, 0.795);
        box("orange", 0.44, 0.12, 1.62, s * 1.41, 1.18);
        box("slate", 0.41, 0.33, 0.09, s * 1.41, 0.82, 0.88);
        panel("strain", waveform, 0.38, 0.24, x + s * 1.41, 0.82, z + 0.929);
        box("orange", 0.17, 0.18, 1.67, s * 1.41, 3.3);
        for (const t of sides) {
          box("orange", 0.16, 2.18, 0.15, s * 1.41, 2.23, t * 0.756);
          rod("steel", 0.044, [s * 1.41, 3.33, t * 0.75], [s * 2, 1.27, t * 0.75]);
        }
        const v = s * 0.75;
        for (let i = -8; i < 8; i++) {
          const a = i * 0.17625,
            b = a + 0.17625,
            y = (u: number) => 1.94 + 0.7 * u * u;
          rod("steel", 0.062, [a, y(a), v], [b, y(b), v]);
          rod("steel", 0.022, [a, 1.31, v], [a, y(a), v]);
          rod("accent", 0.053, [a, i % 2 ? 0.95 : 1.26, v], [b, i % 2 ? 1.26 : 0.95, v]);
        }
        box("steel", 2.84, 0.067, 0.07, 0, 0.95, v);
      }
      break;
    case "glass-reactor-column":
      bench();
      cylinder("glass", 1.12, 2.44, 0, 2.22);
      cylinder("accent", 0.92, 0.52, 0, 1.26);
      for (let i = 0; i < 9; i++) cylinder(i % 4 ? "steel" : "brushed", 1.14, 0.06, 0, 1.04 + i * 0.296);
      for (const s of sides) {
        const u = s * 1.36;
        for (const y of [1.27, 3.19]) rod("steel", 0.13, [s * 0.48, y, 0], [u, y, 0]);
        cylinder("steel", 0.14, 1.94, u, 2.23);
        cylinder("glass", 0.52, 1.28, u, 2.32);
        for (let j = 0; j < 12; j++) cylinder("steel", 0.37, 0.048, u, 1.8 + j * 0.093);
        cylinder("enamel", 0.31, 0.18, u, 1.43, 0.14, q);
        cylinder("desk", 0.48, 0.24, u, 3.08, 0.14, q);
        cylinder("cotton", 0.41, 0.04, u, 3.08, 0.27, q);
        box("enamel", 0.035, 0.17, 0.02, u + 0.044, 3.14, 0.301, -0.64);
      }
      break;
    case "crystal-lattice-model":
      bench();
      scope(1.23);
      cylinder("steel", 2.03, 0.13, -0.77, 1.065);
      function atom(i: number, j: number, k: number): Point {
        return [-0.77 + 0.67 * i + 0.24 * k, 1.32 + 0.84 * j, 0.59 * k - 0.24 * i];
      }
      for (let i = -1; i <= 1; i++)
        for (let j = 0; j <= 2; j++)
          for (let k = -1; k <= 1; k++) {
            const p = atom(i, j, k);
            ball((i + j + k) % 2 ? "accent" : "steel", 0.38, ...p);
            if (i < 1) rod("brushed", 0.06, p, atom(i + 1, j, k));
            if (j < 2) rod("brushed", 0.06, p, atom(i, j + 1, k));
            if (k < 1) rod("brushed", 0.06, p, atom(i, j, k + 1));
          }
      break;
    case "optical-interferometer":
      // Keep optical rail at authentic waist-high precision table height (y <= 1.62) so the Maxwell/Schrödinger board stays 100% unobstructed!
      box("desk", 3.76, 0.12, 1.74, 0, 0.06);
      box("desk", 3.9, 0.56, 1.9, 0, 0.4);
      box("accent", 4, 0.045, 2, 0, 0.705);
      box("slate", 4, 0.08, 2, 0, 0.768);
      for (let i = -12; i <= 12; i++)
        for (let j = -5; j <= 5; j++) cylinder("brushed", 0.065, 0.012, (i + (j % 2) * 0.5) * 0.155, 0.814, j * 0.17);
      for (const [u, v] of [
        [-1.55, 0],
        [0, 0],
        [0, -0.77],
        [1.56, 0],
        [0, 0.75],
      ]) {
        cylinder("steel", 0.3, 0.09, u, 0.855, v);
        cylinder("brushed", 0.095, 0.44, u, 1.12, v);
        if (!u && !v) {
          shape("beam", "glass", 0.44, 0.46, 0.44, x, 1.44, z);
          shape("beam", "mirror", 0.62, 0.46, 0.028, x, 1.44, z, 0.785);
        } else if (u < 0) rod("enamel", 0.24, [u - 0.34, 1.44, 0], [u + 0.35, 1.44, 0]);
        else if (v > 0) {
          box("stone", 0.72, 0.56, 0.08, u, 1.44, v);
          for (let i = -4; i <= 4; i++) box("enamel", 0.032, 0.42, 0.02, i * 0.068, 1.44, v + 0.05);
        } else shape("round", "mirror", 0.5, 0.11, 0.5, x + u, 1.44, z + v, u ? q : 0, q);
      }
      rod("enamel", 0.038, [-1.28, 1.44, 0], [1.56, 1.44, 0]);
      rod("enamel", 0.038, [0, 1.44, -0.74], [0, 1.44, 0.74]);
      break;
    case "molecular-hood-bench":
      bench();
      box("stone", 4, 0.34, 2, 0, 3.12);
      box("glass", 3.96, 0.79, 0.05, 0, 2.56, 0.92);
      for (const s of sides) {
        box("glass", 0.05, 2, 1.87, s * 1.92, 2);
        for (const t of sides) box("steel", 0.08, 2, 0.08, s * 1.92, 2, t * 0.91);
      }
      for (let i = 0; i < 6; i++) {
        const u = -1.56 + i * 0.36;
        cylinder("glass", 0.26, 0.83, u, 1.45, 0.55);
        cylinder(colors[i % 5], 0.22, 0.32 + 0.06 * i, u, 1.19 + 0.03 * i, 0.55);
      }
      for (const y of [1.07, 1.58]) box("steel", 2.17, 0.062, 0.51, -0.67, y, 0.55);
      for (const s of sides) box("steel", 0.068, 0.61, 0.44, -0.67 + s * 1.02, 1.31, 0.55);
      for (let i = 0; i < 3; i++) {
        const u = 0.63 + i * 0.48;
        ball(colors[i], 0.44, u, 1.22, 0.52);
        cylinder("glass", 0.14, 0.48, u, 1.56, 0.52);
      }
      cylinder("steel", 0.05, 0.78, 0.4, 1.39, -0.7);
      for (let i = 0; i < 6; i++) {
        const p = (a: number): Point => [
          0.4 + 0.81 * Math.sin(a),
          2.08 + 0.55 * Math.cos(a),
          -0.32 + 0.38 * Math.cos(a),
        ];
        ball(i ? "desk" : "enamel", 0.34, ...p((i * Math.PI) / 3));
        rod("steel", 0.108, p((i * Math.PI) / 3), p(((i + 1) * Math.PI) / 3));
      }
      break;
    case "fluorescence-microscope-bay":
      bench();
      scope(1.18);
      cylinder("desk", 1.71, 0.11, -0.8, 1.055);
      for (let i = 0; i <= 32; i++) {
        const p = (s: number, j: number): Point => [
          -0.8 + s * 0.61 * Math.cos(j * 0.31),
          1.18 + j * 0.075,
          s * 0.61 * Math.sin(j * 0.31),
        ];
        for (const s of sides) {
          ball(s < 0 ? "accent" : "blue", 0.165, ...p(s, i));
          if (i) rod(s < 0 ? "accent" : "blue", 0.114, p(s, i - 1), p(s, i));
        }
        if (!(i % 2)) rod(i % 4 ? "orange" : "cotton", 0.058, p(-1, i), p(1, i));
      }
      for (const u of [0.44, 1.08, 1.7]) {
        cylinder("glass", 0.48, 0.12, u, 1.06, 0.74);
        cylinder("leafLight", 0.41, 0.043, u, 1.025, 0.74);
      }
      break;
    case "dicom-lightbox-console":
      bench();
      for (const s of sides) {
        const u = -0.4 + s * 0.796;
        box("steel", 0.12, 0.58, 0.12, u, 1.29);
        box("desk", 1.59, 1.97, 0.14, u, 2.32);
        panel(
          "axial" + s,
          () =>
            canvasMap(560, 694, (c) => {
              c.fillStyle = "#0e1a23";
              c.fillRect(0, 0, 560, 694);
              c.translate(280, 347);
              c.scale(1.18, 1.18);
              slice(c, 0, 0, s > 0);
            }),
          1.5,
          1.86,
          x + u,
          2.32,
          z + 0.074,
        );
        box("brushed", 1.2, 0.078, 0.56, u, 1.04, 0.62);
        for (let i = 0; i < 4; i++) box("steel", 1.04, 0.012, 0.057, u, 1.084, 0.49 + i * 0.09);
      }
      cylinder("steel", 0.087, 1.94, 1.63, 1.97);
      ball("cotton", 0.45, 1.63, 2.98);
      for (let i = 0; i < 7; i++) shape("oval", "cotton", 0.69 - i * 0.044, 0.079, 0.42, x + 1.63, 2.58 - i * 0.108, z);
      ball("stone", 0.41, 1.63, 1.65);
      break;
    case "hydroponic-sensor-rig":
      box("desk", 3.95, 0.4, 1.82, 0, 0.2);
      for (const s of sides) for (const t of sides) box("steel", 0.11, 3.48, 0.11, s * 1.88, 1.74, t * 0.8);
      for (const s of sides) {
        cylinder("glass", 0.17, 3.25, s * 1.68, 1.91, 0.69);
        cylinder("blue", 0.067, 3.25, s * 1.68, 1.91, 0.69);
      }
      for (const y of [0.54, 1.54, 2.54]) {
        box("stone", 3.76, 0.28, 1.51, 0, y);
        box("slate", 3.78, 0.14, 1.57, 0, y + 0.86);
        for (const s of sides) box("ice", 3.59, 0.048, 0.12, 0, y + 0.768, s * 0.59);
        for (let j = -3; j <= 3; j++)
          for (const s of sides) {
            const u = j * 0.469,
              v = s * 0.32;
            cylinder("desk", 0.33, 0.11, u, y + 0.19, v);
            for (let i = 0; i < 7; i++) {
              const a = i * 2.4;
              shape(
                "oval",
                i % 2 ? "leaf" : "accent",
                0.19,
                0.108,
                0.45,
                x + u + 0.12 * Math.sin(a),
                y + 0.39 + 0.022 * i,
                z + v + 0.12 * Math.cos(a),
                a,
                -0.63,
              );
            }
          }
        box("desk", 0.42, 0.33, 0.19, 1.68, y + 0.16, 0.84);
        box("accent", 0.24, 0.1, 0.03, 1.68, y + 0.16, 0.95);
      }
      break;
    case "minimal-surface-sculpture":
      cylinder("walnut", 2.38, 0.17, 0, 0.085);
      cylinder("oak", 1.47, 0.78, 0, 0.56);
      cylinder("walnut", 2.57, 0.12, 0, 1);
      // Ruled saddle z=xy, supported at its two low corners.
      for (let i = -14; i <= 14; i++) {
        const t = i / 14;
        rod("brass", 0.048, [-1.19, 2.01 - 0.95 * t, t], [1.19, 2.01 + 0.95 * t, t]);
        rod("accent", 0.041, [1.19 * t, 2.01 - 0.95 * t, -1], [1.19 * t, 2.01 + 0.95 * t, 1]);
      }
      for (const s of sides) rod("walnut", 0.11, [s * 0.73, 0.94, -s * 0.54], [s * 1.19, 1.06, -s]);
      break;
    case "silicon-wafer-probe":
      bench("stone");
      box("stone", 3.88, 2.18, 0.34, 0, 2.09, -0.819);
      box("blue", 3.94, 0.29, 1.39, 0, 3.18, -0.28);
      cylinder("brushed", 2.09, 0.2, 0, 1.12, 0.14);
      cylinder("slate", 1.96, 0.17, 0, 1.28, 0.14);
      shape("round", "steel", 1.98, 0.09, 1.98, x, 1.744, z + 0.085, 0, 0.491);
      const wafer = panel(
        "wafer",
        () =>
          canvasMap(768, 768, (c) => {
            const g = c.createLinearGradient(32, 72, 725, 701);
            ["#5298cf", "#9c79ca", "#e8ba74", "#70dbcc", "#6389cd", "#ad8ec3"].forEach((v, i) =>
              g.addColorStop(i / 5, v),
            );
            c.fillStyle = g;
            c.beginPath();
            c.arc(384, 384, 379, 0, 7);
            c.clip();
            c.fill();
            c.strokeStyle = "#253252";
            c.lineWidth = 3;
            for (let i = 0; i < 16; i++) for (let j = 0; j < 16; j++) c.strokeRect(i * 48, j * 48, 48, 48);
          }),
        1.93,
        1.93,
        x,
        1.79,
        z + 0.11,
      );
      wafer.material.alphaTest = 0.5;
      wafer.rotation.x = -1.08;
      cylinder("steel", 0.55, 0.63, 0, 2.76, 0.14);
      cylinder("desk", 0.29, 0.31, 0, 2.29, 0.14);
      for (const s of sides) {
        box("steel", 0.43, 0.69, 0.48, s * 1.43, 1.35);
        rod("steel", 0.11, [s * 1.43, 1.69, 0], [s * 0.77, 1.83, 0.18]);
        rod("brushed", 0.048, [s * 0.77, 1.83, 0.18], [s * 0.53, 1.69, 0.18]);
      }
      break;
    case "dual-rack-gpu-spine":
      for (let i = -1; i <= 1; i++) {
        const u = i * 1.24;
        box("desk", 1.19, 3.97, 1.94, u, 1.985);
        for (const s of sides) {
          for (let j = 0; j < 14; j++) {
            const y = 0.24 + j * 0.265;
            box("brushed", 1.08, 0.21, 0.06, u, y, s * 0.983);
            for (let k = -2; k <= 2; k++) box("slate", 0.119, 0.165, 0.036, u + k * 0.144, y, s * 1.02);
            box("ice", 0.092, 0.045, 0.04, u + 0.435, y, s * 1.018);
          }
          cylinder("accent", 0.078, 3.87, u + s * 0.537, 1.967, 1.01);
        }
      }
      break;
    case "quadruped-test-gantry":
      box("slate", 4, 0.21, 1.98, 0, 0.105);
      box("orange", 3.94, 0.21, 0.3, 0, 3.46);
      for (const s of sides) {
        box("orange", 0.17, 3.44, 0.29, s * 1.88, 1.72);
        box("desk", 0.41, 0.42, 1.68, s * 1.88, 0.36);
        rod("steel", 0.045, [0, 3.38, 0], [s * 0.72, 1.69, 0]);
      }
      for (let j = 0; j < 4; j++) box("steel", 0.766, 0.16 + j * 0.11, 1.74, -1.16 + j * 0.77, 0.29 + j * 0.055);
      box("stone", 2.02, 0.57, 0.78, 0, 1.64);
      box("orange", 1.92, 0.13, 0.79, 0, 1.91);
      box("desk", 0.54, 0.1, 0.53, 0, 2.02);
      cylinder("steel", 0.32, 0.16, 0, 2.13);
      box("desk", 0.46, 0.44, 0.69, 1.09, 1.69);
      for (const s of sides) {
        cylinder("accent", 0.14, 0.07, 1.16, 1.71, s * 0.347, q);
        for (const t of sides) {
          const u = s * 0.94,
            v = t * 0.49,
            h = s > 0 ? 0.7 : 0.37;
          cylinder("desk", 0.44, 0.29, u, 1.61, v, q);
          // Diagonal stance pairs. Solve equal rigid links for a planted or lifted foot.
          const length = 0.66;
          for (let i = 0; i < 4; i++) {
            const joint = i % 2 === 1;
            const w = [0.21, 0.26, 0.147, 0.19][i];
            const linkScale = new Vector3(w, length, w);
            shape(
              joint ? "oval" : "round",
              (["orange", "desk", "brushed", "desk"] as const)[i],
              w,
              joint ? w : length,
              w,
              x + u,
              1,
              z + v,
              0,
              0,
              0,
              (time, m) => {
                const lift = Math.max(0, s * t * Math.sin(time * 2.7));
                const footY = h + 0.095 + 0.21 * lift * lift;
                const kneeY = (1.61 + footY) / 2;
                const kneeX = u - Math.sqrt(length * length - (1.61 - kneeY) ** 2);
                const a = i < 2 ? u : kneeX,
                  b = i < 2 ? 1.61 : kneeY;
                const c = i < 2 ? kneeX : u,
                  d = i < 2 ? kneeY : footY;
                if (joint) m.setPosition(x + c, d, z + v);
                else
                  m.makeRotationZ(Math.atan2(a - c, d - b))
                    .scale(linkScale)
                    .setPosition(x + (a + c) / 2, (b + d) / 2, z + v);
              },
            );
          }
        }
      }
      break;
    default:
      throw Error(key);
  }
}

function trace(bode: boolean) {
  return canvasMap(800, 480, (c) => {
    c.fillStyle = "#02161e";
    c.fillRect(0, 0, 800, 480);
    c.fillStyle = "#23505b";
    for (let i = 0; i < 20; i++) c.fillRect(i * 40, 60, 2, 380);
    for (let j = 0; j < 10; j++) c.fillRect(0, 60 + j * 40, 800, 2);
    c.font = "bold 32px monospace";
    c.fillStyle = "#9af6db";
    c.fillText(bode ? "BODE    20 dB/div       1 kHz" : "CH1    2.00 V      M  200 µs", 20, 40);
    for (const ch of [0, 1]) {
      c.shadowColor = c.strokeStyle = ch ? "#22eaff" : "#51ff88";
      c.shadowBlur = 13;
      c.lineWidth = 9;
      c.beginPath();
      for (let i = 0; i <= 800; i++) {
        const f = 10 ** ((i - 365) / 150);
        const y = bode
          ? ch
            ? 216 + 120 * Math.atan(f)
            : 102 + 40 * Math.log10(1 + f * f)
          : 210 + ch * 93 + (ch ? 96 : 128) * Math.sin(i * 0.021 - ch * 1.3);
        c.lineTo(i, y);
      }
      c.stroke();
    }
  });
}

export function electronicsBench(r: Room, x: number, z: number, width: number, bode: boolean, island = false) {
  const { box, shape, panel, footprint, sides } = r;
  const size = width * 0.64,
    h = size * 0.56;
  // Face the screens toward the aisle, with the power units on the outside.
  const supplyLeft = x < 18;
  const left = x - width / 2 + (supplyLeft ? width - size : 0);
  footprint(x, z, width, 2);
  box("slate", width, 0.12, 2, x, 0.94, z);
  box("blue", width, 0.04, 2, x, 0.86, z);
  for (const s of sides) {
    const u = x + s * (width / 2 - 0.44);
    box("desk", 0.78, 0.84, 1.78, u, 0.42, z);
    for (let i = 0; i < 4; i++)
      for (const t of sides) {
        box("denim", 0.35, 0.17, 0.08, u + t * 0.19, 0.15 + i * 0.19, z + 0.92);
        box("cotton", 0.16, 0.05, 0.02, u + t * 0.19, 0.17 + i * 0.19, z + 0.97);
      }
  }
  const y = 1 + h / 2,
    front = z + 0.12;
  box("stone", size, h, 0.72, left + size / 2, y, front - 0.36);
  box("desk", size * 0.8, h * 0.94, 0.06, left + size * 0.42, y, front);
  panel(bode ? "bode" : "trace", () => trace(bode), size * 0.76, h * 0.88, left + size * 0.42, y, front + 0.035);
  for (let i = 0; i < 4; i++)
    shape(
      "round",
      i ? "desk" : "blue",
      h * 0.16,
      0.1,
      h * 0.16,
      left + size * 0.91,
      1 + h * (0.17 + i * 0.22),
      front + 0.04,
      0,
      q,
    );
  const u = x + (supplyLeft ? -1 : 1) * width * 0.32;
  for (const i of [0, 1]) {
    const v = 1 + h * (0.19 + i * 0.38);
    box("brushed", width * 0.34, h * 0.38, 0.93, u, v, z - 0.2);
    panel(
      i ? "generator" : "supply",
      () =>
        canvasMap(512, 160, (c) => {
          c.fillStyle = "#071d27";
          c.fillRect(0, 0, 512, 160);
          c.fillStyle = i ? "#74efff" : "#ffcb61";
          c.font = "bold 62px monospace";
          c.fillText(i ? "SINE 1.00 kHz" : "12.0 V  0.5 A", 12, 100);
        }),
      width * 0.235,
      h * 0.2,
      u - width * 0.04,
      v,
      z + 0.27,
    );
    shape("round", "steel", h * 0.17, 0.1, h * 0.17, u + width * 0.12, v, z + 0.31, 0, q);
  }
  // Breadboard with paired rails, jumpers, axial resistors and radial capacitors.
  box("cotton", size, 0.06, 0.56, left + size / 2, 1.03, z + 0.62);
  for (const s of sides) box(s > 0 ? "blue" : "enamel", size, 0.007, 0.02, left + size / 2, 1.063, z + 0.62 + s * 0.22);
  for (let j = 1; j < 12; j++) {
    const a = left + (j * size) / 12;
    if (j % 3 === 0) shape("round", "desk", 0.1, 0.19, 0.1, a, 1.155, z + 0.62);
    else {
      box("steel", 0.02, 0.03, 0.38, a, 1.075, z + 0.62);
      shape("round", j % 2 ? "blue" : "orange", 0.067, 0.18, 0.067, a, 1.1, z + 0.62, 0, q);
    }
  }
  if (island) {
    box("desk", 1.5, 0.31, 0.58, u, 1.155, z + 0.67);
    for (let i = -4; i <= 4; i++) shape("round", "orange", 0.29, 0.07, 0.29, u + i * 0.09, 1.455, z + 0.67, 0, 0, q);
  }
}
