import { artAssembly, waveform } from "../materials";
import { board, type Studio } from "./prints";

import { notice, type Commons } from "./commonsPrints";
export type SouthLobby = Studio | Commons;
type Art = ReturnType<typeof artAssembly>;
type Wing = {
  s: number;
  unit: number;
  X: (offset: number) => number;
  wall: number;
  dz: number;
  footprint: (x: number, z: number, w: number, d: number, shadow?: boolean) => void;
  plant: (x: number, z: number, size: number) => void;
};

function transom({ box, panel }: Art, kind: Studio, radius: number) {
  const w = radius * 2;
  if (kind === "lecture-hall") {
    box("desk", w, 1.2, 0.09, 18, 3.55, 23.89);
    for (const y of [3, 4.1]) box("walnut", w, 0.1, 1.36, 18, y, 23.25);
    for (const s of [-1, 1]) {
      box("walnut", 0.12, 1, 1.34, 18 + s * (radius - 0.06), 3.55, 23.25);
      box("frost", w * 0.2, 1, 0.04, 18 + s * w * 0.39, 3.55, 22.66);
      const x = 18 + s * w * 0.133;
      panel("booth", waveform, 0.23 * w, 0.5, x, 3.68, 23.83, Math.PI);
      box("slate", 0.25 * w, 0.22, 0.55, x, 3.16, 23.1);
      for (let j = -4; j <= 4; j++) box(j % 3 ? "steel" : "warm", 0.048, 0.054, 0.06, x + j * w * 0.024, 3.23, 22.81);
    }
    box("glass", w * 0.58, 1, 0.04, 18, 3.55, 22.65);
  } else if (kind === "engineering-lab") {
    box("frost", w - 0.12, 1.47, 0.055, 18, 3.75, 23.84);
    for (const y of [2.98, 4.51]) box("brushed", w, 0.08, 0.15, 18, y, 23.84);
    for (const s of [-1, 1]) {
      box("brushed", 0.07, 1.45, 0.15, 18 + s * (radius - 0.035), 3.745, 23.84);
      box("brushed", 0.042, 1.45, 0.12, 18 + (s * w) / 6, 3.745, 23.84);
    }
    for (let j = -5; j <= 5; j++) box("inlay", w - 0.14, 0.018, 0.01, 18, 3.745 + j * 0.12, 23.805);
  } else {
    box("frost", w, 1.27, 0.13, 18, 3.705, 23.82);
    for (const y of [2.98, 4.43]) box("birch", w, 0.19, 0.36, 18, y, 23.71);
    for (const i of [-1, 0, 1]) box("birch", 0.09, 1.38, 0.19, 18 + (i * w) / 4, 3.71, 23.68);
  }
}

// Positive X is on the viewer's left when looking back toward the entrance.
export function buildLobby(art: Art, kind: SouthLobby, radius: number, wing?: Wing) {
  if (kind !== "lecture-hall" && kind !== "engineering-lab" && kind !== "observation-lab")
    return vestibule(art, kind, radius, wing);
  if (!wing) return transom(art, kind, radius);
  const { box, shape, panel } = art;
  const { s, unit: u, X, wall, dz: d, footprint, plant } = wing;
  const Z = (v: number) => wall - v * d;
  const back = Math.PI;
  if (kind === "lecture-hall") {
    box("walnut", 4.5 * u, 4.12, 0.12 * d, X(2.7), 2.06, Z(0.12));
    for (let j = 0; j < 16; j++) box("oak", 0.2 * u, 4.1, 0.1 * d, X(0.62 + j * 0.275), 2.05, Z(0.23));
    if (s > 0) {
      box("walnut", 2.96 * u, 1.88, 0.14 * d, X(2.44), 1.92, Z(1));
      panel("programme", () => board(kind, true), 2.73 * u, 1.63, X(2.44), 1.92, Z(1.08), back);
      for (const i of [-1, 1]) {
        box("oak", 0.13 * u, 1, 0.14 * d, X(2.44 + i), 0.5, Z(1));
        box("walnut", 0.44 * u, 0.08, 0.74 * d, X(2.44 + i), 0.04, Z(1));
      }
      footprint(X(2.44), Z(1), 2.96 * u, 0.74 * d);
    } else {
      shape("round", "desk", 0.78 * u, 0.66, 0.78 * d, X(1.35), 0.33, Z(0.83));
      for (let j = -1; j <= 1; j++) {
        shape("round", j ? "denim" : "clay", 0.18 * u, 0.42, 0.18 * d, X(1.35 + j * 0.21), 0.83, Z(0.83));
        box("steel", 0.036 * u, 0.22, 0.036 * d, X(1.35 + j * 0.21), 1.14, Z(0.83));
        box("oak", 0.16 * u, 0.055, 0.06 * d, X(1.4 + j * 0.21), 1.25, Z(0.83));
      }
      footprint(X(1.35), Z(0.83), 0.8 * u, 0.8 * d);
      plant(X(3.32), Z(1), 1.24 * Math.min(u, d));
    }
  } else if (kind === "engineering-lab") {
    for (const v of [0.54, 0.83, 4.52]) box("desk", 0.18 * u, 4.14, 0.34 * d, X(v), 2.07, Z(0.24));
    box("slate", 3.45 * u, 1.13, 0.79 * d, X(2.67), 0.565, Z(0.58));
    footprint(X(2.67), Z(0.58), 3.45 * u, 0.79 * d);
    if (s > 0) {
      for (let j = 0; j < 15; j++) box("steel", 0.028 * u, 2.06, 0.04 * d, X(1.1 + j * 0.16), 2.16, Z(0.24));
      for (let j = 0; j < 14; j++) box("steel", 2.28 * u, 0.03, 0.04 * d, X(2.22), 1.17 + j * 0.15, Z(0.25));
      for (const y of [1.2, 2.07, 3.12]) box("desk", 2.38 * u, 0.08, 0.74 * d, X(2.22), y, Z(0.61));
      for (let j = 0; j < 3; j++) {
        const x = X(1.51 + j * 0.7);
        shape("oval", j ? "orange" : "linen", 0.57 * u, 0.54, 0.56 * d, x, 2.38, Z(0.62));
        box(j ? "orange" : "linen", 0.6 * u, 0.06, 0.68 * d, x, 2.18, Z(0.68));
        for (const t of [-1, 1]) shape("oval", "blue", 0.24 * u, 0.18, 0.21 * d, x + t * 0.12 * u, 1.35, Z(0.68));
      }
      box("enamel", 0.83 * u, 1.27, 0.46 * d, X(3.94), 1.93, Z(0.42));
      box("frost", 0.51 * u, 0.8, 0.03 * d, X(3.94), 1.93, Z(0.66));
      shape("round", "enamel", 0.32 * u, 0.64, 0.3 * d, X(3.94), 1.89, Z(0.75));
    } else {
      box("steel", 2.98 * u, 1.58, 0.1 * d, X(2.7), 2.74, Z(0.16));
      panel("orders", () => board(kind, true), 2.8 * u, 1.41, X(2.7), 2.74, Z(0.22), back);
      for (let j = -1; j <= 1; j++) {
        const x = X(2.7 + j * 0.96);
        shape("round", "steel", 0.66 * u, 0.23 * d, 0.66 * u, x, 1.52, Z(0.62), 0, Math.PI / 2);
        shape("round", "desk", 0.31 * u, 0.25 * d, 0.31 * u, x, 1.52, Z(0.62), 0, Math.PI / 2);
        for (let i = 0; i < 12; i++) {
          const a = (i * Math.PI) / 6;
          box("steel", 0.104 * u, 0.12, 0.19 * d, x + 0.34 * u * Math.cos(a), 1.52 + 0.34 * Math.sin(a), Z(0.62), a);
        }
      }
    }
  } else if (s > 0) {
    for (let j = -2; j <= 2; j++) {
      const x = X(2.34 + j * 0.64),
        z = Z(0.74 + j * j * 0.095),
        yaw = -j * 0.24;
      shape("beam", "birch", 0.67 * u, 0.32, 0.86 * d, x, 0.16, z, yaw);
      shape("oval", "linen", 0.9 * u, 0.32, 1.12 * d, x, 0.42, z, yaw);
      shape("oval", "linen", 0.98 * u, 1.19, 0.51 * d, x, 0.74, z + 0.39 * d, yaw);
    }
    footprint(X(2.34), Z(0.98), 3.65 * u, 1.69 * d);
    shape("round", "birch", 1.21 * u, 0.11, 0.86 * d, X(2.13), 0.43, Z(2.49));
    shape("round", "apricot", 0.54 * u, 0.38, 0.49 * d, X(2.13), 0.19, Z(2.49));
    footprint(X(2.13), Z(2.49), 1.21 * u, 0.86 * d);
    shape("round", "oak", 0.7 * u, 0.39, 0.7 * d, X(3.64), 0.195, Z(2.38));
    for (let j = -1; j <= 1; j++)
      box(j ? "clay" : "denim", 0.19 * u, 0.24, 0.23 * d, X(3.64 + j * 0.19), 0.43, Z(2.38), j * 0.3);
    footprint(X(3.64), Z(2.38), 0.7 * u, 0.7 * d);
  } else {
    for (let j = 0; j < 4; j++) {
      const h = 0.48 + j * 0.44,
        x = X(1.08 + j * 0.55);
      box("birch", 0.54 * u, h, 0.68 * d, x, h / 2, Z(0.47));
      for (let k = 0; k < 3; k++) {
        box(
          (["clay", "leaf", "denim"] as const)[(k + j) % 3],
          0.15 * u,
          0.41,
          0.12 * d,
          x + (k - 1) * 0.166 * u,
          h + 0.205,
          Z(0.51),
        );
        box("linen", 0.114 * u, 0.09, 0.025 * d, x + (k - 1) * 0.166 * u, h + 0.3, Z(0.58));
      }
    }
    footprint(X(1.905), Z(0.47), 2.2 * u, 0.68 * d);
    box("oak", 0.32 * u, 2.6, 0.09 * d, X(3.34), 1.3, Z(0.12));
    for (let j = 1; j <= 25; j++) box("walnut", (j % 5 ? 0.12 : 0.27) * u, 0.022, 0.03 * d, X(3.34), j * 0.1, Z(0.18));
    plant(X(4.16), Z(0.84), 1.03 * Math.min(u, d));
  }
}

function vestibule({ box, shape, panel, group }: Art, kind: Commons, r: number, wing?: Wing) {
  const salon = kind === "seminar-salon",
    home = kind === "home-base",
    street = kind === "immersion-street",
    law = kind === "generic-seminar";
  const wood = home ? "birch" : street ? "oak" : "walnut";
  if (!wing) {
    if (home) {
      box("oak", 2 * r, 0.29, 0.18, 18, 3.055, 23.86);
      return;
    }
    box(salon ? "glass" : law ? "espresso" : "frost", 2 * r, 1.55, 0.06, 18, 3.75, 23.87);
    for (const y of [2.96, 4.46]) box(law ? "stone" : wood, 2 * r, 0.16, 0.24, 18, y, 23.81);
    if (salon) {
      for (let i = -10; i <= 10; i++) {
        const a = i * 0.145;
        shape(
          "beam",
          wood,
          0.17 * r,
          0.15,
          0.15,
          18 + r * Math.sin(a),
          2.95 + 1.36 * Math.cos(a),
          23.74,
          0,
          0,
          -Math.atan2(1.36 * Math.sin(a), r * Math.cos(a)),
        );
      }
    } else if (street) {
      for (let j = -8; j <= 8; j++) box(wood, 0.05, 1.45, 0.08, 18 + (j * r) / 9, 3.69, 23.78);
      for (const y of [3.4, 3.96]) box(wood, 2 * r, 0.055, 0.09, 18, y, 23.77);
    } else box(law ? "walnut" : "warm", r * 1.8, 0.14, 0.1, 18, 3.66, 23.78);
    return;
  }
  const { s, X, wall, unit: u, dz: d, footprint, plant } = wing;
  const Z = (v: number) => wall - v * d;
  type Finish = Parameters<Art["box"]>[0];
  function part(m: Finish, w: number, h: number, l: number, x: number, y: number, z: number, round = false) {
    if (round) shape("round", m, w * u, h, l * d, X(x), y, Z(z));
    else box(m, w * u, h, l * d, X(x), y, Z(z));
  }
  function sign(text: string, x: number, y: number, w: number, h: number) {
    part(wood, w + 0.16, h + 0.16, 0.18, x, y, 0.18);
    panel(text, () => notice(text), w * u, h, X(x), y, Z(0.28), Math.PI);
  }
  part(home ? "oakTrim" : "plaster", 4.85, 4.48, 0.08, 2.85, 2.24, 0.106);
  for (const x of [0.62, 5.04]) {
    part(law ? "stone" : wood, law ? 0.38 : 0.15, 4.5, 0.42, x, 2.25, 0.29);
    if (law) for (const y of [0.16, 3.96]) part("plaster", 0.56, 0.32, 0.55, x, y, 0.4);
  }
  part("warm", 4.25, 0.06, 0.12, 2.84, home ? 3.09 : 3.74, 0.24);
  if (law) {
    for (const x of [0.65, 5.05]) {
      part("limestone", 0.48, 4.38, 0.48, x, 2.19, 1.96, true);
      for (const y of [0.14, 4.15]) part("plaster", 0.67, 0.28, 0.67, x, y, 1.96);
      for (const y of [0.34, 3.95]) part("oakTrim", 0.57, 0.12, 0.57, x, y, 1.96, true);
      footprint(X(x), Z(1.96), 0.67 * u, 0.67 * d);
    }
    part("limestone", 5.24, 0.24, 0.78, 2.85, 4.39, 1.96);
  }
  const seat = (x: number, w: number) => {
    part(wood, w, 0.4, 0.65, x, 0.2, 0.73);
    part(home ? "linen" : "felt", w, 0.13, 0.65, x, 0.465, 0.73);
  };
  if (salon || law) {
    footprint(X(2.8), Z(0.86), 4 * u, 1.4 * d);
    if (salon) {
      for (let i = -15; i <= 15; i++) {
        const a = (i * Math.PI) / 31;
        shape(
          "beam",
          "espresso",
          0.26 * u,
          0.18,
          0.24 * d,
          X(2.83 + 2.18 * Math.sin(a)),
          2.37 + 1.65 * Math.cos(a),
          Z(0.41),
          0,
          0,
          -s * Math.atan2(1.65 * Math.sin(a), 2.18 * u * Math.cos(a)),
        );
      }
      for (const x of [0.65, 5.01]) part("espresso", 0.21, 2.43, 0.27, x, 1.215, 0.41);
      if (s > 0) {
        part("espresso", 3.35, 1.19, 0.79, 2.8, 0.595, 0.72);
        part("walnut", 3.65, 0.16, 1.01, 2.8, 1.27, 0.74);
        part("desk", 2.11, 0.92, 0.09, 2.8, 0.47, 1.15);
        for (const x of [1.42, 4.18]) part("oak", 0.18, 1.19, 0.15, x, 0.595, 1.18);
        part("brass", 0.75, 0.09, 0.68, 2.8, 1.395, 0.75, true);
        part("brass", 0.08, 0.35, 0.08, 2.8, 1.59, 0.75, true);
        shape("oval", "brass", 1.15 * u, 1.15, 1.15 * d, X(2.8), 2.28, Z(0.75));
        for (let j = 0; j < 32; j++) {
          const a = (j * Math.PI) / 16;
          shape(
            "beam",
            "espresso",
            0.15 * u,
            0.045,
            0.065 * d,
            X(2.8 + 0.69 * Math.sin(a)),
            2.28 + 0.69 * Math.cos(a),
            Z(0.75),
            0,
            0,
            -a,
          );
        }
        for (let j = -2; j <= 2; j++)
          part(
            "espresso",
            Math.sqrt(1.15 ** 2 - (j * 0.38) ** 2) + 0.01,
            0.018,
            Math.sqrt(1.15 ** 2 - (j * 0.38) ** 2) + 0.01,
            2.8,
            2.28 + j * 0.19,
            0.75,
            true,
          );
        for (let i = 0; i < 5; i++) part(i % 2 ? "clay" : "sage", 0.14, 0.43, 0.38, 1.27 + i * 0.16, 1.565, 0.84);
      } else {
        part("walnut", 2.27, 1, 0.82, 2, 0.5, 0.71);
        part("oak", 2.41, 0.1, 1, 2, 1.05, 0.71);
        part("brass", 0.06, 0.75, 0.06, 1.47, 1.475, 0.86, true);
        part("brass", 0.54, 0.05, 0.12, 1.71, 1.55, 0.86);
        part("glass", 0.39, 0.4, 0.39, 1.86, 1.3, 0.86, true);
        part("cotton", 0.42, 0.28, 0.42, 1.86, 1.71, 0.86, true);
        for (const x of [2.36, 2.75]) part("linen", 0.22, 0.24, 0.22, x, 1.22, 0.86, true);
        seat(4, 1.05);
        part("sage", 1, 1.34, 0.32, 4, 1.1, 0.48);
        for (const x of [3.51, 4.49]) part("walnut", 0.16, 0.79, 0.94, x, 0.395, 0.86);
      }
    } else if (s > 0 && group.name !== "moot-court-bench") {
      part("walnut", 3.8, 0.93, 0.86, 2.8, 0.465, 0.68);
      part("oak", 4, 0.11, 1, 2.8, 0.985, 0.68);
      sign(
        group.name === "atrium-reading-rotunda" ? "館藏查詢/借閱與歸還" : "個案資料/策略與營運",
        2.8,
        2.46,
        3.25,
        1.59,
      );
      for (let i = 0; i < 13; i++) part(i % 2 ? "denim" : "sage", 0.17, 0.46, 0.35, 1.7 + i * 0.18, 1.27, 0.69);
    } else if (s > 0) {
      part("limestone", 2.74, 1.12, 0.95, 2.82, 0.56, 0.8);
      for (const y of [0.09, 1.15]) part("plaster", 3.01, 0.18, 1.12, 2.82, y, 0.79);
      part("brass", 0.69, 0.14, 0.69, 2.82, 1.31, 0.81, true);
      part("brass", 0.11, 1.77, 0.11, 2.82, 2.25, 0.81, true);
      part("brass", 2.42, 0.08, 0.09, 2.82, 2.9, 0.81);
      for (const x of [1.73, 3.91]) {
        for (const t of [-1, 1]) box("brass", 0.028 * u, 0.99, 0.03 * d, X(x + t * 0.19), 2.45, Z(0.81), t * 0.39);
        shape("oval", "brass", 0.94 * u, 0.21, 0.7 * d, X(x), 1.99, Z(0.81));
      }
      for (let i = 0; i < 3; i++) part(i % 2 ? "clay" : "espresso", 0.61, 0.085, 0.41, 2.13, 1.283 + i * 0.085, 0.88);
    } else {
      part("espresso", 3.56, 3.33, 0.41, 2.8, 1.665, 0.37);
      for (const x of [1.09, 4.51]) part("walnut", 0.15, 3.33, 1, x, 1.665, 0.67);
      for (const y of [0.38, 3.23]) part("walnut", 3.53, 0.2, 1, 2.8, y, 0.67);
      part("brass", 3.31, 0.05, 0.06, 2.8, 2.93, 0.81);
      for (const x of [1.73, 2.64]) {
        part("brass", 0.05, 0.32, 0.05, x, 2.8, 0.82);
        part(x < 2 ? "denim" : "felt", 0.69, 1.73, 0.21, x, 1.82, 0.82);
        for (const t of [-1, 1]) box("felt", 0.17 * u, 1.15, 0.18 * d, X(x + 0.35 * t), 2.08, Z(0.81), t * 0.14);
      }
      part("oak", 0.87, 0.62, 0.26, 3.82, 0.79, 0.92);
      part("brass", 0.32, 0.14, 0.11, 3.82, 1.15, 0.92);
      part("espresso", 0.83, 0.05, 0.02, 3.82, 0.87, 1.06);
    }
    return;
  }
  if (s > 0) {
    footprint(X(2.75), Z(0.88), 3.86 * u, 1.42 * d);
    if (street) {
      sign("語言交換/週三　日語讀書會/週五　旅行會話", 3.49, 2.34, 2.44, 1.84);
      part("desk", 0.8, 0.09, 0.8, 1.23, 0.045, 1.05, true);
      part("brass", 0.07, 2, 0.07, 1.23, 1.06, 1.05, true);
      for (let i = 0; i < 4; i++) {
        const y = 0.46 + i * 0.44;
        part("brass", 1, 0.05, 1, 1.23, y, 1.05, true);
        for (let j = 0; j < 6; j++) {
          const a = (j * Math.PI) / 3;
          shape(
            "beam",
            (["apricot", "denim", "leaf", "linen"] as const)[(j + i) % 4],
            0.42 * u,
            0.32,
            0.034 * d,
            X(1.23 + 0.38 * Math.sin(a)),
            y + 0.19,
            Z(1.05 - 0.38 * Math.cos(a)),
            a,
          );
        }
      }
    } else if (home) {
      seat(1.82, 1.6);
      part("oak", 1.72, 1.12, 0.63, 3.64, 0.56, 0.61);
      for (let j = 0; j < 3; j++) {
        part("walnut", 1.56, 0.27, 0.03, 3.64, 0.22 + j * 0.34, 0.94);
        for (const x of [3.17, 3.47, 3.84, 4.14])
          shape("oval", j === 1 ? "clay" : "linen", 0.23 * u, 0.16, 0.33 * d, X(x), 0.18 + j * 0.34, Z(1.04));
      }
      part("oak", 3.48, 0.24, 0.12, 2.8, 2.5, 0.22);
      for (let i = 0; i < 5; i++) part("brass", 0.09, 0.13, 0.22, 1.44 + i * 0.66, 2.52, 0.36, true);
      part("denim", 0.62, 1.08, 0.2, 2.1, 1.88, 0.42);
      part("clay", 0.43, 0.69, 0.24, 3.42, 2.05, 0.42);
    }
  } else {
    footprint(X(2.32), Z(0.83), 2.85 * u, 1.28 * d);
    if (street) {
      seat(2.86, 1.68);
      part("enamel", 0.69, 1.53, 0.69, 1.42, 0.765, 0.86, true);
      part("enamel", 0.85, 0.16, 0.85, 1.42, 1.53, 0.86, true);
      part("desk", 0.41, 0.09, 0.08, 1.42, 1.26, 1.18);
      part("linen", 0.28, 0.21, 0.045, 1.42, 0.94, 1.2);
    } else if (home) {
      part("oak", 1.94, 0.09, 0.82, 2.15, 0.72, 0.72);
      for (const t of [-1, 1]) part("walnut", 0.12, 0.68, 0.72, 2.15 + t * 0.79, 0.34, 0.72);
      seat(3.46, 0.52);
      part("oak", 2.58, 1.64, 0.12, 2.33, 2.13, 0.22);
      for (let j = 0; j < 3; j++) {
        const x = 1.56 + j * 0.76;
        part(j === 1 ? "apricot" : "linen", 0.69, 0.88, 0.04, x, 2.09, 0.31);
        const t = ["還書", "洗衣", "讀書會"][j];
        panel(t, () => notice(t), 0.62 * u, 0.42, X(x), 2.16, Z(0.34), Math.PI);
        part("enamel", 0.08, 0.08, 0.07, x, 2.45, 0.35);
      }
    }
    plant(X(4.26), Z(0.91), Math.min(u, d) * 0.94);
  }
}
