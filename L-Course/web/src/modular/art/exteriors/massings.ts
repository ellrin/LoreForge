import type { ArtThemeContext, CampusBuildingSpec } from "../../../../../contracts/types";
import { artAssembly, nameplate } from "../materials";
import { buildTower } from "./csieTower";

type Site = ReturnType<typeof artAssembly> & {
  w: number;
  d: number;
  x: number;
  z: number;
  h: number;
  floors: number;
  light: "warm" | "ice";
};
const sides = [-1, 1];

function slab({ box, w, d, h, x, z, floors, light }: Site) {
  const top = h - 0.42,
    rise = (top - 2.65) / (floors - 1);
  box("slate", w - 1.82, top, d - 1.96, 0, top / 2, 0);
  for (let i = 0; i < floors; i++) {
    const y = i ? 2.65 + (i - 1) * rise : 0,
      height = i ? rise : 2.65;
    box("stone", w, 0.17, i ? d : d - 0.2, 0, y + height - 0.085, i ? 0 : -0.1);
    box("slate", w - 0.06, 0.04, d - 0.06, 0, y + height - 0.19, 0);
    for (const s of sides) {
      // Continuous sill, deep soffit and recessed light behind each ribbon window.
      const sill = height * 0.32;
      box("stone", 0.45, sill, d - 1, s * (x - 0.72), y + sill / 2, 0);
      box(light, 0.045, 0.13, d - 2.6, s * (x - 0.79), y + height - 0.41, 0);
      if (i || s < 0) box("stone", w - 1, sill, 0.52, 0, y + sill / 2, s * (z - 0.74));
      else for (const t of sides) box("stone", x - 1.9, sill, 0.52, (t * (x + 0.9)) / 2, sill / 2, z - 0.74);
      box("stone", w, 0.13, 0.58, 0, y + height - 0.23, s * (z - 0.29) - (!i && s > 0 ? 0.2 : 0));
      box("glass", 0.035, height - 0.21, d - 1.38, s * (x - 0.62), y + (height - 0.21) / 2, 0);
      if (i || s < 0) box("glass", w - 1.2, height - 0.21, 0.035, 0, y + (height - 0.21) / 2, s * (z - 0.68));
      else box("glass", x - 1.94, 2.44, 0.035, (x - 0.6 + 1.34) / 2, 1.22, z - 0.68);
      for (let j = -2; j <= 2; j++) {
        box("steel", 0.083, height, 0.064, s * (x - 0.59), y + height / 2, ((z - 0.68) * j) / 2);
        if (i || j) box("steel", 0.065, height, 0.09, ((x - 0.62) * j) / 2, y + height / 2, s * (z - 0.65));
        box(light, 0.88, 0.11, 0.06, j * 1.07, y + height - 0.58, s * (z - 0.88));
      }
    }
  }
  box("glass", x - 1.94, 2.44, 0.035, -(x - 0.6 + 1.34) / 2, 1.22, z - 0.68);
  for (const s of sides) {
    box("stone", 0.13, 0.25, d, s * (x - 0.065), top + 0.125, 0);
    box("stone", w - 0.26, 0.25, 0.13, 0, top + 0.125, s * (z - 0.065));
    for (const u of [1.5, x - 0.49])
      for (const t of sides)
        box(
          "stone",
          u === 1.5 ? 0.24 : 0.86,
          top,
          u === 1.5 ? 0.42 : 1.05,
          s * u,
          top / 2,
          t * (z - (u === 1.5 ? 0.53 : 0.87)),
        );
    box("steel", 1.74, 0.42, 1.36, s * 1.17, top + 0.21, -0.51);
    for (let j = 0; j < 9; j++)
      box("leaf", 0.31, 0.24 + 0.035 * (j % 3), 0.45, s * (0.19 + j * 0.35), top + 0.15, z - 0.52);
  }
}

function courtyard({ box, x, d, h, z, floors, group }: Site) {
  const cedar = group.name === "dept-lang",
    academy = group.name === "dept-phil";
  const trim = cedar ? "clay" : academy ? "desk" : "oak";
  const wall = cedar ? "oak" : "stone";
  const top = h - 0.32,
    wing = x - 2.04;
  box("slate", 4.08, top, d - 2.97, 0, top / 2, -1.485);
  box("glass", 4.08, top - 2.54, 0.05, 0, (top + 2.54) / 2, z - 1.52);
  box(trim, 4.08, 0.15, d - 1.38, 0, top - 0.075, -0.69);
  for (const s of sides) {
    const u = s * (x - wing / 2);
    if (cedar) {
      box("clay", x, 0.15, 1.1, (s * x) / 2, 2.8, z - 0.55);
      box("warm", 0.24, 0.53, 0.24, s * 2.14, 2.455, z - 0.16);
      for (const y of [2.17, 2.72]) box("clay", 0.28, 0.06, 0.28, s * 2.14, y, z - 0.16);
    } else if (academy) {
      for (const col of [1.73, x - 0.33]) {
        box("stone", 0.33, top - 0.48, 0.22, s * col, top / 2, z - 0.12);
        for (const y of [0.12, top - 0.12]) box("stone", 0.56, 0.24, 0.24, s * col, y, z - 0.12);
      }
    }
    box(wall, wing - 0.19, top, d - 0.46, u, top / 2, -0.23);
    box("slate", wing - 0.21, top - 0.3, 0.08, u, top / 2, z - 0.43);
    box("glass", wing - 0.21, top - 0.3, 0.04, u, top / 2, z - 0.32);
    for (const t of sides) box(wall, 0.15, top, d, u + (t * (wing - 0.15)) / 2, top / 2, 0);
    for (let j = -2; j <= 2; j++) box(trim, 0.064, top, 0.19, u + (j * (wing - 0.44)) / 5, top / 2, z - 0.18);
    for (let i = 1; i <= floors; i++) {
      const y = (i * top) / floors;
      box(wall, wing, 0.14, d, u, y - 0.07, 0);
      box("slate", 0.04, (top / floors) * 0.54, d - 1, s * (x - 0.021), y - (top / floors) * 0.47, 0);
      for (let j = -3; j <= 3; j++)
        box(trim, 0.07, (top / floors) * 0.56, 0.08, s * (x - 0.035), y - (top / floors) * 0.47, j * 0.62);
    }
    box("glass", 0.68, 2.54, 0.046, s * 1.69, 1.27, z - 1.52);
    box(wall, 0.56, 0.69, 1.46, s * 1.73, 0.345, z - 0.84);
    box(trim, 0.39, top - 0.69, 0.54, s * 1.73, (top + 0.69) / 2, z - 0.52);
    box(wall, 0.55, 0.32, 1.54, s * 1.73, top - 0.16, z - 0.78);
  }
  box(cedar ? "clay" : academy ? "desk" : wall, 2 * x, 0.21, d, 0, top + 0.105, 0);
  box("glass", 3.52, 0.11, d - 2, 0, top + 0.265, -0.38);
}

function workshop({ box, group, w, d, x, z, h, light }: Site) {
  const eave = h - 0.88,
    sill = 2.76,
    high = eave - sill;
  const farm = group.name === "dept-agri";
  const wall = farm ? "limestone" : "stone";
  const frame = farm ? "oak" : "steel";
  // Recess the opaque core behind the clerestories and leave a shallow glazed vestibule.
  box("slate", w - 0.92, eave, d - 1.56, 0, eave / 2, -0.65);
  box(wall, w - 0.12, sill, 0.42, 0, sill / 2, -z + 0.22);
  box("slate", w - 0.94, high, 0.85, 0, sill + high / 2, z - 1.03);
  box("slate", 3.86, sill, 0.16, 0, sill / 2, z - 1.34);
  box(light, 3.54, 0.08, 0.04, 0, 2.1, z - 1.24);
  box("glass", w - 1.04, high, 0.04, 0, sill + high / 2, z - 0.32);
  for (const s of sides) {
    const wing = x - 1.91;
    box(wall, wing, sill, 0.48, s * (x - wing / 2), sill / 2, z - 0.29);
    box(wall, 0.52, sill, d - 1.1, s * (x - 0.32), sill / 2, 0);
    for (const t of sides) box(wall, 0.56, eave, 0.58, s * (x - 0.28), eave / 2, t * (z - 0.29));
    box("glass", 0.04, high, d - 1.1, s * (x - 0.24), sill + high / 2, 0);
    box(frame, 0.57, 0.12, d, s * (x - 0.29), sill, 0);
    box("glass", 0.95, 2.25, 0.04, s * 0.48, 1.125, z - 0.37);
    box("glass", 0.57, 2.25, 0.04, s * 1.635, 1.125, z - 0.37);
    box(frame, 0.05, 0.59, 0.06, s * 0.1, 1.05, z - 0.32);
    for (let j = -2; j <= 2; j++) {
      const v = (j * (d - 1.16)) / 5;
      box(light, 0.04, 0.14, (d - 1.16) * 0.16, s * (x - 0.435), eave - 0.65, v);
      if (j < 2) box(frame, 0.24, high, 0.07, s * (x - 0.22), sill + high / 2, v + (d - 1.16) / 10);
    }
  }
  for (let j = -3; j <= 3; j++) {
    const bay = (w - 1.12) / 7;
    box(light, bay * 0.82, 0.14, 0.04, j * bay, eave - 0.65, z - 0.58);
    if (j < 3) box(frame, 0.07, high, 0.25, (j + 0.5) * bay, sill + high / 2, z - 0.31);
  }
  box(frame, w, 0.12, 0.51, 0, sill, z - 0.26);
  box("slate", w, 0.16, d, 0, eave - 0.08, 0);
  // Folded roof with backed vertical north lights.
  const pitch = Math.atan(0.74 / x);
  for (const s of sides) {
    const u = (s * x) / 2,
      edge = u + x / 2;
    box(frame, x / Math.cos(pitch) - 0.04, 0.14, d, u, eave + 0.41, 0, pitch);
    box("slate", 0.08, 0.72, d - 0.08, edge - 0.18, eave + 0.36, 0);
    box(light, 0.03, 0.09, d - 0.32, edge - 0.12, eave + 0.52, 0);
    box("glass", 0.06, 0.76, d - 0.06, edge - 0.04, eave + 0.38, 0);
    for (const t of sides)
      for (let i = 0; i < 24; i++) {
        const rise = 0.04 + (0.74 * (i + 0.5)) / 24;
        box(frame, x / 24, rise, 0.06, u - x / 2 + ((i + 0.5) * x) / 24, eave + rise / 2, t * (z - 0.05));
      }
  }
}

export function exterior(spec: CampusBuildingSpec, ctx: ArtThemeContext) {
  // Keep the registry palette intact for the interior, map and UI.
  const accents: Record<string, string> = {
    "dept-lang": "#b65e38",
    "dept-phil": "#827e92",
    "dept-csie": "#788e87",
    "dept-agri": "#80865d",
  };
  const accentHex = accents[spec.id];
  if (accentHex) spec = { ...spec, visualDiff: { ...spec.visualDiff, accentHex } };
  if (spec.massing === "tower") return buildTower(spec, ctx);
  const art = artAssembly(ctx, spec);
  const { box, group, panel, mount, applyTheme, dispose } = art;
  const [w, d] = spec.footprint,
    x = w / 2,
    z = d / 2;
  const light = spec.visualDiff.colorTempK >= 5000 ? "ice" : "warm";
  group.name = spec.id;
  box("slate", w, 0.08, d, 0, 0.04, 0);
  ({ slab, courtyard, workshop })[spec.massing]({ ...art, w, d, x, z, h: spec.height, floors: spec.floors, light });
  const inset = { slab: 0.68, courtyard: 1.52, workshop: 0.36 }[spec.massing];
  for (const s of sides) {
    box("slate", 0.13, 2.45, 0.24, s * 1.34, 1.225, z - inset);
    box(light, 0.038, 2.18, 0.04, s * 1.27, 1.2, z - inset + 0.1);
    box("glass", 0.31, 2.3, 0.04, s * 1.11, 1.15, z - inset);
  }
  box("slate", 3.82, 0.45, inset + 0.23, 0, 2.48, z - inset / 2 - 0.13);
  box(light, 3.44, 0.024, 0.095, 0, 2.25, z - 0.14);
  const lit = spec.massing === "slab" || spec.massing === "workshop";
  if (lit) {
    box("slate", 3.82, 0.68, 0.15, 0, 2.51, z - 0.09);
    for (const s of sides) box(light, 3.68, 0.032, 0.04, 0, 2.51 + s * 0.31, z - 0.025);
  }
  panel(
    lit ? "slab-name" : "name",
    () => nameplate(spec.massing === "workshop" ? spec.title : spec.shortTitle, spec.visualDiff.accentHex),
    lit ? 2.64 : 2.18,
    lit ? 0.56 : 0.428,
    0,
    lit ? 2.51 : 2.48,
    z - 0.009,
  );
  for (const s of sides) box("accent", 0.082, 2.22, 0.055, s * 1.42, 1.14, z - inset + 0.12);
  box("accent", 3.82, 0.052, 0.06, 0, lit ? 2.79 : 2.67, z - 0.033);
  // Lintel returns share the accent batch with recessed jambs.
  for (const s of sides) {
    const count = spec.gridCol + 2;
    for (let i = 0; i < count; i++) {
      const u = 1.98 + ((x - 2.25) * (i + 0.5)) / count;
      const shop = spec.massing === "workshop";
      const depth = shop ? 0.21 : spec.massing === "slab" ? 0.43 : 0.24;
      box("accent", 0.053, shop ? 0.58 : 0.31, depth, s * u, shop ? 0.37 : 2.48, z - depth / 2 - 0.01);
    }
  }
  mount();
  return { group, batchCount: group.children.length, applyTheme, dispose };
}
