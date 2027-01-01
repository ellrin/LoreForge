export type ArtStyle = "Cyberpunk" | "Neon Chibi";
export type AgeGroup = "Young adult" | "Adult" | "Middle-aged" | "Senior";
export type GenderOption = "Woman" | "Man" | "Nonbinary";
export type FaceShape = "Oval" | "Heart" | "Angular" | "Round";
export type ExpressionOption = "Smile" | "Joy" | "Wonder" | "Wink";
export type HairStyle =
  | "Crop"
  | "Sweep"
  | "Undercut"
  | "Shaved"
  | "Quiff"
  | "SlickBack"
  | "MessyFringe"
  | "Curtains"
  | "Pompadour"
  | "ManBun"
  | "Bob"
  | "Pixie"
  | "Ponytail"
  | "Twintails"
  | "Waves"
  | "LongStraight"
  | "HalfUp"
  | "LowBun"
  | "TwinBuns"
  | "SideBraid";
export type FaceDetail = "Natural" | "Freckles" | "Circuit" | "Beard";
export type JacketStyle =
  | "Wardrobe"
  | "TShirt"
  | "Hoodie"
  | "Overcoat"
  | "Bomber"
  | "Trench"
  | "Cyber"
  | "Magic";
export type TrousersStyle =
  | "Tapered"
  | "Cargo"
  | "Wide"
  | "Shorts"
  | "Pleated"
  | "LongSkirt";
export type HatStyle = "None" | "Beret" | "Beanie" | "Witch" | "FlatCap";
export type GlassesStyle = "None" | "Round" | "Square" | "Cat-eye" | "Tinted" | "Visor";
export type BagStyle = "None" | "Satchel" | "Rucksack";
export type HandStyle = "Free" | "Umbrella" | "Suitcase" | "Coffee";
export type RideStyle = "None" | "Broom" | "Jetpack";

export interface CharacterAppearance {
  style?: ArtStyle;
  age?: AgeGroup;
  glove?: string;
  lens?: string;
  headset?: boolean;
  scarf?: boolean;
  gender: GenderOption;
  face: FaceShape;
  expression: ExpressionOption;
  jawWidth?: number;
  faceLength?: number;
  eyeSize?: number;
  noseBridge?: number;
  headSize: number;
  hair: HairStyle;
  skin: string;
  hairColour: string;
  eyes: string;
  height: number;
  build: number;
  shoulders: number;
  detail: FaceDetail;
  jacket: JacketStyle;
  trousers: TrousersStyle;
  fabric: string;
  accent: string;
  bottom: string;
  hat: HatStyle;
  glasses: GlassesStyle;
  bag: BagStyle;
  hand: HandStyle;
  ride: RideStyle;
}

/** Alias kept compatible with LangGame internal modules. */
export type Appearance = CharacterAppearance;

export interface CharacterOutfit {
  appearance?: CharacterAppearance;
  accessoryId?: string | null;
  outerwearId?: string | null;
  topId?: string;
}

export const APPEARANCE_FIELDS = {
  style: { options: ["Cyberpunk", "Neon Chibi"] as const },
  age: { options: ["Young adult", "Adult", "Middle-aged", "Senior"] as const },
  glove: { kind: "dye" as const },
  lens: { kind: "dye" as const },
  headset: { kind: "bool" as const },
  scarf: { kind: "bool" as const },
  gender: { options: ["Woman", "Man", "Nonbinary"] as const },
  face: { options: ["Oval", "Heart", "Angular", "Round"] as const },
  expression: { options: ["Smile", "Joy", "Wonder", "Wink"] as const },
  jawWidth: { minValue: 85, maxValue: 115 },
  faceLength: { minValue: 90, maxValue: 110 },
  eyeSize: { minValue: 85, maxValue: 115 },
  noseBridge: { minValue: 65, maxValue: 135 },
  headSize: { minValue: 72, maxValue: 175 },
  hair: {
    options: [
      "Crop",
      "Sweep",
      "Undercut",
      "Shaved",
      "Quiff",
      "SlickBack",
      "MessyFringe",
      "Curtains",
      "Pompadour",
      "ManBun",
      "Bob",
      "Pixie",
      "Ponytail",
      "Twintails",
      "Waves",
      "LongStraight",
      "HalfUp",
      "LowBun",
      "TwinBuns",
      "SideBraid",
    ] as const,
  },
  skin: { kind: "dye" as const },
  hairColour: { kind: "dye" as const },
  eyes: { kind: "dye" as const },
  height: { minValue: 150, maxValue: 198 },
  build: { minValue: 80, maxValue: 125 },
  shoulders: { minValue: 85, maxValue: 120 },
  detail: { options: ["Natural", "Freckles", "Circuit", "Beard"] as const },
  jacket: {
    options: [
      "Wardrobe",
      "TShirt",
      "Hoodie",
      "Overcoat",
      "Bomber",
      "Trench",
      "Cyber",
      "Magic",
    ] as const,
  },
  trousers: {
    options: ["Tapered", "Cargo", "Wide", "Shorts", "Pleated", "LongSkirt"] as const,
  },
  fabric: { kind: "dye" as const },
  accent: { kind: "dye" as const },
  bottom: { kind: "dye" as const },
  hat: { options: ["None", "Beret", "Beanie", "Witch", "FlatCap"] as const },
  glasses: { options: ["None", "Round", "Square", "Cat-eye", "Tinted", "Visor"] as const },
  bag: { options: ["None", "Satchel", "Rucksack"] as const },
  hand: { options: ["Free", "Umbrella", "Suitcase", "Coffee"] as const },
  ride: { options: ["None", "Broom", "Jetpack"] as const },
} as const;

export const APPEARANCE_KEYS = Object.keys(APPEARANCE_FIELDS) as (keyof CharacterAppearance)[];

const HEX_RE = /^#[0-9a-f]{6}$/i;

export function isValidHex(value: unknown): value is string {
  return typeof value === "string" && HEX_RE.test(value);
}

export function clampInt(value: unknown, min: number, max: number, fallback: number): number {
  if (typeof value !== "number" || !Number.isFinite(value)) return fallback;
  return Math.round(Math.min(max, Math.max(min, value)));
}

export function sameAppearance(a: CharacterAppearance, b: CharacterAppearance): boolean {
  return APPEARANCE_KEYS.every((key) => a[key] === b[key]);
}
