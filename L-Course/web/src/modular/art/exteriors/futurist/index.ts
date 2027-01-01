import * as T from "three";
import type { ArtThemeContext, CampusBuildingSpec } from "../../../../../../contracts/types";
import { DESIGNS, FALLBACK, plinth, type Site } from "./buildings";
import { Kit, type Mat } from "./kit";
import { NEON, glow, panes, surf, themePalette, type PaneTone } from "./palette";

const WARM = new Set(["home-base", "central-library", "dept-lang", "dept-phil", "dept-psy", "dept-agri", "dept-law", "digital-lecture-hall"]);
const VIOLET = new Set(["dept-math", "dept-mgmt", "dept-econ", "dept-med", "dept-chem", "dept-ls"]);
const toneOf = (id: string): PaneTone => (WARM.has(id) ? "warm" : VIOLET.has(id) ? "violet" : "cool");

const hex = (n: number) => `#${n.toString(16).padStart(6, "0")}`;

function signTexture(title: string, dark: boolean, accent: string) {
  const W = 1024,
    H = 200;
  const c = document.createElement("canvas");
  c.width = W;
  c.height = H;
  const g = c.getContext("2d")!;
  const r = 24,
    m = 10;
  // Architectural frosted glass plaque with subtle vertical gradient & hairline accent rails.
  g.beginPath();
  g.roundRect(m, m, W - 2 * m, H - 2 * m, r);
  const bg = g.createLinearGradient(0, m, 0, H - m);
  if (dark) {
    bg.addColorStop(0, "rgba(22, 32, 58, 0.94)");
    bg.addColorStop(1, "rgba(12, 18, 36, 0.96)");
  } else {
    bg.addColorStop(0, "rgba(255, 255, 255, 0.97)");
    bg.addColorStop(1, "rgba(232, 243, 247, 0.97)");
  }
  g.fillStyle = bg;
  g.fill();
  const rail = dark ? accent : "#0f766e";
  g.lineWidth = 3;
  g.strokeStyle = dark ? `${accent}aa` : "rgba(15, 118, 110, 0.48)";
  g.stroke();

  // Top luminous architectural hairline + delicate flank diamonds.
  const barW = W * 0.56;
  const barGrad = g.createLinearGradient((W - barW) / 2, 0, (W + barW) / 2, 0);
  barGrad.addColorStop(0, "transparent");
  barGrad.addColorStop(0.5, rail);
  barGrad.addColorStop(1, "transparent");
  g.fillStyle = barGrad;
  g.fillRect((W - barW) / 2, m + 12, barW, 3);
  g.fillRect((W - barW) / 2, H - m - 15, barW, 3);

  const diamond = (cx: number) => {
    g.save();
    g.translate(cx, H / 2);
    g.rotate(Math.PI / 4);
    g.fillStyle = rail;
    g.fillRect(-7, -7, 14, 14);
    g.restore();
  };
  diamond(72);
  diamond(W - 72);

  let size = 98;
  const font = (px: number) =>
    `600 ${px}px "PingFang TC","Hiragino Sans CNS","Noto Sans TC","Microsoft JhengHei",sans-serif`;
  g.font = font(size);
  const glyphs = [...title].length;
  const spacing = /[\u4e00-\u9fff]/.test(title) ? Math.max(8, 34 - glyphs * 4) : 2;
  const measure = () => g.measureText(title).width + spacing * (glyphs - 1);
  while (measure() > 740 && size > 54) g.font = font((size -= 4));
  g.fillStyle = dark ? "#f5f8ff" : "#0b2c3b";
  if (dark) {
    g.shadowColor = accent;
    g.shadowBlur = 14;
  }
  g.textBaseline = "middle";
  g.textAlign = "left";
  let x = (W - measure()) / 2;
  for (const ch of title) {
    g.fillText(ch, x, H / 2 + 2);
    x += g.measureText(ch).width + spacing;
  }
  const t = new T.CanvasTexture(c);
  t.colorSpace = T.SRGBColorSpace;
  t.anisotropy = 8;
  return t;
}

/** Futurist sculptural exterior for one campus hall (front door faces local +Z at z = depth/2). */
export function futuristExterior(spec: CampusBuildingSpec, ctx: ArtThemeContext) {
  themePalette(ctx.dark);
  const group = new T.Group();
  group.name = spec.id;
  const [w, d] = spec.footprint;
  const k = new Kit();
  const site: Site = { k, w, d, hx: w / 2, fz: d / 2, spec };
  plinth(site);
  (DESIGNS[spec.id] ?? FALLBACK)(site);

  const fam = (((spec.gridCol + 2 * spec.gridRow) % 3) + 3) % 3;
  const tone = toneOf(spec.id);
  const resolve = (m: Mat): T.Material =>
    m === "glowA" ? glow[fam][0] : m === "glowB" ? glow[(fam + 1) % 3][1] : m === "pane" ? panes[tone] : surf[m];
  let calls = k.build(group, resolve);

  // Sign: shortTitle on the entry lintel, crisp by day and by night.
  const accent = hex(NEON[fam][0]);
  const maps = { day: signTexture(spec.shortTitle, false, accent), night: signTexture(spec.shortTitle, true, accent) };
  const signMat = new T.MeshBasicMaterial({ map: ctx.dark ? maps.night : maps.day, toneMapped: false, alphaTest: 0.5 });
  const sign = new T.Mesh(new T.PlaneGeometry(2.9, 0.566), signMat);
  sign.name = "ext-sign";
  sign.position.set(0, 3.24, d / 2 + 0.03);
  group.add(sign);
  calls++;

  function applyTheme(theme: ArtThemeContext) {
    themePalette(theme.dark);
    signMat.map = theme.dark ? maps.night : maps.day;
    signMat.color.setScalar(theme.dark ? 0.8 : 0.96);
    signMat.needsUpdate = true;
  }
  applyTheme(ctx);

  function dispose() {
    group.traverse((o) => {
      if (o instanceof T.Mesh) o.geometry.dispose();
    });
    maps.day.dispose();
    maps.night.dispose();
    signMat.dispose();
    group.clear();
  }
  return { group, batchCount: calls, applyTheme, dispose };
}
