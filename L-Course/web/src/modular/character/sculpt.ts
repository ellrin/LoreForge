import * as T from "three";

export type Dye = T.ColorRepresentation;
type Profile = [y: number, width: number, depth: number, z?: number, x?: number];
export const tint = (dye: Dye, light: number) => new T.Color(dye).multiplyScalar(light);

// Build a single indexed surface per moving joint. Rings can be offset independently
// to sweep a lock of hair, bend an elbow or soften a hem.
export class Sculpt {
  private positions: number[] = [];
  private colours: number[] = [];
  private indices: number[] = [];
  private uv: number[] = [];
  constructor(readonly simple = false) {}

  // Subdivide the profile without overshooting narrow tips or twisting the UVs.
  smooth(dye: Dye, points: Profile[], sides = 18) {
    if (this.simple) return this.loft(dye, points, sides);
    let curve = points;
    for (let j = 0; j < (sides >= 16 ? 2 : 1); j++) {
      const next = [curve[0]];
      for (let i = 1; i < curve.length; i++) {
        const a = curve[i - 1],
          b = curve[i];
        for (const t of [0.25, 0.75]) {
          next.push(
            Array.from({ length: 5 }, (_, k) => (a[k] ?? 0) * (1 - t) + (b[k] ?? 0) * t) as Profile,
          );
        }
      }
      next.push(curve.at(-1)!);
      curve = next;
    }
    this.loft(dye, curve, sides);
  }

  loft(dye: Dye, profile: Profile[], sides = 16, folds = 0, exponent = 1) {
    const n = this.simple ? Math.min(sides, 7) : sides;
    const colour = new T.Color(dye);
    const rounded = (t: number) => Math.sign(t) * Math.abs(t) ** exponent;
    const startRing = this.positions.length / 3;
    profile.forEach(([y, w, d, z = 0, x = 0], j) => {
      const base = this.positions.length / 3;
      for (let i = 0; i < n; i++) {
        const a = (i / n - 0.5) * Math.PI * 2;
        const f = 1 + Math.cos(a * folds) * (folds ? 0.065 : 0);
        this.positions.push(
          x + w * f * rounded(Math.sin(a)),
          y,
          z + d * f * rounded(Math.cos(a)),
        );
        this.colours.push(colour.r, colour.g, colour.b);
        this.uv.push(i / n, (y - profile[0][0]) / (profile.at(-1)![0] - profile[0][0]));
        if (j) {
          const k = base + i,
            l = base + ((i + 1) % n);
          this.indices.push(k - n, l - n, k, k, l - n, l);
        }
      }
    });
    // Append caps after all the rings so side indices never hit cap vertices.
    for (const j of [0, profile.length - 1]) {
      const [y, w, d] = profile[j];
      if (w * d <= 0) continue;
      const start = this.positions.length / 3;
      for (let i = 0; i < n; i++) {
        const a = 3 * (startRing + j * n + i);
        this.positions.push(this.positions[a], y, this.positions[a + 2]);
        this.colours.push(colour.r, colour.g, colour.b);
        this.uv.push(0.5, j ? 1 : 0);
        if (i > 1) this.indices.push(start, start + i - (j ? 1 : 0), start + i - (j ? 0 : 1));
      }
    }
  }

  // A folded strip with independent left and right edges, sewn bottom to top.
  private twoSided = false;
  panel(dye: Dye, rows: [number, number, number, number, number][], side: number) {
    this.twoSided = true;
    const colour = new T.Color(dye);
    for (const [i, [y, x1, z1, x2, z2]] of rows.entries()) {
      const n = this.positions.length / 3;
      for (const [x, z] of [
        [x1, z1],
        [x2, z2],
      ]) {
        this.positions.push(x * side, y, z);
        this.colours.push(colour.r, colour.g, colour.b);
        this.uv.push(0, 0);
      }
      if (i)
        this.indices.push(
          ...(side > 0 ? [n - 2, n - 1, n, n, n - 1, n + 1] : [n - 1, n - 2, n, n - 1, n, n + 1]),
        );
    }
  }

  // A lock is a tapered elliptical sweep around a spline. Paint the streaks in
  // strand coordinates so they follow the parting when the silhouette bends.
  strand(dye: Dye, width: number, points: [number, number, number][], shine = 1) {
    const path = new T.CatmullRomCurve3(points.map((p) => new T.Vector3(...p)));
    const tone = new T.Color(dye),
      sheen = tone.clone().lerp(new T.Color("#ccd1ff"), 0.32);
    const centre = new T.Vector3(),
      tangent = new T.Vector3(),
      radial = new T.Vector3();
    const across = new T.Vector3(),
      normal = new T.Vector3(),
      colour = new T.Color();
    const sides = 14,
      steps = 20;
    for (let j = 0; j <= steps; j++) {
      const t = j / steps,
        base = this.positions.length / 3;
      path.getPoint(t, centre);
      path.getTangent(t, tangent);
      radial.copy(centre);
      radial.y -= 1.639;
      across.crossVectors(tangent, radial).normalize();
      normal.crossVectors(across, tangent).normalize();
      const radius = width * (0.012 + Math.sin(t * Math.PI) ** 0.68 * (1.37 - 0.93 * t));
      for (let i = 0; i < sides; i++) {
        const a = (i / sides) * Math.PI * 2,
          s = Math.sin(a),
          c = Math.cos(a);
        const w = radius * s,
          d = radius * c * 0.53;
        this.positions.push(
          centre.x + across.x * w + normal.x * d,
          centre.y + across.y * w + normal.y * d,
          centre.z + across.z * w + normal.z * d,
        );
        const ridge = Math.max(0, c);
        const glint = Math.exp(-(((t - 0.54 + 0.034 * s + 0.014 * Math.cos(i * 8)) / 0.058) ** 2));
        colour
          .copy(tone)
          .multiplyScalar(0.42 + 0.67 * ridge + 0.11 * Math.sin(i * 19))
          .lerp(sheen, shine * ridge * (glint * 0.55 + (i === 13 ? 0.19 : 0.012)));
        this.colours.push(colour.r, colour.g, colour.b);
        this.uv.push(0, 0);
        const k = base + i,
          l = base + ((i + 1) % sides);
        if (j) this.indices.push(k - sides, l - sides, k, k, l - sides, l);
      }
    }
  }

  oval(dye: Dye, x: number, y: number, z: number, w: number, h: number, d: number, tilt = 0, n = 12) {
    const rings: Profile[] = [];
    const steps = this.simple ? 4 : Math.ceil(n / 2);
    for (let i = 0; i <= steps; i++) {
      const a = (i / steps - 0.5) * Math.PI,
        t = Math.sin(a),
        r = Math.cos(a);
      rings.push([y + h * t, w * r, d * r, z, x + tilt * t]);
    }
    this.loft(dye, rings, n);
  }

  line(dye: Dye, r: number, ...points: [number, number, number][]) {
    const n = this.simple ? 4 : 7,
      delta = new T.Vector3(),
      u = new T.Vector3(),
      v = new T.Vector3();
    const axis = new T.Vector3();
    for (let i = 0; i < points.length; i++) {
      const a = points[Math.max(i - 1, 0)],
        b = points[Math.min(i + 1, points.length - 1)];
      delta.set(b[0] - a[0], b[1] - a[1], b[2] - a[2]).normalize();
      if (!i) axis.set(0, Math.abs(delta.z) > 0.95 ? 1 : 0, Math.abs(delta.z) > 0.95 ? 0 : 1);
      u.crossVectors(axis, delta).normalize();
      v.crossVectors(delta, u).normalize();
      axis.copy(v);
      const base = this.positions.length / 3,
        colour = new T.Color(dye);
      const [x, y, z] = points[i];
      for (let j = 0; j < n; j++) {
        const t = (j / n) * 2 * Math.PI,
          s = r * Math.sin(t),
          c = r * Math.cos(t);
        this.positions.push(
          x + u.x * c + v.x * s,
          y + u.y * c + v.y * s,
          z + u.z * c + v.z * s,
        );
        this.colours.push(colour.r, colour.g, colour.b);
        this.uv.push(0, 0);
        const k = base + j,
          l = base + ((j + 1) % n);
        if (i) this.indices.push(k - n, l - n, k, k, l - n, l);
      }
    }
  }

  attach(parent: T.Object3D, map?: T.Texture, luminous = false) {
    if (!this.indices.length) return;
    const geo = new T.BufferGeometry();
    geo.setIndex(this.indices);
    geo.setAttribute("position", new T.Float32BufferAttribute(this.positions, 3));
    geo.setAttribute("color", new T.Float32BufferAttribute(this.colours, 3));
    if (map) geo.setAttribute("uv", new T.Float32BufferAttribute(this.uv, 2));
    geo.computeVertexNormals();
    const material = luminous
      ? new T.MeshBasicMaterial({ vertexColors: true })
      : new T.MeshStandardMaterial({
          vertexColors: true,
          map: map ?? null,
          roughness: 0.76,
          metalness: 0,
          emissive: map ? 0xffffff : 0x000000,
          emissiveMap: map ?? null,
          emissiveIntensity: 0.19,
        });
    if (this.twoSided) material.side = T.DoubleSide;
    parent.add(new T.Mesh(geo, material));
    return material;
  }
}
