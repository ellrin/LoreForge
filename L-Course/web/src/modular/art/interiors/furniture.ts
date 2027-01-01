import { artAssembly, terminal } from "../materials";

export function furniture(art: ReturnType<typeof artAssembly>,
  footprint: (x: number, z: number, w: number, d: number) => void) {
  const { box, shape, panel } = art;
  const sides = [-1, 1];

  function chair(x: number, z: number, yaw: number) {
    footprint(x, z, .84, .84);
    const sin = Math.sin(yaw), cos = Math.cos(yaw);
    shape("round", "steel", .086, .36, .086, x, .25, z);
    for (let i = 0; i < 5; i++) {
      const a = yaw + i * Math.PI * .4;
      const dx = Math.sin(a), dz = Math.cos(a);
      shape("beam", "steel", .05, .045, .31, x + dx * .135, .0875, z + dz * .135, a);
      shape("round", "desk", .078, .065, .078, x + dx * .278, .0325, z + dz * .278);
    }
    shape("beam", "desk", .48, .06, .45, x, .426, z, yaw);
    shape("oval", "felt", .61, .14, .58, x, .482, z, yaw);
    for (let j = -2; j <= 2; j++) {
      const u = j * .104, v = -.27 + j * j * .012;
      const px = x + cos * u + sin * v, pz = z - sin * u + cos * v;
      shape("beam", "slate", .112, .55 - j * j * .016, .066, px, .745, pz, yaw - j * .22, -.11);
      shape("beam", "felt", .108, .37 - j * j * .014, .038, px + sin * .046, .816, pz + cos * .046, yaw - j * .22, -.11);
    }
    for (const s of sides) {
      shape("beam", "steel", .034, .21, .044, x + s * cos * .245, .56, z - s * sin * .245, yaw);
      shape("beam", "desk", .063, .038, .28, x + s * cos * .245, .68, z - s * sin * .245, yaw);
    }
  }

  function plant(x: number, z: number, size = 1) {
    footprint(x, z, .92 * size, .92 * size);
    shape("round", "plaster", .52 * size, .51 * size, .52 * size, x, .255 * size, z);
    shape("round", "desk", .46 * size, .02 * size, .46 * size, x, .51 * size, z);
    shape("round", "oak", .044 * size, 1.22 * size, .044 * size, x, 1.12 * size, z);
    for (let i = 0; i < 15; i++) {
      const a = i * 2.4, radius = (.22 - .005 * i) * size;
      const dx = Math.sin(a) * radius, dz = Math.cos(a) * radius, y = (.78 + .07 * i) * size;
      shape("beam", "oak", .014 * size, .014 * size, radius, x + dx / 2, y, z + dz / 2, a);
      shape("oval", i % 3 ? "leaf" : "leafLight", .25 * size, .06 * size, .43 * size,
        x + dx, y, z + dz, a, -.45 + .3 * Math.sin(i));
    }
  }

  function books(x: number, y: number, z: number) {
    for (const [i, cover] of (["blue", "clay", "slate"] as const).entries()) {
      shape("beam", cover, .24, .038, .31, x, y + .019 + .038 * i, z, i * .09);
      shape("beam", "plaster", .241, .026, .3, x, y + .019 + .038 * i, z, i * .09);
    }
  }

  function lamp(x: number, z: number, y = .76) {
    shape("round", "steel", .2, .024, .2, x, y + .012, z);
    shape("round", "steel", .026, .43, .026, x, y + .239, z);
    shape("round", "clay", .26, .14, .26, x, y + .47, z);
    shape("round", "warm", .239, .04, .239, x, y + .38, z);
  }

  function table(x: number, z: number, w: number, d: number) {
    footprint(x, z, w, d);
    box("oak", w, .072, d, x, .724, z);
    box("slate", w - .08, .065, d - .08, x, .6555, z);
    for (const s of sides) for (const t of sides)
      box("steel", .075, .623, .075, x + s * (w / 2 - .11), .3115, z + t * (d / 2 - .11));
  }

  function monitor(x: number, z: number, base: number, yaw: number, screen = terminal) {
    const dx = Math.sin(yaw), dz = Math.cos(yaw);
    shape("beam", "steel", .32, .02, .17, x, base + .01, z, yaw);
    shape("beam", "steel", .065, .16, .045, x, base + .1, z, yaw);
    shape("beam", "desk", .74, .435, .048, x, base + .38, z, yaw);
    panel(screen.name, screen, .7, .394, x + dx * .026, base + .38, z + dz * .026, yaw);
    shape("beam", "steel", .46, .018, .16, x + dx * .3, base + .009, z + dz * .3, yaw);
    for (let j = 0; j < 4; j++) {
      const p = .245 + j * .036;
      shape("beam", "desk", .43, .006, .028, x + dx * p, base + .021, z + dz * p, yaw);
    }
  }

  function discussion(x: number, z: number, screen = terminal) {
    footprint(x, z, 2.18, 2.18);
    shape("round", "slate", .88, .05, .88, x, .025, z);
    shape("round", "steel", .22, .63, .22, x, .365, z);
    shape("round", "oak", 2.18, .08, 2.18, x, .72, z);
    for (let i = 0; i < 4; i++) {
      const a = i * Math.PI / 2;
      chair(x + Math.sin(a) * 1.62, z + Math.cos(a) * 1.62, a + Math.PI + .14 * Math.sin(i + x));
    }
    books(x - .49, .76, z - .26);
    box("steel", .33, .022, .46, x + .53, .771, z);
    box("desk", .02, .27, .46, x + .375, .917, z);
    panel(screen.name, screen, .43, .242, x + .387, .917, z, Math.PI / 2);
    for (let j = 0; j < 5; j++) box("desk", .021, .005, .39, x + .42 + j * .033, .7845, z);
    box("desk", .31, .02, .21, x, .77, z - .68);
    box("blue", .28, .005, .18, x, .7825, z - .68);
    for (const s of sides) {
      box("plaster", .19, .015, .28, x + s * .1, .7675, z + .64);
      for (let i = 0; i < 6; i++) box("felt", .146, .002, .004, x + s * .1, .776, z + .56 + i * .03);
    }
    shape("round", "clay", .11, .14, .11, x + .48, .83, z + .49);
    shape("round", "desk", .095, .003, .095, x + .48, .901, z + .49);
    box("clay", .052, .065, .024, x + .55, .83, z + .49);
  }

  function shelf(x: number, z: number, levels = 6, mahogany = false) {
    const h = levels * .46 + .07;
    const frame = mahogany ? "mahogany" : "oak";
    const covers = mahogany
      ? (["burgundy", "denim", "sage", "amber", "clay", "parchment"] as const)
      : (["blue", "clay", "leaf", "plaster", "slate", "felt"] as const);
    footprint(x, z, .62, 3.66);
    for (const t of sides) box(frame, .62, h, .07, x, h / 2, z + t * 1.79);
    for (let i = 0; i <= levels; i++) {
      const y = i * .46;
      box(frame, .61, .07, 3.52, x, y + .035, z);
      if (i === levels) break;
      for (let j = 0; j < 30; j++) {
        const height = .23 + .02 * ((i + 5 * j) % 8);
        const finish = covers[(i + j + Math.floor(j / 3)) % 6];
        const v = z - 1.68 + j * .115;
        box(finish, .42, height, .105, x, y + .07 + height / 2, v);
        box(mahogany ? "goldLeaf" : "oakTrim", .424, .025, .081, x, y + .145, v);
      }
    }
  }

  function bench(x: number, z: number) {
    footprint(x, z, .78, 5.8);
    box("oak", .78, .37, 5.8, x, .185, z);
    for (let i = -2; i <= 2; i++) box("felt", .76, .12, 1.11, x, .43, z + i * 1.15);
    books(x, .49, z + 1.76);
  }

  function tier(x: number, z: number, rise: number, yaw: number) {
    // Local +Z runs behind the seat. Grounded university amphitheater desk + 3 fixed seats.
    const sin = Math.sin(yaw), cos = Math.cos(yaw);
    function part(name: Parameters<typeof box>[0], w: number, h: number, d: number,
      u: number, y: number, v: number, pitch = 0) {
      shape("beam", name, w, h, d, x + cos*u + sin*v, rise+y, z - sin*u + cos*v, yaw, pitch);
    }
    // Solid oak writing surface + under-desk book shelf + full modesty apron
    part("oak", 3.16, .062, .56, 0, .74, -.44);
    part("walnut", 3.12, .50, .048, 0, .46, -.68);
    part("slate", 2.98, .032, .26, 0, .56, -.52);
    // Sturdy grounded side end-panels + steel base shoes + center stanchion resting on `rise`
    for (const s of sides) {
      part("walnut", .078, .71, .46, s * 1.48, .355, -.46);
      part("steel", .10, .05, .54, s * 1.48, .025, -.46);
    }
    part("steel", .068, .71, .085, 0, .355, -.58);
    for (let i=-1;i<=1;i++) {
      const u=i*1.02;
      part("denim", .76, .115, .56, u, .47, .26);
      part("denim", .78, .58, .12, u, .75, .54, .1);
      for (const s of sides) {
        part("steel", .052, .48, .072, u+s*.35, .24, .34);
        part("steel", .044, .30, .044, u+s*.38, .53, .45);
        part("oak", .066, .047, .40, u+s*.38, .70, .32);
      }
    }
  }

  return { shelf, bench, tier, chair, plant, books, lamp, table, monitor, discussion };
}
