import * as T from "three";
import type { Appearance } from "./types";

// Geometry layout is written by LangGame's pack-face pipeline. The CC0 source has
// separate eyelids, lashes, sclerae, irises, a mouth cavity and expression poses.
const stride = 26;
let model: DataView | undefined;
let image: HTMLImageElement;
let loading: Promise<void> | undefined;

export function isFaceLoaded(): boolean {
  return !!model;
}

// A failed request must not hold the street or studio on a blank screen.
async function readPortrait() {
  const controller = new AbortController();
  const img = new Image();
  const timeout = window.setTimeout(() => {
    controller.abort();
    img.src = "";
  }, 8000);
  try {
    const base = import.meta.env.BASE_URL ?? "./";
    img.src = `${base}characters/portrait.webp`;
    const [bytes] = await Promise.all([
      fetch(`${base}characters/portrait.bin`, { signal: controller.signal }).then((r) => {
        if (!r.ok) throw new Error("Missing portrait mesh");
        return r.arrayBuffer();
      }),
      img.decode(),
    ]);
    const source = new DataView(bytes);
    const count = source.getUint32(0, true);
    const indexBytes = bytes.byteLength - 4 - count * stride;
    if (!count || indexBytes <= 0 || indexBytes % 6 || img.naturalWidth !== 1024 || img.naturalHeight !== 1024)
      throw new Error("Invalid face data");
    model = source;
    image = img;
  } finally {
    window.clearTimeout(timeout);
  }
}

export function loadFace() {
  return (loading ??= readPortrait().catch((err) => {
    loading = undefined;
    console.warn("Using simple traveller head", err);
  }));
}

export const plans = {
  Cyberpunk: { width: 1, height: 1.07, eye: 1, jaw: 0, bridge: 1 },
  "Neon Chibi": { width: 1.035, height: 0.96, eye: 1.13, jaw: 0.055, bridge: 0.8 },
};

const bell = (x: number, r: number) => Math.exp(-((x / r) ** 2));

export function headGeometry(a: Appearance, source = model!) {
  const plan = plans[a.style ?? "Neon Chibi"];
  const n = source.getUint32(0, true);
  const geometry = new T.BufferGeometry();
  const position = new Float32Array(n * 3),
    normal = new Float32Array(n * 3),
    uv = new Float32Array(n * 2),
    color = new Float32Array(n * 3);
  const skin = new T.Color(a.skin).multiply(new T.Color(1.11, 1.58, 1.86));
  const hair = new T.Color(a.hairColour).multiplyScalar(0.37).lerp(new T.Color("#43243a"), 0.63);
  const liner = new T.Color("#381d39");
  const white = new T.Color(0xffffff);
  const jaw =
    plan.jaw +
    ((a.jawWidth ?? 100) - 100) * 0.006 +
    (a.face === "Round" ? 0.11 : a.face === "Angular" ? 0.075 : a.face === "Heart" ? -0.032 : 0);
  const age = a.age === "Senior" ? 1 : a.age === "Middle-aged" ? 0.68 : a.age === "Adult" ? 0.25 : 0;
  const pose = a.expression === "Wink" ? 3 : a.expression === "Joy" ? 1 : a.expression === "Wonder" ? 2 : 0;
  const sex = a.gender === "Man" ? 1 : a.gender === "Nonbinary" ? 0.42 : 0;
  const mature = plan.bridge * (0.65 * sex + 0.35 * age);
  const eyeSize = (a.eyeSize ?? 100) / 100 - 1;
  const length = (a.faceLength ?? 100) / 100 - 1;
  const weight = pose === 0 ? 0.72 - 0.42 * mature : pose === 2 ? 0.68 : 1;
  for (let i = 0; i < n; i++) {
    const o = 4 + i * stride,
      group = source.getUint8(o);
    // A full smile closes both eyelids. Limit only the open mouth on the
    // shorter chibi jaw so the lower lip stays clear of the chin.
    const amount =
      pose === 1
        ? 1 -
          (0.12 + (1 - plan.bridge) * 0.42) *
            (1 - T.MathUtils.smoothstep(source.getInt16(o + 3, true), 4000, 6800))
        : weight;
    const axis = (k: number) =>
      source.getInt16(o + 1 + k * 2, true) * 0.00001 +
      (source.getInt8(o + 14 + pose * 3 + k) / 3800) * amount;
    const x = -axis(0),
      y = axis(1),
      z = -axis(2);
    const absX = Math.abs(x);
    // Use overlapping regions so the lids, eyeballs and lashes move together.
    const eyeMask =
      bell(absX - 0.04, 0.036) * bell(y - 0.091, 0.039) * T.MathUtils.smoothstep(z, 0.008, 0.056);
    const browMask =
      bell(y - 0.128, 0.023) * bell(absX - 0.044, 0.048) * T.MathUtils.smoothstep(z, 0.018, 0.07);

    const eyeScale = (plan.eye - 1 - 0.1 * sex - 0.1 * mature) * eyeMask;
    const lower = bell(y - 0.032, 0.033);
    const bridge =
      bell(x, 0.017) * bell(y - 0.063, 0.032) * T.MathUtils.smoothstep(z, 0.065, 0.1);
    const localWidth =
      1 +
      lower * (jaw + 0.095 * sex) +
      eyeScale * 0.28 +
      0.09 * mature * bell(y - 0.014, 0.023);
    const cheek = bell(y - 0.057, 0.034) * bell(absX - 0.049, 0.03);
    const chin = bell(y, 0.017) * bell(absX, 0.023);
    const chinFront =
      bell(y - 0.011, 0.009) * bell(absX, 0.03) * T.MathUtils.smoothstep(z, 0.045, 0.078);
    const noseTip =
      bell(y - 0.058, 0.008) * bell(x, 0.009) * T.MathUtils.smoothstep(z, 0.09, 0.106);
    const lips = bell(x, 0.018) * T.MathUtils.smoothstep(z, 0.07, 0.09);
    const lipProfile =
      lips *
      (pose === 1
        ? 0
        : 0.0019 * bell(y - 0.029, 0.008) - 0.0019 * bell(y - 0.038, 0.006));
    const softness = 1 - plan.bridge;
    // Keep a compact mouth on shorter faces. Deform the cavity, lips and
    // skin together so an open smile remains connected in profile.
    const mouth =
      bell(y - 0.03, 0.024) * bell(x, 0.039) * T.MathUtils.smoothstep(z, 0.035, 0.074);
    const smile =
      bell(y - 0.033, 0.01) * bell(absX - 0.023, 0.014) * T.MathUtils.smoothstep(z, 0.06, 0.085);
    const lift =
      pose === 0 || pose === 3
        ? (0.0034 + 0.006 * softness + (pose === 3 ? 0.0015 : 0)) * smile * (1 - mature)
        : 0;
    // The eye line is the shared pivot for hair, headsets and spectacles.
    const aperture =
      eyeSize *
      eyeMask *
      T.MathUtils.smoothstep(y, 0.044, 0.068) *
      (1 - T.MathUtils.smoothstep(y, 0.118, 0.143));
    const eyeOffset =
      aperture * (x - Math.sign(x) * 0.04) * T.MathUtils.smoothstep(absX, 0.006, 0.019);
    const jawDrop =
      length *
      0.09 *
      (1 - T.MathUtils.smoothstep(y, 0, 0.077)) *
      T.MathUtils.smoothstep(z, 0.005, 0.07);
    position[i * 3] =
      1.51 *
      (x * (1 - 0.82 * softness * mouth) + eyeOffset) *
      plan.width *
      localWidth *
      (group === 8 ? 0.89 : 1);
    position[i * 3 + 1] =
      1.6 +
      1.53 *
        ((y - 0.091) * (y > 0.091 ? 0.96 : plan.height + 0.144 * mature) +
          (eyeScale * 1.5 + aperture) * (y - 0.091) -
          jawDrop -
          0.006 * mature * browMask +
          (group === 4 ? mature * (0.51 * (y - 0.13) + 0.22 * (absX - 0.043)) : 0) +
          (0.01 - 0.002 * softness) * chin +
          0.004 * bell(y - 0.032, 0.016) * bell(x, 0.04) +
          0.003 * softness * mouth +
          lift);
    position[i * 3 + 2] =
      1.49 *
      (z +
        0.009 +
        0.005 * cheek +
        bridge *
          (0.019 * ((a.noseBridge ?? 100) / 100) * plan.bridge - 0.0165 + 0.005 * mature) +
        0.002 * chin +
        0.004 * chinFront +
        lipProfile -
        0.0036 * noseTip -
        0.004 * bell(x, 0.012) * bell(y - 0.046, 0.008) +
        sex * 0.004 * browMask);
    const tint = group >= 7 ? skin : group === 4 ? hair : group === 2 || group === 3 ? liner : white;
    tint.toArray(color, i * 3);
    // Blend out the small hard crease in the base mesh at the nose tip.
    const soften = 0.36 * noseTip;
    normal[i * 3] = (-source.getInt8(o + 7) / 127) * (1 - soften);
    normal[i * 3 + 1] = (source.getInt8(o + 8) / 127) * (1 - soften);
    normal[i * 3 + 2] = (-source.getInt8(o + 9) / 127) * (1 - soften) + soften;
    uv[i * 2] = source.getUint16(o + 10, true) / 61440;
    uv[i * 2 + 1] = 1 - source.getUint16(o + 12, true) / 61440;
  }
  geometry.setIndex(
    new T.BufferAttribute(
      new Uint16Array(
        source.buffer,
        source.byteOffset + 4 + n * stride,
        (source.byteLength - 4 - n * stride) / 2,
      ),
      1,
    ),
  );
  geometry.setAttribute("position", new T.BufferAttribute(position, 3));
  geometry.setAttribute("normal", new T.BufferAttribute(normal, 3));
  geometry.setAttribute("uv", new T.BufferAttribute(uv, 2));
  geometry.setAttribute("color", new T.BufferAttribute(color, 3));
  return geometry;
}

export function portrait(a: Appearance, parent: T.Group) {
  if (!model) return;
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1024;
  const ctx = canvas.getContext("2d")!;
  ctx.drawImage(image, 0, 0);
  decorate(ctx, a);
  const texture = new T.CanvasTexture(canvas);
  texture.colorSpace = T.SRGBColorSpace;
  texture.anisotropy = 4;
  const material = new T.MeshStandardMaterial({
    map: texture,
    vertexColors: true,
    alphaTest: 0.28,
    alphaToCoverage: true,
    side: T.DoubleSide,
    roughness: 1,
  });
  const mesh = new T.Mesh(headGeometry(a), material);
  mesh.name = "Portrait";
  parent.add(mesh);
  return mesh;
}

// Paint the eye colours in the separate iris tile and place cosmetics on
// the face UVs. None of these layers are repainted during a walk.
function decorate(ctx: CanvasRenderingContext2D, a: Appearance) {
  const adult = a.style === "Cyberpunk";
  const neon = !adult;
  const male = a.gender === "Man";
  const dot = (x: number, y: number, rx: number, ry: number, c: CanvasGradient | string) => {
    ctx.fillStyle = c;
    ctx.beginPath();
    ctx.ellipse(x, y, rx, ry, 0, 0, 2 * Math.PI);
    ctx.fill();
  };
  const wash = (x: number, y: number, w: number, h: number, c: string) => {
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(w, h);
    const g = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
    g.addColorStop(0, c);
    g.addColorStop(1, c.slice(0, 7) + "00");
    dot(0, 0, 1, 1, g);
    ctx.restore();
  };
  ctx.drawImage(image, 0, 900, 508, 122, 0, 900, 508, 122);
  ctx.clearRect(768, 384, 256, 186);
  ctx.clearRect(768, 574, 256, 186);
  for (const side of [-1, 1]) {
    ctx.save();
    ctx.translate(896 + 64 * side, 476);
    const iris = ctx.createLinearGradient(0, -48, 0, 51);
    iris.addColorStop(0, "#21192e");
    iris.addColorStop(0.37, "#362541");
    iris.addColorStop(0.78, a.eyes);
    iris.addColorStop(1, "#fff9db");
    dot(0, 0, 36, 55, "#271932");
    dot(0, 0, 32, 50, iris);
    dot(0, -6, 16, 29, "#21172f");
    if (neon) {
      ctx.strokeStyle = a.accent;
      ctx.lineWidth = 3;
      ctx.beginPath();
      ctx.ellipse(0, 0, 24, 36, 0, 0.4, 5.2);
      ctx.stroke();
      ctx.fillStyle = a.accent;
      ctx.fillRect(-2, -29, 4, 41);
    }
    dot(-14, -19, 8, 11, "#fffdfa");
    dot(-22, -3, 3, 4, "#fff8df");
    dot(15, 17, 4, 6, "#fff6d9");
    dot(4, 38, 9, 3, "#ffefdbaf");
    ctx.restore();
    const x = 382 + side * 136;
    wash(x, 489, 94, 51, male ? "#fd79781a" : adult ? "#fb707563" : "#ff6a878a");
    if (a.detail === "Freckles")
      for (let j = 0; j < 13; j++)
        dot(382 + side * (48 + ((37 * j) % 124)), 490 + 10 * Math.sin(j * 2), 2, 2, "#96433598");
    if (a.age === "Senior" || a.age === "Middle-aged") {
      ctx.strokeStyle = "#78302967";
      ctx.lineWidth = 3;
      ctx.beginPath();
      ctx.moveTo(x - 24 * side, 464);
      ctx.quadraticCurveTo(x, 477, x + 32 * side, 454);
      ctx.stroke();
      if (a.age === "Senior") {
        ctx.beginPath();
        ctx.moveTo(382 + side * 46, 535);
        ctx.lineTo(382 + side * 66, 574);
        ctx.stroke();
      }
    }
  }
  if (adult) {
    wash(379, 562, 55, 19, male ? "#9f57474e" : "#d0396174");
    wash(382, 573, 11, 3, "#fff2df94");
    wash(379, 505, 8, 11, "#fff9d58c");
  }
  if (a.detail === "Circuit" || neon) {
    const path = new Path2D("M499 490 H538 L561 467 H609 M535 502 H550 L574 478 H603");
    ctx.strokeStyle = "#2a1838";
    ctx.lineWidth = 7;
    ctx.stroke(path);
    ctx.strokeStyle = a.accent;
    ctx.lineWidth = 4;
    ctx.stroke(path);
    dot(499, 490, 6, 6, a.accent);
  }
  if (a.detail === "Beard") {
    ctx.fillStyle = a.hairColour + "c7";
    ctx.fill(
      new Path2D(
        "M164 525 Q236 607 322 609 L352 596 H410 L450 609 Q548 605 600 525 L624 705 H142Z M315 560 Q382 506 449 560 Q382 542 315 560",
      ),
    );
  }
}
