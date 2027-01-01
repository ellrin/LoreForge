import { instrument } from "./instruments";
import { landscape } from "./views";
import { teachingChart } from "./charts";
import type { Group } from "three";
import type {
  ArtInteriorBuildResult,
  ArtInteriorRoomBounds,
  ArtThemeContext,
  CampusBuildingSpec,
} from "../../../../../contracts/types";
import { sketch, waveform } from "../materials";
import { roomShell } from "./shell";

export function buildComputeLabInterior(
  spec: CampusBuildingSpec,
  room: ArtInteriorRoomBounds,
  ctx: ArtThemeContext,
): ArtInteriorBuildResult<Group> {
  const r = roomShell(spec, room, ctx);
  const cs = spec.id === "dept-csie",
    fab = spec.id === "dept-photonics-semi";
  const {
    box,
    shape,
    panel,
    mount,
    footprint,
    person,
    finish,
    left,
    right,
    span,
    mid,
    sx,
    sz,
    sides,
    chair,
    books,
    lamp,
    table,
    plant,
    monitor,
    discussion,
  } = r;
  const { width } = room;
  // North stage, recessed display and liquid-cooled blades.
  box("slate", span, 4.75, 0.18, mid, 2.375, 0.16);

  for (const s of sides) {
    const offset = s < 0 ? left : right - 36;
    const wing = 7.2 + Math.abs(offset);
    const center = 18 + s * (10.6 + wing / 2);
    box("stone", wing, 4.72, 0.1, center, 2.36, 0.305);
    for (let j = 0; j < 9; j++) box("oak", 0.076, 4.62, 0.15, 18 + s * (10.75 + 0.21 * j), 2.31, 0.43);
  }
  mount((camera) => camera.z < 0.6 * sz);
  box("slate", 21, 0.13, 6.2, 18, 0.065, 4.3);
  box("oak", 21, 0.05, 6.2, 18, 0.155, 4.3);
  footprint(18, 4.3, 21, 6.2, false);
  mount();
  box("desk", 12.86, 4.38, 0.83, 18, 2.37, 1.715);
  box("steel", 12.68, 2.95, 0.05, 18, 2.865, 2.155);
  panel(
    spec.visualDiff.wallChart,
    () => teachingChart(spec.visualDiff.wallChart, spec.id),
    12.5,
    2.77,
    18,
    2.865,
    2.185,
  );
  box("accent", 12.86, 0.08, 0.28, 18, 1.35, 2.24);
  if (!fab)
    for (const s of sides) {
      for (let i = 0; i < 4; i++) {
        const x = 18 + s * (6.98 + i);
        box("desk", 0.96, 4.18, 0.65, x, 2.27, 1.65);
        for (let j = 0; j < 15; j++) {
          const y = 0.47 + j * 0.25;
          box("slate", 0.81, 0.207, 0.09, x, y, 2.02);
          for (let k = -2; k <= 2; k++) box("steel", 0.062, 0.11, 0.026, x + k * 0.094, y, 2.078);
          box("ice", 0.037, 0.024, 0.018, x + 0.31, y, 2.074);
          if (!(j % 3)) box("blue", 0.19, 0.042, 0.04, x - 0.284, y, 2.115);
        }
        for (const t of sides) {
          box("steel", 0.042, 4.18, 0.31, x + t * 0.459, 2.27, 2.13);
          shape("round", "blue", 0.052, 3.91, 0.052, x + t * 0.38, 2.28, 2.14);
        }
        box("glass", 0.876, 4.18, 0.025, x, 2.27, 2.24);
      }
    }
  mount((camera) => camera.z < 2.3 * sz);
  for (const s of sides) plant(18 + s * 12.6, 2.62, 1.42);
  // The stage footprint already covers the lectern.
  if (cs) {
    const lectern = 18 - 3.9;
    box("slate", 0.98, 0.08, 0.56, lectern, 0.22, 6.86);
    box("oak", 0.88, 0.86, 0.48, lectern, 0.69, 6.86);
    box("oak", 1.16, 0.07, 0.7, lectern, 1.155, 6.86);
    books(lectern + 0.28, 1.19, 6.86);
  } else if (!fab) {
    box("slate", 4, 0.68, 1.3, 18, 0.52, 6.2);
    for (const s of sides) monitor(18 + s * 0.52, 6.15, 0.86, 0, waveform);
  }
  mount();
  // West panorama. Cables occupy a second plane between the courtyard and glazing.
  panel(
    spec.visualDiff.windowView,
    () => landscape(spec.visualDiff.windowView),
    23.4,
    4.68,
    left + 0.15,
    2.36,
    12.1,
    Math.PI / 2,
  );
  if (cs) {
    for (const y of [1.7, 2.89]) box("slate", 0.41, 0.09, 14.2, left + 0.355, y, 12.1);
    for (const s of sides) {
      const p = 12.1 + s * 5.1;
      box("steel", 0.09, 3.99, 0.12, left + 0.52, 2, p);
      for (let i = 1; i <= 3; i++) {
        const run = -s * i * 1.55;
        shape(
          "beam",
          "inlay",
          0.052,
          0.052,
          Math.hypot(2.2, run),
          left + 0.52,
          2.8,
          p + run / 2,
          0,
          Math.atan2(2.2, run),
        );
      }
    }
  }
  box("glass", 0.032, 4.67, 23.4, left + 0.63, 2.36, 12.1);
  for (let z = 0.45; z < 24; z += 3.32) box("steel", 0.19, 4.75, 0.103, left + 0.73, 2.375, z);
  for (const y of [0.17, 4.53]) box("slate", 0.2, 0.22, 23.5, left + 0.73, y, 12.1);
  footprint(left + 0.44, 12.1, 0.8, 23.5, false);
  mount((camera) => camera.x < 0.86 * sx);
  for (const z of [8, 16]) {
    box("oak", 0.65, 0.39, 7.2, left + 1.21, 0.195, z);
    footprint(left + 1.21, z, 0.65, 7.2);
    for (let j = -2; j <= 2; j++) box("felt", 0.61, 0.097, 1.38, left + 1.21, 0.4385, z + j * 1.43);
    books(left + 1.23, 0.487, z + 1.1);
  }
  plant(left + 1.4, 21);
  if (cs) discussion(11, 11.5);
  else {
    instrument(r, 11.62, 11.16);
    if (!fab) instrument(r, 24.38, 11.16);
  }
  discussion(9.85, 18.57);
  footprint(5.7, 11.7, 0.74, 2.12);
  for (const s of sides) {
    box("steel", 0.74, 0.09, 0.1, 5.7, 0.045, 11.7 + s);
    box("steel", 0.06, 1.98, 0.06, 5.7, 1.08, 11.7 + s);
  }
  box("glass", 0.035, 1.3, 1.95, 5.7, 1.4, 11.7);
  box("oak", 0.14, 0.04, 2, 5.7, 0.73, 11.7);
  const notes = panel("discussion", cs ? sketch : waveform, 1.84, 0.92, 5.723, 1.4, 11.7, Math.PI / 2);
  notes.material.transparent = true;
  notes.material.opacity = 0.78;

  // East pairs face west so the compiler output is legible from the aisle.
  for (const [x, z] of [
    [23.6, 11],
    [28.5, 11.2],
    [25.2, 18.7],
  ]) {
    if (!cs && !fab && x === 23.6) continue;
    table(x, z, 0.94, 2.4);
    for (const s of sides) {
      monitor(x + 0.13, z + s * 0.49, 0.76, -Math.PI / 2);
      chair(x - 1.02, z + s * 0.5, Math.PI / 2 + s * 0.12);
    }
    lamp(x + 0.09, z - 1);
    books(x - 0.17, 0.76, z + 0.997);
  }
  mount();
  box("plaster", 0.16, 4.75, 23.68, right - 0.2, 2.375, 12.1);
  box("oak", 0.28, 2.99, 7.92, right - 0.42, 2.865, 14.5);
  panel(
    "architecture",
    cs ? sketch : () => teachingChart(spec.visualDiff.wallChart, spec.id),
    7.68,
    2.77,
    right - 0.564,
    2.865,
    14.5,
    -Math.PI / 2,
  );
  box("steel", 0.5, 0.08, 7.9, right - 0.53, 4.4, 14.5);

  footprint(right - 0.43, 14.5, 0.36, 7.92, false);
  box("oak", 0.11, 3.45, 4.78, right - 0.335, 1.725, 7.8);
  footprint(right - 0.62, 7.8, 0.68, 4.78);
  const spines = ["slate", "clay", "plaster", "blue", "leaf", "felt"] as const;
  for (let i = 0; i < 8; i++) {
    const y = 0.06 + i * 0.48;
    box("oak", 0.55, 0.06, 4.78, right - 0.665, y, 7.8);
    if (i < 3)
      for (let j = 0; j < 8; j++) {
        const z = 5.735 + j * 0.59;
        box("slate", 0.5, 0.404, 0.565, right - 0.65, y + 0.232, z);
        box("steel", 0.04, 0.035, 0.21, right - 0.92, y + 0.32, z);
      }
    else if (i < 7)
      for (let j = 0; j < 47; j++) {
        const h = 0.26 + ((j * 7 + i) % 9) * 0.018;
        box(spines[(j * 5 + i) % 6], 0.35, h, 0.094, right - 0.69, y + 0.03 + h / 2, 5.5 + j * 0.1);
      }
  }
  mount((camera) => camera.x > width - sx);
  const bench = right - 1.6;
  table(bench, 20.8, 1.42, 4.15);
  chair(bench - 1.3, 21.75, 1.44);
  for (const z of [19.58, 21.8]) {
    box("steel", 1, 0.085, 0.94, bench, 0.8025, z);
    box("leaf", 0.96, 0.023, 0.88, bench, 0.8565, z);
    for (let j = -5; j <= 5; j++) {
      box("steel", 0.025, 0.18, 0.37, bench + j * 0.06, 0.958, z - 0.16);
      box("desk", 0.018, 0.1, 0.24, bench + j * 0.065, 0.918, z + 0.22);
    }
    for (const s of sides) {
      box(s > 0 ? "clay" : "blue", 0.047, 0.05, 0.81, bench + s * 0.41, 0.893, z);
      box(s > 0 ? "clay" : "blue", 0.22, 0.05, 0.05, bench + s * 0.324, 0.943, z + 0.34);
    }
  }
  box("desk", 0.53, 0.55, 1, bench + 0.18, 1.035, 20.7);
  panel("scope", waveform, 0.9, 0.45, bench - 0.09, 1.035, 20.7, -Math.PI / 2);
  for (let i = 0; i < 7; i++) box("slate", 0.54, 0.18, 3.8, right - 0.56, 0.87 + i * 0.21, 20.8);
  box("steel", 0.58, 0.76, 3.8, right - 0.58, 0.38, 20.8);
  footprint(right - 0.58, 20.8, 0.58, 3.8, false);

  // Low exhibits frame the entry without narrowing the carpet.
  for (const s of sides) {
    const x = 18 + s * 2.97;
    footprint(x, 20.24, 1.36, 2.48);
    box("slate", 1.23, 0.12, 2.34, x, 0.06, 20.24);
    box(s < 0 ? "oak" : "felt", 1.32, 0.62, 2.44, x, 0.43, 20.24);
    box("oak", 1.36, 0.06, 2.48, x, 0.77, 20.24);
    for (let j = -1; j <= 1; j++) {
      box("desk", 0.31, 0.055, 0.44, x + j * 0.34, 0.8275, 19.85);
      for (let k = 0; k < 5; k++)
        box("steel", 0.036, 0.22 + 0.06 * j, 0.32, x + j * 0.34 + (k - 2) * 0.054, 0.965 + j * 0.03, 19.85);
    }
    box("glass", 1.15, 0.41, 0.64, x, 1.005, 19.85);
    books(x - 0.29, 0.8, 20.76);
    if (s > 0) lamp(x - 0.45, 19.21, 0.8);
  }
  if (cs) plant(14.98, 18.23, 1.25);

  person("prof-lin", spec.visualDiff.npcRoleLabel, 10.1, 8.56, 0.88, "professor");
  person(
    "student-front1",
    "專題生品萱",
    cs || fab ? 24.85 : 26.08,
    cs || fab ? 10.28 : 8.55,
    -2.34,
    "student",
    "eecs-birch",
  );
  person("student-front2", "專題生承翰", 13.88, 13.54, -1.98);
  person("student-west1", "專題生小宇", 8.2, 16.87, 1.58, "student", "indigo");
  person("student-west2", "專題生沛晴", 11.86, 14.95, -1.05, "student", "mentor");
  person("ta-east1", "助教阿哲", right - 3.6, 10.18, 0.8, "engineer");
  person("student-east2", "專題生奕辰", 27.6, 18.21, 2.25);
  person("student-east3", "研究生思妤", right - 4, 20.2, 1.78, "student", "linen");
  return finish();
}
