import * as T from "three";
import { mergeGeometries } from "three/addons/utils/BufferGeometryUtils.js";
import {
  buildLangGameAvatar,
  loadFace,
  type LangGameAvatarHandle,
} from "./modular/character/model";
import {
  DEFAULT_APPEARANCE,
  loadSavedAppearance,
  sanitizeAppearance,
  saveAppearance,
} from "./modular/character/styles";
import type { CharacterAppearance } from "./modular/character/types";

export {
  DEFAULT_APPEARANCE,
  buildLangGameAvatar,
  loadFace,
  loadSavedAppearance,
  sanitizeAppearance,
  saveAppearance,
  type CharacterAppearance,
  type LangGameAvatarHandle,
};

export type Dress = Partial<
  Record<
    | "fabric"
    | "bottom"
    | "accent"
    | "jacket"
    | "bag"
    | "glasses"
    | "hair"
    | "age"
    | "detail"
    | "gender",
    string
  >
> &
  Partial<Record<"height" | "build", number>> & {
    /** Optional full LangGame sculpted appearance override. */
    appearance?: CharacterAppearance;
  };

export interface WalkerHandle {
  body: T.Group;
  root?: T.Group;
  pose: (phase: number, moving: boolean, riding?: boolean, seconds?: number) => void;
  applyAppearance: (appearance: CharacterAppearance) => void;
  dispose: () => void;
}

export type PlayerAvatarHandle = LangGameAvatarHandle;

const HAIR: Record<string, number> = {
  Senior: 0xb9c0c6,
  Bun: 0x3b2a22,
  Bob: 0x4a2f24,
  Long: 0x2c211d,
};

function makeGroundShadow(): { mesh: T.Mesh; dispose: () => void } {
  const shadowCanvas = document.createElement("canvas");
  shadowCanvas.width = shadowCanvas.height = 96;
  const ctx = shadowCanvas.getContext("2d");
  if (ctx) {
    const g = ctx.createRadialGradient(48, 48, 0, 48, 48, 48);
    g.addColorStop(0, "rgba(4,7,14,.78)");
    g.addColorStop(0.35, "rgba(4,7,14,.52)");
    g.addColorStop(1, "rgba(4,7,14,0)");
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 96, 96);
  }
  const shadowTex = new T.CanvasTexture(shadowCanvas);
  const shadowMat = new T.MeshBasicMaterial({
    transparent: true,
    map: shadowTex,
    depthWrite: false,
  });
  const shadowGeo = new T.PlaneGeometry(1.25, 1.05);
  const mesh = new T.Mesh(shadowGeo, shadowMat);
  mesh.rotation.x = -Math.PI / 2;
  mesh.position.y = 0.018;
  return {
    mesh,
    dispose: () => {
      shadowTex.dispose();
      shadowGeo.dispose();
      shadowMat.dispose();
    },
  };
}

function isLangGameSpec(dress: Dress): boolean {
  if (dress.appearance) return true;
  const rec = dress as Record<string, unknown>;
  return (
    typeof rec.hairColour === "string" ||
    typeof rec.skin === "string" ||
    typeof rec.headSize === "number" ||
    typeof rec.jawWidth === "number" ||
    typeof rec.style === "string"
  );
}

/**
 * Create the sculpted LangGame 3D player avatar with live `applyAppearance` support.
 * Feet sit at y = 0, forward is +Z, and scale matches `appearance.height` (~1.73m default).
 */
export function createPlayerAvatar(
  appearance: CharacterAppearance = loadSavedAppearance(),
): PlayerAvatarHandle {
  return buildLangGameAvatar(appearance, { castShadow: true });
}

/**
 * Build a walking character rig (forward is +Z).
 * - Uses the sculpted LangGame 3D avatar when given a `CharacterAppearance` (or default player call with empty dress).
 * - Preserves the fast low-poly rig for legacy NPC callers (`art/npcs.ts`) that inspect joint children directly,
 *   while still exposing live `applyAppearance()` hot-swapping on every handle.
 */
export function makeWalker(companion = false, dress: Dress = {}): WalkerHandle {
  const useLangGame = !companion && (isLangGameSpec(dress) || Object.keys(dress).length === 0);

  if (useLangGame) {
    const initial = dress.appearance
      ? sanitizeAppearance(dress.appearance)
      : isLangGameSpec(dress)
        ? sanitizeAppearance(dress, DEFAULT_APPEARANCE)
        : loadSavedAppearance();
    const avatar = buildLangGameAvatar(initial, { castShadow: true });
    const shadow = makeGroundShadow();
    const container = new T.Group();
    container.add(avatar.root, shadow.mesh);
    return {
      body: container,
      root: container,
      pose: (phase, moving, riding = false, seconds = 0) =>
        avatar.pose(phase, moving, riding, seconds),
      applyAppearance: (next: CharacterAppearance) => {
        avatar.applyAppearance(next);
      },
      dispose: () => {
        shadow.dispose();
        avatar.dispose();
      },
    };
  }

  // Legacy low-poly rig preserved for companion Echo & classroom NPCs (`art/npcs.ts`)
  const body = new T.Group();
  const materials: T.Material[] = [],
    geometries: T.BufferGeometry[] = [];
  let upgraded: LangGameAvatarHandle | null = null;
  let legacyDisposed = false;

  const color = (c: number) => {
    const mat = new T.MeshStandardMaterial({
      color: c,
      flatShading: true,
      roughness: 0.72,
      metalness: 0.07,
    });
    materials.push(mat);
    return mat;
  };
  const charcoal = color(companion ? 0x5b429e : 0x232631),
    fabric = color(companion ? 0xb98cff : 0x333844),
    legsMat = color(companion ? 0x6f54b8 : 0x333844),
    boots = color(companion ? 0x2b2344 : 0x171c29),
    skin = color(companion ? 0xe8f1ff : 0xc88e72);
  const trim = color(companion ? 0x8df5cf : 0xeec032),
    hair = color(companion ? 0xffd23f : 0x181f2a);
  if (companion) {
    if (dress.fabric) fabric.color.set(dress.fabric);
    if (dress.bottom) legsMat.color.set(dress.bottom);
    if (dress.accent) trim.color.set(dress.accent);
    if (dress.hair && dress.hair.startsWith("#")) hair.color.set(dress.hair);
  } else {
    if (dress.fabric) {
      fabric.color.set(dress.fabric);
      charcoal.color.set(dress.fabric).multiplyScalar(0.72);
    }
    if (dress.bottom) legsMat.color.set(dress.bottom);
    if (dress.accent) trim.color.set(dress.accent);
    hair.color.setHex(HAIR[dress.age ?? ""] ?? HAIR[dress.hair ?? ""] ?? 0x181f2a);
  }
  const white = color(0xd9e6ea),
    visor = color(companion ? 0x3a4856 : 0x344655);
  const ellipsoid = new T.SphereGeometry(1, 10, 8);
  geometries.push(ellipsoid);

  function ell(
    parent: T.Object3D,
    x: number,
    y: number,
    z: number,
    w: number,
    h: number,
    d: number,
    mat: T.Material,
  ) {
    const p = new T.Mesh(ellipsoid, mat);
    p.position.set(x, y, z);
    p.scale.set(w, h, d);
    parent.add(p);
    return p;
  }

  function form(
    parent: T.Object3D,
    x: number,
    y: number,
    z: number,
    profile: [number, number][],
    depth: number,
    mat: T.Material,
  ) {
    const geo = new T.LatheGeometry(
      profile.map(([r, py]) => new T.Vector2(r, py)),
      10,
    );
    geometries.push(geo);
    const part = new T.Mesh(geo, mat);
    part.position.set(x, y, z);
    part.scale.z = depth;
    parent.add(part);
    return part;
  }

  function joint(x: number, y: number, z: number) {
    const g = new T.Group();
    g.position.set(x, y, z);
    body.add(g);
    return g;
  }

  const legs: T.Group[] = [],
    arms: T.Group[] = [];
  for (const side of [-1, 1]) {
    const leg = joint(side * 0.137, 0.98, 0);
    legs.push(leg);
    form(
      leg,
      0,
      0,
      0,
      [
        [0.055, -0.83],
        [0.1, -0.77],
        [0.09, -0.64],
        [0.115, -0.48],
        [0.103, -0.43],
        [0.147, -0.18],
        [0.146, -0.025],
        [0.08, 0.02],
      ],
      0.91,
      legsMat,
    );
    form(
      leg,
      0,
      -0.63,
      0,
      [
        [0.1, -0.23],
        [0.11, -0.15],
        [0.1, 0.025],
      ],
      1.04,
      boots,
    );
    ell(leg, 0, -0.878, 0.066, 0.115, 0.094, 0.185, boots);
    ell(leg, side * 0.09, -0.28, -0.015, 0.07, 0.125, 0.108, charcoal);
  }
  form(
    body,
    0,
    0,
    0,
    [
      [0.16, 0.9],
      [0.24, 0.99],
      [0.25, 1.11],
      [0.21, 1.29],
      [0.13, 1.39],
    ],
    0.72,
    charcoal,
  );
  form(
    body,
    0,
    0,
    0,
    [
      [0.2, 1.08],
      [0.255, 1.11],
      [0.27, 1.21],
      [0.27, 1.34],
      [0.293, 1.53],
      [0.278, 1.63],
      [0.16, 1.69],
    ],
    0.69,
    fabric,
  );
  form(
    body,
    0,
    0,
    0,
    [
      [0.255, 1.53],
      [0.292, 1.55],
      [0.284, 1.62],
      [0.15, 1.695],
    ],
    0.73,
    companion ? charcoal : trim,
  );
  form(
    body,
    0,
    0,
    0,
    [
      [0.143, 1.63],
      [0.155, 1.72],
      [0.14, 1.75],
    ],
    1,
    boots,
  );
  ell(body, 0, 1.43, -0.185, 0.161, 0.026, 0.014, companion ? white : trim);
  ell(body, 0, 1.4, -0.184, 0.104, 0.017, 0.012, white);
  for (const side of [-1, 1]) {
    const arm = joint(side * 0.264, 1.58, 0);
    arm.rotation.z = side * 0.1;
    arms.push(arm);
    form(
      arm,
      0,
      0,
      0,
      [
        [0.052, -0.56],
        [0.073, -0.51],
        [0.083, -0.35],
        [0.102, -0.3],
        [0.088, -0.25],
        [0.129, -0.12],
        [0.12, -0.04],
        [0.065, 0.022],
      ],
      1.06,
      fabric,
    );
    ell(arm, side * 0.013, -0.09, 0, 0.133, 0.139, 0.135, companion ? charcoal : trim);
    ell(arm, 0, -0.535, 0, 0.068, 0.1, 0.07, boots);
    ell(arm, side * 0.083, -0.32, 0.004, 0.016, 0.065, 0.066, companion ? trim : white);
  }
  ell(body, 0, 1.797, 0, 0.144, 0.184, 0.145, skin);
  ell(body, 0, 1.9, -0.014, 0.162, 0.146, 0.152, hair);
  ell(body, 0, 1.806, -0.075, 0.158, companion ? 0.18 : 0.118, 0.102, hair);
  for (const side of [-1, 1]) {
    ell(body, side * 0.131, 1.81, 0.004, 0.057, companion ? 0.14 : 0.091, 0.098, hair);
    if (companion) {
      ell(body, side * 0.166, 1.83, -0.003, 0.043, 0.076, 0.068, visor);
      ell(body, side * 0.188, 1.83, -0.008, 0.025, 0.045, 0.041, trim);
    }
  }
  for (let n = 0; n < 5; n++) {
    const x = (n - 2) * 0.047;
    const lock = ell(body, x, 1.875, 0.105, 0.05, 0.095, 0.052, hair);
    lock.rotation.z = 0.36;
  }
  for (let i = 0; i < 9; i++) {
    const theta = i * 2.4,
      r = 0.118;
    const lock = form(
      body,
      Math.sin(theta) * r,
      1.91,
      Math.cos(theta) * r,
      [
        [0.001, -(companion ? 0.195 : 0.072)],
        [0.042, -0.02],
        [0.062, 0.033],
        [0.025, 0.073],
        [0.001, 0.087],
      ],
      0.76,
      hair,
    );
    lock.rotation.z = Math.sin(theta) * 0.32;
    lock.rotation.x = Math.cos(theta) * -0.3;
  }
  if (!companion && (dress.jacket === "Trench" || dress.jacket === "Overcoat")) {
    const hem = dress.jacket === "Trench" ? 0.4 : 0.56;
    form(
      body,
      0,
      0,
      0,
      [
        [0.36, hem],
        [0.33, hem + 0.2],
        [0.25, 1.06],
        [0.24, 1.14],
      ],
      0.78,
      fabric,
    );
    ell(body, 0, 1.1, 0.02, 0.255, 0.028, 0.19, trim);
    for (const side of [-1, 1])
      ell(body, side * 0.1, 1.6, 0.15, 0.05, 0.13, 0.03, dress.jacket === "Trench" ? trim : white);
  }
  if (!companion && dress.bag === "Rucksack") {
    ell(body, 0, 1.36, -0.27, 0.19, 0.25, 0.12, trim);
    ell(body, 0, 1.24, -0.36, 0.13, 0.1, 0.05, charcoal);
  } else if (!companion && dress.bag === "Satchel") {
    ell(body, 0.3, 0.98, -0.02, 0.07, 0.13, 0.17, boots);
  }
  if (!companion && (dress.glasses === "Round" || dress.glasses === "Square")) {
    for (const side of [-1, 1])
      ell(
        body,
        side * 0.056,
        1.8,
        0.142,
        0.042,
        dress.glasses === "Round" ? 0.04 : 0.028,
        0.012,
        visor,
      );
  }
  if (companion) {
    const shades = color(
      dress.glasses?.startsWith("#") ? parseInt(dress.glasses.slice(1), 16) : 0xff3048,
    );
    for (const side of [-1, 1]) {
      ell(body, side * 0.056, 1.812, 0.144, 0.046, 0.036, 0.018, shades);
    }
    ell(body, 0, 1.815, 0.146, 0.034, 0.011, 0.014, shades);
    ell(body, 0.135, 1.775, 0.085, 0.014, 0.014, 0.068, trim);
  }
  if (!companion && dress.detail === "Beard") ell(body, 0, 1.7, 0.085, 0.1, 0.075, 0.07, hair);

  const cloth = new T.MeshStandardMaterial({
    vertexColors: true,
    flatShading: true,
    roughness: 0.72,
    metalness: 0.07,
  });
  materials.push(cloth);
  for (const j of [body, ...legs, ...arms]) {
    const parts = j.children.filter(
      (p): p is T.Mesh<T.BufferGeometry, T.MeshStandardMaterial> => p instanceof T.Mesh,
    );
    const posed = parts.map((part) => {
      part.updateMatrix();
      const geo = part.geometry.clone().applyMatrix4(part.matrix);
      const colors = new Float32Array(geo.getAttribute("position").count * 3);
      for (let idx = 0; idx < colors.length; idx += 3) part.material.color.toArray(colors, idx);
      geo.setAttribute("color", new T.BufferAttribute(colors, 3));
      return geo;
    });
    const merged = mergeGeometries(posed);
    posed.forEach((g) => g.dispose());
    if (merged) {
      j.remove(...parts);
      geometries.push(merged);
      j.add(new T.Mesh(merged, cloth));
    }
  }
  const shadowCanvas = document.createElement("canvas");
  shadowCanvas.width = shadowCanvas.height = 96;
  const ctx = shadowCanvas.getContext("2d");
  if (ctx) {
    const g = ctx.createRadialGradient(48, 48, 0, 48, 48, 48);
    g.addColorStop(0, "rgba(4,7,14,.9)");
    g.addColorStop(0.35, "rgba(4,7,14,.68)");
    g.addColorStop(1, "rgba(4,7,14,0)");
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, 96, 96);
  }
  const shadowTex = new T.CanvasTexture(shadowCanvas);
  const shadowMat = new T.MeshBasicMaterial({
    transparent: true,
    map: shadowTex,
    depthWrite: false,
  });
  const shadowGeo = new T.PlaneGeometry(1.35, 1.15);
  const shadow = new T.Mesh(shadowGeo, shadowMat);
  shadow.rotation.x = -Math.PI / 2;
  shadow.position.y = 0.032;
  body.add(shadow);
  geometries.push(shadowGeo);
  materials.push(shadowMat);

  const tall = companion ? 0.94 : (dress.height ?? 178) / 178,
    broad = companion ? 0.94 : (tall * (dress.build ?? 100)) / 100;
  body.scale.set(broad, tall, broad);

  const disposeLegacy = () => {
    if (legacyDisposed) return;
    legacyDisposed = true;
    shadowTex.dispose();
    geometries.forEach((g) => g.dispose());
    materials.forEach((m) => m.dispose());
  };

  return {
    body,
    root: body,
    pose: (phase: number, moving: boolean, riding = false, seconds = 0) => {
      if (upgraded) {
        upgraded.pose(phase, moving, riding, seconds);
        return;
      }
      for (let i = 0; i < 2; i++) {
        const angle = moving ? Math.sin(phase + i * Math.PI) * 0.39 : 0;
        legs[i].rotation.x = angle;
        arms[i].rotation.x = -angle * 0.75;
      }
    },
    applyAppearance: (next: CharacterAppearance) => {
      if (!upgraded) {
        body.clear();
        body.scale.set(1, 1, 1);
        disposeLegacy();
        upgraded = buildLangGameAvatar(next, { castShadow: true });
        body.add(upgraded.root);
      } else {
        upgraded.applyAppearance(next);
      }
    },
    dispose: () => {
      upgraded?.dispose();
      disposeLegacy();
    },
  };
}
