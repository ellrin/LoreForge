import type { Group } from "three";
import type {
  ArtInteriorBuildResult,
  ArtInteriorRoomBounds,
  ArtNpcPlacement,
  ArtThemeContext,
  CampusBuildingSpec,
} from "../../../../../contracts/types";
import { artAssembly, poster } from "../materials";
import { makeArtNpc } from "../npcs";
import { furniture } from "./furniture";

import { ceiling } from "./ceilings";
import {
  buildCollegeCeiling,
  buildCollegeEnvelope,
  buildCollegeFloorDetails,
  collegeFloorFinish,
} from "./collegeThemes";
import { buildLobby, type SouthLobby } from "./lobby";

export function roomShell(
  spec: CampusBuildingSpec,
  room: ArtInteriorRoomBounds,
  ctx: ArtThemeContext,
  southLobby?: SouthLobby,
) {
  const art = artAssembly(ctx, spec);
  const { group, box, shape, panel, shadow, mount, applyTheme, dispose } = art;
  const {
    width,
    depth,
    ceilingHeight,
    doorClearZone: [cx, half, south],
  } = room;
  // The teaching space ends at station 24. Fit the vestibule independently so even
  // its overhead glass stays outside the door rectangle in shorter rooms.
  const sx = Math.min(cx, width - cx) / 18,
    sz = (depth - south) / 24;
  const sy = Math.min(4.75, ceilingHeight - 0.55) / 4.75;
  const left = 18 - cx / sx,
    right = 18 + (width - cx) / sx;
  const worldX = (x: number) => cx + (x - 18) * sx;
  group.position.x = worldX(0);
  group.scale.set(sx, sy, sz);
  group.name = spec.visualDiff.centerpieceProp;
  group.userData = {
    colorTempK: spec.visualDiff.colorTempK,
    renderedNpcs: true,
    chart: spec.visualDiff.wallChart,
    windowView: spec.visualDiff.windowView,
  };
  const obstacles: [number, number, number, number][] = [];
  function footprint(x: number, z: number, w: number, d: number, contact = true) {
    obstacles.push([worldX(x - w / 2), (z - d / 2) * sz, worldX(x + w / 2), (z + d / 2) * sz]);
    if (contact) shadow(x, z, w + Math.min(0.18, w * 0.24), d + Math.min(0.18, d * 0.24));
  }
  const furnishings = furniture(art, footprint);
  const { plant } = furnishings;
  const shop = southLobby === "engineering-lab",
    family = spec.id === "dept-psy";
  const residential = southLobby === "home-base",
    street = southLobby === "immersion-street";
  const salon = southLobby === "seminar-salon",
    cases = southLobby === "generic-seminar";
  const floor = collegeFloorFinish(spec, southLobby);
  const sides = [-1, 1];
  const span = right - left - 0.12,
    mid = (left + right) / 2;
  art.floorSlab(floor, right - left, depth / sz, mid);
  buildCollegeFloorDetails(art, spec, left, right, southLobby);
  if (!southLobby || southLobby === "lecture-hall") box("felt", 4.74, 0.002, 16.55, 18, 0.012, 15.675);
  const opening = half / sx,
    back = south / sz;
  const wings = sides
    .map((s) => {
      const available = (s < 0 ? 18 - left : right - 18) - opening;
      const edge = 18 + s * opening,
        wing = available - 0.1;
      return { s, available, edge, wing, center: edge + s * (0.04 + wing / 2) };
    })
    .filter(({ available }) => available > 0.12 && back > 0);
  mount();
  if (buildCollegeCeiling(art, spec, southLobby, left, right, back, opening)) {
    // College-specific architectural ceiling mounted above
  } else if (residential || street || salon || cases) {
    ceiling(art, southLobby, left, right, back, opening);
  } else {
    for (const { available, edge, s } of wings)
      box("acoustic", available, 0.16, back, edge + (s * available) / 2, 4.63, 24 + back / 2);
    const ceilingWidth = right - left;
    let start = 0;
    for (const z of [5, 12, 19]) {
      const end = z - 0.64;
      box("acoustic", ceilingWidth, 0.16, end - start, mid, 4.63, (start + end) / 2);
      box("recess", ceilingWidth, 0.16, 1.28, mid, 4.63, z);
      start = z + 0.64;
    }
    box("acoustic", ceilingWidth, 0.16, 24 - start, mid, 4.63, (start + 24) / 2);
    const columns = Math.round(ceilingWidth / 6);
    for (let i = 0; i < columns; i++) {
      const x = left + ((i + 0.5) * ceilingWidth) / columns;
      for (const z of [2.25, 8.75, 15.25, 21.75]) {
        box("aluminium", 1.54, 0.035, 1.54, x, 4.535, z);
        box("diffuser", 1.44, 0.012, 1.44, x, 4.514, z);
      }
    }
  }
  mount((camera) => camera.y > 4.06 * sy);
  const npcs: ArtNpcPlacement[] = [];
  function person(
    id: string,
    name: string,
    x: number,
    z: number,
    yaw: number,
    role: ArtNpcPlacement["role"] = "student",
    styleKey?: string,
    elevation = 0.008,
  ) {
    npcs.push({ id: spec.id + "-" + id, name, position: [worldX(x), elevation * sy, z * sz], yaw, role, styleKey });
  }
  function finish(): ArtInteriorBuildResult<Group> {
    // Keep the transom on the room side of the clear doorway.
    mount();
    buildCollegeEnvelope(art, spec, left, right, width, sx, sz, footprint, southLobby);
    if (!southLobby || southLobby === "lecture-hall") box("acoustic", opening * 2, 0.4, 0.3, 18, 4.35, 23.8);
    if (southLobby) buildLobby(art, southLobby, opening);
    else {
      box("frost", opening * 2, 1.2, 0.045, 18, 3.55, 23.9);
      box("steel", opening * 2, 0.044, 0.065, 18, 2.95, 23.9);
      for (let i = 1; i < 9; i++) box("inlay", opening * 2, 0.011, 0.01, 18, 2.95 + i * 0.13, 23.874);
    }
    mount((camera) => camera.z > 23.95 * sz || camera.y > 4.06 * sy);
    for (const { s, available, edge, wing, center } of wings) {
      const unit = Math.min(1, (available - 0.1) / 5.4, (6.8 / sx - opening) / 5.24),
        dz = Math.min(1, back / 2);
      const X = (u: number) => edge + s * u * unit;
      const wall = 24 + back - 0.4 * dz;
      box("plaster", wing - 0.35 * unit, 4.55, 0.12 * dz, center + s * 0.175 * unit, 2.275, wall);
      box("plaster", 0.055 * unit, 4.55, back, edge + s * (available - 0.09), 2.275, 24 + back / 2);
      const frame = shop ? "desk" : family || residential ? "birch" : southLobby ? "walnut" : "oak";
      box("steel", 0.052 * unit, 4.55, 0.14 * dz, X(0.08), 2.275, wall);
      box(frame, 0.068 * unit, 4.55, 0.13 * dz, X(0.15), 2.275, wall);
      box("frost", 0.21 * unit, 4.55, 0.037 * dz, X(0.29), 2.275, wall);
      for (let j = 0; j < 24; j++)
        box("inlay", 0.21 * unit, 0.012, 0.01 * dz, X(0.29), 0.32 + j * 0.154, wall - 0.024 * dz);
      footprint(X(0.235), wall, 0.38 * unit, 0.14 * dz, false);
      // Two doors held fully open, entirely on the jamb side of the clear zone.
      const leaf = Math.min(opening, 2.18 * dz),
        hinge = wall - 0.14 * dz;

      const jamb = X(0.15);
      if (street || residential) {
        for (let j = 1; j < 7; j++) box(frame, 0.064 * unit, 2.68, 0.035 * dz, jamb, 1.46, hinge - (leaf * j) / 7);
        for (const y of [0.64, 1.93, 2.44]) box(frame, 0.067 * unit, 0.046, leaf, jamb, y, hinge - leaf / 2);
      }
      box(
        cases ? "espresso" : residential ? "oak" : salon ? "glass" : "frost",
        0.045 * unit,
        2.71,
        leaf,
        jamb,
        1.46,
        hinge - leaf / 2,
      );
      if (cases || residential) {
        // Open leaves remain entirely outside the walking corridor.
        for (const y of [0.66, 1.99]) {
          box(cases ? "walnut" : "birch", 0.094 * unit, 1.02, leaf * 0.82, jamb, y, hinge - leaf / 2);
          box(cases ? "espresso" : "oak", 0.11 * unit, 0.9, leaf * 0.77, jamb, y, hinge - leaf / 2);
        }
      }
      for (const z of [hinge, hinge - leaf]) box(frame, 0.093 * unit, 2.91, 0.075 * dz, jamb, 1.455, z);
      for (const y of [0.075, 2.84]) box(frame, 0.093 * unit, 0.14, leaf, jamb, y, hinge - leaf / 2);
      box("steel", 0.094 * unit, 0.038, leaf, jamb, 1.06, hinge - leaf / 2);
      box("steel", 0.05 * unit, 0.61, 0.052 * dz, X(0.064), 1.16, hinge - leaf + 0.18 * dz);
      footprint(X(0.15), hinge - leaf / 2, 0.24 * unit, leaf + 0.08 * dz, false);
      if (southLobby && (southLobby !== "observation-lab" || family)) {
        buildLobby(art, southLobby, opening, { s, unit, X, wall, dz, footprint, plant });
        continue;
      }
      const x = X(2.5);
      box("oak", 3.53 * unit, 2.35, 0.09 * dz, x, 2.24, wall - 0.105 * dz);
      box("warm", 3.4 * unit, 0.027, 0.11 * dz, x, 3.36, wall - 0.205 * dz);
      if (s < 0) {
        for (const t of sides)
          panel(
            t < 0 ? "course" : "project",
            () => poster(t > 0, spec),
            1.57 * unit,
            2.09,
            x + t * 0.844 * unit,
            2.24,
            wall - 0.16 * dz,
            Math.PI,
          );
        box("oak", 3.24 * unit, 0.067, 0.48 * dz, x, 0.9335, wall - 0.32 * dz);
        for (const t of sides) box("steel", 0.06 * unit, 0.9, 0.38 * dz, x + t * 1.46 * unit, 0.45, wall - 0.32 * dz);
        footprint(x, wall - 0.32 * dz, 3.24 * unit, 0.48 * dz, false);
        shape("round", "slate", 0.31 * unit, 0.54, 0.31 * dz, X(0.65), 0.27, wall - 0.36 * dz);
        for (const t of sides) {
          shape("round", "steel", 0.025 * unit, 0.41, 0.025 * dz, X(0.65 + t * 0.06), 0.745, wall - 0.36 * dz);
          box("oak", 0.08 * unit, 0.042, 0.04 * dz, X(0.65 + t * 0.09), 0.97, wall - 0.36 * dz);
        }
        footprint(X(0.65), wall - 0.36 * dz, 0.31 * unit, 0.31 * dz, false);
      } else {
        box("oak", 3.46 * unit, 0.38, 0.66 * dz, x, 0.19, wall - 0.4 * dz);
        box("felt", 3.36 * unit, 0.12, 0.62 * dz, x, 0.44, wall - 0.4 * dz);
        footprint(x, wall - 0.4 * dz, 3.46 * unit, 0.66 * dz, false);
        let u = 0.79;
        for (const [i, w] of [0.62, 1.04, 0.76, 1].entries()) {
          const p = X(u + w / 2),
            split = i % 2 ? 2.51 : 2.08;
          for (const [lo, hi] of [
            [1.34, split],
            [split, 3.17],
          ]) {
            box(
              (i % 2 === 0) === (lo === 1.34) ? "blue" : "oak",
              (w - 0.035) * unit,
              hi - lo - 0.034,
              0.31 * dz,
              p,
              (lo + hi) / 2,
              wall - 0.31 * dz,
            );
            box("steel", 0.16 * unit, 0.026, 0.035 * dz, p, lo + 0.13, wall - 0.4825 * dz);
          }
          u += w;
        }
      }
      plant(X(4.75), wall - 0.64 * dz, Math.min(unit, dz) * (s < 0 ? 0.76 : 0.99));
    }

    mount((camera) => camera.z > depth - 0.55 * sz);
    art.motion.forEach((move) => move(0));
    // Refine campus NPC accents & college attire so CSIE doesn't wear fluorescent lime vests and
    // Bio-Agri botanists wear earth-tone field jackets instead of cloning Physics's white lab coats.
    const bioAgri = spec.id === "dept-agri" || spec.id === "dept-ls";
    const npcAccent =
      spec.id === "dept-csie" ? "#5b8ea6" :
      spec.id === "dept-phil" ? "#b8935a" :
      spec.id === "dept-med" ? "#269993" :
      bioAgri ? "#5c8a6a" :
      spec.visualDiff.accentHex;
    const npcSpec: CampusBuildingSpec = {
      ...spec,
      templateId: bioAgri ? "seminar-salon" : spec.templateId,
      visualDiff: { ...spec.visualDiff, accentHex: npcAccent },
    };
    const people = npcs.map((p) => makeArtNpc(p, npcSpec));
    for (const p of people) {
      // Counteract room scaling for people. Keep the authored clearance in miniature rooms.
      const pos = p.group.position;
      pos.set((pos.x - group.position.x) / sx, pos.y / sy, pos.z / sz);
      const size = Math.min(1, sx * 1.54, sz * 1.54);
      p.group.scale.set(size / sx, Math.min(1, sy * 2, size * 1.33) / sy, size / sz);
      group.add(p.group);
    }
    return {
      group,
      obstacles,
      npcs,
      applyTheme,
      update(t) {
        art.motion.forEach((move) => move(t));
        people.forEach((p) => p.update(t));
      },
      dispose() {
        people.forEach((p) => p.dispose());
        dispose();
      },
    };
  }
  return { spec, ...art, ...furnishings, footprint, person, finish, left, right, span, mid, sx, sz, sides };
}
