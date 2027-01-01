import type { Group } from "three";
import type { ArtExteriorBuildResult, ArtThemeContext, CampusBuildingSpec } from "../../../../../contracts/types";
import { artAssembly, nameplate } from "../materials";

export function buildTower(spec: CampusBuildingSpec, ctx: ArtThemeContext): ArtExteriorBuildResult<Group> {
  const { group, box, panel, shadow, mount, applyTheme: themeAssembly, dispose } = artAssembly(ctx, spec);
  const cladding = spec.id === "dept-csie" ? "brushed" : "stone";
  const [w, d] = spec.footprint,
    x = w / 2,
    z = d / 2;
  const roof = spec.height - 0.55,
    rise = (roof - 3.1) / (spec.floors - 1);
  const a = x - 0.95,
    b = z - 0.45;
  group.name = spec.id;
  const light = spec.visualDiff.colorTempK >= 5400 ? "ice" : "warm";
  shadow(0, 0, w, d);

  // Recessed lobby with a continuous granite sill and a folded metal fascia.
  box("slate", w, 0.06, d, 0, 0.03, 0);
  box("steel", 3.5, 0.008, 0.075, 0, 0.064, z - 0.06);
  box("slate", 4.68, 2.95, d - 2.25, 0, 1.535, -1.125);
  box(cladding, w, 0.09, d, 0, 3.055, 0);
  for (const s of [-1, 1]) {
    box(cladding, x - 2.48, 2.95, d, (s * (x + 2.2)) / 2, 1.535, 0);
    for (const t of [-1, 1]) box("slate", 0.14, 2.95, 0.76, s * (x - 0.07), 1.535, t * (z - 0.38));
    // Recesses in the stone wings echo the shaft windows at pedestrian height.
    box("slate", 0.036, 1.85, d - 1.55, s * (x - 0.122), 1.69, 0);
    box("glass", 0.025, 1.78, d - 1.61, s * (x - 0.083), 1.69, 0);
    for (let k = -2; k <= 2; k++) {
      box("steel", 0.085, 1.85, 0.051, s * (x - 0.095), 1.69, k * 0.91);
      if (k !== 2) box(light, 0.012, 0.04, 0.62, s * (x - 0.097), 2.39, k * 0.91 + 0.455);
    }
    box(cladding, 0.14, 0.085, d - 1.4, s * (x - 0.07), 0.748, 0);
    box("steel", 0.075, 2.9, 0.045, s * 1.56, 1.51, z - 2.22);
    box("glass", 0.68, 2.95, 0.04, s * 2, 1.535, z - 0.72);
    box("steel", 0.055, 2.95, 0.09, s * 1.67, 1.535, z - 0.72);
    for (let j = 0; j < 5; j++) box("steel", 0.055, 2.95, 0.12, s * (2.41 + j * 0.15), 1.535, z - 0.06);
    box(light, 0.05, 2.53, 0.05, s * 1.43, 1.61, z - 2.21);
  }
  box(cladding, 2.7, 0.82, 0.24, 0, 0.47, z - 2.13);
  box("steel", 2.79, 0.06, 0.32, 0, 0.91, z - 2.09);
  for (const s of [-1, 1]) box("glass", 0.68, 2.93, 0.028, s * 2, 1.525, z - 0.83);
  box(light, 2.7, 0.052, 0.045, 0, 2.72, z - 2.22);
  box("slate", 4.86, 0.5, 1.5, 0, 3.25, z - 0.78);
  box("steel", 4.9, 0.045, 1.53, 0, 3.0225, z - 0.78);
  box(light, 3.68, 0.028, 0.16, 0, 2.986, z - 0.12);
  const sign = panel(
    "name",
    () => nameplate(spec.shortTitle, spec.visualDiff.accentHex),
    2.36,
    0.45,
    0,
    3.26,
    z - 0.008,
  );

  // Opaque floor cores behind recessed ribbons of glazing on all four elevations.
  box("slate", 2 * a - 0.7, roof - 3.1, 2 * b - 0.7, 0, (roof + 3.1) / 2, 0);
  for (const s of [-1, 1])
    for (const t of [-1, 1]) box(cladding, 0.61, roof - 3.1, 0.61, s * (a - 0.305), (roof + 3.1) / 2, t * (b - 0.305));
  for (let i = 0; i < spec.floors - 1; i++) {
    const y = 3.1 + i * rise;
    box("slate", 2 * a - 0.04, 0.34, 2 * b - 0.04, 0, y + 0.17, 0);
    box("steel", 2 * a - 0.03, 0.036, 2 * b - 0.03, 0, y + 0.358, 0);
    for (const s of [-1, 1])
      for (const side of [false, true]) {
        const span = 2 * (side ? b : a) - 1.22,
          edge = side ? a : b;
        function strip(
          mat: Parameters<typeof box>[0],
          width: number,
          h: number,
          depth: number,
          u: number,
          v: number,
          inset: number,
        ) {
          const p = s * (edge - inset);
          if (side) box(mat, depth, h, width, p, y + v, u);
          else box(mat, width, h, depth, u, y + v, p);
        }
        strip("glass", span, rise - 0.376, 0.03, 0, (rise + 0.376) / 2, 0.145);
        for (let k = -2; k <= 2; k++) {
          const u = (span * k) / 5;
          if ((i + k + s) % 3) strip(light, span * 0.15, 0.065, 0.05, u, rise - 0.23, 0.306);
          strip("slate", span * 0.14, 0.28, 0.13, u, 0.516, 0.275);
          if (k < 2) strip("steel", 0.056, rise - 0.376, 0.22, u + span / 10, (rise + 0.376) / 2, 0.09);
        }
      }
  }
  box(cladding, 2 * a + 0.08, 0.12, 2 * b + 0.08, 0, roof - 0.06, 0);
  box(light, 2 * a + 0.09, 0.018, 2 * b + 0.09, 0, roof - 0.095, 0);
  box("slate", 3.94, 0.49, 3.16, 0, roof + 0.245, 0);
  for (const s of [-1, 1])
    for (let j = 1; j <= 4; j++) {
      box("steel", 4, 0.032, 0.09, 0, roof + j * 0.1, s * 1.6);
      box("steel", 0.09, 0.032, 3.2, s * 2, roof + j * 0.1, 0);
    }
  box(cladding, 4.24, 0.06, 3.48, 0, roof + 0.52, 0);
  for (const s of [-1, 1]) box("accent", 0.096, roof - 3.1, 0.06, s * (a - 0.27), (roof + 3.1) / 2, b);
  mount();
  function applyTheme(theme: ArtThemeContext) {
    themeAssembly(theme);
    // The brightest glyph (#edf4f5) stays below .78 in linear RGB.
    if (theme.dark) sign.material.color.setScalar(0.84);
  }
  applyTheme(ctx);
  return { group, batchCount: group.children.length, applyTheme, dispose };
}
