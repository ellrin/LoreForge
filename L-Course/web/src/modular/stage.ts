import * as THREE from "three";
import { EffectComposer } from "three/addons/postprocessing/EffectComposer.js";
import { OutputPass } from "three/addons/postprocessing/OutputPass.js";
import { RenderPass } from "three/addons/postprocessing/RenderPass.js";
import { UnrealBloomPass } from "three/addons/postprocessing/UnrealBloomPass.js";
import { Reflector } from "three/addons/objects/Reflector.js";
import { skyOf, activeLook } from "./look";

/** 2 = everything, 1 = no reflections, 0 = the plain picture. */
type Tier = 0 | 1 | 2;
const KEY = "lcourse.quality.v1";
const WEEK = 7 * 86_400_000;
const SLOW_MS = 30;

function startTier(): { tier: Tier; fixed: boolean } {
  try {
    const kept = JSON.parse(localStorage.getItem(KEY) ?? "null") as { tier: Tier; at: number; fixed?: boolean } | null;
    if (kept && (kept.fixed || Date.now() - kept.at < WEEK)) return { tier: kept.tier, fixed: Boolean(kept.fixed) };
  } catch { /* first visit */ }
  return { tier: 2, fixed: false };
}

const MIRROR = {
  name: "WetGround",
  uniforms: {
    color: { value: null }, tDiffuse: { value: null }, textureMatrix: { value: null },
    strength: { value: .5 }, blur: { value: .004 }, eye: { value: new THREE.Vector3() }, reach: { value: 40 }, centre: { value: new THREE.Vector2() },
  },
  vertexShader: `
uniform mat4 textureMatrix; varying vec4 vUv; varying vec3 vW;
void main() { vUv = textureMatrix * vec4(position, 1.); vW = (modelMatrix * vec4(position, 1.)).xyz; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.); }`,
  fragmentShader: `
uniform sampler2D tDiffuse; uniform float strength; uniform float blur; uniform vec3 eye; uniform float reach; uniform vec2 centre;
varying vec4 vUv; varying vec3 vW;
float hash(vec2 p) { return fract(sin(dot(p, vec2(41.3, 289.1))) * 43758.5); }
float noise(vec2 p) { vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y); }
void main() {
  vec2 uv = vUv.xy / vUv.w;
  float pool = smoothstep(.28, .78, noise(vW.xz * .23) * .7 + noise(vW.xz * .9) * .3);
  // ripples fade out with distance, where they would only shimmer
  uv.x += (noise(vW.xz * vec2(1.4, 3.)) - .5) * blur * 1.4 / (1. + distance(eye, vW) * .06);
  float turn = hash(gl_FragCoord.xy) * 6.2832, spread = blur * (1.9 - pool);
  vec3 c = vec3(0.); float total = 0.;
  // a tall, soft spread: wet paving smears lights towards the viewer
  for (int i = 0; i < 14; i++) {
    float r = sqrt((float(i) + .5) / 14.), a = float(i) * 2.39996 + turn;
    float w = 1.2 - r;
    c += w * min(texture2D(tDiffuse, clamp(uv + vec2(cos(a) * .32, sin(a) * 3.4) * r * spread, .002, .998)).rgb, vec3(1.6));
    total += w;
  }
  vec3 v = normalize(eye - vW);
  float graze = pow(1. - max(v.y, 0.), 2.2);
  float inside = smoothstep(0., .04, uv.x) * smoothstep(1., .96, uv.x);
  float a = strength * inside * (.3 + .7 * graze) * (.4 + .6 * pool) * (1. - smoothstep(reach * .6, reach, length(vW.xz - centre)));
  gl_FragColor = vec4(c / total, clamp(a, 0., .9));
}`,
};

export interface StageOptions {
  /** Middle of the walkable floor and how far around it effects are worth drawing. */
  centre: [x: number, z: number];
  reach: number;
  /** The light that casts shadows. */
  sun: THREE.DirectionalLight;
  /** Parts that would put the whole room in the dark (ceilings, walls). */
  open?: THREE.Object3D[];
  floorY?: number;
  /** The floor is painted, not lit: it needs a layer that receives shadows. */
  painted?: boolean;
  indoor?: boolean;
}

/** One renderer setup for every scene: shadows, glow, wet floor, weather, and stepping down when it is slow. */
export class Stage {
  private tier: Tier;
  private readonly fixed: boolean;
  private composer?: EffectComposer;
  private bloom?: UnrealBloomPass;
  private mirror?: Reflector;
  private readonly shade?: THREE.Mesh<THREE.PlaneGeometry, THREE.ShadowMaterial>;
  private readonly ring: THREE.Mesh<THREE.RingGeometry, THREE.MeshBasicMaterial>;
  private ringAt = -1;
  private ringReach = 1;
  private weather?: THREE.LineSegments | THREE.Points;
  private weatherKind = "";
  private dark = true;
  private w = 1;
  private h = 1;
  private frames = 0;
  private slow = 0;
  private drawn = 0;
  private last = 0;

  constructor(private readonly renderer: THREE.WebGLRenderer, private readonly scene: THREE.Scene, private readonly camera: THREE.PerspectiveCamera, private readonly o: StageOptions) {
    ({ tier: this.tier, fixed: this.fixed } = startTier());
    renderer.shadowMap.type = THREE.PCFShadowMap;
    const y = o.floorY ?? 0;
    if (o.painted) {
      this.shade = new THREE.Mesh(new THREE.PlaneGeometry(o.reach * 2.4, o.reach * 2.4), new THREE.ShadowMaterial({ opacity: .4, depthWrite: false }));
      this.shade.rotation.x = -Math.PI / 2;
      this.shade.position.set(o.centre[0], y + .003, o.centre[1]);
      this.shade.receiveShadow = true;
      this.shade.raycast = () => undefined;
      scene.add(this.shade);
    }
    this.ring = new THREE.Mesh(new THREE.RingGeometry(.93, 1, 96), new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false, blending: THREE.AdditiveBlending, toneMapped: false }));
    this.ring.rotation.x = -Math.PI / 2;
    this.ring.visible = false;
    this.ring.raycast = () => undefined;
    scene.add(this.ring);
    const { shadow } = o.sun;
    const cam = shadow.camera;
    cam.left = cam.bottom = -o.reach;
    cam.right = cam.top = o.reach;
    cam.near = 1;
    cam.far = 90;
    shadow.bias = -.0004;
    shadow.normalBias = .03;
    shadow.radius = 4;
    o.sun.target.position.set(o.centre[0], 0, o.centre[1]);
    if (!o.sun.target.parent) scene.add(o.sun.target);
    this.build();
  }

  private build() {
    const { renderer, o } = this;
    this.composer?.dispose();
    this.bloom?.dispose();
    this.composer = this.bloom = undefined;
    if (this.mirror) { this.mirror.removeFromParent(); this.mirror.geometry.dispose(); this.mirror.dispose(); this.mirror = undefined; }
    renderer.shadowMap.enabled = this.tier > 0;
    o.sun.castShadow = this.tier > 0;
    o.sun.shadow.mapSize.setScalar(this.tier === 2 ? 2048 : 1024);
    o.sun.shadow.map?.dispose();
    o.sun.shadow.map = null;
    if (this.shade) this.shade.visible = this.tier > 0;
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, [1, 1.5, 2][this.tier]));
    if (this.tier > 0) {
      const target = new THREE.WebGLRenderTarget(1, 1, { type: THREE.HalfFloatType, samples: 4 });
      this.composer = new EffectComposer(renderer, target);
      this.composer.addPass(new RenderPass(this.scene, this.camera));
      this.composer.addPass(this.bloom = new UnrealBloomPass(new THREE.Vector2(1, 1), .4, .55, .8));
      this.composer.addPass(new OutputPass());
    }
    if (this.tier === 2) {
      this.mirror = new Reflector(new THREE.PlaneGeometry(o.reach * 2, o.reach * 2), { shader: MIRROR, textureWidth: 1024, textureHeight: 640, multisample: 0, clipBias: .003 });
      const mat = this.mirror.material as THREE.ShaderMaterial;
      mat.transparent = true;
      mat.depthWrite = false;
      mat.uniforms.reach.value = o.reach;
      mat.uniforms.centre.value.set(...o.centre);
      this.mirror.rotation.x = -Math.PI / 2;
      this.mirror.position.set(o.centre[0], (o.floorY ?? 0) + .002, o.centre[1]);
      this.mirror.renderOrder = -2;
      this.mirror.raycast = () => undefined;
      this.scene.add(this.mirror);
    }
    this.scene.traverse((x) => {
      if (x instanceof THREE.Mesh) for (const m of [x.material].flat()) m.needsUpdate = true;
    });
    this.theme(this.dark);
    this.setSize(this.w, this.h);
  }

  /** Whatever has been built or dressed by now casts and catches shadows. */
  private shadows() {
    this.scene.traverse((x) => {
      if (!(x instanceof THREE.Mesh)) return;
      const mats = [x.material].flat() as THREE.Material[];
      const solid = mats.every((m) => m instanceof THREE.MeshStandardMaterial && !m.transparent);
      x.receiveShadow = solid || x === this.shade;
      x.castShadow = solid && !(x.geometry instanceof THREE.PlaneGeometry);
    });
    for (const part of this.o.open ?? []) part.traverse((x) => { x.castShadow = false; });
  }

  theme(dark: boolean) {
    this.dark = dark;
    const look = activeLook();
    this.renderer.toneMapping = THREE.NeutralToneMapping;
    this.renderer.toneMappingExposure = dark ? 1.04 : .92;
    if (this.bloom) {
      // Only lamps glow: lit clothes and white shells stay below the threshold.
      this.bloom.strength = dark ? .4 : .1;
      this.bloom.threshold = dark ? (this.o.indoor ? 1.05 : .82) : 1.1;
    }
    this.o.sun.color.setHex(skyOf(dark).light);
    if (this.shade) this.shade.material.opacity = dark ? .5 : .26;
    if (this.mirror) {
      const u = (this.mirror.material as THREE.ShaderMaterial).uniforms;
      const wet = { wet: 1, glass: .85, metal: .6, wood: .34, stone: .24 }[look.floor];
      u.strength.value = wet * (dark ? .85 : .4) * (this.o.indoor ? .7 : 1);
      u.blur.value = { wet: .004, glass: .0015, metal: .006, wood: .008, stone: .01 }[look.floor];
    }
    this.setWeather(this.o.indoor ? "clear" : look.weather);
  }

  private setWeather(kind: string) {
    if (kind === "mist") kind = "clear"; // mist is the haze, see createCampusHorizon
    if (kind === this.weatherKind) return;
    this.weatherKind = kind;
    if (this.weather) { this.weather.removeFromParent(); this.weather.geometry.dispose(); (this.weather.material as THREE.Material).dispose(); this.weather = undefined; }
    if (kind === "clear") return;
    const rain = kind === "rain", n = rain ? 900 : 700, step = rain ? 2 : 1;
    const at = new Float32Array(n * 3 * step);
    for (let i = 0; i < n; i++) {
      const x = (Math.random() - .5) * 56, y = Math.random() * 24, z = (Math.random() - .5) * 56;
      at.set([x, y, z], i * 3 * step);
      if (rain) at.set([x + .03, y - .75, z], i * 6 + 3);
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.BufferAttribute(at, 3));
    this.weather = rain
      ? new THREE.LineSegments(geo, new THREE.LineBasicMaterial({ color: 0xa9cfe6, transparent: true, opacity: .26, depthWrite: false }))
      : new THREE.Points(geo, new THREE.PointsMaterial({ color: 0xf2f8ff, size: .11, transparent: true, opacity: .8, depthWrite: false }));
    this.weather.frustumCulled = false;
    this.weather.raycast = () => undefined;
    this.scene.add(this.weather);
  }

  /** 完成一關：光從這裡沿著地面跑出去。 */
  pulse(x: number, z: number, color: THREE.ColorRepresentation, reach = 16, y = .03) {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    this.ring.position.set(x, y, z);
    this.ring.material.color.set(color);
    this.ringReach = reach;
    this.ringAt = performance.now();
  }

  setSize(w: number, h: number) {
    this.w = w; this.h = h;
    this.renderer.setSize(w, h, false);
    this.composer?.setPixelRatio(this.renderer.getPixelRatio());
    this.composer?.setSize(w, h);
  }

  /** `resting`: the scene draws slowly on purpose (a panel is open), so its pace says nothing. */
  render(resting = false) {
    const now = performance.now();
    if (this.tier > 0 && this.drawn++ % 24 === 0) this.shadows();
    if (this.ringAt >= 0) {
      const t = (now - this.ringAt) / 1700;
      this.ring.visible = t < 1;
      if (t >= 1) this.ringAt = -1;
      this.ring.scale.setScalar(.5 + this.ringReach * (1 - (1 - Math.min(t, 1)) ** 2));
      this.ring.material.opacity = .9 * (1 - t) ** 1.5;
    }
    if (this.weather) {
      const fall = (now / 1000) * (this.weatherKind === "rain" ? 15 : 1.1);
      this.weather.position.set(this.camera.position.x, -(fall % 24), this.camera.position.z);
      // the column wraps: draw it where the camera is, one height below or above
      if (this.weather.position.y < -12) this.weather.position.y += 24;
    }
    if (this.mirror) (this.mirror.material as THREE.ShaderMaterial).uniforms.eye.value.copy(this.camera.position);
    if (this.composer) this.composer.render(); else this.renderer.render(this.scene, this.camera);
    if (resting) this.last = now; else this.watch(now);
  }

  /** Two seconds of slow frames in a row: drop one level and remember it for a week. */
  private watch(now: number) {
    // one long gap is a tab that was away; a computer that slow has many in a row
    const took = Math.min(now - this.last, 500);
    this.last = now;
    if (this.fixed || this.tier === 0) return;
    this.frames += Math.max(1, took / 100);
    if (this.frames < 45) return; // shaders and pictures are still arriving
    this.slow = took > SLOW_MS ? this.slow + took : Math.max(0, this.slow - took * 2);
    if (this.slow < 2000) return;
    this.tier = (this.tier - 1) as Tier;
    this.frames = this.slow = 0;
    try { localStorage.setItem(KEY, JSON.stringify({ tier: this.tier, at: Date.now() })); } catch { /* this visit only */ }
    this.build();
  }

  dispose() {
    this.setWeather("clear");
    this.composer?.dispose();
    this.bloom?.dispose();
    this.mirror?.geometry.dispose();
    this.mirror?.dispose();
    this.mirror?.removeFromParent();
    this.o.sun.shadow.map?.dispose();
  }
}
