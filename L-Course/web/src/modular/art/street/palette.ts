import * as THREE from "three";

/**
 * Campus street palette.
 * Day   — porcelain white + silver + mint/teal glow (aligned to the white–mint sculpture reference).
 * Night — deep violet sky, wet graphite boulevards and a purple · gold · blue cyberpunk neon triad.
 */
export const NEON = {
  purple: 0xa855f7,
  violet: 0xc084fc,
  gold: 0xfacc15,
  amber: 0xf59e0b,
  blue: 0x38bdf8,
  cyan: 0x22d3ee,
} as const;

export const MINT = {
  teal: 0x2dd4bf,
  mint: 0x5eead4,
  ice: 0xbdeff5,
  glass: 0x9ff0dc,
} as const;

const TRIAD = [NEON.purple, NEON.gold, NEON.blue] as const;
const TRIAD_SOFT = [NEON.violet, NEON.amber, NEON.cyan] as const;

/** Neighbouring blocks never share a neon colour (horizontal +1, vertical +2 mod 3). */
export function nightNeonFor(col: number, row: number, soft = false): number {
  return (soft ? TRIAD_SOFT : TRIAD)[(col + row * 2) % 3];
}

export interface StreetPalette {
  apron: number;
  lawn: number;
  lawnAlt: number;
  paving: number;
  pavingGrout: number;
  carriage: number;
  carriageMetal: number;
  carriageRough: number;
  junction: number;
  zebra: number;
  lineBase: number;
  curb: (i: number) => number;
  pole: number;
  lampHead: (i: number) => number;
  trunk: number;
  canopy: number;
  canopyAlt: number;
  planter: number;
  planterRim: (i: number) => number;
  wall: number;
  wallGlow: number;
  bench: number;
  benchGlow: (i: number) => number;
  hemiSky: number;
  hemiGround: number;
  hemiIntensity: number;
  sun: number;
  sunIntensity: number;
  environment: number;
  haze: number;
}

export const DAY: StreetPalette = {
  apron: 0xcfe3dc,
  lawn: 0x84c99c,
  lawnAlt: 0x9fd8b1,
  paving: 0xc9d6e0,
  pavingGrout: 0xa4b6c4,
  carriage: 0xa3b3be,
  carriageMetal: 0.08,
  carriageRough: 0.74,
  junction: 0xc0cfd9,
  zebra: 0xffffff,
  lineBase: 0x9fc3c6,
  curb: () => MINT.teal,
  pole: 0xc9d4da,
  lampHead: () => MINT.mint,
  trunk: 0xdfe7ea,
  canopy: 0x57bf8b,
  canopyAlt: 0x78d1a3,
  planter: 0xeef3f4,
  planterRim: () => MINT.teal,
  wall: 0xf1f6f6,
  wallGlow: MINT.teal,
  bench: 0xf6f9f9,
  benchGlow: () => MINT.mint,
  hemiSky: 0xf0fbff,
  hemiGround: 0xd4ece2,
  hemiIntensity: 0.72,
  sun: 0xfff5e6,
  sunIntensity: 2.7,
  environment: 0.36,
  haze: 0xd6ecef,
};

export const NIGHT: StreetPalette = {
  apron: 0x0d0d24,
  lawn: 0x17294a,
  lawnAlt: 0x1e355c,
  paving: 0x363d68,
  pavingGrout: 0x4b5388,
  carriage: 0x151933,
  carriageMetal: 0.48,
  carriageRough: 0.28,
  junction: 0x2b3159,
  zebra: 0x484f80,
  lineBase: 0x3a4278,
  curb: (i) => (i % 2 ? NEON.blue : NEON.purple),
  pole: 0x525d8a,
  lampHead: (i) => TRIAD[i % 3],
  trunk: 0x4c5685,
  canopy: 0x21576e,
  canopyAlt: 0x2b6b82,
  planter: 0x38416b,
  planterRim: (i) => TRIAD_SOFT[i % 3],
  wall: 0x2f375e,
  wallGlow: NEON.violet,
  bench: 0x3c436b,
  benchGlow: (i) => TRIAD[(i + 1) % 3],
  hemiSky: 0x867cf2,
  hemiGround: 0x22204f,
  hemiIntensity: 1.25,
  sun: 0xc2ceff,
  sunIntensity: 1.2,
  environment: 0.65,
  haze: 0x221c52,
};

export const paletteOf = (dark: boolean) => (dark ? NIGHT : DAY);

export const color = (hex: number) => new THREE.Color(hex);
