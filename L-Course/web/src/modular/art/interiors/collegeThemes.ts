import * as T from "three";
import type { CampusBuildingSpec } from "../../../../../contracts/types";
import { canvasMap, label, type artAssembly, type Finish } from "../materials";
import type { SouthLobby } from "./lobby";

export type CollegeStyle =
  | "humanities"  // 文學院 — Romantic Humanities Library & Salon (dept-phil, dept-lang)
  | "science"     // 理學院 — Pragmatic Bauhaus Precision Science Hall (dept-phys, dept-chem, dept-math, dept-psy)
  | "engineering" // 電資/工學院 — Exposed-Truss EECS & Engineering Lab
  | "bio-agri"    // 生農學院 — Cedar Timber Conservatory & Botanical Hall (dept-agri, dept-ls)
  | "medicine"    // 醫學院 — Clinical White-and-Teal Amphitheater & Imaging Hall (dept-med)
  | "law-social"  // 法/社/管 — Dignified Limestone & Mahogany Forum / Moot Hall (dept-law, dept-mgmt, dept-econ)
  | "commons";    // 校園生活圈 — Central Library / Home Base / Lecture Commons

export function collegeStyleOf(spec: CampusBuildingSpec): CollegeStyle {
  if (spec.id === "dept-med") return "medicine";
  if (spec.id === "dept-agri" || spec.id === "dept-ls") return "bio-agri";
  if (spec.college === "humanities") return "humanities";
  if (spec.college === "science") return "science";
  if (spec.college === "social-science") return "law-social";
  if (spec.college === "eecs" || spec.college === "engineering" || spec.college === "interdisciplinary")
    return "engineering";
  return "commons";
}

export interface CollegeLightingProfile {
  keyColor: number;
  skyColor: number;
  groundColor: number;
  bgDark: number;
  bgLight: number;
  ceilDark: number;
  ceilLight: number;
  keyDark: number;
  keyLight: number;
  skyDark: number;
  skyLight: number;
}

export function collegeLighting(spec: CampusBuildingSpec | null): CollegeLightingProfile {
  const style = spec ? collegeStyleOf(spec) : "commons";
  switch (style) {
    case "humanities":
      // Warm amber candlelight / golden sunlight streaming into a romantic timber salon
      return {
        keyColor: 0xffd596, skyColor: 0xffe4bc, groundColor: 0x6b4730,
        bgDark: 0x1f1612, bgLight: 0xeadbc5, ceilDark: 0x2c1b15, ceilLight: 0x5c3a28,
        keyDark: 1.42, keyLight: 1.32, skyDark: 1.35, skyLight: 1.45,
      };
    case "science":
      // Crisp, neutral-cool Bauhaus architectural daylight for rational precision
      return {
        keyColor: 0xf4fbff, skyColor: 0xe6f4ff, groundColor: 0x708290,
        bgDark: 0x18232d, bgLight: 0xdce7ef, ceilDark: 0x293744, ceilLight: 0xe4ebf0,
        keyDark: 1.32, keyLight: 1.24, skyDark: 1.52, skyLight: 1.56,
      };
    case "engineering":
      // Focused cool studio/industrial task light with deep slate contrast
      return {
        keyColor: 0xdcf0ff, skyColor: 0xc9e2f5, groundColor: 0x425162,
        bgDark: 0x131c26, bgLight: 0xcfdbe6, ceilDark: 0x1e2a36, ceilLight: 0xd2dce5,
        keyDark: 1.34, keyLight: 1.2, skyDark: 1.45, skyLight: 1.48,
      };
    case "bio-agri":
      // Sunlit botanical conservatory pouring fresh natural daylight
      return {
        keyColor: 0xfff7d6, skyColor: 0xe6ffea, groundColor: 0x5e785a,
        bgDark: 0x182820, bgLight: 0xdceee0, ceilDark: 0x243b30, ceilLight: 0xe6f4e8,
        keyDark: 1.4, keyLight: 1.36, skyDark: 1.55, skyLight: 1.65,
      };
    case "medicine":
      // Spotless high-clarity clinical white & surgical teal illumination
      return {
        keyColor: 0xf2ffff, skyColor: 0xe2f9fa, groundColor: 0x6b8c92,
        bgDark: 0x162930, bgLight: 0xe2f2f5, ceilDark: 0x253e46, ceilLight: 0xedf7f9,
        keyDark: 1.36, keyLight: 1.28, skyDark: 1.58, skyLight: 1.62,
      };
    case "law-social":
      // Dignified warm travertine & mahogany civic authority
      return {
        keyColor: 0xffedd1, skyColor: 0xf2e6d4, groundColor: 0x6c5c4c,
        bgDark: 0x1e1d1c, bgLight: 0xe6dfd3, ceilDark: 0x2c2926, ceilLight: 0xeae3d6,
        keyDark: 1.34, keyLight: 1.22, skyDark: 1.42, skyLight: 1.48,
      };
    default:
      return {
        keyColor: 0xfff4e2, skyColor: 0xe5efff, groundColor: 0x697684,
        bgDark: 0x1c2836, bgLight: 0xdce7f2, ceilDark: 0x2c3b4c, ceilLight: 0xeef3f7,
        keyDark: 1.3, keyLight: 1.18, skyDark: 1.48, skyLight: 1.5,
      };
  }
}

export function collegeFloorFinish(spec: CampusBuildingSpec, southLobby?: SouthLobby): Finish {
  if (southLobby === "home-base" || spec.id === "dept-psy") return "birch";
  if (southLobby === "immersion-street") return "paving";
  switch (collegeStyleOf(spec)) {
    case "humanities": return "walnut";
    case "science": return "terrazzo";
    case "engineering": return "floor";
    case "bio-agri": return "sageStone";
    case "medicine": return "clinicalWhite";
    case "law-social": return "travertine";
    default: return southLobby === "generic-seminar" ? "travertine" : "floor";
  }
}

/** Add floor inlays/datum grids/carpets strictly flush above the floor slab (y = 0.011..0.014, zero z-fighting). */
export function buildCollegeFloorDetails(
  art: ReturnType<typeof artAssembly>,
  spec: CampusBuildingSpec,
  left: number,
  right: number,
  southLobby?: SouthLobby,
) {
  if (southLobby === "home-base" || southLobby === "immersion-street") return;
  const { box, shape, panel } = art;
  const style = collegeStyleOf(spec);
  const w = right - left, mid = (left + right) / 2;

  if (style === "humanities") {
    // Rich woven burgundy-and-gold scholarly rug beneath the central salon + mahogany border inlay
    const rug = panel(
      "humanities-rug",
      () =>
        canvasMap(512, 512, (c) => {
          c.fillStyle = "#5c1d24";
          c.fillRect(0, 0, 512, 512);
          c.strokeStyle = "#d9a94e";
          c.lineWidth = 14;
          c.strokeRect(20, 20, 472, 472);
          c.strokeStyle = "#f0d7a3";
          c.lineWidth = 5;
          c.strokeRect(42, 42, 428, 428);
          // Classical ornamental medallion
          c.beginPath();
          c.arc(256, 256, 128, 0, Math.PI * 2);
          c.strokeStyle = "#d9a94e99";
          c.lineWidth = 8;
          c.stroke();
          c.beginPath();
          c.arc(256, 256, 78, 0, Math.PI * 2);
          c.strokeStyle = "#f0d7a388";
          c.lineWidth = 4;
          c.stroke();
        }),
      12.4,
      12.4,
      18,
      0.012,
      11.12,
    );
    rug.rotation.x = -Math.PI / 2;
    for (const s of [-1, 1]) {
      box("goldLeaf", 0.09, 0.004, 22.8, 18 + s * 15.8, 0.011, 12);
      box("espresso", 0.24, 0.004, 22.8, 18 + s * 16.05, 0.011, 12);
    }
  } else if (style === "science") {
    // Bauhaus gridded terrazzo datum lines (2.4m precision module + center measurement axis)
    for (let x = left + 2; x < right - 1; x += 2.4) box("steel", 0.032, 0.003, 23.2, x, 0.011, 12);
    for (let z = 2; z <= 22; z += 2.4) box("steel", w - 1.2, 0.003, 0.032, mid, 0.011, z);
    // Bold datum reference axis down the center
    box("concrete", 0.14, 0.004, 21.5, 18, 0.012, 12.5);
    for (let z = 4; z <= 22; z += 2) box("accent", 0.42, 0.004, 0.045, 18, 0.013, z);
  } else if (style === "engineering") {
    // Industrial recessed steel cable trenches & anti-static bay demarcation strips
    for (const s of [-1, 1]) {
      box("brushed", 0.44, 0.004, 22.6, 18 + s * 3.1, 0.011, 12.2);
      box("darkTruss", 0.34, 0.005, 22.6, 18 + s * 3.1, 0.012, 12.2);
      box("amber", 0.055, 0.004, 22.6, 18 + s * 3.45, 0.012, 12.2);
    }
    for (const z of [6.5, 14.8, 22.2]) box("brushed", w - 2.4, 0.004, 0.28, mid, 0.011, z);
  } else if (style === "bio-agri") {
    // Warm terracotta walkway framing & cedar threshold inlays on sage conservatory stone
    for (const s of [-1, 1]) {
      box("terracotta", 0.32, 0.004, 23.2, 18 + s * 2.55, 0.012, 12.2);
      box("cedar", 0.1, 0.004, 23.2, 18 + s * 2.8, 0.012, 12.2);
    }
    for (let z = 3; z <= 21; z += 3) box("terracotta", w - 1.6, 0.003, 0.12, mid, 0.011, z);
  } else if (style === "medicine") {
    // Spotless clinical stone with surgical-teal zoning bands & curved observation arc
    for (const s of [-1, 1]) {
      box("clinicalTeal", 0.18, 0.004, 22.8, 18 + s * 2.6, 0.012, 12.2);
      box("clinicalTeal", 0.06, 0.004, 22.8, 18 + s * 14.8, 0.012, 12.2);
    }
    for (let i = -8; i <= 8; i++) {
      const a = (i * Math.PI) / 18;
      shape("beam", "clinicalTeal", 0.72, 0.005, 0.14, 18 + Math.sin(a) * 6.8, 0.013, 10.6 + Math.cos(a) * 4.2, a);
    }
  } else if (style === "law-social" || spec.id === "central-library") {
    // Honed travertine with mahogany & burnished brass institutional border inlay
    for (const s of [-1, 1]) {
      box("mahogany", 0.28, 0.004, 22.8, 18 + s * 15.6, 0.011, 12);
      box("goldLeaf", 0.07, 0.004, 22.8, 18 + s * 15.32, 0.012, 12);
      box("mahogany", 0.14, 0.004, 20.5, 18 + s * 2.45, 0.011, 13.5);
    }
    if (spec.id === "central-library") {
      shape("round", "goldLeaf", 7.4, 0.004, 7.4, 18, 0.011, 10.7);
      shape("round", "travertine", 7.1, 0.005, 7.1, 18, 0.012, 10.7);
    }
  }
}

/**
 * Distinct architectural ceilings per college (all mounted in the y > 4.06 cutaway batch).
 * Strictly stays under y <= 5.65 so preflight k=0.8 (ceilingHeight=6.24) always passes!
 */
export function buildCollegeCeiling(
  art: ReturnType<typeof artAssembly>,
  spec: CampusBuildingSpec,
  southLobby: SouthLobby | undefined,
  left: number,
  right: number,
  back: number,
  opening: number,
): boolean {
  const { box, shape } = art;
  const sides = [-1, 1];
  const width = right - left, mid = (left + right) / 2;
  const style = collegeStyleOf(spec);

  // Keep home-base and immersion-street bespoke ceilings in ceilings.ts
  if (southLobby === "home-base" || southLobby === "immersion-street") return false;

  // Lobby vestibule ceiling wings
  const lobbyMat: Finish =
    style === "humanities" ? "mahogany" :
    style === "bio-agri" ? "cedar" :
    style === "medicine" ? "clinicalWhite" :
    style === "engineering" ? "slate" :
    style === "science" ? "concrete" : "travertine";
  for (const s of sides) {
    const w = (s < 0 ? 18 - left : right - 18) - opening;
    if (w > 0 && back > 0)
      box(lobbyMat, w, 0.16, back, 18 + s * (opening + w / 2), 4.62, 24 + back / 2);
  }

  if (style === "humanities") {
    // ROMANTIC HUMANITIES: Deep coffered dark mahogany timber beams over warm sunlit limewash coffers + 3 brass chandeliers!
    box("limewash", width, 0.12, 24, mid, 4.66, 12);
    // Longitudinal heavy mahogany timber girders
    for (const x of [left + 2.2, 9.5, 18, 26.5, right - 2.2])
      box("mahogany", 0.34, 0.36, 23.8, x, 4.48, 12);
    // Cross coffer ribs + arched timber corbels (starting at z=4.6 so north chart sightline is 100% clear)
    for (const z of [4.6, 8.8, 13.0, 17.2, 21.4]) {
      box("mahogany", width - 0.3, 0.32, 0.32, mid, 4.48, z);
      box("goldLeaf", width - 0.6, 0.045, 0.36, mid, 4.31, z);
      for (const s of sides)
        box("mahogany", 1.8, 0.26, 0.26, 18 + s * (width / 2 - 1.1), 4.18, z, s * 0.26);
    }
    // 4 Symmetric ornate brass ring chandeliers flanking the central sightline (zero overlap with north board!)
    for (const cx of [11.2, 24.8]) {
      for (const z of [9.0, 17.2]) {
        shape("round", "goldLeaf", 0.055, 0.56, 0.055, cx, 4.3, z);
        shape("round", "goldLeaf", 0.32, 0.12, 0.32, cx, 4.5, z);
        for (let i = 0; i < 12; i++) {
          const a = (i * Math.PI) / 6;
          const rx = cx + Math.sin(a) * 0.96, rz = z + Math.cos(a) * 0.96;
          shape("beam", "goldLeaf", 0.52, 0.055, 0.055, rx, 4.04, rz, a);
          if (i % 2 === 0) {
            shape("beam", "brass", 0.026, 0.026, 1.0, cx + Math.sin(a) * 0.48, 4.18, z + Math.cos(a) * 0.48, a, 0.22);
            shape("round", "brass", 0.12, 0.05, 0.12, rx, 4.08, rz);
            shape("oval", "warm", 0.15, 0.2, 0.15, rx, 4.21, rz);
          }
        }
      }
    }
    return true;
  }

  if (style === "science") {
    // PRAGMATIC BAUHAUS SCIENCE: Fair-faced concrete ribs over crisp bright architectural ceiling + linear LED daylight channels
    box("acoustic", width, 0.12, 24, mid, 4.66, 12);
    for (let z = 4.2; z <= 22.5; z += 3.0) {
      box("concrete", width - 0.2, 0.22, 0.22, mid, 4.5, z);
      box("steel", width - 0.4, 0.045, 0.26, mid, 4.38, z);
    }
    // 5 crisp parallel continuous linear architectural daylight channels running north-south
    for (const x of [4.2, 11.1, 18, 24.9, 31.8]) {
      box("aluminium", 0.42, 0.09, 22.8, x, 4.56, 12);
      box("ice", 0.26, 0.03, 22.6, x, 4.5, 12);
    }
    return true;
  }

  if (style === "engineering") {
    // EECS & ENGINEERING: Exposed structural steel Warren trusses silhouetted against bright industrial deck + cable trays
    box("acoustic", width, 0.12, 24, mid, 4.66, 12);
    for (const z of [4.6, 8.8, 13.0, 17.2, 21.4]) {
      // Top & bottom dark steel truss chords (clear of chart sightline)
      box("darkTruss", width - 0.3, 0.09, 0.14, mid, 4.62, z);
      box("darkTruss", width - 0.3, 0.1, 0.14, mid, 4.32, z);
      // Diagonal Warren truss web struts
      const segs = 14, step = (width - 1.0) / segs;
      for (let i = 0; i < segs; i++) {
        const cx = left + 0.5 + (i + 0.5) * step;
        const tilt = i % 2 ? 0.42 : -0.42;
        box("darkTruss", 0.065, 0.36, 0.08, cx, 4.47, z, tilt);
      }
    }
    // 2 Suspended overhead aluminum cable trays with teal/amber telemetry conduits
    for (const s of sides) {
      const tx = 18 + s * 6.8;
      box("brushed", 0.86, 0.06, 20.6, tx, 4.34, 13.4);
      for (const e of sides) box("steel", 0.05, 0.12, 20.6, tx + e * 0.42, 4.38, 13.4);
      box("blue", 0.07, 0.04, 20.4, tx - 0.16, 4.38, 13.4);
      box("amber", 0.05, 0.04, 20.4, tx + 0.18, 4.38, 13.4);
    }
    // Hanging linear industrial high-bay task lights
    for (const x of [5.5, 18, 30.5]) {
      for (const z of [6.4, 13.8, 21.0]) {
        box("darkTruss", 0.34, 0.08, 3.4, x, 4.34, z);
        box("ice", 0.22, 0.025, 3.25, x, 4.29, z);
      }
    }
    return true;
  }

  if (style === "bio-agri") {
    // BIO-AGRICULTURE: Angled conservatory glass skylight roof supported by warm cedar A-frame timber trusses!
    for (const s of sides) {
      box("cedar", 5.2, 0.14, 24, mid + s * (width / 2 - 2.6), 4.62, 12);
      box("skyGlass", 13.4, 0.05, 23.6, mid + s * 6.3, 5.22, 12, -s * 0.12);
      for (const u of [2.6, 6.4])
        box("cedar", 0.13, 0.14, 23.8, mid + s * u, 5.62 - u * 0.12, 12);
    }
    box("cedar", 0.24, 0.26, 24, mid, 5.62, 12);
    for (const z of [4.8, 9.0, 13.2, 17.4, 21.6]) {
      box("cedar", width - 0.6, 0.16, 0.18, mid, 4.56, z);
      box("cedar", 0.16, 0.94, 0.16, mid, 5.1, z);
      for (const s of sides) {
        box("cedar", 13.2, 0.18, 0.18, mid + s * 6.2, 5.12, z, -s * 0.12);
        box("oak", 3.6, 0.11, 0.12, mid + s * 2.1, 4.98, z, s * 0.3);
      }
      if (z === 9.0 || z === 17.4)
        box("sunShaft", 0.04, 3.6, 5.8, mid - 2.2, 2.7, z, 0.24);
    }
    return true;
  }

  if (style === "medicine") {
    // MEDICINE: Spotless white-and-teal acoustic ceiling baffles + circular surgical ring-light arrays!
    box("clinicalWhite", width, 0.12, 24, mid, 4.66, 12);
    for (let z = 4.2; z <= 22.8; z += 1.9) {
      box("clinicalWhite", width - 0.6, 0.18, 0.09, mid, 4.52, z);
      if (Math.round(z) % 4 === 0) box("clinicalTeal", width - 1.2, 0.045, 0.12, mid, 4.41, z);
    }
    for (const x of [9.5, 18, 26.5]) {
      for (const z of [7.5, 17.5]) {
        shape("round", "clinicalTeal", 2.34, 0.07, 2.34, x, 4.44, z);
        shape("round", "ice", 2.12, 0.05, 2.12, x, 4.4, z);
        shape("round", "clinicalWhite", 1.54, 0.06, 1.54, x, 4.38, z);
      }
    }
    return true;
  }

  if (style === "law-social" || spec.id === "central-library") {
    // LAW / SOCIAL / MANAGEMENT & CENTRAL LIBRARY: Deep limestone & mahogany coffered ceiling over luminous recessed coffers
    box("limewash", width, 0.12, 24, mid, 4.66, 12);
    for (const x of [left + 3.2, 10.6, 25.4, right - 3.2]) {
      box("travertine", 0.42, 0.28, 23.8, x, 4.5, 12);
      box("mahogany", 0.22, 0.07, 23.8, x, 4.35, 12);
    }
    for (const z of [4.6, 9.6, 14.8, 20.0, 23.5]) {
      box("travertine", width - 0.4, 0.28, 0.42, mid, 4.5, z);
      box("mahogany", width - 0.6, 0.07, 0.22, mid, 4.35, z);
    }
    if (spec.id === "central-library") {
      // Glowing circular skylight oculus directly visible from below with mahogany ring ribs
      shape("round", "skyGlass", 6.8, 0.05, 6.8, 18, 4.44, 10.7);
      for (let i = 0; i < 16; i++) {
        const a = (i * Math.PI) / 8;
        shape("beam", "mahogany", 1.48, 0.22, 0.24, 18 + Math.sin(a) * 3.55, 4.45, 10.7 + Math.cos(a) * 3.55, a);
        shape("beam", "goldLeaf", 1.42, 0.08, 0.12, 18 + Math.sin(a) * 3.4, 4.34, 10.7 + Math.cos(a) * 3.4, a);
      }
      for (let i = 0; i < 6; i++)
        shape("beam", "mahogany", 6.8, 0.09, 0.09, 18, 4.42, 10.7, (i * Math.PI) / 6);
    } else {
      for (const x of [7.2, 18, 28.8])
        for (const z of [6.4, 16.5]) {
          shape("round", "goldLeaf", 1.12, 0.09, 1.12, x, 4.32, z);
          shape("round", "warm", 0.92, 0.045, 0.92, x, 4.26, z);
        }
    }
    return true;
  }

  return false;
}

/** Framed romantic landscape / classical calligraphy artwork texture for 文學院. */
function romanticArtwork(variant: number) {
  return canvasMap(512, 640, (c) => {
    if (variant === 0) {
      // Warm romantic sunset seascape / cypress hills oil painting
      const g = c.createLinearGradient(0, 0, 0, 640);
      g.addColorStop(0, "#2c3e55");
      g.addColorStop(0.42, "#c67d4b");
      g.addColorStop(0.68, "#f0c678");
      g.addColorStop(1, "#3d2a22");
      c.fillStyle = g;
      c.fillRect(0, 0, 512, 640);
      c.fillStyle = "#fff1c2";
      c.beginPath();
      c.arc(276, 324, 52, 0, Math.PI * 2);
      c.fill();
      c.fillStyle = "#2b201b";
      c.beginPath();
      c.moveTo(0, 460);
      c.quadraticCurveTo(150, 380, 310, 445);
      c.quadraticCurveTo(420, 405, 512, 455);
      c.lineTo(512, 640);
      c.lineTo(0, 640);
      c.fill();
      // Cypress silhouettes
      for (const [cx, h] of [[92, 180], [134, 140], [412, 165]]) {
        c.beginPath();
        c.ellipse(cx, 460 - h / 2, 18, h / 2, 0, 0, Math.PI * 2);
        c.fill();
      }
    } else {
      // Classical Chinese calligraphy scroll on warm aged Xuan paper
      c.fillStyle = "#efe3c6";
      c.fillRect(0, 0, 512, 640);
      c.strokeStyle = "#8a6840";
      c.lineWidth = 6;
      c.strokeRect(24, 24, 464, 592);
      const cols = ["格物致知", "博學審問", "慎思明辨"];
      cols.forEach((col, ci) => {
        [...col].forEach((ch, ri) => {
          label(c, ch, 372 - ci * 116, 130 + ri * 118, 78, "#261d18");
        });
      });
      // Red artist chop seal
      c.fillStyle = "#a82d26";
      c.fillRect(68, 494, 46, 46);
      label(c, "文", 91, 518, 28, "#f5e8cc");
    }
  });
}

/** Crisp chalk derivation texture for 理學院 secondary sliding blackboard. */
function scienceChalkboard(id: string) {
  return canvasMap(1024, 512, (c) => {
    c.fillStyle = "#182e29";
    c.fillRect(0, 0, 1024, 512);
    c.strokeStyle = "#2d4c45";
    c.lineWidth = 2;
    for (let x = 32; x < 1024; x += 64) {
      c.beginPath(); c.moveTo(x, 0); c.lineTo(x, 512); c.stroke();
    }
    for (let y = 32; y < 512; y += 64) {
      c.beginPath(); c.moveTo(0, y); c.lineTo(1024, y); c.stroke();
    }
    c.textAlign = "left";
    c.fillStyle = "#e8f3ee";
    c.font = '600 44px "PingFang TC", monospace';
    const lines = id === "dept-chem"
      ? ["ΔG = ΔH - TΔS", "k = A · exp(-Ea / RT)", "pH = pKa + log([A-]/[HA])", "ψ(r,θ,φ) = R(r) · Y(θ,φ)"]
      : ["∇ · E = ρ / ε₀      ∇ × B = μ₀J + μ₀ε₀ ∂E/∂t", "iℏ ∂ψ/∂t = -(ℏ²/2m)∇²ψ + V(r)ψ", "δS = δ ∫ L(q, q̇, t) dt = 0", "Δx · Δp ≥ ℏ / 2"];
    lines.forEach((line, i) => {
      c.fillStyle = i === 0 ? "#f4e3a4" : "#dff0ea";
      c.fillText(line, 44, 104 + i * 96, 940);
    });
  });
}

/** Botanical herbarium specimen plate texture for 生農學院. */
function botanicalPlate() {
  return canvasMap(768, 512, (c) => {
    c.fillStyle = "#f2ebd9";
    c.fillRect(0, 0, 768, 512);
    c.strokeStyle = "#6c7f63";
    c.lineWidth = 8;
    c.strokeRect(18, 18, 732, 476);
    label(c, "植物標本與生態群落圖譜", 384, 72, 44, "#2d4531");
    // Stylized botanical leaf illustrations
    for (const [cx, cy, hue] of [[186, 280, "#467a52"], [384, 286, "#5c8f58"], [582, 280, "#3b6e56"]] as const) {
      c.strokeStyle = "#5c4430";
      c.lineWidth = 5;
      c.beginPath(); c.moveTo(cx, 430); c.quadraticCurveTo(cx + 8, 290, cx, 150); c.stroke();
      c.fillStyle = hue;
      for (let i = 0; i < 6; i++) {
        const s = i % 2 ? 1 : -1;
        c.beginPath();
        c.ellipse(cx + s * 34, 380 - i * 38, 36, 15, s * -0.45, 0, Math.PI * 2);
        c.fill();
      }
    }
  });
}

/** Clinical medical imaging DICOM lightbox texture for 醫學院. */
function medicalLightbox(idx: number) {
  return canvasMap(512, 640, (c) => {
    c.fillStyle = "#08141c";
    c.fillRect(0, 0, 512, 640);
    c.strokeStyle = "#2dd4bf";
    c.lineWidth = 5;
    c.strokeRect(14, 14, 484, 612);
    const g = c.createRadialGradient(256, 310, 20, 256, 310, 195);
    g.addColorStop(0, "#d4f7fa");
    g.addColorStop(0.55, "#5998a8");
    g.addColorStop(1, "#0b1c26");
    c.fillStyle = g;
    if (idx === 0) {
      // Axial brain MRI slice
      c.beginPath(); c.ellipse(256, 310, 154, 190, 0, 0, Math.PI * 2); c.fill();
      c.strokeStyle = "#0b1c26"; c.lineWidth = 8;
      c.beginPath(); c.moveTo(256, 130); c.lineTo(256, 490); c.stroke();
      c.beginPath(); c.ellipse(216, 290, 26, 62, 0.2, 0, Math.PI * 2); c.stroke();
      c.beginPath(); c.ellipse(296, 290, 26, 62, -0.2, 0, Math.PI * 2); c.stroke();
    } else if (idx === 1) {
      // Thoracic X-ray ribcage
      c.strokeStyle = "#c9f0f5"; c.lineWidth = 10;
      c.beginPath(); c.moveTo(256, 120); c.lineTo(256, 510); c.stroke();
      for (let i = 0; i < 6; i++) {
        c.beginPath(); c.ellipse(256, 180 + i * 52, 140 - Math.abs(i - 2.5) * 14, 22, 0, 0, Math.PI * 2); c.stroke();
      }
    } else {
      // Clinical ECG + vital spectrum
      c.strokeStyle = "#2dd4bf"; c.lineWidth = 6;
      c.beginPath();
      for (let x = 36; x < 476; x += 4) {
        const phase = ((x - 36) % 110) / 110;
        const spike = phase > 0.42 && phase < 0.48 ? -130 : phase > 0.48 && phase < 0.54 ? 55 : Math.sin(phase * Math.PI * 2) * 14;
        c.lineTo(x, 310 + spike);
      }
      c.stroke();
    }
    label(c, ["MRI 軸向切面", "胸腔影像判讀", "臨床心電監測"][idx], 256, 578, 36, "#9be8e4");
  });
}

/**
 * Add unmistakable architectural envelope & focal features per college
 * (Gothic arches + sunbeams + wainscoting + classical bust/globe for Humanities,
 *  Bauhaus concrete + sliding slate chalkboards + Foucault pendulum for Science,
 *  Industrial wall channels + ventilation duct for Engineering,
 *  Cedar conservatory arches + terracotta specimen wall for Bio-Agri,
 *  White-and-teal acoustic banding + glowing DICOM lightboxes for Medicine,
 *  Fluted travertine pilasters + mahogany dado + green-glass banker lamps for Law/Social/Mgmt).
 */
export function buildCollegeEnvelope(
  art: ReturnType<typeof artAssembly>,
  spec: CampusBuildingSpec,
  left: number,
  right: number,
  roomWidth: number,
  sx: number,
  sz: number,
  footprint: (x: number, z: number, w: number, d: number, contact?: boolean) => void,
  southLobby?: SouthLobby,
) {
  if (southLobby === "home-base") return;
  const { box, shape, panel, mount } = art;
  const style = collegeStyleOf(spec);
  const sides = [-1, 1];
  const q = Math.PI / 2;

  if (style === "humanities") {
    if (southLobby === "immersion-street") {
      // Literary touches on the humanities arcade: warm gold-framed calligraphy & brass lantern collars
      box("goldLeaf", 8.8, 0.07, 0.12, 18, 4.36, 2.02);
      mount((c) => c.z < 2.05 * sz);
      return;
    }
    // 1. Tall Gothic/classical arched mahogany tracery over the entire west window wall + golden sunlight shafts
    for (let i = 0; i < 8; i++) {
      const z = 0.94 + (i + 0.5) * 2.83;
      box("mahogany", 0.24, 0.58, 2.7, left + 0.44, 4.24, z);
      for (const s of sides)
        box("mahogany", 0.22, 0.62, 0.85, left + 0.46, 3.82, z + s * 1.05, 0);
      box("mahogany", 0.12, 3.55, 0.075, left + 0.46, 2.02, z);
      box("goldLeaf", 0.16, 0.06, 2.72, left + 0.48, 3.45, z);
    }
    mount((c) => c.x < 0.95 * sx);
    // Golden sunlight shafts slanting across the west gallery onto the mahogany floor (visible inside room)
    for (let i = 1; i < 8; i += 2) {
      const z = 0.94 + (i + 0.5) * 2.83;
      shape("beam", "sunShaft", 0.04, 4.2, 2.1, left + 2.35, 1.95, z, 0, 0, -0.54);
    }
    mount((c) => c.y > 4.06 || c.x < 0.95 * sx);
    // 2. Mahogany panelled wainscoting + dado rail on north wall + gold-framed oil painting & calligraphy
    box("mahogany", right - left - 1.2, 1.26, 0.08, (left + right) / 2, 0.63, 0.68);
    box("goldLeaf", right - left - 1.2, 0.055, 0.12, (left + right) / 2, 1.28, 0.7);
    for (const [idx, x] of [[0, 4.4], [1, 31.6]] as const) {
      box("goldLeaf", 2.52, 3.06, 0.1, x, 2.78, 0.72);
      box("mahogany", 2.34, 2.88, 0.1, x, 2.78, 0.74);
      panel(`humanities-art-${idx}`, () => romanticArtwork(idx), 2.12, 2.66, x, 2.78, 0.805);
      box("warm", 1.8, 0.045, 0.16, x, 4.35, 0.8);
    }
    mount((c) => c.z < 0.85 * sz);
    // East mahogany wainscoting
    box("mahogany", 0.14, 1.28, 23.2, right - 0.32, 0.64, 12.05);
    box("goldLeaf", 0.18, 0.055, 23.2, right - 0.35, 1.3, 12.05);
    mount((c) => c.x > roomWidth - sx);
    // 3. Classical alabaster bust on fluted pedestal (west) + antique brass armillary globe (east)
    const bx = 6.5, bz = 1.65;
    footprint(bx, bz, 0.9, 0.9);
    shape("round", "travertine", 0.68, 0.14, 0.68, bx, 0.07, bz);
    shape("round", "parchment", 0.44, 1.08, 0.44, bx, 0.68, bz);
    shape("round", "travertine", 0.62, 0.1, 0.62, bx, 1.27, bz);
    shape("oval", "cotton", 0.52, 0.28, 0.32, bx, 1.48, bz);
    shape("round", "cotton", 0.14, 0.16, 0.14, bx, 1.66, bz);
    shape("oval", "cotton", 0.26, 0.34, 0.28, bx, 1.86, bz);
    const gx = 29.5, gz = 1.65;
    footprint(gx, gz, 0.95, 0.95);
    shape("round", "mahogany", 0.66, 0.12, 0.66, gx, 0.06, gz);
    shape("round", "mahogany", 0.22, 0.96, 0.22, gx, 0.6, gz);
    shape("round", "goldLeaf", 0.72, 0.07, 0.72, gx, 1.12, gz);
    shape("oval", "parchment", 0.64, 0.64, 0.64, gx, 1.58, gz);
    shape("round", "goldLeaf", 0.78, 0.045, 0.78, gx, 1.58, gz, 0, 0.42);
    shape("round", "goldLeaf", 0.78, 0.045, 0.78, gx, 1.58, gz, 0, 1.15, 0.4);
    mount();
    return;
  }

  if (style === "science") {
    // 1. Bauhaus concrete piers & crisp horizontal steel window louvers
    for (let i = 0; i <= 8; i++) box("concrete", 0.38, 4.55, 0.28, left + 0.42, 2.275, 0.46 + i * 2.91);
    for (const y of [3.72, 3.96, 4.2]) box("steel", 0.34, 0.045, 23.4, left + 0.56, y, 12.1);
    mount((c) => c.x < 0.95 * sx);
    // 2. Full-span multi-track anodized steel sliding chalkboard rails + secondary green-obsidian slate leaf (on non-psy labs)
    if (spec.id !== "dept-psy" && spec.id !== "dept-math") {
      box("steel", 26.8, 0.08, 0.16, 16.4, 4.45, 0.58);
      box("steel", 26.8, 0.08, 0.18, 16.4, 1.66, 0.62);
      box("steel", 10.6, 2.66, 0.12, 8.6, 3.04, 0.52);
      box("chalkSlate", 10.36, 2.46, 0.1, 8.6, 3.04, 0.56);
      panel("science-chalk", () => scienceChalkboard(spec.id), 10.2, 2.34, 8.6, 3.04, 0.625);
      for (let i = 0; i < 6; i++) box(i % 2 ? "cotton" : "amber", 0.14, 0.03, 0.03, 5.2 + i * 0.36, 1.72, 0.66);
      mount((c) => c.z < 0.85 * sz);
      // Precision brass Foucault / torsion pendulum tower in glass frame (northwest clear corner)
      const px = 3.2, pz = 2.4;
      footprint(px, pz, 1.2, 1.2);
      box("concrete", 1.16, 0.24, 1.16, px, 0.12, pz);
      for (const a of sides)
        for (const b of sides) box("steel", 0.06, 3.1, 0.06, px + a * 0.52, 1.67, pz + b * 0.52);
      box("steel", 1.12, 0.08, 1.12, px, 3.24, pz);
      shape("round", "steel", 0.02, 2.45, 0.02, px, 1.98, pz);
      shape("oval", "goldLeaf", 0.38, 0.38, 0.38, px, 0.78, pz);
      shape("round", "accent", 0.86, 0.015, 0.86, px, 0.25, pz);
      mount();
    }
    return;
  }

  if (style === "engineering") {
    // Overhead galvanized ventilation duct along west window header
    shape("round", "brushed", 0.44, 23.2, 0.44, left + 0.88, 4.18, 12.1, 0, q);
    for (let z = 2; z <= 22; z += 4)
      shape("round", "darkTruss", 0.49, 0.08, 0.49, left + 0.88, 4.18, z, 0, q);
    mount((c) => c.x < 1.15 * sx);
    // Acoustic dark-slate fluted panels + aluminum equipment rail on east wall (high band above benches)
    box("darkTruss", 0.12, 0.92, 22.8, right - 0.3, 3.92, 12.1);
    box("steel", 0.16, 0.07, 22.8, right - 0.32, 3.44, 12.1);
    for (let z = 1.6; z <= 22.6; z += 1.4) {
      box("slate", 0.14, 0.74, 0.09, right - 0.34, 3.92, z);
      if (Math.round(z) % 3 === 0) box("ice", 0.04, 0.04, 0.32, right - 0.37, 3.44, z);
    }
    mount((c) => c.x > roomWidth - sx);
    return;
  }

  if (style === "bio-agri") {
    for (let i = 0; i <= 8; i++) box("cedar", 0.34, 4.55, 0.18, left + 0.44, 2.275, 0.46 + i * 2.91);
    for (const y of [0.24, 2.32, 3.68, 4.44]) box("cedar", 0.36, 0.15, 23.4, left + 0.44, y, 12.1);
    mount((c) => c.x < 0.95 * sx);
    box("cedar", 7.8, 2.86, 0.16, 8.6, 2.82, 0.52);
    panel("botanical-plate", botanicalPlate, 7.42, 2.52, 8.6, 2.82, 0.61);
    mount((c) => c.z < 0.85 * sz);
    const tx = 9.8, tz = 1.22;
    footprint(tx, tz, 5.6, 0.88);
    box("terracotta", 5.4, 0.72, 0.78, tx, 0.36, tz);
    box("cedar", 5.56, 0.09, 0.88, tx, 0.76, tz);
    for (let j = -4; j <= 4; j++) {
      const lx = tx + j * 0.58;
      shape("oval", j % 2 ? "leaf" : "leafLight", 0.54, 0.66 + (Math.abs(j) % 3) * 0.12, 0.48, lx, 1.08, tz);
    }
    mount();
    box("cedar", 0.14, 1.06, 23.2, right - 0.3, 0.53, 12.1);
    box("terracotta", 0.18, 0.07, 23.2, right - 0.32, 1.08, 12.1);
    mount((c) => c.x > roomWidth - sx);
    return;
  }

  if (style === "medicine") {
    box("clinicalWhite", 11.4, 4.42, 0.14, 8.6, 2.24, 0.46);
    box("clinicalTeal", right - left - 1.0, 0.16, 0.06, (left + right) / 2, 1.12, 0.57);
    for (const [idx, lx] of [[0, 4.9], [1, 8.6], [2, 12.3]] as const) {
      box("steel", 2.94, 2.66, 0.12, lx, 2.74, 0.56);
      box("clinicalTeal", 2.86, 0.08, 0.14, lx, 4.08, 0.58);
      panel(`dicom-${idx}`, () => medicalLightbox(idx), 2.72, 2.44, lx, 2.74, 0.635);
    }
    mount((c) => c.z < 0.85 * sz);
    box("clinicalWhite", 0.32, 0.52, 23.4, left + 0.44, 4.22, 12.1);
    box("clinicalTeal", 0.36, 0.1, 23.4, left + 0.46, 3.92, 12.1);
    mount((c) => c.x < 0.95 * sx);
    box("clinicalTeal", 0.16, 0.18, 23.2, right - 0.28, 1.12, 12.1);
    box("clinicalTeal", 0.16, 0.12, 23.2, right - 0.28, 3.84, 12.1);
    mount((c) => c.x > roomWidth - sx);
    return;
  }

  if (style === "law-social" || spec.id === "central-library") {
    // Prominent fluted travertine classical pilasters framing the north ceremonial wall
    for (const px of [3.8, 7.6, 10.6, 25.4, 28.4, 32.2]) {
      box("travertine", 0.56, 4.46, 0.24, px, 2.23, 0.64);
      box("goldLeaf", 0.66, 0.1, 0.3, px, 4.24, 0.66);
      box("mahogany", 0.66, 0.26, 0.3, px, 0.13, 0.66);
    }
    box("mahogany", right - left - 1.2, 1.16, 0.08, (left + right) / 2, 0.58, 0.68);
    box("goldLeaf", right - left - 1.2, 0.045, 0.1, (left + right) / 2, 1.18, 0.7);
    mount((c) => c.z < 0.85 * sz);
    box("mahogany", 0.1, 1.18, 23.2, right - 0.3, 0.59, 12.05);
    box("goldLeaf", 0.12, 0.05, 23.2, right - 0.31, 1.2, 12.05);
    for (let i = 0; i <= 7; i++) {
      const z = 1.6 + i * 3.0;
      box("travertine", 0.2, 4.46, 0.54, right - 0.28, 2.23, z);
      box("goldLeaf", 0.24, 0.1, 0.62, right - 0.3, 4.24, z);
      box("mahogany", 0.24, 0.24, 0.64, right - 0.3, 0.12, z);
    }
    mount((c) => c.x > roomWidth - sx);
    const lampSpots = spec.id === "dept-econ"
      ? [[18, 8.95], [15.5, 10.7], [20.5, 10.7]]
      : [[1.8, 7.4], [1.8, 12.6], [1.8, 17.8]];
    for (const [lx, lz] of lampSpots) {
      const ly = spec.id === "dept-econ" ? 0.98 : 0.76;
      shape("round", "goldLeaf", 0.24, 0.04, 0.24, lx, ly + 0.02, lz);
      shape("round", "goldLeaf", 0.036, 0.34, 0.036, lx, ly + 0.19, lz);
      shape("oval", "bankerGreen", 0.42, 0.18, 0.24, lx, ly + 0.38, lz);
      shape("round", "warm", 0.26, 0.05, 0.14, lx, ly + 0.32, lz);
    }
    mount();
  }
}
