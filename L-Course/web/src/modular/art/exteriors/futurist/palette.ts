import * as T from "three";

/** Night neon families [primary, secondary]: electric violet, neon gold, cyber blue. */
export const NEON: [number, number][] = [
  [0xa855f7, 0xc084fc],
  [0xfacc15, 0xf59e0b],
  [0x38bdf8, 0x22d3ee],
];
const DAY_GLOW: [number, number] = [0x0f766e, 0x0d9488];
const NIGHT_GAIN = 1.68;

const basic = () => new T.MeshBasicMaterial({ toneMapped: false });
/** glow[family][0 primary | 1 secondary] — shared by every building. */
export const glow = NEON.map(() => [basic(), basic()] as const);

export const surf = {
  shell: new T.MeshStandardMaterial({ roughness: 0.38, metalness: 0.02 }),
  ceramic: new T.MeshStandardMaterial({ roughness: 0.46, metalness: 0.04 }),
  metal: new T.MeshStandardMaterial({ roughness: 0.25, metalness: 0.85 }),
  glass: new T.MeshStandardMaterial({
    roughness: 0.06,
    metalness: 0.1,
    transparent: true,
    depthWrite: false,
    opacity: 0.45,
  }),
  leaf: new T.MeshStandardMaterial({ roughness: 0.82, metalness: 0 }),
};

const pane = () => new T.MeshStandardMaterial({ roughness: 0.14, metalness: 0.35 });
export const panes = { warm: pane(), cool: pane(), violet: pane() };
export type PaneTone = keyof typeof panes;
const PANE_NIGHT: Record<PaneTone, number> = { warm: 0xffb45e, cool: 0x7cc8ff, violet: 0xb49cff };

let current: boolean | null = null;

export function themePalette(dark: boolean) {
  if (current === dark) return;
  current = dark;
  for (let i = 0; i < glow.length; i++) {
    const [a, b] = glow[i];
    if (dark) {
      a.color.setHex(NEON[i][0]).multiplyScalar(NIGHT_GAIN);
      b.color.setHex(NEON[i][1]).multiplyScalar(NIGHT_GAIN * 0.9);
    } else {
      a.color.setHex(DAY_GLOW[0]);
      b.color.setHex(DAY_GLOW[1]);
    }
  }
  const { shell, ceramic, metal, glass, leaf } = surf;
  shell.color.setHex(dark ? 0x42507d : 0xeef4f6);
  shell.emissive.setHex(dark ? 0x1a2444 : 0x000000);
  shell.emissiveIntensity = dark ? 0.52 : 0;
  shell.roughness = dark ? 0.48 : 0.38;
  ceramic.color.setHex(dark ? 0x35436e : 0xc0d2de);
  ceramic.emissive.setHex(dark ? 0x141d38 : 0x000000);
  ceramic.emissiveIntensity = dark ? 0.44 : 0;
  ceramic.roughness = dark ? 0.54 : 0.44;
  metal.color.setHex(dark ? 0x96add4 : 0xa2b6c4);
  metal.metalness = dark ? 0.48 : 0.84;
  metal.roughness = dark ? 0.36 : 0.24;
  if (dark) {
    glass.color.setHex(0x373585);
    glass.emissive.setHex(0x5c46e6);
    glass.emissiveIntensity = 0.58;
    glass.opacity = 0.62;
    leaf.color.setHex(0x286e58);
    leaf.emissive.setHex(0x164a3e);
  } else {
    glass.color.setHex(0x68dec8);
    glass.emissive.setHex(0x2dd4bf);
    glass.emissiveIntensity = 0.26;
    glass.opacity = 0.56;
    leaf.color.setHex(0x4cb582);
    leaf.emissive.setHex(0x000000);
  }
  for (const tone of Object.keys(panes) as PaneTone[]) {
    const m = panes[tone];
    if (dark) {
      m.color.setHex(0x1f2842);
      m.emissive.setHex(PANE_NIGHT[tone]);
      m.emissiveIntensity = tone === "warm" ? 0.82 : 0.86;
      m.metalness = 0.12;
    } else {
      m.color.setHex(0x5da7c2);
      m.emissive.setHex(0x000000);
      m.emissiveIntensity = 0;
      m.metalness = 0.38;
    }
  }
}
