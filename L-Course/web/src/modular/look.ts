/** How a course's place looks: a small list of choices, never code, paths or lessons. */
export type Surface = "metal" | "glass" | "wood" | "wet" | "stone";
export interface Look {
  accent: string;
  sky: "day" | "dusk" | "night" | "dawn" | "overcast" | "aurora";
  weather: "clear" | "mist" | "rain" | "snow";
  landmark: "none" | "tower" | "arch" | "dome" | "crane" | "tree" | "rings";
  floor: Surface;
  facade: Surface;
}
export const PLAIN: Look = { accent: "#5DDEFA", sky: "night", weather: "clear", landmark: "none", floor: "wet", facade: "metal" };

const MOODS: Record<string, Partial<Look>> = {
  systems: { landmark: "tower" },
  robotics: { landmark: "crane", sky: "dusk", floor: "metal" },
  ai: { landmark: "rings", sky: "aurora", facade: "glass" },
};
/** A course without a look of its own takes the mood of its field, in its own colour. */
export const moodOf = (d: { id: string; domain: string; accent: string }): Look =>
  ({ ...PLAIN, landmark: "arch", ...MOODS[d.domain], accent: d.accent });

const lightness = (hex: string) => {
  const [r, g, b] = [1, 3, 5].map((i) => { const v = parseInt(hex.slice(i, i + 2), 16) / 255; return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4; });
  return .2126 * r + .7152 * g + .0722 * b;
};
/** A colour too dark to be seen on the night street is lightened until it can be. */
export function readable(accent: string): string {
  let hex = /^#[0-9a-f]{6}$/i.test(accent) ? accent : PLAIN.accent;
  for (let i = 0; i < 12 && lightness(hex) < .22; i++) {
    hex = "#" + [1, 3, 5].map((at) => Math.round(parseInt(hex.slice(at, at + 2), 16) * .85 + 255 * .15).toString(16).padStart(2, "0")).join("");
  }
  return hex;
}

let current: Look = PLAIN;
export const activeLook = () => current;
export function setLook(look: Look) { current = { ...look, accent: readable(look.accent) }; }

const SKY = {
  day: "sky-solarpunk-day-rich", dawn: "sky-morning", overcast: "sky-afternoon",
  night: "sky-cyber-night-rich", dusk: "sky-dusk", aurora: "sky-night",
};
// The app's light or dark theme decides the half of the day; the look picks within it.
const PAIR: Record<Look["sky"], [dark: Look["sky"], light: Look["sky"]]> = {
  day: ["night", "day"], night: ["night", "day"], dusk: ["dusk", "dawn"], dawn: ["dusk", "dawn"],
  overcast: ["aurora", "overcast"], aurora: ["aurora", "overcast"],
};
/** The sky picture, the haze that meets it, and the colour of the main light. */
export function skyOf(dark: boolean) {
  const id = PAIR[activeLook().sky][dark ? 0 : 1];
  const [haze, light] = ({
    night: [0x24384c, 0xcde6ff], dusk: [0x6b4a72, 0xffc9a8], aurora: [0x17323c, 0xbdf5e4],
    day: [0xbfe0f0, 0xfff1d9], dawn: [0xc9d3e2, 0xffe3c2], overcast: [0xc6d6e2, 0xf0f4f8],
  } as const)[id];
  return { id, url: `/art-assets/skies/${SKY[id]}.png`, haze, light };
}
