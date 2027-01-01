import {
  APPEARANCE_FIELDS,
  clampInt,
  isValidHex,
  type ArtStyle,
  type CharacterAppearance,
} from "./types";

export const APPEARANCE_STORAGE_KEY = "lcourse.character.appearance.v2";

// Visual layers stay separate from course progression and weather states.
export const traveller: CharacterAppearance = {
  style: "Neon Chibi",
  age: "Adult",
  headset: false,
  scarf: false,
  headSize: 141,
  expression: "Smile",
  gender: "Nonbinary",
  face: "Oval",
  jawWidth: 100,
  faceLength: 100,
  eyeSize: 100,
  noseBridge: 100,
  hair: "Crop",
  detail: "Natural",
  skin: "#d79c77",
  hairColour: "#382738",
  eyes: "#348678",
  height: 173,
  build: 100,
  shoulders: 100,
  jacket: "Wardrobe",
  trousers: "Tapered",
  fabric: "#315369",
  accent: "#e3ac5b",
  bottom: "#263245",
  bag: "Satchel",
  glasses: "None",
  hat: "None",
  hand: "Free",
  ride: "None",
};

/** Default L-Course scholar avatar (~1.73m, crisp Cyberpunk academic silhouette). */
export const DEFAULT_APPEARANCE: CharacterAppearance = {
  ...traveller,
  style: "Cyberpunk",
  age: "Young adult",
  gender: "Nonbinary",
  face: "Oval",
  expression: "Smile",
  jawWidth: 100,
  faceLength: 100,
  eyeSize: 100,
  noseBridge: 100,
  headSize: 88,
  hair: "Crop",
  hairColour: "#231f2a",
  skin: "#e3ac8f",
  eyes: "#2c7a7b",
  detail: "Natural",
  height: 173,
  build: 100,
  shoulders: 104,
  jacket: "Cyber",
  trousers: "Tapered",
  fabric: "#24293b",
  bottom: "#1f2433",
  accent: "#ffb326",
  bag: "Satchel",
  glasses: "None",
  hat: "None",
  hand: "Free",
  ride: "None",
  headset: false,
  scarf: false,
};

export const styles: Record<string, CharacterAppearance> = {
  "Chrome drifter": {
    ...traveller,
    style: "Cyberpunk",
    gender: "Man",
    age: "Middle-aged",
    headSize: 78,
    face: "Angular",
    skin: "#e9c2ac",
    hair: "Sweep",
    hairColour: "#f8de92",
    detail: "Circuit",
    jacket: "Overcoat",
    fabric: "#bab9be",
    accent: "#15dacc",
    bottom: "#345261",
    glove: "#b12338",
    glasses: "Tinted",
    lens: "#c3362e",
    trousers: "Cargo",
    height: 191,
    shoulders: 107,
    build: 93,
    bag: "None",
  },
  "Night courier": {
    ...traveller,
    style: "Cyberpunk",
    gender: "Woman",
    age: "Young adult",
    headSize: 86,
    build: 89,
    shoulders: 97,
    face: "Heart",
    hair: "Ponytail",
    hairColour: "#382859",
    skin: "#bf7552",
    eyes: "#ffab4a",
    detail: "Circuit",
    jacket: "Cyber",
    fabric: "#322947",
    accent: "#fd5199",
    glove: "#32243b",
    bottom: "#282643",
    bag: "None",
    headset: true,
    ride: "Jetpack",
    height: 174,
  },
  "Neon runner": {
    ...traveller,
    style: "Neon Chibi",
    headset: true,
    gender: "Man",
    headSize: 143,
    face: "Angular",
    hair: "Undercut",
    hairColour: "#bbe1f6",
    skin: "#e3ac8f",
    eyes: "#19bed7",
    detail: "Circuit",
    jacket: "Cyber",
    fabric: "#222039",
    accent: "#33f6ef",
    trousers: "Cargo",
    bottom: "#33344d",
    bag: "None",
    ride: "Jetpack",
    height: 182,
  },
  "Magical girl": {
    ...traveller,
    style: "Neon Chibi",
    gender: "Woman",
    headSize: 142,
    expression: "Joy",
    face: "Heart",
    skin: "#ffd6bc",
    hair: "Twintails",
    detail: "Freckles",
    hairColour: "#b15379",
    eyes: "#5869ce",
    jacket: "Magic",
    fabric: "#602e63",
    accent: "#ff859b",
    trousers: "Pleated",
    bottom: "#422853",
    bag: "None",
    ride: "Broom",
    height: 166,
  },
  Traveller: traveller,
  "Rainy day": {
    ...traveller,
    style: "Neon Chibi",
    gender: "Woman",
    headSize: 139,
    face: "Round",
    hair: "Bob",
    hairColour: "#372821",
    skin: "#965539",
    jacket: "Trench",
    fabric: "#44736a",
    accent: "#ffb55e",
    glasses: "Round",
    hat: "Beret",
    hand: "Umbrella",
    trousers: "Wide",
    bag: "None",
    build: 108,
  },
};

export const CHARACTER_PRESETS = styles;

export const proportions: Record<ArtStyle, number> = {
  Cyberpunk: 87,
  "Neon Chibi": 142,
};

export const complexions = [
  "#522f27",
  "#744431",
  "#965539",
  "#b27554",
  "#d79c77",
  "#eeb091",
  "#facbb2",
  "#ffe0cc",
];

export const dyePalette = [
  "#251e32",
  "#384260",
  "#296979",
  "#43e4df",
  "#a0c8ed",
  "#eff3ed",
  "#ffbd5b",
  "#b65f41",
  "#9a4069",
  "#ff839f",
  "#9762de",
];

export const hairColourPalette: Record<string, string> = {
  "Soft black": "#1b1821",
  Espresso: "#382821",
  Chestnut: "#704130",
  Auburn: "#9e4936",
  Copper: "#cb6c39",
  Honey: "#d9a462",
  Blonde: "#f8de92",
  Silver: "#c1c4cf",
  Platinum: "#eff3ed",
  "Ice blue": "#bbe1f6",
  Indigo: "#382859",
  Violet: "#9762de",
  Rose: "#b15379",
  "Neon pink": "#ff68b2",
  Cyan: "#43e4df",
  Mint: "#80f5b9",
};

export const bodyPresets = {
  Petite: { height: 156, build: 91, shoulders: 94 },
  Slim: { height: 174, build: 85, shoulders: 96 },
  Regular: { height: 173, build: 100, shoulders: 100 },
  Athletic: { height: 181, build: 103, shoulders: 115 },
  Broad: { height: 184, build: 119, shoulders: 107 },
} as const;

export const rides = {
  None: { rate: 1, label: "" },
  Broom: { rate: 5, label: "騎乘掃帚" },
  Jetpack: { rate: 6, label: "騎乘噴射滑板" },
} as const;

/** Validate & normalize arbitrary unknown input into a safe CharacterAppearance. */
export function sanitizeAppearance(raw: unknown, fallback: CharacterAppearance = DEFAULT_APPEARANCE): CharacterAppearance {
  if (!raw || typeof raw !== "object") return { ...fallback };
  const input = raw as Record<string, unknown>;
  const out: Record<string, unknown> = { ...fallback };

  for (const [key, rule] of Object.entries(APPEARANCE_FIELDS)) {
    const val = input[key];
    if (val === undefined) {
      if (key in input && (key === "glove" || key === "lens")) out[key] = undefined;
      continue;
    }
    if ("options" in rule) {
      if ((rule.options as readonly unknown[]).includes(val)) out[key] = val;
    } else if ("minValue" in rule) {
      const fb = (fallback as unknown as Record<string, number | undefined>)[key] ?? 100;
      out[key] = clampInt(val, rule.minValue, rule.maxValue, fb);
    } else if (rule.kind === "bool") {
      if (typeof val === "boolean") out[key] = val;
    } else if (rule.kind === "dye") {
      if (isValidHex(val)) out[key] = val;
      else if (val === null && (key === "glove" || key === "lens")) out[key] = undefined;
    }
  }
  return out as unknown as CharacterAppearance;
}

export function loadSavedAppearance(): CharacterAppearance {
  try {
    if (typeof window === "undefined" || !window.localStorage) return { ...DEFAULT_APPEARANCE };
    const raw = window.localStorage.getItem(APPEARANCE_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_APPEARANCE };
    return sanitizeAppearance(JSON.parse(raw));
  } catch {
    return { ...DEFAULT_APPEARANCE };
  }
}

export function saveAppearance(appearance: CharacterAppearance): void {
  try {
    if (typeof window === "undefined" || !window.localStorage) return;
    window.localStorage.setItem(APPEARANCE_STORAGE_KEY, JSON.stringify(sanitizeAppearance(appearance)));
  } catch {
    // Ignore private-mode / quota errors gracefully
  }
}

function pick<T>(arr: readonly T[]): T {
  return arr[Math.floor(Math.random() * arr.length)];
}

function randInt(min: number, max: number): number {
  return Math.floor(min + Math.random() * (max - min + 1));
}

export function randomizeAppearance(current?: CharacterAppearance): CharacterAppearance {
  const style = current?.style ?? pick(APPEARANCE_FIELDS.style.options);
  const hairColours = Object.values(hairColourPalette);
  const glasses = Math.random() < 0.42 ? pick(APPEARANCE_FIELDS.glasses.options) : "None";
  const hat = Math.random() < 0.35 ? pick(APPEARANCE_FIELDS.hat.options) : "None";
  return sanitizeAppearance({
    style,
    age: pick(APPEARANCE_FIELDS.age.options),
    gender: pick(APPEARANCE_FIELDS.gender.options),
    face: pick(APPEARANCE_FIELDS.face.options),
    expression: pick(APPEARANCE_FIELDS.expression.options),
    jawWidth: randInt(92, 108),
    faceLength: randInt(94, 106),
    eyeSize: randInt(92, 110),
    noseBridge: randInt(80, 120),
    headSize: clampInt(proportions[style] + randInt(-6, 6), 72, 175, proportions[style]),
    hair: pick(APPEARANCE_FIELDS.hair.options),
    skin: pick(complexions),
    hairColour: pick(hairColours),
    eyes: pick(dyePalette),
    height: randInt(158, 188),
    build: randInt(88, 114),
    shoulders: randInt(92, 112),
    detail: Math.random() < 0.5 ? "Natural" : pick(APPEARANCE_FIELDS.detail.options),
    jacket: pick(APPEARANCE_FIELDS.jacket.options),
    trousers: pick(APPEARANCE_FIELDS.trousers.options),
    fabric: pick(dyePalette),
    accent: pick(dyePalette),
    bottom: pick(["#1f2433", "#263245", "#2d2a3e", "#34424d", "#3a2e38", "#22292f"]),
    glove: Math.random() < 0.25 ? pick(dyePalette) : undefined,
    hat,
    scarf: Math.random() < 0.2,
    headset: Math.random() < 0.25,
    glasses,
    lens: glasses === "Tinted" ? pick(dyePalette) : undefined,
    bag: pick(APPEARANCE_FIELDS.bag.options),
    hand: Math.random() < 0.65 ? "Free" : pick(APPEARANCE_FIELDS.hand.options),
    ride: "None",
  });
}
