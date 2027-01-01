import type { Room } from "./studios";
import { canvasMap } from "../materials";

export function forum(r: Room) {
  const { shape, box, footprint, chair, sides, books, panel } = r;
  const library = r.group.name === "atrium-reading-rotunda",
    policy = r.group.name === "policy-roundtable-ring";
  const z = 10.7,
    pi = Math.PI;
  const covers = ["denim", "clay", "sage", "linen", "walnut"] as const;
  function stacks(x: number, levels: number, y: number) {
    for (let j = 0; j <= levels; j++) {
      shape("round", "walnut", 1.88, 0.05, 1.88, x, y + j * 0.325, z);
      if (j === levels) break;
      for (let i = 0; i < 42; i++) {
        const a = (i * pi) / 21,
          h = 0.19 + 0.019 * ((i + 3 * j) % 5);
        shape(
          "beam",
          covers[(i + j) % 5],
          0.101,
          h,
          0.32,
          x + 0.724 * Math.sin(a),
          y + j * 0.325 + 0.025 + h / 2,
          z + 0.724 * Math.cos(a),
          a,
        );
      }
    }
  }
  if (library) {
    footprint(18, z, 6.3, 6.3);
    shape("round", "walnut", 2.66, 0.73, 2.66, 18, 0.365, z);
    shape("round", "oak", 6.3, 0.11, 6.3, 18, 0.785, z);
    stacks(18, 2, 0.865);
    for (const s of sides) {
      footprint(18 + s * 6.2, z, 1.88, 1.88);
      stacks(18 + s * 6.2, 9, 0.025);
    }
    for (let i = 0; i < 12; i++) {
      const a = (i * pi) / 6,
        x = 18 + 2.37 * Math.sin(a),
        v = z + 2.37 * Math.cos(a);
      shape("round", "brass", 0.35, 0.05, 0.35, x, 0.865, v);
      shape("round", "brass", 0.05, 0.46, 0.05, x, 1.1, v);
      shape("oval", "leaf", 0.67, 0.29, 0.38, x, 1.34, v, a);
      shape("beam", "warm", 0.53, 0.044, 0.25, x, 1.25, v, a);
      books(x + 0.51 * Math.cos(a), 0.84, v - 0.51 * Math.sin(a));
    }
  } else {
    footprint(18, z, 6.68, 6.68);
    for (let i = 0; i < 48; i++) {
      const a = (i * pi) / 24,
        dx = Math.sin(a),
        dz = Math.cos(a);
      if (!policy && Math.cos(a) > 0.73) continue;
      for (const radius of policy ? [1.73, 2.78] : [2.78]) {
        const y = radius < 2 ? 0.98 : 0.8;
        shape(
          "beam",
          policy ? "walnut" : "stone",
          radius * 0.136,
          0.106,
          0.99,
          18 + dx * radius,
          y,
          z + dz * radius,
          a,
        );
        shape(
          "beam",
          "accent",
          radius * 0.16,
          0.031,
          0.06,
          18 + dx * (radius + 0.48),
          y - 0.055,
          z + dz * (radius + 0.48),
          a,
        );
        if (i % 3 === 0)
          shape("beam", "desk", 0.17, y - 0.05, 0.63, 18 + dx * radius, (y - 0.05) / 2, z + dz * radius, a);
      }
      if (i % 4 === 0) books(18 + dx * 2.81, 0.853, z + dz * 2.81);
    }
    shape("round", "slate", 2.34, 0.83, 2.34, 18, 0.415, z);
    if (policy) {
      for (let i = -3; i <= 3; i++)
        for (const s of sides) {
          const h = 0.14 + (0.5 + 0.5 * Math.sin(i * 1.8 + s)) * (s === 1 ? 0.31 : 0.58);
          box(s === 1 ? "accent" : "blue", 0.24, h, 0.36, 18 + i * 0.28, 0.83 + h / 2, z + s * 0.22);
        }
    } else {
      box("desk", 1.94, 0.68, 0.84, 18, 1.17, z);
      panel(
        "sales",
        () =>
          canvasMap(960, 300, (c) => {
            c.fillStyle = "#16374b";
            c.fillRect(0, 0, 960, 300);
            for (let j = 0; j < 14; j++) {
              c.fillStyle = j % 2 ? "#8ec3d6" : "#eeb769";
              c.fillRect(29 + j * 65, 272, 49, -61 - 12 * j - 42 * Math.sin(j));
            }
          }),
        1.83,
        0.57,
        18,
        1.17,
        z + 0.425,
      );
    }
  }
  for (let i = 0; i < 12; i++) {
    const a = (pi * i) / 6;
    if (!library && !policy && Math.cos(a) > 0.73) continue;
    const d = library ? 4.14 : 4.36;
    chair(18 + d * Math.sin(a), z + d * Math.cos(a), a + pi);
  }
  if (!policy)
    for (const s of sides) {
      const x = 18 + s * 9.75;
      if (library) {
        for (const v of [7, 12, 17, 21]) r.shelf(x, v, 6);
      } else {
        for (const v of [6, 11, 20]) {
          r.table(x, v, 1.58, 3.75);
          for (const t of sides) {
            chair(x + s * 1.38, v + t * 0.82, (-s * pi) / 2);
            books(x, 0.76, v + t * 0.82);
          }
        }
      }
    }
}
