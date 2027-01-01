import { canvasMap } from "../materials";
import { chart, timeline } from "./prints";
import type { Room } from "./studios";

const q = Math.PI / 2;
const toys = ["clay", "denim", "leaf", "birch"] as const;

export function observation(r: Room, professor: string) {
  const { box, shape, panel, footprint, chair, monitor, table, books, lamp, shelf, sides, person, left, right, plant } = r;
  // Separate perimeter footprints leave real floor for the observer and a west doorway.
  footprint(10.9, 3, 8, 0.24, false);
  box("desk", 8, 3.83, 0.24, 10.9, 1.915, 3);
  box("birch", 8.06, 0.26, 6.24, 10.9, 3.92, 5.99);
  for (const s of sides) {
    const x = 10.9 + s * 3.88,
      d = s < 0 ? 3.99 : 5.72;
    footprint(x, 8.85 - d / 2, 0.24, d, false);
    box("oak", 0.24, 3.8, d, x, 1.9, 8.85 - d / 2);
  }
  footprint(10.9, 9.02, 8, 0.32, false);
  box("oak", 8, 0.73, 0.32, 10.9, 0.365, 9.02);
  box("walnut", 8, 0.48, 0.33, 10.9, 3.56, 9.02);
  box("mirror", 7.67, 2.58, 0.05, 10.9, 2.025, 9);
  for (const s of sides) {
    box("birch", 0.29, 3.81, 0.44, 10.9 + s * 3.82, 1.905, 9.04);
    box("desk", 0.1, 2.62, 0.2, 10.9 + s * 2.52, 2.03, 9.04);
  }
  box("birch", 7.99, 0.12, 0.53, 10.9, 0.76, 9.04);
  shape("round", "enamel", 0.19, 0.1, 0.19, 14.18, 3.56, 9.21, 0, q);
  table(10.5, 7.93, 4.13, 0.94);
  box("oak", 4.12, 0.31, 0.93, 10.5, 0.915, 7.93);
  for (const s of sides) monitor(10.47 + s * 0.49, 7.9, 1.07, 0, timeline);
  lamp(12.11, 7.94, 1.07);
  for (const s of sides) {
    box("walnut", 2.41, 1.58, 0.08, 10.95 + s * 1.28, 2.38, 3.16);
    panel("coding", timeline, 2.26, 1.42, 10.95 + s * 1.28, 2.38, 3.21);
    box("warm", 0.58, 0.17, 0.15, 10.95 + s * 3.1, 2.63, 3.26);
  }
  person("observer", "觀察研究員", 8.65, 6.67, 0.63, "mentor");
  person("notes", "沛晴", 11.58, 10.25, 1.84, "student", "linen");

  // A tripod records the play table from the side, leaving the north chart visible.
  footprint(14.45, 10.66, 1.24, 1.24);
  for (let i = 0; i < 3; i++) {
    const a = (i * Math.PI * 2) / 3;
    shape("beam", "desk", 0.056, 1.64, 0.056, 14.45 + 0.26 * Math.sin(a), 0.787, 10.66 + 0.26 * Math.cos(a), a, -0.323);
  }
  const yaw = Math.atan2(4.55, -2.16);
  shape("beam", "desk", 0.39, 0.33, 0.58, 14.45, 1.68, 10.66, yaw);
  shape("round", "slate", 0.27, 0.33, 0.27, 14.82, 1.68, 10.48, yaw, q);
  box("enamel", 0.055, 0.05, 0.05, 14.49, 1.76, 10.87);
  for (let i = 0; i < 5; i++)
    for (let j = 0; j < 3; j++)
      box((i + j) % 3 ? "linen" : "apricot", 1.69, 0.035, 1.94, 17.22 + i * 1.7, 0.022, 6.55 + j * 1.96);
  footprint(19, 8.5, 2.67, 2.67);
  shape("round", "birch", 2.67, 0.13, 2.67, 19, 0.56, 8.5);
  shape("round", "oak", 0.84, 0.48, 0.84, 19, 0.27, 8.5);
  for (let i = 0; i < 4; i++)
    for (let j = 0; j <= i; j++)
      shape(i === 2 ? "round" : "beam", toys[i], 0.39, 0.22, 0.39, 19 + (j - i / 2) * 0.41, 1.395 - i * 0.22, 8.5);
  for (const s of sides) {
    const x = 19 + s * 1.87;
    footprint(x, 8.5, 0.76, 0.78);
    for (const t of sides) for (const v of sides) box("birch", 0.062, 0.32, 0.062, x + t * 0.26, 0.19, 8.5 + v * 0.26);
    shape("round", "apricot", 0.73, 0.103, 0.73, x, 0.398, 8.5);
    shape("oval", "birch", 0.14, 0.57, 0.68, x + s * 0.31, 0.62, 8.5);
  }
  for (let i = 0; i < 5; i++) box(toys[i % 4], 0.46, 0.42, 0.46, 21.69 + i * 0.47, 0.25, 10.59);
  function cubbies(x: number, z: number) {
    footprint(x, z, 0.91, 4.21);
    for (const y of [0.065, 0.61, 1.17]) box("birch", 0.9, 0.094, 4.2, x, y, z);
    for (let i = -2; i <= 2; i++) box("birch", 0.9, 1.12, 0.075, x, 0.56, z + i * 1.03);
    for (let j = 0; j < 4; j++) {
      const v = z - 1.55 + j * 1.03;
      shape("round", "oak", 0.73, 0.29, 0.73, x, 0.257, v);
      for (let i = -1; i <= 1; i++) box(toys[(j + i + 1) % 4], 0.32, 0.27, 0.14, x, 0.4, v + i * 0.17);
      shape("round", "oak", 0.55, 0.055, 0.55, x, 0.69, v);
      for (let i = 0; i < 4; i++)
        shape("round", toys[(i + j) % 4], 0.52 - i * 0.085, 0.091, 0.52 - i * 0.085, x, 0.765 + i * 0.092, v);
      shape("round", "birch", 0.93, 0.095, 0.93, x, 1.17, v);
    }
  }
  cubbies(8.46, 11.94);
  cubbies(26.43, 9.65);
  cubbies(right - 1, 9.7);
  shelf(left + 1.58, 9.8, 2);
  shelf(left + 1.58, 20.41, 2);
  footprint(left + 1.54, 15.12, 1.18, 6.28);
  box("birch", 1.18, 0.37, 6.28, left + 1.54, 0.185, 15.12);
  for (let i = -2; i <= 2; i++) {
    shape("oval", "linen", 1.32, 0.31, 1.55, left + 1.54, 0.46, 15.12 + i * 1.22);
    shape("oval", i % 2 ? "apricot" : "denim", 0.33, 0.8, 1.37, left + 1.1, 0.74, 15.12 + i * 1.22);
  }
  footprint(6.55, 15.37, 2.42, 2.42);
  shape("round", "birch", 2.42, 0.1, 2.42, 6.55, 0.71, 15.37);
  shape("round", "oak", 0.65, 0.66, 0.65, 6.55, 0.33, 15.37);
  books(6.55, 0.76, 15.37);
  for (const s of sides) chair(6.55, 15.37 + s * 1.81, s > 0 ? Math.PI : 0);
  person("faculty", professor, 4.68, 13.92, 1.53, "professor");
  person("reader", "品萱", 8.52, 16.38, -q, "student", "eecs-birch");
  person("record", "承翰", 15.62, 7.07, 1.15);
  person("test", "思妤", 9.67, 11.34, 0.13, "student", "indigo");
  // Offset the east sorting station to leave space for shared reading.
  for (const s of sides) {
    const x = 18 + s * 5.03,
      z = s < 0 ? 15.34 : 12.95;
    footprint(x, z, 2.36, 1.27);
    box("birch", 2.36, 0.105, 1.27, x, 0.59, z);
    for (const t of sides) box("oak", 0.14, 0.54, 1.09, x + t * 0.97, 0.27, z);
    for (let j = 0; j < 4; j++) {
      const u = x - 0.8 + j * 0.53;
      if (s < 0) {
        box("oak", 0.44, 0.18, 0.65, u, 0.73, z);
        for (let i = -1; i <= 1; i++) box(toys[i + 1], 0.35, 0.38, 0.065, u, 0.91, z + i * 0.13);
      } else {
        shape("round", "oak", 0.08, 0.63, 0.08, u, 0.95, z);
        for (let i = 0; i <= j; i++) shape("round", toys[i], 0.4 - i * 0.05, 0.12, 0.4 - i * 0.05, u, 0.71 + i * 0.12, z);
        shape("oval", "clay", 0.13, 0.13, 0.13, u, 1.28, z);
      }
    }
  }
  plant(left + 3.46, 19, 1.42);

  const rug = panel("reading-rug", () => canvasMap(640, 512, c => {
    c.beginPath();
    c.roundRect(2, 2, 636, 508, 88);
    c.fillStyle = "#e3ccb0";
    c.fill();
    c.beginPath();
    c.roundRect(19, 19, 602, 474, 73);
    c.strokeStyle = "#c4a888";
    c.lineWidth = 5;
    c.stroke();
  }), 5, 4, 24.5, 0.012, 15.65);
  rug.rotation.x = -q;
  rug.material.alphaTest = 0.5;
  const tx = 23.8, tz = 15.61;
  footprint(tx, tz, 2.08, 2.08);
  shape("round", "oak", 0.72, 0.51, 0.72, tx, 0.255, tz);
  shape("round", "birch", 2.08, 0.11, 2.08, tx, 0.565, tz);
  for (const s of sides) {
    const z = tz + s * 1.48;
    footprint(tx, z, 0.68, 0.68);
    shape("round", "oak", 0.42, 0.3, 0.42, tx, 0.15, z);
    shape("round", "birch", 0.68, 0.085, 0.68, tx, 0.3425, z);
    shape("oval", "birch", 0.68, 0.1, 0.68, tx, 0.36, z);
    box("leaf", 0.54, 0.04, 0.37, tx - 0.37, 0.64, tz + s * 0.19);
    box("linen", 0.51, 0.035, 0.34, tx - 0.37, 0.6775, tz + s * 0.19);
    shape("round", s < 0 ? "clay" : "denim", 0.19, 0.006, 0.19, tx - 0.34, 0.698, tz + s * 0.19);
  }
  for (let i = 0; i < 3; i++)
    box(toys[i], 0.31, 0.28, 0.31, tx + 0.35, 0.76 + (i === 2 ? 0.28 : 0), tz + (i === 2 ? 0 : i * 0.33 - 0.165));
  person("fieldnotes", "觀察研究生", 25.53, 16.78, -2.11, "student", "fieldnotes");

  const x = right - 1;
  // Echo two milestones from the teaching chart in framed, square prints.
  const milestones = chart("observation-lab");
  for (const s of sides) {
    const z = 15.52 + s * 5.7;
    for (let j = -9; j <= 9; j++)
      box("birch", 0.085, 3.16, 0.17, right - 0.32, 2.96, z + j * 0.22);
    box("oak", 0.12, 2.23, 2.23, right - 0.43, 2.86, z);
    panel("milestone" + s, () => canvasMap(768, 768, c => {
      c.drawImage(milestones.image, s < 0 ? 0 : 2304, 0, 768, 768, 0, -80, 768, 768);
      c.fillStyle = "#e5e1cf";
      c.fillRect(0, 0, 768, 114);
      c.fillRect(0, 684, 768, 84);
    }), 2.06, 2.06, right - 0.5, 2.86, z, -q);
  }
  milestones.dispose();
  for (let j = -16; j <= 16; j++)
    box("birch", 0.13, 0.94, 0.17, x - 0.41, 4.08, 15.52 + j * 0.215);
  footprint(x, 15.52, 1.3, 7.14, false);
  box("walnut", 0.18, 3.69, 7.12, x + 0.56, 1.845, 15.52);
  // The two glass leaves look into a narrow assessment bay with test objects.
  box("denim", 0.08, 2.57, 6.86, x + 0.41, 2.19, 15.52);
  box("birch", 0.59, 0.13, 6.82, x + 0.03, 1.44, 15.52);
  for (let j = 0; j < 3; j++) {
    const z = 13.25 + j * 2.27;
    box("linen", 0.055, 1.49, 1.98, x + 0.33, 2.42, z);
    for (let i = 0; i <= j; i++) {
      for (let k = 0; k <= i; k++)
        box(toys[(i + j) % 4], 0.34, 0.36, 0.36, x + 0.01, 1.69 + (j - i) * 0.36, z + (k - i / 2) * 0.39);
    }
    shape("oval", "clay", 0.33, 0.38, 0.38, x + 0.01, 1.7 + (j + 1) * 0.36, z);
    for (const t of sides) box("walnut", 0.76, 2.56, 0.07, x, 2.19, z + t * 1.13);
  }
  for (const offset of [-0.47, -0.29]) box("glass", 0.045, 2.52, 6.86, x + offset, 2.19, 15.52);
  for (const y of [0.86, 3.52]) box("birch", 1.13, 0.18, 7.12, x, y, 15.52);
  box("birch", 0.96, 0.82, 7.12, x, 0.41, 15.52);
  for (const t of [-1, 1]) box("birch", 1.11, 3.5, 0.14, x, 1.75, 15.52 + t * 3.48);
  table(32.96, 15.52, 1.52, 6.65);
  for (const s of sides) {
    chair(31.59, 15.52 + s * 1.41, q);
    for (const j of [-0.43, 0.43]) monitor(33.19, 15.52 + s * 1.41 + j, 0.76, -q, timeline);
    books(32.83, 0.76, 15.52 + s * 2.68);
  }
  shape("round", "desk", 0.34, 0.05, 0.34, 32.62, 0.785, 15.52);
  shape("round", "steel", 0.04, 0.29, 0.04, 32.62, 0.955, 15.52);
  shape("oval", "felt", 0.19, 0.25, 0.19, 32.62, 1.2, 15.52);
  person("coding", "奕辰", 30.45, 14.11, q);
  person("research", "研究助理", 31.2, 15.55, 2.23, "mentor");
}
