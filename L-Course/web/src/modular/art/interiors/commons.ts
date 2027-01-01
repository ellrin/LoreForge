import { forum } from "./forum";
import { landscape } from "./views";
import { teachingChart } from "./charts";
import { HemisphereLight } from "three";
import type { ArtInteriorRoomBounds, ArtThemeContext, CampusBuildingSpec } from "../../../../../contracts/types";
import { canvasMap, label } from "../materials";
import { collegeStyleOf } from "./collegeThemes";
import { notice, type Commons } from "./commonsPrints";
import { roomShell } from "./shell";

const pi = Math.PI,
  q = pi / 2;
export function commons(kind: Commons, spec: CampusBuildingSpec, room: ArtInteriorRoomBounds, ctx: ArtThemeContext) {
  const r = roomShell(spec, room, ctx, kind);
  const {
    box,
    shape,
    panel,
    footprint,
    person,
    chair,
    table,
    shelf,
    plant,
    books,
    monitor,
    sides,
    mount,
    left,
    right,
    mid,
    span,
    sx,
    sz,
  } = r;
  const salon = kind === "seminar-salon",
    street = kind === "immersion-street",
    home = kind === "home-base",
    law = kind === "generic-seminar";
  const court = spec.id === "dept-law";
  const style = collegeStyleOf(spec);
  const wood = home ? "birch" : street ? "oak" : style === "humanities" ? "mahogany" : "walnut";
  const wallBg = home ? "limewash" : street ? "espresso" : style === "humanities" ? "parchment" : "travertine";
  const { wallChart, windowView, npcRoleLabel } = spec.visualDiff;
  const kelvin = spec.visualDiff.colorTempK;
  r.group.add(new HemisphereLight(kelvin <= 3300 ? 0xffd29e : kelvin < 4000 ? 0xffdfb5 : 0xfff4e6, 0xb99c83, 0.48));
  function plaque(text: string, x: number, y: number, z: number, w: number, h: number, yaw = -q) {
    shape("beam", wood, w + 0.16, h + 0.16, 0.13, x, y, z, yaw);
    panel(text, () => notice(text), w, h, x + 0.071 * Math.sin(yaw), y, z + 0.071 * Math.cos(yaw), yaw);
  }
  function cup(x: number, y: number, z: number) {
    shape("round", "linen", 0.26, 0.024, 0.26, x, y + 0.012, z);
    shape("round", "linen", 0.16, 0.17, 0.16, x, y + 0.1, z);
    shape("round", "walnut", 0.142, 0.008, 0.142, x, y + 0.186, z);
    box("linen", 0.082, 0.083, 0.03, x + 0.09, y + 0.1, z);
  }
  function light(x: number, z: number, y = 0.76, tall = false) {
    const h = tall ? 1.64 : 0.354,
      w = tall ? 0.48 : 0.29;
    if (tall) footprint(x, z, 0.62, 0.62);
    shape("round", "brass", w, 0.045, w, x, y + 0.023, z);
    shape("round", "brass", 0.043, h, 0.043, x, y + h / 2, z);
    shape("round", "warm", w, 0.1, w, x, y + h, z);
    if (law) shape("oval", "leaf", 0.49, 0.22, 0.26, x, y + h + 0.09, z);
    else shape("round", tall ? "linen" : "brass", w + 0.04, w * 0.6, w + 0.04, x, y + h + w * 0.3 + 0.04, z);
  }
  function seat(x: number, z: number, a: number, base = 0, stool = false) {
    const h = stool ? 0.71 : 0.45;
    if (!base) footprint(x, z, 0.8, 0.8);
    for (const i of sides)
      for (const j of sides) {
        const dx = i * 0.21,
          dz = j * 0.21;
        shape(
          "beam",
          wood,
          0.061,
          h,
          0.061,
          x + dx * Math.cos(a) + dz * Math.sin(a),
          base + h / 2,
          z + dz * Math.cos(a) - dx * Math.sin(a),
          a,
        );
      }
    shape("beam", wood, 0.57, 0.086, 0.54, x, base + h, z, a);
    shape("oval", law ? "denim" : street ? "clay" : "sage", 0.67, 0.16, 0.63, x, base + h + 0.065, z, a);
    for (const i of sides)
      shape(
        "beam",
        wood,
        0.052,
        0.49,
        0.06,
        x + i * 0.25 * Math.cos(a) - 0.23 * Math.sin(a),
        base + h + 0.22,
        z - i * 0.25 * Math.sin(a) - 0.23 * Math.cos(a),
        a,
      );
    shape(
      "beam",
      stool ? "oak" : law ? "denim" : "sage",
      0.55,
      stool ? 0.14 : 0.35,
      0.092,
      x - 0.24 * Math.sin(a),
      base + h + 0.37,
      z - 0.24 * Math.cos(a),
      a,
    );
  }
  function round(x: number, z: number, width: number, height: number) {
    footprint(x, z, width, width);
    shape("round", wood, width * 0.54, 0.08, width * 0.54, x, 0.04, z);
    shape("round", wood, 0.23, height - 0.08, 0.23, x, (height - 0.08) / 2, z);
    shape("round", "oak", width, 0.085, width, x, height - 0.0425, z);
    books(x - 0.29, height, z);
    cup(x + 0.26, height, z + 0.14);
  }
  function pastries(x: number, y: number, z: number) {
    shape("round", "linen", 0.52, 0.035, 0.52, x, y + 0.018, z);
    for (let i = 0; i < 3; i++) shape("oval", "apricot", 0.16, 0.12, 0.24, x + (i - 1) * 0.135, y + 0.08, z, 0.23);
  }
  const chartWidth = home ? 6.6 : street ? 8.52 : 13.4;
  const chartY = home ? 2.34 : salon ? 2.875 : 2.865,
    chartH = home ? 1.38 : salon ? 2.55 : 2.77;
  const north = home ? 10.25 : street ? 2 : 0.55;
  box(
    wallBg,
    span,
    home ? 3.55 : 4.55,
    0.24,
    mid,
    home ? 1.775 : 2.275,
    north - 0.31,
  );
  box(wood, chartWidth + 0.26, chartH + 0.24, 0.16, 18, chartY, north - 0.09);
  box("accent", chartWidth, 0.038, 0.05, 18, chartY - chartH / 2 - 0.058, north);
  panel(wallChart, () => teachingChart(wallChart, spec.id), chartWidth, chartH, 18, chartY, north);
  footprint(mid, north / 2, span, north, false);
  mount((c) => c.z < north * sz);

  if (!street && !home) {
    for (const s of sides) {
      for (let j = 0; j < 5; j++) {
        const x = 18 + s * (8.1 + j * 2.17);
        box(law ? "limestone" : "espresso", 2.14, 4.55, 0.22, x, 2.275, 0.4);
        for (const t of sides) box(law ? "plaster" : "walnut", 0.14, 4.55, 0.18, x + t * 0.94, 2.275, 0.58);
        box("warm", 1.8, 0.055, 0.16, x, 4.08, 0.58);
      }
      plant(18 + s * 9, 2.1, 1.55);
    }
    panel(windowView, () => landscape(windowView), 23.52, 4.49, left + 0.15, 2.27, 12.12, q);
    box("glass", 0.05, 4.5, 23.54, left + 0.21, 2.26, 12.12);
    for (let i = 0; i <= 8; i++) {
      const z = 0.94 + i * 2.83;
      box(law ? "plaster" : wood, law ? 0.59 : 0.32, 4.55, law ? 0.51 : 0.13, left + 0.46, 2.275, z);
      if (law) for (const y of [0.23, 4.04]) box("stone", 0.74, 0.44, 0.72, left + 0.48, y, z);
    }
    for (const y of [0.21, 3.67, 4.41]) box(wood, 0.33, 0.17, 23.5, left + 0.41, y, 12.12);
    footprint(left + 0.46, 12.25, 0.89, 23.3, false);
    mount((c) => c.x < 0.9 * sx);
    box(wallBg, 0.24, 4.55, 23.85, right - 0.17, 2.275, 12.05);
    mount((c) => c.x > room.width - sx);
  }
  if (salon) {
    if (spec.id === "dept-econ") forum(r);
    else {
      const z = 11.12;
      footprint(18, z, 8.24, 8.24, false);
      shape("round", "espresso", 8.24, 0.14, 8.24, 18, 0.07, z);
      shape("round", "felt", 8.02, 0.012, 8.02, 18, 0.146, z);
      shape("round", "walnut", 5.94, 0.135, 5.94, 18, 0.9325, z);
      shape("round", "brass", 5.941, 0.022, 5.941, 18, 0.92, z);
      for (let i = 0; i < 10; i++) {
        const a = ((i + 0.5) * pi) / 5,
          dx = Math.sin(a),
          dz = Math.cos(a);
        shape("beam", "espresso", 0.32, 0.713, 0.67, 18 + dx * 2.34, 0.5085, z + dz * 2.34, a);
        seat(18 + dx * 3.51, z + dz * 3.51, a + pi, 0.152);
        books(18 + dx * 2.51, 1, z + dz * 2.51);
        cup(18 + dx * 2.43 + dz * 0.4, 1, z + dz * 2.43 - dx * 0.4);
      }
    }
    person("faculty", npcRoleLabel, 12.84, 12.43, 0.64, "professor");
    person("discussion", "沛晴", 12.94, 14.28, 2.74, "student", "linen");
    person("notes", "思妤", 23.09, 12.65, -0.69, "student", "indigo");
    person("debate", "以安", 23.18, 14.44, -2.74);
  } else if (law) {
    if (court) {
      function plate(title: string, x: number, y: number, z: number, w: number, yaw = 0) {
        shape("beam", "brass", w, 0.32, 0.035, x, y, z, yaw);
        panel(
          title,
          () =>
            canvasMap(512, 128, (c) => {
              c.fillStyle = "#382721";
              c.fillRect(0, 0, 512, 128);
              label(c, title, 256, 64, 92, "#ffdfa4");
            }),
          w - 0.045,
          0.28,
          x + 0.02 * Math.sin(yaw),
          y,
          z + 0.02 * Math.cos(yaw),
          yaw,
        );
      }
      // Keep the entire bench, including the microphones, below the chart sill.
      footprint(18, 9.35, 9.8, 3.2);
      box("espresso", 9.8, 0.16, 3.2, 18, 0.08, 9.35);
      box("oak", 9.56, 0.13, 2.96, 18, 0.225, 9.35);
      box("walnut", 9.14, 0.8, 1.22, 18, 0.69, 10);
      box("oak", 9.4, 0.12, 1.4, 18, 1.15, 10);
      for (let i = -2; i <= 2; i++) {
        const x = 18 + i * 1.8;
        box("oak", 1.69, 0.69, 0.07, x, 0.69, 10.64);
        box("walnut", 1.54, 0.55, 0.04, x, 0.69, 10.69);
        seat(x, 8.8, 0, 0.29);
        if (i) books(x, 1.21, 10);
      }
      plate("審 判 長", 18, 0.71, 10.73, 1.36);
      shape("round", "espresso", 0.48, 0.055, 0.48, 17.8, 1.2375, 10.32);
      shape("round", "walnut", 0.16, 0.29, 0.16, 17.8, 1.345, 10.32, 0, q);
      shape("round", "espresso", 0.058, 0.58, 0.058, 18.09, 1.345, 10.32, 0, 0, q);
      for (const s of sides) {
        const mic = 18 + s * 0.87;
        shape("round", "desk", 0.18, 0.036, 0.18, mic, 1.228, 10.3);
        shape("round", "desk", 0.028, 0.2, 0.028, mic, 1.335, 10.24, 0, -0.59);
        shape("oval", "desk", 0.085, 0.085, 0.18, mic, 1.42, 10.16);
        const x = 18 + s * 2.65,
          yaw = -s * 0.58;
        footprint(x, 12.45, 2.06, 1.92);
        shape("beam", "espresso", 1.62, 0.13, 1.15, x, 0.065, 12.45, yaw);
        shape("beam", "oak", 1.42, 0.96, 0.94, x, 0.61, 12.45, yaw);
        shape("beam", "walnut", 1.68, 0.12, 1.18, x, 1.15, 12.45, yaw);
        plate(s < 0 ? "控 方" : "辯 方", x + 0.49 * Math.sin(yaw), 0.76, 12.45 + 0.49 * Math.cos(yaw), 1.1, yaw);
        books(x, 1.21, 12.45);
        const rail = 18 + s * 2.96;
        footprint(rail, 14.22, 3.84, 0.24);
        for (const y of [0.15, 0.71]) box("walnut", 3.84, 0.1, 0.21, rail, y, 14.22);
        for (let i = -6; i <= 6; i++) {
          const post = Math.abs(i) === 6;
          box("oak", post ? 0.18 : 0.072, post ? 0.83 : 0.46, 0.14, rail + i * 0.3, post ? 0.415 : 0.43, 14.22);
        }
      }
    } else forum(r);
    if (court)
      for (const s of sides) {
        for (const dx of [2.02, 2.22]) box("smoked", 0.085, 0.004, 17.3, 18 + s * dx, 0.011, 15.25);
        for (let j = 0; j < 10; j++) box("oakTrim", 1.98, 0.003, 0.075, 18 + s * 1.01, 0.01, 7 + j * 1.83);
        for (let row = 0; row < 2; row++) {
          const offset = 6.1 + row * 2.72,
            base = 0.09 + row * 0.16;
          footprint(18 + s * (offset + 0.28), 13.16, 2.7, 10.8, false);
          box("smoked", 2.7, base, 10.8, 18 + s * (offset + 0.28), base / 2, 13.16);
          for (let i = -3; i <= 3; i++) {
            const z = 13.16 + i * 1.46,
              x = 18 + s * (offset - 0.059 * i * i),
              a = s * i * 0.08;
            shape("beam", "espresso", 0.89, 0.11, 1.51, x, base + 0.785, z, a);
            shape("beam", "walnut", 0.12, 0.73, 1.49, x - s * 0.31, base + 0.365, z, a);
            shape("beam", "brass", 0.03, 0.04, 1.49, x - s * 0.39, base + 0.62, z, a);
            seat(x + s * 1.03, z, -s * q + a, base);
            books(x, base + 0.84, z - 0.26);
            {
              box("linen", 0.41, 0.036, 0.32, x, base + 0.858, z + 0.25);
              box("clay", 0.06, 0.004, 0.32, x - s * 0.14, base + 0.878, z + 0.25);
              if (i % 2 === 0) box("brass", 0.065, 0.14, 0.34, x - s * 0.31, base + 0.91, z);
            }
          }
        }
      }
    person("faculty", npcRoleLabel, 9.7, court ? 6.5 : 8.8, 1.19, "professor");
    person("discussion", "沛晴", 11.45, 4.1, 1.63, "student", "linen");
    person("notes", "思妤", 24.55, 4.1, -1.63, "student", "indigo");
  }
  if (law) {
    for (let i = 0; i < 8; i++) {
      const z = 4.8 + i * 2.59;
      table(2, z, 1.38, 2.52);
      box("walnut", 1.38, 0.73, 0.08, 2, 1.125, z - 1.21);
      box("oak", 0.08, 0.49, 2.4, 1.35, 1, z);
      if (!court) light(1.77, z - 0.69);
      books(2.22, 0.76, z + 0.15);
      chair(3.25, z, -q);
    }
  } else if (salon) {
    for (const z of [9, 17.4]) {
      footprint(3.02, z, 1.56, 4.62);
      box(wood, 1.44, 0.36, 4.59, 3, 0.18, z);
      const fabric = "denim";
      for (let i = -1; i <= 1; i++) {
        const v = z + i * 1.47;
        box(fabric, 1.31, 0.32, 1.42, 3.12, 0.51, v);
        shape("beam", fabric, 0.38, 1.02, 1.42, 2.47, 0.85, v, 0, 0, 0.15);
        shape("oval", i ? "clay" : "leaf", 0.61, 0.76, 0.81, 2.98, 0.91, v, i * 0.17);
      }
      for (const s of sides) box(fabric, 1.54, 0.76, 0.24, 3.02, 0.38, z + s * 2.18);
      round(5.13, z, 1.76, 0.46);
      light(2.99, z + 2.83, 0, true);
    }
  }
  // East collections.
  if (salon) {
    for (let j = 0; j < 6; j++) shelf(right - 0.69, 2.62 + j * 3.72, 9, style === "humanities");
    for (const z of [5.1, 12.45, 19.8]) box("warm", 0.37, 0.09, 2.3, right - 1.34, 4.17, z);
    box("warm", 0.24, 0.09, 22.46, right - 1.11, 4.28, 11.94);
    box("brass", 0.09, 0.09, 22.3, right - 1.17, 3.92, 11.94);
    for (const s of sides) shape("beam", "oak", 0.09, 4.08, 0.09, right - 1.66, 2, 11 + s * 0.47, 0, 0, -0.23);
    for (let i = 1; i < 12; i++) box("oak", 0.16, 0.07, 0.9, right - 2.13 + i * 0.079, i * 0.34, 11);
    footprint(right - 1.68, 11, 1.04, 1.09);
    plaque(
      spec.id === "dept-econ" ? "政策分析/成本與效益" : "知之為知之/不知為不知/《論語》",
      right - 1.21,
      2.69,
      15.42,
      3.47,
      1.81,
    );
    for (const z of [8, 15.25, 20.28]) {
      table(32.5, z, 1.34, 3.09);
      light(32.57, z - 0.9);
      books(32.5, 0.76, z + 0.64);
      seat(31.24, z, q);
    }
  } else if (law) {
    for (let i = 0; i < 5; i++) {
      const z = 5 + i * 4.1;
      shelf(right - 0.68, z, 8, style === "law-social");
      shelf(right - 1.41, z, 3, style === "law-social");
    }
    plaque(
      spec.id === "dept-law"
        ? "法理研讀/程序正義與平等原則"
        : spec.id === "dept-mgmt"
          ? "個案研討/供應鏈與營運"
          : "館藏查詢/主題索引與分類",
      right - 1.19,
      2.82,
      14,
      4.47,
      1.72,
    );
  }
  if (salon || law) {
    person("west", "品萱", 6.46, 13.92, -1.18, "student", "fieldnotes");
    if (law) person("window", "以安", 6.9, 15.67, -2.74);
    person("east", "奕辰", 29.94, 14.41, 1.13, "student", "fieldnotes");
    person("archive", "承翰", 30.07, 16.34, 1.99, "student", "indigo");
  }
  if (street) {
    box("espresso", 7.6, 0.98, 1.44, 18, 0.49, 4.55);
    footprint(18, 4.55, 7.86, 1.6);
    box("birch", 7.86, 0.12, 1.6, 18, 1.04, 4.55);
    for (let j = -23; j <= 23; j++) box("oak", 0.07, 0.86, 0.1, 18 + j * 0.16, 0.5, 5.3);
    for (let j = -2; j <= 2; j++) {
      seat(18 + j * 1.34, 6.06, pi, 0, true);
      cup(18 + j * 1.34, 1.1, 4.98);
    }
    for (const s of sides) {
      box("walnut", 0.18, 4.4, 0.2, 18 + s * 5.46, 2.2, 3.94);
      box("oak", 0.18, 0.17, 3.56, 18 + s * 5.46, 4.34, 3.56);
      box("smoked", 0.09, 0.005, 18, 18 + s * 2.77, 0.011, 15);
      footprint(18 + s * 5.46, 3.94, 0.2, 0.2);
      const x = 18 + s * 6.3;
      footprint(x, 14, 0.98, 20, false);
      // Close the return walls so the path cannot slip behind the storefronts.
      for (const z of [3, 25.8]) {
        const length = z === 3 ? 2 : 3.6;
        const endX = z === 3 ? x + s * 0.36 : x + s * 1.65;
        box("walnut", 0.22, 4.12, length, endX, 2.06, z);
        footprint(endX, z, 0.22, length, false);
        if (z > 24) {
          box("walnut", 1.1, 4.12, 0.18, x + s * 1.04, 2.06, 23.91);
          footprint(x + s * 1.04, 23.91, 1.1, 0.18, false);
        }
      }
      box("espresso", 0.24, 4.16, 20, x + s * 0.36, 2.08, 14);
      box("walnut", 0.48, 0.68, 20, x, 0.34, 14);
      box("oak", 0.52, 0.94, 20, x, 3.58, 14);
      const shops = s < 0 ? ["車站案內", "乘車券", "古書店", "文庫"] : ["和菓子", "烘焙坊", "珈琲屋", "茶屋"];
      for (const [i, title] of shops.entries()) {
        const z = 6.5 + i * 5;
        box("warm", 0.08, 2.4, 4.86, x + s * 0.17, 1.88, z);
        box("glass", 0.04, 2.42, 4.84, x - s * 0.31, 1.89, z);
        for (let j = -2; j <= 2; j++) box("walnut", 0.14, 2.48, 0.064, x - s * 0.35, 1.9, z + j * 0.82);
        for (const y of [0.72, 2.34, 2.94]) box("walnut", 0.19, 0.09, 5, x - s * 0.36, y, z);
        for (const t of sides) box("espresso", 0.78, 3.57, 0.15, x, 1.785, z + t * 2.42);
        shape("beam", "slate", 2.73, 0.12, 5, x - s * 0.96, 3.47, z, 0, 0, s * 0.22);
        for (let j = -12; j <= 12; j++) box("brushed", 2.77, 0.085, 0.06, x - s * 0.96, 3.55, z + j * 0.2, s * 0.22);
        box("walnut", 0.14, 0.18, 5, x - s * 2.26, 3.14, z);
        for (const t of sides) {
          const v = z + t * 2,
            u = x - s * 1.93;
          box("espresso", 0.024, 0.34, 0.024, u, 3.12, v);
          shape("oval", "warm", 0.37, 0.51, 0.37, u, 2.76, v);
          for (const y of [2.54, 2.98]) shape("round", "espresso", 0.21, 0.048, 0.21, u, y, v);
        }
        for (let j = -2; j <= 2; j++) {
          const v = z + 0.41 * j;
          box(i % 2 ? "clay" : "denim", 0.07, 0.69, 0.39, x - s * 0.74, 2.73, v);
          box("linen", 0.078, 0.023, 0.39, x - s * 0.74, 2.46, v);
        }
        box("walnut", 0.86, 0.08, 2.16, x - s * 0.5, 3.07, z);
        const signX = x - s * 1.39,
          signZ = z - 1.34;
        box("espresso", 0.2, 1.76, 0.62, signX, 2.42, signZ);
        panel(
          title,
          () =>
            canvasMap(256, 768, (c) => {
              c.fillStyle = "#edcc96";
              c.fillRect(0, 0, 256, 768);
              [...title].forEach((ch, j) =>
                label(c, ch, 128, 384 + (j - (title.length - 1) / 2) * 168, 142, "#412d25"),
              );
            }),
          0.53,
          1.57,
          signX - s * 0.11,
          2.42,
          signZ,
          -s * q,
        );
        if (s < 0 && i < 2) {
          plaque(i ? "售票口/きっぷ" : "大學前　→　中央站/普通　・　快速", x + 0.46, 1.74, z, 2.16, 1.04, q);
          continue;
        }
        for (let j = 0; j < 3; j++) {
          const y = 0.78 + j * 0.5;
          box("walnut", 0.52, 0.05, 4.62, x - s * 0.09, y, z);
          if (s < 0)
            for (let k = -15; k <= 15; k++) {
              const h = 0.26 + ((k + 15 + j) % 5) * 0.035;
              box(
                (["sage", "clay", "slate", "linen"] as const)[(k + 15 + j) % 4],
                0.32,
                h,
                0.13,
                x - s * 0.09,
                y + 0.025 + h / 2,
                z + k * 0.145,
              );
            }
          else for (let k = -3; k <= 3; k++) pastries(x - s * 0.08, y + 0.025, z + k * 0.61);
        }
      }
    }
    for (const x of [15.4, 16.1, 19.9, 20.6]) pastries(x, 1.1, 4.46);
    box("walnut", 11.08, 0.13, 0.23, 18, 4.34, 3.94);
    panel(windowView, () => landscape(windowView), 10.7, 0.73, 18, 4.92, 2.04);
    for (const z of [9, 15.2, 20.45]) {
      round(22.39, z, 1.34, 0.76);
      for (const s of sides) seat(22.39, z + s * 1.19, s < 0 ? 0 : pi);
    }
    plaque("珈琲屋/手沖咖啡　八十元/紅茶　六十元/檸檬塔　九十元", 23.54, 1.56, 16.6, 1.74, 1.36);
    footprint(23.54, 16.6, 0.26, 1.9);
    for (const z of [15.94, 17.26]) box("walnut", 0.13, 1, 0.12, 23.54, 0.5, z);
    footprint(13.84, 8.4, 0.58, 1.62);
    box("walnut", 0.56, 0.1, 1.52, 13.84, 0.05, 8.4);
    box("oak", 0.09, 2, 0.1, 13.84, 1, 8.4);
    plaque("電車路線/大學前 → 中央站", 13.84, 1.79, 8.4, 1.43, 0.94, q);
    person("faculty", npcRoleLabel, 13.78, 6.48, 1.18, "professor");
    person("reader", "品萱", 13.94, 14.9, -1.23, "student", "fieldnotes");
    person("books", "以安", 13.82, 16.63, -2.37);
    person("browse", "沛晴", 13.33, 12.64, -1.37, "student", "linen");
    person("coffee", "思妤", 21.31, 13.63, 1.28, "student", "indigo");
    person("talk", "奕辰", 22.61, 12.29, -0.72);
    person("menu", "承翰", 21.18, 16.61, 2.24, "student", "fieldnotes");
  }
  if (home) {
    for (const s of sides) {
      const x = 18 + s * 10.9;
      box("limewash", 0.2, 3.55, 17.4, x, 1.775, 18.9);
      box("oak", 0.08, 1.08, 17.4, x - s * 0.13, 0.54, 18.9);
      box("birch", 0.16, 0.08, 17.4, x - s * 0.16, 1.09, 18.9);
      footprint(x, 18.95, 0.4, 17.4, false);
      for (let j = 0; j < 6; j++) box("birch", 1.15, 1.13, 0.21, 18 + s * (4 + j * 1.17), 0.565, north - 0.03);
    }
    // Sleeping alcove and reading window.
    box("birch", 0.23, 3.55, 6.46, 11.61, 1.775, 13.48);
    footprint(11.61, 13.48, 0.23, 6.46);
    shelf(11.14, 13.47, 7);
    const hills = (t: number) => () =>
      canvasMap(400, 380, (c) => {
        c.fillStyle = "#fae8cc";
        c.fillRect(0, 0, 400, 380);
        c.fillStyle = "#e39b6a";
        c.beginPath();
        c.arc(200 + t * 83, 112, 59, 0, 7);
        c.fill();
        ["#abbfae", "#759292", "#476362"].forEach((color, i) => {
          c.fillStyle = color;
          c.beginPath();
          c.ellipse(200 + t * (i % 2 ? 155 : -114), 340 + i * 56, 306, 179, 0, 0, 7);
          c.fill();
        });
      });
    const bed = 15.35;
    footprint(13.53, bed, 3.6, 2.43);
    box("oak", 3.58, 0.35, 2.4, 13.53, 0.175, bed);
    box("oak", 0.16, 1.53, 2.4, 11.83, 0.765, bed);
    box("linen", 0.22, 0.97, 2.22, 12.0, 1, bed);
    box("cotton", 3.12, 0.31, 2.19, 13.68, 0.505, bed);
    box("cotton", 2.29, 0.25, 2.27, 14.14, 0.78, bed);
    shape("oval", "cotton", 2.48, 0.34, 2.38, 14.1, 0.84, bed);
    for (const t of sides) {
      shape("oval", "cotton", 0.86, 0.59, 1.1, 12.54, 0.94, bed + t * 0.54, 0, 0, -0.34);
      box("denim", 0.77, 0.49, 0.06, 14.75, 0.75, bed + t * 1.15);
      box("walnut", 0.09, 1.04, 1.13, 11.78, 2.38, bed + t * 0.69);
      panel("hills" + t, hills(t), 1, 0.91, 11.831, 2.38, bed + t * 0.69, q);
    }
    box("denim", 0.77, 0.1, 2.35, 14.75, 0.991, bed);
    for (const x of [14.43, 14.51]) box("linen", 0.023, 0.006, 2.34, x, 1.044, bed);
    shape("round", "linen", 3, 0.006, 1.46, 14.01, 0.012, 17.5);
    footprint(12.46, 13, 0.88, 0.88);
    shape("round", "oak", 0.48, 0.58, 0.48, 12.46, 0.29, 13);
    shape("round", "birch", 0.88, 0.09, 0.88, 12.46, 0.625, 13);
    shape("round", "brass", 0.07, 0.42, 0.07, 12.46, 0.88, 13);
    shape("round", "warm", 0.49, 0.34, 0.49, 12.46, 1.23, 13);
    shape("round", "linen", 0.51, 0.05, 0.51, 12.46, 1.41, 13);
    panel(windowView, () => landscape(windowView), 6.63, 2.05, 7.24, 2.19, 20.03, q);
    for (let i = -2; i <= 2; i++) box("oak", 0.15, 2.26, 0.09, 7.34, 2.17, 20.03 + i * 1.63);
    footprint(8.34, 19.6, 1.69, 3.8);
    box("oak", 1.65, 0.38, 3.8, 8.34, 0.19, 19.6);
    for (let j = -1; j <= 1; j++) {
      box("sage", 1.49, 0.26, 1.21, 8.38, 0.5, 19.6 + j * 1.23);
      shape("oval", "sage", 0.61, 1.36, 1.58, 7.81, 0.74, 19.6 + j * 1.23);
    }
    light(8.5, 17.33, 0, true);
    person("reader", "品萱", 10.04, 19.12, -0.92, "student", "fieldnotes");
    table(18, 11.37, 4.3, 1.25);
    for (const s of sides)
      monitor(18 + s * 0.41, 11.23, 0.76, -s * 0.15, () => notice(s < 0 ? "今日筆記/間隔複習" : "讀書計畫/主題整理"));
    chair(18, 12.58, pi);
    books(16.95, 0.76, 11.49);
    r.lamp(16.31, 11.22);
    shelf(14.1, 12.24, 7);
    shape("round", "linen", 2.55, 0.006, 2.55, 18, 0.012, 12.59);
    const rug = panel(
      "oatmeal-rug",
      () =>
        canvasMap(1024, 640, (c) => {
          c.fillStyle = "#d7bc96";
          c.fillRect(0, 0, 1024, 640);
          for (let i = 0; i < 1024; i += 6) {
            c.fillStyle = "#fff5dc66";
            c.fillRect(i, 0, 3, 640);
            c.fillStyle = "#83664633";
            c.fillRect(0, i, 1024, 2);
          }
          for (const inset of [18, 32, 56]) {
            c.strokeStyle = inset === 32 ? "#aa7958" : "#f8e6cc";
            c.lineWidth = inset === 32 ? 8 : 5;
            c.strokeRect(inset, inset, 1024 - inset * 2, 640 - inset * 2);
          }
        }),
      4.86,
      3.04,
      18,
      0.009,
      16.97,
    );
    rug.rotation.x = -q;
    footprint(18, 16.71, 1.88, 1.88);
    shape("round", "walnut", 1.03, 0.08, 1.03, 18, 0.049, 16.71);
    shape("round", "oak", 0.45, 0.34, 0.45, 18, 0.259, 16.71);
    shape("round", "oak", 1.88, 0.091, 1.88, 18, 0.4745, 16.71);
    cup(18.49, 0.52, 16.84);
    for (const s of sides) {
      const x = 18 + s * 1.62;
      footprint(x, 17.69, 1.02, 1.02);
      for (let i = 0; i < 6; i++) shape("round", i % 2 ? "linen" : "oakTrim", 1, 0.05, 1, x, 0.034 + i * 0.05, 17.69);
      shape("oval", s < 0 ? "leafLight" : "clay", 1.02, 0.18, 1.02, x, 0.31, 17.69);
      const page = 17.8 + s * 0.205;
      box("sage", 0.41, 0.02, 0.59, page, 0.53, 16.77);
      box("cotton", 0.395, 0.045, 0.56, page, 0.5625, 16.77);
      for (let i = 0; i < 9; i++) box("felt", i % 4 ? 0.29 : 0.21, 0.003, 0.012, page, 0.586, 16.57 + i * 0.048);
    }
    // Coffee peninsula adjacent to the desk, with an open notebook at the near edge.
    footprint(22.51, 12.7, 4.34, 1.33);
    box("oak", 4.21, 0.9, 1.2, 22.51, 0.45, 12.7);
    box("cotton", 4.34, 0.08, 1.33, 22.51, 0.94, 12.7);
    for (let j = 0; j < 5; j++) box("birch", 0.79, 0.76, 0.05, 20.86 + j * 0.82, 0.47, 13.31);
    for (const s of sides) {
      box("cotton", 0.32, 0.027, 0.41, 21.36 + s * 0.165, 0.994, 13);
      for (let j = 0; j < 7; j++) box("felt", 0.24, 0.004, 0.006, 21.36 + s * 0.165, 1.01, 12.86 + j * 0.046);
    }
    cup(21.98, 0.98, 13.1);
    pastries(22.8, 0.98, 12.76);
    shape("round", "brushed", 0.38, 0.5, 0.38, 24, 0.25 + 0.98, 12.66);
    shape("round", "glass", 0.34, 0.31, 0.34, 23.45, 1.135, 12.66);
    shape("round", "cotton", 0.4, 0.23, 0.4, 23.45, 1.43, 12.66);
    box("brass", 0.04, 0.57, 0.04, 23.45, 1.265, 12.4);
    box("brass", 0.12, 0.04, 0.42, 23.45, 1.31, 12.6);
    person("echo", "Echo 學伴", 21.32, 14.03, -0.38, "mentor", "echo");
    footprint(27.9, 14.12, 1.5, 7.7);
    box("oak", 1.47, 3.17, 7.7, 27.9, 1.585, 14.12);
    for (let j = -2; j <= 2; j++) {
      const z = 14.12 + j * 1.51;
      box("birch", 0.09, 2.97, 1.46, 27.14, 1.58, z);
      box("brass", 0.08, 0.53, 0.047, 27.06, 1.45, z + 0.58);
      if (j === 1) {
        panel(
          "mirror",
          () =>
            canvasMap(256, 512, (c) => {
              const gradient = c.createLinearGradient(0, 0, 256, 512);
              ["#e1e8e7", "#92abb5", "#e5d7c0"].forEach((v, i) => gradient.addColorStop(i / 2, v));
              c.fillStyle = gradient;
              c.fillRect(0, 0, 256, 512);
              c.rotate(0.51);
              c.fillStyle = "#ffffff61";
              for (const x of [206, 268]) c.fillRect(x, -156, 36, 715);
            }),
          1.14,
          2.62,
          27.08,
          1.58,
          z,
          -q,
        );
        box("mirror", 0.01, 2.62, 1.14, 27.06, 1.58, z);
      }
    }
    footprint(27.91, 19.99, 1.45, 3.9);
    box("oak", 1.45, 0.8, 3.9, 27.91, 0.4, 19.99);
    for (const y of [0.85, 1.68, 2.51]) box("birch", 1.45, 0.1, 3.9, 27.91, y, 19.99);
    for (const z of [18.7, 21.3]) {
      box("felt", 0.95, 0.54, 1.04, 27.75, 1.17, z);
      box("linen", 0.98, 0.07, 1.08, 27.75, 1.44, z);
      box("espresso", 0.02, 0.09, 0.34, 27.27, 1.23, z);
    }
    function stack(y: number, z: number) {
      for (const [i, cover] of (["denim", "clay", "sage", "apricot"] as const).entries()) {
        const v = z + (i % 2) * 0.07;
        box(cover, 0.58, 0.1, 0.82, 27.58, y + i * 0.1 + 0.05, v);
        box("cotton", 0.012, 0.04, 0.32, 27.29, y + i * 0.1 + 0.05, v);
      }
    }
    stack(0.9, 20);
    stack(2.56, 21.26);
    // Radio, framed landscape and headphones.
    box("walnut", 0.48, 0.52, 0.97, 27.56, 1.99, 18.74);
    box("linen", 0.035, 0.42, 0.55, 27.32, 1.99, 18.58);
    for (let i = 0; i < 7; i++) box("felt", 0.015, 0.36, 0.021, 27.3, 1.99, 18.37 + i * 0.07);
    for (const y of [1.89, 2.11]) shape("round", "brushed", 0.14, 0.09, 0.14, 27.3, y, 19.04, 0, 0, q);
    box("espresso", 0.12, 0.66, 0.79, 27.45, 2.06, 20);
    panel("hills1", hills(1), 0.68, 0.55, 27.385, 2.06, 20, -q);
    box("desk", 0.36, 0.05, 0.45, 27.52, 1.755, 21.29);
    box("walnut", 0.06, 0.58, 0.06, 27.52, 2.07, 21.29);
    for (let i = -6; i <= 6; i++) {
      const a = (i * pi) / 12;
      shape("beam", "desk", 0.11, 0.046, 0.085, 27.52, 2.1 + 0.26 * Math.cos(a), 21.29 + 0.26 * Math.sin(a), 0, a);
    }
    for (const s of sides) shape("oval", "denim", 0.26, 0.3, 0.17, 27.52, 2.04, 21.29 + s * 0.26);
    shape("round", "clay", 0.54, 0.37, 0.54, 27.55, 2.745, 18.77);
    for (let i = -2; i <= 2; i++)
      for (let j = 0; j < 7 - Math.abs(i); j++)
        shape(
          "oval",
          j % 2 ? "leafLight" : "leaf",
          0.23,
          0.26,
          0.19,
          27.5 - Math.min(j, 3) * 0.16,
          2.97 - Math.max(0, j - 2) * 0.17,
          18.77 + i * 0.15,
          0,
          i * 0.3,
        );
    shape("round", "linen", 0.32, 0.36, 0.32, 27.56, 2.74, 20);
    box("espresso", 0.018, 0.06, 0.018, 27.56, 2.95, 20);
    plant(25.65, 17.54, 1.3);
  }
  return r.finish();
}
