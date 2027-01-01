import * as T from "three";
import type { Appearance, CharacterAppearance, CharacterOutfit } from "./types";
import { headGeometry, isFaceLoaded, loadFace, portrait } from "./head";
import { hair } from "./portrait";
import { flightJacket, shoulderPad, handheld, headwear, mount, pack, overcoat } from "./gear";
import { Sculpt, tint } from "./sculpt";
import { jacket, sleeve } from "./tailoring";
import { DEFAULT_APPEARANCE, sanitizeAppearance, traveller } from "./styles";

const ink = "#201f30",
  milk = "#fff3de";

export function clothing(outfit: CharacterOutfit): Appearance {
  const a = outfit.appearance ?? DEFAULT_APPEARANCE;
  if (a.jacket !== "Wardrobe") return a;
  const hand = outfit.accessoryId === "outfit-umbrella" ? "Umbrella" : a.hand;
  switch (outfit.outerwearId ?? outfit.topId) {
    case "outfit-cyber-jacket":
      return { ...a, hand, jacket: "Cyber", fabric: "#203255", accent: "#5dffef" };
    case "outfit-winter-parka":
      return { ...a, hand, jacket: "Bomber", fabric: "#283544" };
    case "outfit-summer-linen":
      return { ...a, hand, fabric: "#dacfb9" };
    case "outfit-rain-trench":
      return { ...a, hand, jacket: "Trench", fabric: "#464a4f" };
    default:
      return { ...a, hand };
  }
}

function tailor(a: Appearance, b: Sculpt, shoulder: number, scarf: boolean) {
  b.smooth(a.bottom, [
    [0.757, 0.12, 0.097],
    [0.784, 0.194, 0.113],
    [0.845, 0.208, 0.137],
    [0.956, 0.185, 0.137],
  ]);
  if (a.trousers === "Pleated") {
    b.loft(
      a.bottom,
      [
        [0.616, 0.316, 0.268],
        [0.669, 0.309, 0.259],
        [0.837, 0.237, 0.195],
        [0.963, 0.192, 0.148],
      ],
      64,
      16,
    );
    b.loft(
      milk,
      [
        [0.581, 0.325, 0.273],
        [0.603, 0.329, 0.277],
        [0.63, 0.302, 0.254],
      ],
      64,
      16,
    );
    b.loft(
      a.accent,
      [
        [0.627, 0.319, 0.272],
        [0.644, 0.317, 0.269],
      ],
      64,
      16,
    );
    b.loft(
      milk,
      [
        [0.654, 0.316, 0.265],
        [0.661, 0.315, 0.264],
      ],
      64,
      16,
    );
  } else if (a.trousers === "LongSkirt") {
    b.loft(
      a.bottom,
      [
        [0.24, 0.34, 0.295],
        [0.42, 0.315, 0.27],
        [0.64, 0.275, 0.232],
        [0.84, 0.228, 0.185],
        [0.96, 0.194, 0.15],
      ],
      48,
    );
  }
  if (b.simple) {
    const coat = a.jacket === "Trench";
    b.loft(a.fabric, [
      [coat ? 0.671 : 0.946, coat ? 0.266 : 0.176, coat ? 0.21 : 0.144],
      [0.981, 0.184, 0.144],
      [1.052, coat ? 0.156 : 0.193, coat ? 0.121 : 0.155],
      [1.218, shoulder - 0.035, 0.154, 0.009],
      [1.342, shoulder - 0.015, 0.129],
      [1.396, shoulder * 0.78, 0.091],
      [1.423, 0.079, 0.074],
    ]);
    b.loft(ink, [
      [1.36, 0.114, 0.11],
      [1.438, 0.09, 0.085],
      [1.454, 0.094, 0.087],
    ]);
    return;
  }
  if (a.jacket === "Overcoat") {
    overcoat(b, a, shoulder);
    return;
  }
  jacket(b, a, shoulder);
  if (a.jacket === "Cyber") {
    flightJacket(a, b, shoulder);
    return;
  }
  if (scarf || a.scarf) {
    const collar = "#ad2d42";
    b.loft(
      collar,
      [
        [1.314, 0.149, 0.15],
        [1.387, 0.167, 0.162],
        [1.453, 0.154, 0.141],
        [1.463, 0.104, 0.09],
      ],
      24,
    );
    b.loft(
      a.accent,
      [
        [1.428, 0.162, 0.152],
        [1.441, 0.159, 0.15],
      ],
      24,
    );
    b.line(collar, 0.041, [-0.086, 1.366, 0.118], [-0.088, 1.235, 0.16], [-0.086, 1.078, 0.123]);
  }
}

function limbs(a: Appearance, body: T.Group, side: number, shoulder: number, simple: boolean) {
  const arm = new T.Group(),
    leg = new T.Group(),
    b = new Sculpt(simple),
    l = new Sculpt(simple);
  const magic = a.jacket === "Magic",
    cyber = a.jacket === "Cyber",
    wide = a.trousers === "Wide",
    shorts = a.trousers === "Shorts";
  const c = a.fabric,
    trim = a.accent;
  arm.position.set(side * shoulder, 1.331, 0);
  leg.position.set(side * 0.099, 0.854, 0);
  body.add(arm, leg);
  const out = side * 0.069;
  if (!simple && a.jacket === "TShirt") {
    // Bare forearm below short-sleeve cuff
    b.smooth(
      a.skin,
      [
        [-0.476, 0.041, 0.044, 0.051, out],
        [-0.371, 0.051, 0.055, 0.017, out],
        [-0.218, 0.059, 0.065, -0.014, out * 0.75],
        [-0.17, 0.064, 0.069, -0.01, out * 0.68],
      ],
      14,
    );
    b.smooth(
      c,
      [
        [-0.19, 0.072, 0.078, -0.011, out * 0.7],
        [-0.107, 0.075, 0.084, 0, out * 0.48],
        [0.014, 0.082, 0.092],
        [0.06, 0.059, 0.062],
        [0.075, 0.018, 0.02],
      ],
      14,
    );
  } else if (simple || (a.jacket !== "Bomber" && a.jacket !== "Wardrobe" && a.jacket !== "Hoodie")) {
    b.smooth(
      c,
      [
        [-0.476, 0.044, 0.047, 0.051, out],
        [-0.371, 0.058, 0.063, 0.017, out],
        [-0.218, 0.068, 0.078, -0.016, out * 0.75],
        [-0.107, 0.072, 0.081, 0, out * 0.48],
        [0.014, 0.081, 0.091],
        [0.06, 0.058, 0.061],
        [0.075, 0.017, 0.02],
      ],
      14,
    );
  }
  const glove = a.glove ?? a.skin;
  b.oval(glove, out, -0.512, 0.079, 0.038, 0.073, 0.046);
  if (a.glove) {
    for (let i = 0; i < 4; i++) {
      const x = out + (i - 1.5) * 0.017;
      b.oval(glove, x, -0.548, 0.114, 0.008, 0.028, 0.012);
      b.oval(tint(glove, 0.52), x, -0.537, 0.126, 0.007, 0.005, 0.003);
    }
  }
  if (a.jacket === "Overcoat") {
    b.oval(ink, side * 0.055, -0.065, 0.065, 0.034, 0.038, 0.02);
    b.oval(trim, side * 0.061, -0.065, 0.084, 0.012, 0.014, 0.004);
    for (let i = 0; i < 3; i++) {
      const y = -0.424 + i * 0.056;
      b.loft(
        ink,
        [
          [y, 0.077, 0.086, 0.043 - i * 0.014, out],
          [y + 0.036, 0.078, 0.087, 0.036 - i * 0.014, out],
        ],
        12,
        0,
        0.72,
      );
      b.oval("#85775f", side * 0.114, y + 0.019, 0.11 - i * 0.014, 0.022, 0.013, 0.016);
    }
    l.oval("#686a8a", 0, -0.429, 0.103, 0.073, 0.079, 0.037);
    l.oval(ink, 0, -0.427, 0.131, 0.055, 0.045, 0.017);
    l.line(trim, 0.006, [-0.038, -0.421, 0.148], [0, -0.434, 0.153], [0.038, -0.421, 0.148]);
  }
  if (!simple) {
    b.oval(glove, out * 0.55, -0.502, 0.116, 0.022, 0.04, 0.023);
    if (a.jacket === "Overcoat") {
      b.loft(ink, [
        [-0.463, 0.055, 0.056, 0.056, out],
        [-0.388, 0.065, 0.071, 0.021, out],
      ]);
      b.loft(trim, [
        [-0.455, 0.057, 0.058, 0.052, out],
        [-0.439, 0.061, 0.062, 0.044, out],
      ]);
    } else sleeve(b, a, side);
    if (cyber) shoulderPad(a, b, side);
  }
  const boot = magic ? 0.32 : 0.177;
  if (shorts) {
    // Bare calf below knee-length tailored shorts
    l.loft(
      a.skin,
      [
        [boot - 0.885, 0.052, 0.058],
        [boot - 0.805, 0.056, 0.062],
        [-0.428, 0.061, 0.071, 0.02],
        [-0.33, 0.07, 0.08, 0.014],
      ],
      14,
    );
    l.loft(
      a.bottom,
      [
        [-0.355, 0.084, 0.094, 0.014],
        [-0.182, 0.097, 0.109, 0.009],
        [-0.034, 0.096, 0.109],
        [0.023, 0.087, 0.1],
        [0.062, 0.061, 0.062],
      ],
      14,
    );
    if (!simple) {
      l.loft(
        tint(a.bottom, 0.72),
        [
          [-0.362, 0.086, 0.096, 0.014],
          [-0.34, 0.087, 0.097, 0.014],
        ],
        14,
      );
    }
  } else {
    l.loft(
      a.trousers === "Pleated" ? tint(a.bottom, 0.61) : a.bottom,
      [
        [boot - 0.885, wide ? 0.102 : 0.06, wide ? 0.112 : 0.068],
        [boot - 0.805, wide ? 0.099 : 0.063, wide ? 0.108 : 0.068],
        [-0.428, wide ? 0.095 : 0.067, 0.079, 0.021],
        [-0.182, 0.095, 0.107, 0.009],
        [-0.034, 0.095, 0.108],
        [0.023, 0.087, 0.1],
        [0.062, 0.061, 0.062],
      ],
      14,
    );
  }
  l.loft(
    magic ? milk : ink,
    [
      [-0.85, 0.078, 0.128, 0.04],
      [-0.786, 0.079, 0.132, 0.041],
      [-0.745, 0.067, 0.091, 0.015],
      [boot - 0.854, 0.073, 0.079],
    ],
    16,
    0,
    0.75,
  );
  if (!simple) {
    l.loft(
      trim,
      [
        [-0.851, 0.081, 0.134, 0.04],
        [-0.827, 0.081, 0.135, 0.04],
      ],
      16,
      0,
      0.68,
    );
    if (wide) {
      l.loft(
        tint(a.bottom, 0.63),
        [
          [boot - 0.897, 0.103, 0.113],
          [boot - 0.865, 0.104, 0.115],
        ],
        16,
      );
      l.line(
        tint(a.bottom, 1.47),
        0.003,
        [0, boot - 0.868, 0.114],
        [0, boot - 0.805, 0.108],
        [0, -0.428, 0.101],
        [0, -0.182, 0.117],
      );
    } else
      l.loft(magic ? trim : c, [
        [boot - 0.896, 0.081, 0.095],
        [boot - 0.835, 0.081, 0.091],
      ]);
    for (let i = 0; i < 3; i++)
      l.line(
        magic ? trim : milk,
        0.005,
        [-0.043, -0.77 + i * 0.016, 0.137 - i * 0.014],
        [0.043, -0.77 + i * 0.016, 0.137 - i * 0.014],
      );
    if (a.trousers === "Tapered") {
      l.line(
        tint(a.bottom, 1.62),
        0.004,
        [side * 0.064, boot - 0.834, 0],
        [side * 0.067, -0.428, 0.021],
        [side * 0.095, -0.182, 0.009],
        [side * 0.095, -0.036, 0],
      );
    }
    if (a.trousers === "Cargo" && a.jacket !== "Overcoat" && a.jacket !== "Trench") {
      l.loft(
        tint(a.bottom, 1.6),
        [
          [-0.336, 0.034, 0.082, 0.023, side * 0.082],
          [-0.171, 0.037, 0.081, 0.017, side * 0.088],
        ],
        12,
        0,
        0.35,
      );
      l.loft(
        tint(a.bottom, 0.78),
        [
          [-0.238, 0.043, 0.088, 0.02, side * 0.087],
          [-0.169, 0.041, 0.087, 0.021, side * 0.089],
        ],
        12,
        0,
        0.36,
      );
      l.line(trim, 0.005, [side * 0.13, -0.209, -0.044], [side * 0.132, -0.218, 0.02], [side * 0.129, -0.209, 0.083]);
      l.loft(
        tint(a.bottom, 1.4),
        [
          [-0.31, 0.019, 0.01, 0.106, side * 0.083],
          [-0.193, 0.019, 0.01, 0.106, side * 0.083],
        ],
        8,
        0,
        0.48,
      );
      l.oval(trim, side * 0.083, -0.218, 0.117, 0.009, 0.009, 0.004, 0, 8);
    }
  }
  l.attach(leg);
  b.attach(arm);
  const mesh = leg.children[0] as T.Mesh<T.BufferGeometry>;
  if (a.ride === "Broom") {
    const bent = mesh.geometry.getAttribute("position").clone();
    const normals = mesh.geometry.getAttribute("normal").clone();
    const knee = -0.428,
      axis = new T.Vector3(1, 0, 0),
      v = new T.Vector3();
    for (let i = 0; i < bent.count; i++) {
      const angle = 0.97 * T.MathUtils.smoothstep(knee - bent.getY(i), -0.075, 0.075);
      v.fromBufferAttribute(bent, i);
      v.y -= knee;
      v.applyAxisAngle(axis, angle);
      bent.setXYZ(i, v.x, v.y + knee, v.z);
      v.fromBufferAttribute(normals, i).applyAxisAngle(axis, angle);
      normals.setXYZ(i, v.x, v.y, v.z);
    }
    mesh.geometry.morphAttributes.position = [bent];
    mesh.geometry.morphAttributes.normal = [normals];
    mesh.updateMorphTargets();
  }
  return { arm, leg, knee: mesh.morphTargetInfluences };
}

function rig(root: T.Group, outfit: CharacterOutfit, simple = false, existingFace?: ReturnType<typeof portrait>) {
  const a = clothing(outfit),
    b = new Sculpt(simple),
    body = new T.Group();
  root.add(body);
  const size = a.headSize / 100;
  const scale = a.height / (143 + 42 * size);
  body.scale.set((scale * a.build) / 100, scale, scale * (0.5 + a.build / 200));
  const shoulder = ((a.gender === "Man" ? 0.215 : a.gender === "Woman" ? 0.182 : 0.199) * a.shoulders) / 100;
  tailor(a, b, shoulder, outfit.accessoryId === "outfit-tartan-scarf");
  const neck = a.gender === "Woman" ? 0.052 : 0.067;
  b.smooth(
    a.skin,
    [
      [1.387, 0.079, 0.073],
      [1.464, neck, neck, -0.016],
      [1.54, neck, neck, -0.012],
      [1.607, neck + 0.009, neck + 0.01, -0.019],
    ],
    24,
  );
  pack(b, a);
  b.attach(body);
  const head = new T.Group(),
    locks = new Sculpt(simple);
  head.position.y = a.style === "Cyberpunk" ? 1.458 : 1.423;
  head.scale.set(((a.style === "Cyberpunk" ? 99 : 102) * size) / a.build, size, size / (0.5 + a.build / 200));
  body.add(head);
  const skull = new T.Group();
  skull.position.y = -1.43;
  head.add(skull);
  const face = existingFace ?? (simple ? undefined : portrait(a, skull));
  if (existingFace) skull.add(existingFace);
  if (!face) {
    locks.oval(a.skin, 0, 1.61, 0, 0.152, 0.175, 0.151);
    locks.oval("#822d45", 0, 1.515, 0.126, 0.017, 0.005, 0.005);
    for (const s of [-1, 1]) {
      locks.oval(ink, s * 0.061, 1.579, 0.137, 0.02, 0.026, 0.01);
      locks.oval("#ffffff", s * 0.061 - 0.004, 1.587, 0.146, 0.006, 0.007, 0.003);
    }
  }
  if (!simple) {
    headwear(locks, a, skull);
  }
  hair(a, locks);
  if (a.headset) {
    const led = new Sculpt();
    for (const s of [-1, 1]) {
      locks.oval(ink, s * 0.168, 1.579, 0.013, 0.038, 0.078, 0.07);
      locks.oval("#50506c", s * 0.196, 1.579, 0.013, 0.016, 0.057, 0.053, 0, 24);
      locks.oval(ink, s * 0.209, 1.579, 0.013, 0.01, 0.046, 0.043, 0, 24);
      const ring: [number, number, number][] = [];
      for (let i = 0; i <= 24; i++) {
        const t = (i * Math.PI) / 12;
        ring.push([s * 0.215, 1.579 + 0.039 * Math.cos(t), 0.013 + 0.038 * Math.sin(t)]);
      }
      led.line(a.accent, 0.003, ...ring);
      locks.line("#848199", 0.005, [s * 0.194, 1.607, 0.067], [s * 0.194, 1.634, 0.049], [s * 0.186, 1.652, 0.009]);
      if (s === 1)
        locks.line("#3b394c", 0.009, [s * 0.164, 1.571, 0.06], [s * 0.14, 1.527, 0.117], [s * 0.085, 1.505, 0.125]);
      if (s === 1) led.oval(a.accent, 0.084, 1.505, 0.125, 0.013, 0.008, 0.009);
      led.oval(a.accent, s * 0.218, 1.58, 0.013, 0.008, 0.015, 0.015);
      led.line(a.accent, 0.005, [s * 0.185, 1.612, 0.074], [s * 0.185, 1.55, 0.078], [s * 0.177, 1.534, 0.072]);
    }
    led.attach(skull, undefined, true);
  }
  locks.attach(skull);
  const left = limbs(a, body, -1, shoulder, simple),
    right = limbs(a, body, 1, shoulder, simple);
  const prop = new T.Group(),
    accessory = new Sculpt(simple);
  body.add(prop);
  handheld(accessory, a, shoulder + 0.069);
  accessory.attach(prop);
  const { vehicle, exhaust } = mount(a, body);
  return {
    root,
    face,
    body,
    head,
    prop,
    vehicle,
    exhaust,
    look: a,
    key: JSON.stringify(outfit),
    leftArm: left.arm,
    rightArm: right.arm,
    leftKnee: left.knee,
    rightKnee: right.knee,
    leftLeg: left.leg,
    rightLeg: right.leg,
  };
}

export type CitizenAvatarHandle = ReturnType<typeof rig>;

export function buildCitizenAvatar(outfit: CharacterOutfit) {
  return rig(new T.Group(), outfit);
}

export function disposeAvatar(root: T.Group) {
  root.traverse((o) => {
    if (o instanceof T.Mesh) {
      if (o.material && "map" in o.material) {
        (o.material as T.MeshStandardMaterial).map?.dispose();
      }
      if (Array.isArray(o.material)) {
        o.material.forEach((m) => m.dispose());
      } else {
        o.material?.dispose();
      }
      o.geometry?.dispose();
    }
  });
  root.clear();
}

export function applyOutfitToAvatar(h: CitizenAvatarHandle, outfit: CharacterOutfit) {
  const key = JSON.stringify(outfit);
  if (h.key === key && (h.face || !isFaceLoaded())) return;
  const next = clothing(outfit);
  const changed = (Object.keys({ ...h.look, ...next }) as (keyof Appearance)[]).filter((k) => h.look[k] !== next[k]);
  const shapeKeys: (keyof Appearance)[] = ["jawWidth", "faceLength", "noseBridge", "eyeSize", "expression", "face"];
  if (h.face && changed.length && changed.every((k) => shapeKeys.includes(k))) {
    h.face.geometry.dispose();
    h.face.geometry = headGeometry(next);
    h.look = next;
    h.key = key;
    return;
  }
  const portraitKeys: (keyof Appearance)[] = [
    "style",
    "age",
    "skin",
    ...shapeKeys,
    "eyes",
    "hairColour",
    "gender",
    "detail",
    "accent",
  ];
  const keepFace =
    !h.face || changed.some((k) => portraitKeys.includes(k)) ? undefined : h.face;
  keepFace?.removeFromParent();
  disposeAvatar(h.root);
  Object.assign(h, rig(h.root, outfit, false, keepFace));
}

export function poseAvatar(
  h: CitizenAvatarHandle,
  swing: number,
  active = false,
  seconds = 0,
  umbrellaOpen = true,
) {
  const riding = active && h.look.ride !== "None";
  const seated = riding && h.look.ride === "Broom";
  const carrying = h.look.hand !== "Free" && (h.look.hand !== "Umbrella" || umbrellaOpen);
  h.head.rotation.z = riding ? (seated ? 0.075 : 0) : swing * 0.032;
  h.head.rotation.x = riding ? -0.052 : 0;
  h.body.position.y = riding ? h.body.scale.y * ((seated ? 0.3 : 0.44) + 0.024 * Math.sin(seconds * 4)) : 0;
  h.prop.visible = !riding && carrying;
  h.vehicle.visible = h.exhaust.visible = riding;
  if (riding) h.exhaust.scale.y = 0.87 + 0.14 * Math.sin(seconds * 23) + 0.07 * Math.sin(seconds * 41);
  if (h.leftKnee && h.rightKnee) h.leftKnee[0] = h.rightKnee[0] = seated ? 1 : 0;
  h.leftLeg.rotation.x = riding ? (seated ? -0.55 : 0) : swing;
  h.rightLeg.rotation.x = riding ? (seated ? -0.47 : 0) : -swing;
  h.leftLeg.rotation.z = seated ? -0.135 : 0;
  h.rightLeg.rotation.z = seated ? 0.135 : 0;
  h.leftArm.rotation.x = riding ? (seated ? -0.51 : 0.24) : -swing * 0.68;
  h.rightArm.rotation.x = riding ? (seated ? -0.35 : -0.24) : carrying ? 0 : swing * 0.68;
  const reach = seated ? Math.atan2(h.rightArm.position.x + 0.046, 0.512) : riding ? -0.285 : 0;
  h.leftArm.rotation.z = reach;
  h.rightArm.rotation.z = -reach;
  if (!riding && carrying && h.look.hand === "Umbrella") {
    h.rightArm.rotation.x = -0.56;
    h.rightArm.rotation.z = 0.1;
  }
}

export interface LangGameAvatarHandle {
  /** Root THREE.Group (feet sit on y=0, forward is +Z, scaled to appearance.height cm). */
  root: T.Group;
  /** Alias of `root` for seamless compatibility with `Avatar.ts` `makeWalker` callers. */
  body: T.Group;
  /** Access underlying rig handle if needed for custom camera framing. */
  rig: CitizenAvatarHandle;
  /** Smooth walk / idle / mount animation driver. */
  pose: (phase: number, moving: boolean, riding?: boolean, seconds?: number) => void;
  /** Live-update sculpted face, body proportions, hair, outfit & gear in place. */
  applyAppearance: (appearance: CharacterAppearance) => void;
  /** Return the currently applied CharacterAppearance. */
  getAppearance: () => CharacterAppearance;
  /** Free all GPU geometries, materials, and face canvas textures. */
  dispose: () => void;
}

/**
 * Build a live-updatable LangGame sculpted 3D avatar.
 * Automatically preloads & swaps in the 1024px sculpted face mesh when portrait assets finish loading.
 */
export function buildLangGameAvatar(
  appearance: CharacterAppearance = DEFAULT_APPEARANCE,
  options?: { castShadow?: boolean },
): LangGameAvatarHandle {
  let current = sanitizeAppearance(appearance);
  let disposed = false;
  const castShadow = options?.castShadow ?? true;
  const handle = buildCitizenAvatar({ appearance: current });

  const enableShadows = () => {
    if (!castShadow) return;
    handle.root.traverse((part) => {
      if (part instanceof T.Mesh) {
        part.castShadow = true;
        part.receiveShadow = true;
      }
    });
  };
  enableShadows();

  const applyAppearance = (next: CharacterAppearance) => {
    if (disposed) return;
    current = sanitizeAppearance(next);
    applyOutfitToAvatar(handle, { appearance: current });
    enableShadows();
  };

  // If the sculpted portrait binary/texture hasn't loaded yet, fetch it and seamlessly upgrade in-place.
  if (!isFaceLoaded()) {
    void loadFace().then(() => {
      if (!disposed && isFaceLoaded() && !handle.face) {
        handle.key = "";
        applyOutfitToAvatar(handle, { appearance: current });
        enableShadows();
      }
    });
  }

  return {
    root: handle.root,
    body: handle.root,
    rig: handle,
    pose(phase: number, moving: boolean, riding = false, seconds = 0) {
      const swing = moving ? 0.39 * Math.sin(phase) : 0;
      poseAvatar(handle, swing, riding, seconds);
      if (!moving && !riding) {
        handle.head.rotation.y = 0.08;
        handle.head.rotation.x = 0.03;
      } else {
        handle.head.rotation.y = 0;
      }
    },
    applyAppearance,
    getAppearance: () => ({ ...current }),
    dispose() {
      disposed = true;
      disposeAvatar(handle.root);
    },
  };
}

export function buildPedestrianNpc(seed: number, isRaining: boolean) {
  const i = Math.abs(Math.floor(seed));
  const look: Appearance = {
    ...traveller,
    gender: i % 2 ? "Woman" : "Man",
    headSize: 125,
    height: 157 + (i % 34),
    build: 88 + (i % 31),
    skin: ["#f6cfaf", "#d59872", "#92583c", "#62372c", "#ecb089"][i % 5],
    hair: i % 2 ? "Ponytail" : "Crop",
    hairColour: ["#2f2731", "#a27351", "#744238", "#c7b9a0"][i % 4],
    fabric: ["#865638", "#3f5a73", "#922e41", "#283844", "#537260", "#d1974f", "#403549"][i % 7],
    jacket: i % 3 ? "Trench" : "Bomber",
    bag: i % 3 ? "None" : "Rucksack",
    hand: isRaining && i % 3 === 0 ? "Umbrella" : "Free",
  };
  return rig(
    new T.Group(),
    { topId: "top-wool-jumper", appearance: look, outerwearId: null, accessoryId: null },
    true,
  );
}

export { loadFace, isFaceLoaded } from "./head";
