import type { artAssembly } from "../materials";
import type { Commons } from "./commonsPrints";

export function ceiling(
  { box, shape }: ReturnType<typeof artAssembly>,
  kind: Commons,
  left: number,
  right: number,
  back: number,
  opening: number,
) {
  const sides = [-1, 1],
    width = right - left,
    mid = (left + right) / 2;
  const home = kind === "home-base",
    street = kind === "immersion-street",
    salon = kind === "seminar-salon";
  const height = home ? 3.55 : 4.55;
  for (const s of sides) {
    const w = (s < 0 ? 18 - left : right - 18) - opening;
    if (w > 0 && back > 0)
      box("limewash", w, 0.14, back, 18 + s * (opening + w / 2), home ? 3.27 : 4.62, 24 + back / 2);
  }
  if (street) {
    // Barrel vault spanning the two shop ridges, with timber ties and king posts.
    const arch = (i: number) => [6.5 * Math.sin((i * Math.PI) / 24), 3.8 + 2.22 * Math.cos((i * Math.PI) / 24)];
    for (let i = -12; i < 12; i++) {
      const [a, b] = arch(i),
        [x, y] = arch(i + 1),
        angle = Math.atan2(y - b, x - a),
        length = Math.hypot(x - a, y - b);
      box("twilight", length + 0.035, 0.12, 23.96, 18 + (x + a) / 2, (y + b) / 2, 12, angle);
      for (const z of [2, 7.5, 13, 18.5, 23.8])
        box("walnut", length + 0.035, 0.15, 0.14, 18 + (x + a) / 2, (y + b) / 2 - 0.11, z, angle);
    }
    for (const z of [2, 7.5, 13, 18.5, 23.8]) {
      box("walnut", 13, 0.13, 0.16, 18, 4.48, z);
      box("oak", 0.09, 1.4, 0.12, 18, 5.18, z);
      for (const s of sides) box("oak", 3.56, 0.09, 0.11, 18 + s * 1.68, 5.13, z, -s * 0.37);
    }
    for (const z of [0.1, 23.92]) box("twilight", 13, 1.65, 0.12, 18, 5.23, z);
    return;
  }
  box("limewash", width, 0.14, 24, mid, height + 0.07, 12);
  if (home) {
    for (const z of [11, 16, 21]) box("birch", 22, 0.2, 0.32, 18, 3.45, z);
    box("limewash", 22, 0.35, 1.4, 18, 3.375, 23.3);
    for (const x of [9, 12, 18, 24, 27]) for (const z of [12, 18.5]) downlight(x, z, 0.32);
    return;
  }
  function downlight(x: number, z: number, diameter: number) {
    shape("round", "cotton", diameter, 0.016, diameter, x, height - 0.008, z);
    shape("round", "softWhite", diameter * 0.83, 0.006, diameter * 0.83, x, height - 0.019, z);
  }
  // Seminar rooms and the library share the same shallow ceiling.
  // Individual inset frames keep the relief shallow and break up long perspective lines.
  const cell = (width - 0.4) / 7;
  for (let i = 0; i < 7; i++) {
    const x = left + 0.2 + (i + 0.5) * cell;
    for (const z of [3, 9, 15, 21]) {
      const trim = salon ? 0.055 : 0.11;
      const relief = salon ? 0.024 : 0.045;
      const y = height - relief / 2;
      for (const s of sides) {
        box("plaster", cell - 0.28, relief, trim, x, y, z + s * (2.84 - trim / 2));
        box("plaster", trim, relief, 5.68 - 2 * trim, x + (s * (cell - 0.28 - trim)) / 2, y, z);
      }
      if (salon) downlight(x, z, 0.51);
      else {
        box("cotton", 1.72, 0.03, 0.91, x, height - 0.015, z);
        box("softWhite", 1.58, 0.008, 0.77, x, height - 0.034, z);
      }
    }
  }
}
