import * as THREE from "three";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import { loadCast, type Cast, type Look } from "../arrival/cast";
import { loadSavedAppearance, type CharacterAppearance } from "./character";
import { Assembly, createCampusHorizon, release } from "./CampusAtmosphere";
import { outfits, Walker } from "./DataCenterScene";
import { activeLook } from "./look";
import { skin } from "./skins";
import { Stage } from "./stage";

export type StudySpot = "desk" | "notes" | "shelf" | "wardrobe" | "echo";
/** Where each label hangs, in metres. */
const SPOTS: Record<StudySpot, [number, number, number]> = {
  shelf: [-3.35, 3.02, .5], desk: [-.35, 1.98, 1], notes: [2.05, 2.62, .1], wardrobe: [3.85, 2.86, .8], echo: [2.98, .3, 3.2],
};
const SHELVES = 5, PER_SHELF = 14, NOTES = 9;
const W = 9.6, D = 6.4, H = 3.7;
const mat = (color: number, metalness = .08, roughness = .7) => new THREE.MeshStandardMaterial({ color, metalness, roughness });

/** The learner's room: one notebook for every lesson, one slip for every concept due. */
export class StudyScene {
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(42, 1, .08, 260);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly horizon = createCampusHorizon({ originOffset: [0, 30] });
  private readonly sun = new THREE.DirectionalLight(0xffffff);
  private readonly fill = new THREE.HemisphereLight(0xe3efff, 0x6d5b4c);
  private readonly lamp = new THREE.PointLight(0xffc987, 0, 6, 1.7);
  private readonly strip = new THREE.PointLight(0xffb870, 0, 7, 1.6);
  private readonly warm = new THREE.PointLight(0xffb870, 0, 8, 1.5);
  private readonly shade = new THREE.MeshBasicMaterial({ toneMapped: false });
  private readonly screen = new THREE.MeshBasicMaterial({ toneMapped: false });
  private readonly wall = skin(mat(0x4a5866, .35, .55), "panel", .55);
  private readonly hull = skin(mat(0x26323f, .6, .42), "metal", .5);
  private readonly ground = skin(mat(0x26333f, .45, .4), "tiles", .7);
  /** Light lines in the course's own colour, and the warm ones every home on the street has. */
  private readonly neon = new THREE.MeshBasicMaterial({ toneMapped: false });
  private readonly amber = new THREE.MeshBasicMaterial({ toneMapped: false });
  private readonly slip = new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false });
  private readonly holo = new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false });
  private readonly stage: Stage;
  private readonly things = new Map<StudySpot, THREE.Group>();
  private readonly labels = new Map<StudySpot, HTMLElement>();
  private readonly player = new Walker(new THREE.Vector2(2.2, 2.7));
  private readonly echo = new Walker(new THREE.Vector2(2.98, 2.45));
  private readonly learned = new THREE.Group();
  private readonly events = new AbortController();
  private readonly resize: ResizeObserver;
  private readonly look = new THREE.Vector2();
  private readonly drift = new THREE.Vector2();
  private cast?: Cast;
  private outfit = "academy-cadet";
  private customAppearance: CharacterAppearance | null = loadSavedAppearance();
  private walkSpeedMultiplier = 2.8;
  private raf = 0;
  private disposed = false;
  paused = false;
  /** Echo is being told something: the room closes in on it. */
  listening = false;
  private near = 0;
  private last = 0;

  constructor(private readonly host: HTMLElement, onPick: (spot: StudySpot) => void) {
    const { renderer, scene } = this;
    renderer.domElement.style.cssText = "display:block;width:100%;height:100%";
    host.prepend(renderer.domElement);
    const generator = new THREE.PMREMGenerator(renderer), room = new RoomEnvironment();
    this.environment = generator.fromScene(room, .04);
    scene.environment = this.environment.texture;
    room.dispose();
    generator.dispose();
    this.sun.position.set(-5, 9, 8);
    this.lamp.position.set(-1.3, 1.25, 1.1);
    this.strip.position.set(-1, 1.2, 1.9);
    this.warm.position.set(3.2, 2.3, 1.7);
    const open = this.build();
    scene.add(this.horizon.group, this.sun, this.fill, this.lamp, this.strip, this.warm, this.learned, this.player.root, this.echo.root);
    this.stage = new Stage(renderer, scene, this.camera, { centre: [0, D / 2], reach: 6, sun: this.sun, indoor: true, open: [open] });
    this.player.facing = -.1;
    this.echo.facing = -.5;

    const signal = this.events.signal, ray = new THREE.Raycaster();
    this.things.set("echo", this.echo.root);
    const spotAt = (e: PointerEvent) => {
      const r = host.getBoundingClientRect();
      ray.setFromCamera(new THREE.Vector2((e.clientX - r.left) / r.width * 2 - 1, 1 - (e.clientY - r.top) / r.height * 2), this.camera);
      return [...this.things].map(([id, g]) => ({ id, at: ray.intersectObject(g)[0]?.distance ?? Infinity })).sort((a, b) => a.at - b.at).find((x) => x.at < Infinity)?.id;
    };
    renderer.domElement.addEventListener("click", (e) => { const id = spotAt(e as PointerEvent); if (id) onPick(id); }, { signal });
    renderer.domElement.addEventListener("pointermove", (e) => { renderer.domElement.style.cursor = spotAt(e) ? "pointer" : ""; }, { signal });
    window.addEventListener("lcourse-appearance", (e) => {
      const next = (e as CustomEvent<CharacterAppearance | null>).detail;
      if (next && typeof next === "object") this.applyAppearance(next);
    }, { signal });
    window.addEventListener("lcourse-walk-speed", (e) => {
      const mult = (e as CustomEvent<number>).detail;
      if (typeof mult === "number") this.setWalkSpeedMultiplier(mult);
    }, { signal });
    if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
      host.addEventListener("pointermove", (e) => this.look.set(e.clientX / innerWidth - .5, e.clientY / innerHeight - .5), { signal });
    }
    const fit = () => {
      const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
      this.camera.aspect = w / h;
      // a narrow window steps back instead of cutting the shelf off
      this.camera.fov = THREE.MathUtils.clamp(66 / this.camera.aspect, 40, 88);
      this.camera.updateProjectionMatrix();
      this.stage.setSize(w, h);
      this.labels.forEach((el, id) => this.place(id, el));
    };
    this.resize = new ResizeObserver(fit);
    this.resize.observe(host);
    fit();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then((cast) => {
      if (this.disposed) return;
      this.cast = cast;
      this.wear(this.outfit);
      this.echo.dress(cast, {}, true);
    }).catch((error) => console.warn("Study characters did not load", error));
  }

  private thing(id: StudySpot) {
    const g = new THREE.Group();
    this.things.set(id, g);
    this.scene.add(g);
    return g;
  }

  private build() {
    const { hull, neon, amber, holo } = this;
    const steel = mat(0x71869a, .75, .34), ink = mat(0x131c26, .5, .5), cloth = mat(0x1d2c3b, .05, .95), top = skin(mat(0x8a5f3f, .1, .5), "wood", .8);
    const shell = new THREE.Group(), walls = new Assembly(), glass = mat(0x9fcfe2, 0, 1);
    Object.assign(glass, { transparent: true, opacity: .08, depthWrite: false });
    // back wall with a wide window over the desk, two side walls, no front wall
    const [l, r, sill, head] = [-2.05, 1.25, 1.02, 3.15], mid = (l + r) / 2;
    walls.box(this.wall, l + W / 2, H, .16, (l - W / 2) / 2, H / 2, 0);
    walls.box(this.wall, W / 2 - r, H, .16, (r + W / 2) / 2, H / 2, 0);
    walls.box(this.wall, r - l, sill, .16, mid, sill / 2, 0);
    walls.box(this.wall, r - l, H - head, .16, mid, (H + head) / 2, 0);
    walls.box(this.wall, W, .1, D + 3, 0, H + .02, D / 2 + 1.5);
    walls.box(glass, r - l, head - sill, .03, mid, (sill + head) / 2, 0);
    for (const x of [l, mid, r]) walls.box(steel, .06, head - sill, .2, x, (sill + head) / 2, .02);
    for (const y of [sill, head]) walls.box(steel, r - l + .06, .06, .26, mid, y, .04);
    // the window's own light line, and one running round the room where walls meet the ceiling
    walls.box(neon, r - l + .14, .022, .022, mid, head + .07, .14);
    for (const x of [l - .06, r + .06]) walls.box(neon, .022, head - sill + .14, .022, x, (sill + head) / 2, .14);
    walls.box(amber, W - .3, .03, .03, 0, H - .1, .13);
    for (const s of [-1, 1]) {
      walls.box(this.wall, .16, H, D, s * W / 2, H / 2, D / 2);
      walls.box(amber, .03, .03, D, s * (W / 2 - .12), H - .1, D / 2);
      walls.box(neon, .03, .02, D, s * (W / 2 - .1), .03, D / 2);
      for (let i = 0; i < 4; i++) walls.box(hull, .1, H, .16, s * (W / 2 - .1), H / 2, 1 + i * 1.6);
    }
    for (let i = 0; i < 5; i++) walls.box(hull, .22, .2, D + 3, -W / 2 + .8 + i * 2, H - .1, D / 2 + 1.5);
    walls.mount(shell);
    const floor = new THREE.Mesh(new THREE.BoxGeometry(W, .1, D + 5), this.ground);
    floor.position.set(0, -.05, D / 2 + 2.5);
    const rug = new THREE.Mesh(new THREE.CylinderGeometry(1.7, 1.7, .02, 64), cloth);
    const ring = new THREE.Mesh(new THREE.TorusGeometry(1.72, .014, 6, 96), neon);
    ring.rotation.x = Math.PI / 2;
    for (const x of [rug, ring]) x.position.set(1.7, .012, 2.8);
    this.scene.add(shell, floor, rug, ring);

    const shelf = new Assembly();
    for (const s of [-1, 1]) {
      shelf.box(hull, .07, 2.75, .44, -3.35 + s * 1.09, 1.37, .34);
      shelf.box(neon, .016, 2.7, .016, -3.35 + s * 1.09, 1.37, .57);
    }
    for (let i = 0; i <= SHELVES; i++) {
      shelf.box(hull, 2.16, .05, .42, -3.35, .12 + i * .515, .34);
      if (i) shelf.box(amber, 2.08, .014, .014, -3.35, .088 + i * .515, .52);
    }
    shelf.box(ink, 2.16, 2.62, .03, -3.35, 1.36, .13);
    shelf.mount(this.thing("shelf"));

    const desk = new Assembly();
    desk.box(top, 2.5, .06, 1, -.4, .8, .8);
    desk.box(hull, 2.54, .05, 1.04, -.4, .75, .8);
    desk.box(neon, 2.5, .016, .016, -.4, .735, 1.32);
    for (const x of [-1.55, .75]) desk.box(steel, .07, .74, .8, x, .37, .8);
    // one real screen, two sheets of light beside it
    desk.box(ink, .86, .52, .03, -.35, 1.15, .56);
    desk.box(this.screen, .8, .46, .01, -.35, 1.15, .582);
    for (const s of [-1, 1]) {
      const x = -.35 + s * .74;
      desk.box(holo, .5, .4, .006, x, 1.2, .64);
      desk.box(neon, .5, .008, .01, x, 1.4, .64);
      for (let i = 0; i < 4; i++) desk.box(neon, .38 - ((i * 7) % 4) * .07, .012, .008, x - .03 * (i % 2), 1.31 - i * .07, .645);
    }
    desk.box(ink, .62, .02, .22, -.35, .845, .98);
    desk.box(steel, .2, .02, .2, -1.45, .845, .9);
    desk.box(steel, .025, .5, .025, -1.45, 1.09, .9);
    desk.box(this.shade, .34, .035, .1, -1.33, 1.34, .9);
    desk.box(cloth, .52, .1, .48, -.35, .5, 1.75);
    desk.box(neon, .5, .012, .012, -.35, .445, 1.99);
    desk.box(steel, .07, .45, .07, -.35, .23, 1.75);
    desk.box(steel, .46, .03, .42, -.35, .03, 1.75);
    desk.mount(this.thing("desk"));

    // what is due hangs in the air, off a rail
    const notes = new Assembly();
    notes.box(hull, 1.3, .07, .1, 2.05, 2.46, .14);
    notes.box(hull, 1.3, .07, .1, 2.05, 1.38, .14);
    notes.box(holo, 1.18, 1.02, .008, 2.05, 1.92, .13);
    for (const y of [2.42, 1.42]) notes.box(neon, 1.2, .014, .014, 2.05, y, .19);
    notes.mount(this.thing("notes"));

    const closet = new Assembly();
    closet.box(hull, 1.5, 2.6, .66, 3.85, 1.3, .46);
    for (const s of [-1, 1]) {
      closet.box(this.wall, .69, 2.44, .03, 3.85 + s * .365, 1.3, .805);
      closet.box(neon, .014, 2.44, .014, 3.85 + s * .745, 1.3, .8);
    }
    closet.box(amber, .02, 1.5, .03, 3.85, 1.4, .82);
    closet.mount(this.thing("wardrobe"));
    return shell;
  }

  /** `books`: the colour of each lesson's course. */
  furnish(books: string[], due: number) {
    release(this.learned);
    this.scene.add(this.learned);
    const parts = new Assembly(), covers = new Map<string, [THREE.Material, THREE.Material]>();
    // a dark spine with a line of light in the colour of its course
    books.slice(-SHELVES * PER_SHELF).forEach((accent, i) => {
      let set = covers.get(accent);
      if (!set) {
        const cover = mat(0, .3, .5);
        cover.color.set(accent).lerp(new THREE.Color(0x22303d), .55);
        covers.set(accent, set = [cover, new THREE.MeshBasicMaterial({ color: new THREE.Color(accent).multiplyScalar(1.25), toneMapped: false })]);
      }
      const row = SHELVES - 1 - Math.floor(i / PER_SHELF), h = .3 + .025 * ((i * 7) % 5);
      const w = .1 + .012 * (i % 3), x = -4.33 + (i % PER_SHELF) * .142, y = .145 + row * .515;
      parts.box(set[0], w, h, .27, x, y + h / 2, .36);
      parts.box(set[1], w * .6, .018, .006, x, y + h * .78, .498);
      parts.box(set[1], w * .3, h * .34, .006, x, y + h * .36, .498);
    });
    for (let i = 0; i < Math.min(due, NOTES); i++) {
      const x = 1.68 + (i % 3) * .37, y = 2.2 - Math.floor(i / 3) * .3;
      parts.box(this.slip, .31, .23, .008, x, y, .17);
      parts.box(this.amber, .31, .014, .01, x, y + .115, .175);
      for (const k of [0, 1]) parts.box(this.amber, .2 - k * .06, .012, .008, x - .03, y + .03 - k * .055, .176);
    }
    parts.mount(this.learned);
  }

  label(id: StudySpot, el: HTMLElement | null) {
    if (!el) { this.labels.delete(id); return; }
    this.labels.set(id, el);
    this.place(id, el);
  }

  private aim(x: number, y: number, near = 0) {
    const t = near * near * (3 - 2 * near), mix = THREE.MathUtils.lerp;
    this.camera.position.set(mix(x * .9, 1.9 + x * .3, t), mix(2.15, 1.7, t) - y * .4 * (1 - t / 2), mix(8.9, 5.1, t));
    this.camera.lookAt(mix(x * .2, 2.1, t), mix(1.6, 1.42, t), mix(0, 2.4, t));
    this.camera.updateMatrixWorld();
  }

  /** Labels keep still while the room moves a little with the pointer: they are there to be clicked. */
  private place(id: StudySpot, el: HTMLElement) {
    this.aim(0, 0);
    const v = new THREE.Vector3(...SPOTS[id]).project(this.camera);
    el.style.transform = `translate(-50%, -100%) translate(${Math.round((v.x + 1) / 2 * this.host.clientWidth)}px, ${Math.round((1 - v.y) / 2 * this.host.clientHeight)}px)`;
  }

  wear(outfitId: string) {
    this.outfit = outfitId;
    if (this.cast) {
      const look: Look = this.customAppearance
        ? ({ ...this.customAppearance } as unknown as Look)
        : (outfits[outfitId] ?? outfits["academy-cadet"]);
      this.player.dress(this.cast, look);
    }
  }

  applyAppearance(appearance: CharacterAppearance | null) {
    this.customAppearance = appearance;
    if (this.cast) {
      const look: Look = appearance
        ? ({ ...appearance } as unknown as Look)
        : (outfits[this.outfit] ?? outfits["academy-cadet"]);
      this.player.dress(this.cast, look);
    }
  }

  setWalkSpeedMultiplier(mult: number) {
    this.walkSpeedMultiplier = THREE.MathUtils.clamp(Number.isFinite(mult) ? mult : 2.8, 1.0, 4.0);
  }

  getWalkSpeedMultiplier() {
    return this.walkSpeedMultiplier;
  }

  applyTheme(dark: boolean) {
    this.stage.theme(dark);
    this.horizon.applyTheme(dark);
    const accent = new THREE.Color(activeLook().accent);
    this.wall.color.setHex(dark ? 0x3a4a5a : 0xcfd6da);
    this.hull.color.setHex(dark ? 0x26323f : 0x8fa0ae);
    this.ground.color.setHex(dark ? 0x26333f : 0xaab7c0);
    this.neon.color.copy(accent).multiplyScalar(dark ? 1.5 : .8);
    this.amber.color.setHex(0xffb861).multiplyScalar(dark ? 1.5 : .95);
    this.holo.color.copy(accent);
    this.holo.opacity = dark ? .13 : .2;
    this.slip.color.setHex(0xffb861);
    this.slip.opacity = dark ? .24 : .5;
    this.sun.intensity = dark ? .55 : 1.1;
    this.fill.intensity = dark ? .7 : .95;
    this.scene.environmentIntensity = dark ? .42 : .5;
    this.lamp.intensity = dark ? 2.6 : .4;
    this.strip.color.copy(accent);
    this.strip.intensity = dark ? 6 : 0;
    this.warm.intensity = dark ? 3.4 : 0;
    this.shade.color.setHex(0xffdca6).multiplyScalar(dark ? 1.5 : .95);
    this.screen.color.copy(accent).lerp(new THREE.Color(0xffffff), dark ? .1 : .5).multiplyScalar(dark ? .75 : 1);
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    this.raf = requestAnimationFrame(this.frame);
    const dt = Math.min(.1, (now - this.last) / 1000);
    this.last = now;
    if (this.paused) return;
    this.drift.lerp(this.look, .05);
    const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
    this.near = still ? Number(this.listening) : THREE.MathUtils.clamp(this.near + (this.listening ? dt : -dt) / .9, 0, 1);
    this.player.root.visible = this.near < .3;
    this.echo.facing = this.near > .5 ? -.35 : -.5;
    this.aim(this.drift.x, this.drift.y, this.near);
    for (const w of [this.player, this.echo]) w.pose(dt, false, .02);
    this.stage.render();
  };

  dispose() {
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.events.abort();
    this.resize.disconnect();
    this.player.dispose();
    this.echo.dispose();
    this.horizon.dispose();
    release(this.scene);
    this.stage.dispose();
    this.environment.dispose();
    this.renderer.forceContextLoss();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
