import { electronicsBench, instrument } from "./instruments";
import { canvasMap, waveform } from "../materials";
import { teachingChart } from "./charts";
import { board } from "./prints";
import type { Room } from "./studios";

const q = Math.PI / 2;

export function engineering(r: Room, professor: string) {
  const { box, shape, footprint, monitor, chair, table, panel, sides, right, person } = r;
  function bay(x: number, z: number, w: number, d: number) {
    footprint(x, z, w, d);
    for (const s of sides) {
      for (let i = 0; i < Math.ceil(w); i++)
        box("oakTrim", 0.52, 0.004, 0.055, x + ((i + 0.5) * w) / Math.ceil(w) - w / 2, 0.012, z + s * (d / 2 + 0.27));
      for (let i = 0; i < Math.ceil(d); i++)
        box("oakTrim", 0.055, 0.004, 0.52, x + s * (w / 2 + 0.27), 0.012, z + ((i + 0.5) * d) / Math.ceil(d) - d / 2);
    }
  }
  const me = r.spec.id === "dept-me";
  person("faculty", professor, me ? 12.82 : 14.35, 13.32, -2.4, "professor");
  person("arm", "品萱", me ? 11.18 : 10.38, 12.85, 1.39, "student", "eecs-birch");
  person("dyno", "承翰", 24.09, 9.47, -0.86);
  person("lathe", me ? "工坊技師" : "實驗技師", 9.99, 16.19, -q, "engineer");
  person("cad", "沛晴", 5.36, 18.02, -1, "student", "linen");
  person("print", "思妤", 5.84, 20.29, -2.67, "student", "indigo");
  person("vice", "奕辰", 28.77, 16.63, q);
  person("mill", me ? "加工助教" : "實驗助教", 23.75, 13.02, 3, "mentor");

  if (r.spec.id === "dept-ee") {
    instrument(r, 11.45, 10.9);
    electronicsBench(r, 24.5, 11.25, 4.8, true);
    electronicsBench(r, 13.84, 18.18, 3.55, true);
    electronicsBench(r, 22.16, 18.18, 3.55, false);
    electronicsBench(r, 7, 14.4, 4.2, false);
    electronicsBench(r, 30.75, 14.4, 4.2, true);
    for (const x of [3.15, 31]) {
      table(x, 19.35, 2.8, 1.6);
      monitor(x, 19.35, 0.76, 0, () => teachingChart(r.spec.visualDiff.wallChart, r.spec.id));
    }
    return;
  }
  function gear(x: number, y: number, z: number, r: number) {
    shape("round", "steel", 2 * r, 0.12, 2 * r, x, y, z, 0, 0, q);
    shape("round", "desk", r, 0.15, r, x, y, z, 0, 0, q);
    for (let i = 0; i < 14; i++) {
      const a = (i * Math.PI) / 7;
      shape("beam", "steel", 0.12, 0.26 * r, 0.28 * r, x, y + r * Math.cos(a), z + r * Math.sin(a), 0, a);
    }
  }

  // Shoulder and elbow sit outside the diagram's viewing cone.
  if (r.spec.id === "dept-me") {
    bay(15, 10.6, 6.7, 3);
    box("slate", 6.7, 0.23, 3, 15, 0.115, 10.6);
    shape("round", "steel", 1.61, 0.19, 1.61, 13, 0.325, 10.6);
    shape("round", "orange", 1.33, 0.55, 1.33, 13, 0.69, 10.6);
    const joints = [
      [13, 1],
      [12.52, 2.69],
      [13.54, 2.84],
      [13.75, 1.45],
      [15.38, 1.19],
      [16.33, 1.27],
    ];
    joints.forEach(([x, y], i) => {
      const size = 0.72 - i * 0.078;
      shape("round", "desk", size, 0.78, size, x, y, 10.6, 0, q);
      for (const s of sides) {
        shape("round", "steel", size * 0.72, 0.08, size * 0.72, x, y, 10.6 + s * 0.39, 0, q);
        shape("round", "orange", size * 0.39, 0.09, size * 0.39, x, y, 10.6 + s * 0.4, 0, q);
        if (!i) continue;
        const [a, b] = joints[i - 1];
        box(
          "orange",
          Math.hypot(x - a, y - b),
          size * 0.84,
          0.21,
          (x + a) / 2,
          (y + b) / 2,
          10.6 + s * 0.22,
          Math.atan2(y - b, x - a),
        );
      }
    });
    for (const s of sides) box("steel", 0.11, 0.41, 0.16, 16.33 + s * 0.17, 1, 10.6);
    box("steel", 1.84, 0.54, 1.28, 16.5, 0.5, 10.6);
  } else instrument(r, 11.98, 10.86);
  // Keep the entire winding north of the east-facing camera's left frustum plane.
  const dx = 20.85,
    dz = 7.68;
  bay(dx, dz, 4.45, 2.72);
  box("desk", 4.45, 0.56, 2.72, dx, 0.28, dz);
  if (r.spec.id === "dept-ce") {
    // Paired bridge bearings and a low hydraulic load ram.
    for (const t of sides) {
      box("steel", 0.83, 0.46, 1.52, dx + t * 1.51, 0.79, dz);
      box("accent", 0.95, 0.075, 1.59, dx + t * 1.51, 1.04, dz);
    }
    for (const y of [1.13, 1.36]) box("brushed", 4.12, 0.088, 1.26, dx, y, dz);
    for (let i = -4; i <= 4; i++) box("steel", 0.084, 0.24, 1.16, dx + i * 0.48, 1.24, dz);
    shape("round", "orange", 0.59, 0.52, 0.59, dx, 0.82, dz);
  } else if (r.spec.id === "robotics-foundry") {
    for (let i = 0; i < 9; i++) {
      const h = 0.19 + 0.077 * (i % 5);
      box(i % 2 ? "steel" : "slate", 0.47, h, 2.6, dx + (i - 4) * 0.49, 0.56 + h / 2, dz);
      box("orange", 0.46, 0.05, 2.61, dx + (i - 4) * 0.49, 0.585 + h, dz);
    }
  } else {
    for (let i = 0; i < 15; i++) box("steel", 4.45, 0.1, 0.15, dx, 0.61, dz - 1.26 + i * 0.18);
    shape("round", "steel", 0.24, 3.63, 0.24, dx, 1.02, dz, 0, 0, q);
    for (let j = 0; j < 14; j++) shape("round", "orange", 0.7, 0.063, 0.7, dx - 0.03 + j * 0.079, 1.02, dz, 0, 0, q);
    for (const x of [dx - 1.24, dx + 1.51]) {
      box("slate", 1, 0.74, 1.08, x, 1.03, dz);
      for (let j = -3; j <= 3; j++) box("steel", 0.071, 0.58, 0.14, x + j * 0.12, 1.03, dz + 0.57);
    }
    box("desk", 1.04, 0.61, 0.19, dx + 1.51, 1.03, dz + 0.72);
    panel("dyno", waveform, 0.94, 0.47, dx + 1.51, 1.03, dz + 0.82);
  }
  if (!me) {
    if (r.spec.id === "dept-ce") civil(r);
    else robotics(r);
    return;
  }
  // West machine line, with the lathe axis parallel to the window.
  bay(8.1, 14.6, 2.03, 5.4);
  for (const z of [12.62, 16.55]) box("denim", 1.83, 0.86, 1.29, 8.1, 0.43, z);
  box("slate", 2.03, 0.19, 5.4, 8.1, 0.955, 14.6);
  for (const s of sides) shape("round", "steel", 0.14, 4.97, 0.14, 8.1 + s * 0.41, 1.11, 14.6, 0, q);
  box("denim", 1.49, 1.04, 1.22, 8.1, 1.57, 12.65);
  for (let j = 0; j < 3; j++)
    shape("round", j ? "steel" : "desk", 0.83 - j * 0.15, 0.14, 0.83 - j * 0.15, 8.1, 1.65, 13.32 + j * 0.14, 0, q);
  shape("round", "steel", 0.21, 2.31, 0.21, 8.1, 1.65, 14.81, 0, q);
  box("slate", 1.12, 0.54, 0.81, 8.1, 1.38, 16.27);
  shape("round", "denim", 0.4, 1, 0.4, 8.1, 1.65, 16.32, 0, q);
  box("steel", 0.64, 0.4, 0.58, 8.66, 1.34, 14.75);
  gear(8.99, 1.28, 14.75, 0.24);
  bay(9.6, 8.45, 1.79, 1.91);
  box("desk", 1.79, 0.15, 1.91, 9.6, 0.075, 8.45);
  shape("round", "steel", 0.28, 2.62, 0.28, 9.6, 1.45, 7.91);
  box("denim", 0.93, 0.61, 1.49, 9.6, 2.77, 8.42);
  shape("round", "steel", 0.26, 0.68, 0.26, 9.6, 2.15, 8.87);
  shape("round", "desk", 0.08, 0.52, 0.08, 9.6, 1.61, 8.87);
  box("slate", 1.38, 0.15, 1.49, 9.6, 1.14, 8.59);
  table(3.4, 19.35, 1.48, 5.5);
  chair(4.78, 19.35, -q);
  for (const s of sides)
    monitor(3.21, 19.35 + s * 0.43, 0.76, q, () => teachingChart(r.spec.visualDiff.wallChart, r.spec.id));
  box("steel", 0.54, 0.04, 0.04, 3.58, 0.78, 20.52);
  for (const s of sides) box("steel", 0.036, 0.04, 0.23, 3.58 + s * 0.12, 0.78, 20.59);
  gear(3.55, 1.04, 21.38, 0.25);
  for (const y of [0.85, 2.14]) box("desk", 1.16, 0.18, 1.27, 3.4, y, 17.54);
  for (const s of sides) for (const t of sides) box("steel", 0.07, 1.16, 0.07, 3.4 + s * 0.51, 1.5, 17.54 + t * 0.54);
  shape("round", "clay", 0.49, 0.32, 0.49, 3.4, 1.1, 17.54);
  shape("round", "slate", 0.2, 0.67, 0.2, 3.4, 1.72, 17.54);

  // Machining centres have a real open volume behind the safety glazing.
  function cnc(x: number, z: number) {
    bay(x, z, 3.2, 3.87);
    box("slate", 3.2, 0.77, 3.87, x, 0.385, z);
    box("stone", 3.2, 0.42, 3.87, x, 3.13, z);
    box("desk", 0.45, 2.15, 3.87, x + 1.37, 1.845, z);
    for (const s of sides) {
      for (const y of [1, 2.74]) box("stone", 3.2, 0.46, 0.43, x, y, z + s * 1.72);
      for (const t of sides) box("stone", 0.52, 1.3, 0.43, x + t * 1.34, 1.86, z + s * 1.72);
      box("glass", 0.056, 2.15, 1.48, x - 1.49, 1.845, z + s * 0.75);
      box("steel", 0.08, 0.81, 0.06, x - 1.56, 1.78, z + s * 0.11);
      for (const t of sides) box("desk", 0.092, 1.55, 0.07, x - 0.17 + t * 0.98, 1.88, z + s * 1.946);
      box("mirror", 1.92, 1.34, 0.05, x - 0.17, 1.88, z + s * 1.946);
    }
    box("denim", 1, 0.55, 1.09, x, 2.65, z);
    shape("round", "steel", 0.51, 0.5, 0.51, x, 2.14, z);
    shape("round", "desk", 0.16, 0.48, 0.16, x, 1.66, z);
    box("steel", 1.74, 0.27, 2.42, x, 0.905, z);
    box("desk", 0.24, 1.09, 0.76, x - 1.57, 1.9, z + 1.51);
    panel("mill", waveform, 0.63, 0.42, x - 1.7, 2.14, z + 1.51, -q);
    for (let j = -2; j <= 2; j++)
      box(j === 2 ? "enamel" : "steel", 0.06, 0.11, 0.08, x - 1.71, 1.63, z + 1.5 + j * 0.12);
  }
  cnc(26.5, 11.7);
  cnc(30.8, 7.1);
  bay(30.7, 16.52, 1.84, 6.14);
  box("desk", 1.84, 0.23, 6.14, 30.7, 1, 16.52);
  for (const s of sides) {
    box("slate", 1.59, 0.9, 1.11, 30.7, 0.45, 16.52 + s * 2.28);
    const z = 16.52 + s * 1.8;
    box("denim", 1.13, 0.25, 1.04, 30.53, 1.24, z);
    for (const t of sides) box("steel", 0.18, 0.36, 0.95, 30.52 + t * 0.3, 1.49, z);
    shape("round", "steel", 0.13, 1.42, 0.13, 30.36, 1.27, z, 0, 0, q);
    box("steel", 0.055, 0.64, 0.055, 29.65, 1.27, z);
  }
  const wall = right - 0.48;
  footprint(wall - 0.16, 14.7, 0.7, 11, false);
  box("desk", 0.26, 3.06, 10.96, wall, 2.46, 14.7);
  for (let j = 0; j < 38; j++)
    for (let i = 0; i < 11; i++) box("felt", 0.02, 0.052, 0.052, wall - 0.14, 1.22 + i * 0.25, 9.59 + j * 0.27);
  for (let i = 0; i < 8; i++) {
    const z = 10 + i * 0.51;
    box("steel", 0.12, 1.39 - i * 0.1, 0.12, wall - 0.24, 2.38, z);
    for (const t of sides) box("steel", 0.14, 0.27, 0.085, wall - 0.24, 3.13 - i * 0.05, z + t * 0.12);
    box("steel", 0.14, 0.09, 0.31, wall - 0.24, 3 - i * 0.05, z);
  }
  gear(wall - 0.28, 2.74, 14.9, 0.7);
  gear(wall - 0.28, 2.12, 15.93, 0.4);
  box("steel", 0.12, 1.56, 0.09, wall - 0.26, 2.52, 16.84);
  for (const y of [2.54, 3]) box("steel", 0.12, 0.08, 0.49, wall - 0.26, y, 16.99);
  panel("mechanics", () => board("engineering-lab"), 2.62, 1.63, wall - 0.21, 2.68, 18.69, -q);
  box("steel", 0.09, 0.19, 0.52, wall - 0.25, 3.49, 18.69);

  for (const s of sides) {
    const x = 18 + s * 4.27;
    bay(x, 18.78, 1.48, 2.16);
    for (const a of sides)
      for (const b of sides) shape("round", "desk", 0.21, 0.12, 0.21, x + a * 0.56, 0.105, 18.78 + b * 0.87, 0, 0, q);
    box("desk", 1.48, 0.97, 2.16, x, 0.67, 18.78);
    for (let j = 0; j < 5; j++) {
      box("enamel", 1.47, 0.157, 2.19, x, 0.31 + j * 0.18, 18.78);
      box("steel", 1.16, 0.03, 2.22, x, 0.36 + j * 0.18, 18.78);
    }
    for (const t of sides)
      for (let j = 0; j < 5; j++) {
        box("enamel", 0.032, 0.157, 1.91, x + t * 0.748, 0.31 + j * 0.18, 18.78);
        box("steel", 0.042, 0.03, 1.54, x + t * 0.772, 0.36 + j * 0.18, 18.78);
      }
    gear(x, 1.39, 18.77, 0.21);
  }
  // A wheeled measurement console between the two main work bays.
  bay(22.85, 15.46, 1.6, 1.34);
  box("slate", 1.58, 0.97, 1.31, 22.85, 0.49, 15.46);
  box("steel", 1.6, 0.075, 1.34, 22.85, 1.01, 15.46);
  box("desk", 1.18, 0.61, 0.55, 22.85, 1.36, 15.31);
  panel("meter", waveform, 0.77, 0.45, 22.72, 1.37, 15.59);
  for (const y of [1.22, 1.48]) shape("round", "steel", 0.13, 0.08, 0.13, 23.26, y, 15.61, 0, q);
  for (let j = 0; j < 5; j++) box("steel", 1.17, 0.035, 0.05, 22.85, 0.22 + j * 0.15, 16.13);
}

function civil({ box, shape, footprint, sides, panel }: Room) {
  // Compression specimens on a two-tier trolley.
  const x = 14.35,
    z = 18.35;
  footprint(x, z, 2.28, 1.4);
  for (const a of sides)
    for (const b of sides) {
      shape("round", "desk", 0.26, 0.13, 0.26, x + a, 0.13, z + b * 0.54, 0, 0, q);
      box("steel", 0.08, 0.98, 0.08, x + a, 0.71, z + b * 0.54);
    }
  for (const y of [0.28, 1.04]) {
    box("slate", 2.28, 0.12, 1.4, x, y, z);
    for (let j = -1; j <= 1; j++)
      for (const s of sides) {
        const u = x + j * 0.61,
          v = z + s * 0.3;
        shape("round", "paving", 0.42, 0.63, 0.42, u, y + 0.375, v);
        shape("round", "cotton", 0.43, 0.09, 0.43, u, y + 0.48, v);
      }
  }
  // Three splayed legs and a transiting telescope in a yellow yoke.
  footprint(21.42, 18.4, 1.82, 1.82);
  for (let j = 0; j < 3; j++) {
    const a = (2 * Math.PI * j) / 3;
    shape("beam", "amber", 0.12, 1.84, 0.12, 21.42 + 0.36 * Math.sin(a), 0.871, 18.4 + 0.36 * Math.cos(a), a, -0.4);
  }
  shape("round", "desk", 0.54, 0.14, 0.54, 21.42, 1.75, 18.4);
  for (const s of sides) box("amber", 0.14, 0.58, 0.42, 21.42 + s * 0.23, 2.1, 18.4);
  shape("round", "amber", 0.38, 0.72, 0.38, 21.42, 2.18, 18.4, 0, q);
  shape("round", "desk", 0.28, 0.82, 0.28, 21.42, 2.18, 18.4, 0, q);
  shape("round", "mirror", 0.21, 0.03, 0.21, 21.42, 2.18, 18.82, 0, q);
  footprint(23.35, 17.82, 1.54, 1.2);
  box("oak", 1.54, 0.88, 1.2, 23.35, 0.44, 17.82);
  for (let j = -2; j <= 2; j++)
    for (const s of sides) {
      const h = 0.58 + 0.16 * ((j + 3 + s) % 3);
      shape("round", s > 0 ? "blue" : "cotton", 0.24, h, 0.24, 23.35 + j * 0.27, 0.88 + h / 2, 17.82 + s * 0.24);
      shape("round", "desk", 0.13, 0.01, 0.13, 23.35 + j * 0.27, 0.88 + h, 17.82 + s * 0.24);
    }
  for (const u of [7, 26.8]) {
    footprint(u, 14.2, 3.5, 1.6);
    for (const s of sides) for (const t of sides) box("slate", 0.13, 2.6, 0.13, u + s * 1.67, 1.3, 14.2 + t * 0.71);
    for (const y of [0.12, 0.94, 1.76]) {
      box("steel", 3.5, 0.1, 1.6, u, y, 14.2);
      for (const v of [-1, -0.35, 0.3]) {
        for (const t of [0.1, 0.63]) box("brushed", 0.51, 0.1, 1.4, u + v, y + t, 14.2);
        box("brushed", 0.1, 0.44, 1.4, u + v, y + 0.365, 14.2);
      }
      for (let i = 0; i < 4; i++) shape("round", "clay", 0.12, 1.56, 0.12, u + 0.78 + i * 0.16, y + 0.11, 14.2, 0, q);
    }
  }
  box("blue", 1.3, 0.61, 0.04, 23.35, 0.48, 18.43);
  panel("plans", () => teachingChart("truss-stress-diagram", "dept-ce"), 1.27, 0.57, 23.35, 0.48, 18.46);
}

function robotics({ box, shape, footprint, panel, sides }: Room) {
  for (const x of [14.42, 26.7]) {
    const z = x < 18 ? 18.48 : 11.4;
    footprint(x, z, 2.7, 1.58);
    box("desk", 2.7, 0.71, 1.58, x, 0.355, z);
    box("amber", 2.7, 0.07, 1.58, x, 0.745, z);
    for (let j = -1; j <= 1; j++) {
      const u = x + j * 0.86;
      box("brushed", 0.8, 0.24, 1.46, u, 0.9, z);
      box("desk", 0.7, 0.64, 1.05, u, 1.34, z);
      for (const s of sides) box("amber", 0.07, 0.16, 0.08, u + s * 0.21, 1.74, z);
      box("amber", 0.49, 0.07, 0.08, u, 1.83, z);
      for (let i = 0; i < 4; i++)
        box(i <= j + 2 ? "warm" : "slate", 0.094, 0.16, 0.04, u - 0.2 + i * 0.13, 1.34, z + 0.54);
    }
  }
  footprint(21.85, 18, 2.6, 1.66);
  box("brushed", 2.6, 0.96, 1.66, 21.85, 0.48, 18);
  box("amber", 2.6, 0.08, 1.66, 21.85, 1, 18);
  box("desk", 2.26, 1.26, 0.1, 21.85, 1.67, 17.31);
  panel(
    "calibration",
    () =>
      canvasMap(720, 400, (c) => {
        c.fillStyle = "#e6e3d7";
        c.fillRect(0, 0, 720, 400);
        c.fillStyle = "#13202b";
        for (let j = 0; j < 45; j++) if (j % 2) c.fillRect((j % 9) * 80, Math.floor(j / 9) * 80, 80, 80);
      }),
    2.16,
    1.2,
    21.85,
    1.67,
    17.37,
  );
  shape("round", "desk", 0.57, 0.42, 0.57, 21.85, 1.25, 18.32);
  box("slate", 1.24, 0.41, 0.42, 21.85, 1.66, 18.32);
  for (const s of sides) {
    shape("round", "amber", 0.32, 0.12, 0.32, 21.85 + s * 0.41, 1.66, 18.55, 0, q);
    shape("round", "desk", 0.24, 0.14, 0.24, 21.85 + s * 0.41, 1.66, 18.57, 0, q);
  }
  for (const x of [7.1, 31]) {
    const facing = x < 18 ? 1 : -1;
    footprint(x, 15.6, 1.6, 3.45);
    box("desk", 1.4, 2.72, 3.45, x - facing * 0.1, 1.36, 15.6);
    for (let i = -1; i <= 1; i++)
      for (const y of [0.5, 1.36, 2.22]) {
        const v = 15.6 + i * 1.1;
        box("brushed", 0.09, 0.8, 1.04, x + facing * 0.64, y, v);
        shape("round", "steel", 0.56, 0.13, 0.56, x + facing * 0.72, y, v, 0, 0, q);
        shape("round", "desk", 0.34, 0.15, 0.34, x + facing * 0.72, y, v, 0, 0, q);
        box("amber", 0.03, 0.08, 0.12, x + facing * 0.69, y + 0.28, v + 0.39);
      }
  }
}
