import { laboratory, instrument } from "./instruments";
import { landscape } from "./views";
import { teachingChart } from "./charts";
import type { ArtInteriorRoomBounds, ArtThemeContext, CampusBuildingSpec } from "../../../../../contracts/types";
import { collegeStyleOf } from "./collegeThemes";
import { seminar, type Studio } from "./prints";
import { roomShell } from "./shell";
import { engineering } from "./workshop";
import { observation } from "./observation";

export type Room = ReturnType<typeof roomShell>;
const quarter = Math.PI / 2;

function lecture(r: Room, professor: string) {
  const { box, shape, panel, footprint, books, lamp, tier, left, right, sides, person } = r;
  footprint(18, 4, 19.8, 5.8);
  box("walnut", 19.8, 0.11, 5.8, 18, 0.055, 4);
  box("oak", 19.1, 0.11, 5.38, 18, 0.165, 3.79);

  box("walnut", 15.92, 0.12, 0.55, 18, 4.33, 0.54);
  box("warm", 15.57, 0.036, 0.085, 18, 4.26, 0.74);
  for (let i = 0; i < 7; i++) box("linen", 0.1, 0.025, 0.026, 15 + i * 0.18, 1.363, 0.68);
  box("walnut", 2.46, 0.91, 0.84, 11.87, 0.675, 5.21);
  for (let i = -8; i <= 8; i++) box("oak", 0.069, 0.82, 0.06, 11.87 + i * 0.136, 0.68, 5.65);
  box("oak", 2.72, 0.085, 1, 11.87, 1.17, 5.21);
  box("steel", 0.62, 0.026, 0.37, 11.38, 1.23, 5.26);
  box("desk", 0.62, 0.34, 0.034, 11.38, 1.41, 5.43);
  box("ice", 0.085, 0.042, 0.012, 11.38, 1.42, 5.452);
  lamp(10.77, 5.2, 1.213);
  box("acoustic", 1.62, 0.26, 1.11, 18, 4.43, 13.4);
  box("slate", 1.15, 0.22, 0.84, 18, 4.21, 13.4);
  shape("round", "glass", 0.19, 0.13, 0.19, 18, 4.21, 12.95, 0, quarter);
  if (r.spec.id === "dept-math") instrument(r, 26.53, 5, 0.22);
  person("faculty", professor, 9.1, 6.04, 0.6, "professor", undefined, 0.22);
  box("walnut", 0.23, 1.38, 23, left + 0.68, 0.69, 12.1);
  for (let i = 0; i < 32; i++) box("oak", 0.08, 1.26, 0.65, left + 0.82, 0.69, 1 + i * 0.71);
  for (const s of sides) {
    // Cross aisle on the two side sight lines. Set the rear corners back for the lobby.
    footprint(18 + s * 7.82, 11.05, 10.88, 4.8);
    footprint(18 + s * 7.82, 18.25, 10.88, 4.8);
    footprint(18 + s * 9.42, 21.85, 7.68, 2.4);
    for (let i = 0; i < 5; i++) {
      const z = 9.85 + i * 2.4 + (i >= 2 ? 2.4 : 0),
        rise = 0.075 + i * 0.111;
      box("felt", i === 4 ? 7.68 : 10.88, rise, 2.4, 18 + s * (i === 4 ? 9.42 : 7.82), rise / 2, z);
      box("oak", 1.14, 0.035, 2.38, 18 + s * 12.69, rise + 0.0175, z);
      for (let j = i === 4 ? 1 : 0; j < 3; j++)
        tier(18 + s * (4.04 + j * 3.21), z + 0.27 - j * j * 0.094, rise, s * j * 0.063);
    }
  }
  footprint(right - 1, 12.1, 1.65, 23.6, false);
  for (let j = 0; j < 60; j++) {
    const z = 0.6 + j * 0.39,
      d = 0.37 + 0.93 * Math.sin((Math.PI * j) / 59);
    box(j % 3 ? "oak" : "walnut", d, 4.53, j % 3 ? 0.31 : 0.19, right - 0.27 - d / 2, 2.265, z);
  }
  for (const s of sides) {
    box("walnut", 0.18, 2.87, 1.91, right - 1.65, 2.78, 14 + s * 2.6);
    panel("seminar" + s, () => seminar(s), 1.72, 2.65, right - 1.75, 2.78, 14 + s * 2.6, -quarter);
  }
  footprint(31.85, 13.7, 1.02, 4.1);
  box("oak", 1.02, 0.095, 4.1, 31.85, 1.09, 13.7);
  for (const s of sides) {
    shape("round", "steel", 0.14, 1.05, 0.14, 31.85, 0.525, 13.7 + s * 1.57);
    shape("round", "slate", 0.76, 0.07, 0.76, 31.85, 0.035, 13.7 + s * 1.57);
  }
  books(31.85, 1.14, 13.7);
  person("assistant", "課程助教", 32.92, 13.1, -1.3, "mentor");
  person("questions", "奕辰", 33.14, 14.77, -2.1, "student", "indigo");
  person("aisle", "思妤", 12.16, 14.71, -1.32, "student", "linen");
  person("east", "以安", 23.58, 14.59, 1.3, "student", "indigo");
  person("west", "品萱", 3.3, 14.2, 1.1, "student", "eecs-birch");
  person("notes", "承翰", 3.62, 15.66, -2.85);
}

export function studio(kind: Studio, spec: CampusBuildingSpec, room: ArtInteriorRoomBounds, ctx: ArtThemeContext) {
  const r = roomShell(spec, room, ctx, kind);
  const { box, panel, footprint, mount, mid, span, left, right, sx, sz } = r;
  const shop = kind === "engineering-lab",
    hall = kind === "lecture-hall";
  const style = collegeStyleOf(spec);
  const wallMat =
    style === "medicine" ? "clinicalWhite" :
    style === "science" ? "concrete" :
    style === "engineering" ? "slate" :
    style === "bio-agri" ? "limewash" : "plaster";
  const trim =
    style === "bio-agri" ? "cedar" :
    style === "medicine" ? "clinicalTeal" :
    style === "science" ? "steel" :
    shop ? "slate" : hall ? "walnut" : "birch";
  const x = hall || shop ? 18 : 22.3,
    w = hall ? 15.5 : 12.8;
  box(wallMat, span, 4.55, 0.19, mid, 2.275, 0.18);
  box(trim, w + 0.28, 3.04, 0.26, x, 2.865, 0.41);
  panel(spec.visualDiff.wallChart, () => teachingChart(spec.visualDiff.wallChart, spec.id), w, 2.77, x, 2.865, 0.55);
  box("accent", w + 0.37, 0.08, 0.44, x, 1.39, 0.52);
  footprint(x, 0.43, w + 0.37, 0.64, false);
  mount((c) => c.z < 0.7 * sz);
  panel(
    spec.visualDiff.windowView,
    () => landscape(spec.visualDiff.windowView),
    23.38,
    4.48,
    left + 0.15,
    2.28,
    12.1,
    quarter,
  );
  box("glass", 0.045, 4.48, 23.38, left + 0.23, 2.28, 12.1);
  for (let i = 0; i <= 8; i++) box(trim, 0.29, 4.55, 0.116, left + 0.4, 2.275, 0.46 + i * 2.91);
  for (const y of [0.22, 3.58, 4.45]) box(trim, 0.31, 0.16, 23.48, left + 0.41, y, 12.1);
  footprint(left + 0.45, 12.1, 0.84, 23.6, false);
  mount((c) => c.x < 0.89 * sx);
  box(wallMat, 0.18, 4.55, 23.6, right - 0.18, 2.275, 12.1);
  mount((c) => c.x > room.width - sx);
  if (kind === "observation-lab" && spec.id !== "dept-psy") laboratory(r);
  else
    ({ "lecture-hall": lecture, "engineering-lab": engineering, "observation-lab": observation })[kind](
      r,
      spec.visualDiff.npcRoleLabel,
    );
  return r.finish();
}
