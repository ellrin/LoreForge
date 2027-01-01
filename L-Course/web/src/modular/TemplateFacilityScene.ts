import * as THREE from "three";
import { Stage } from "./stage";
import { RoomEnvironment } from "three/addons/environments/RoomEnvironment.js";
import type {
  ArtBuildingHooks,
  ArtInteriorBuildResult,
  CampusBuildingSpec,
} from "../../../contracts/types";
import { loadCast, type Cast, type Look } from "../arrival/cast";
import { loadSavedAppearance, type CharacterAppearance } from "./character";
import {
  Assembly, buildChassisBadge, buildCurtainWalls, buildModularSideWalls, buildSuspendedCeiling,
  createCampusHorizon, InteriorGuidance, objectiveLight, release,
  type ProximityCandidate, type SceneObjectiveTarget, type SceneProximityTarget,
} from "./CampusAtmosphere";
import { brushedSill, oakFinish } from "./CampusStreetScene";
import { collegeLighting } from "./art/interiors/collegeThemes";
import { crosses, outfits, route, SouthExit, Walker } from "./DataCenterScene";
import type { CourseStationSpec, TemplateRoomKind } from "./objectiveResolver";

const artModules = import.meta.glob<{
  artBuildingHooks?: ArtBuildingHooks<THREE.Group>;
  default?: ArtBuildingHooks<THREE.Group>;
}>("./art/index.ts", { eager: true });

function resolveArtHooks(): ArtBuildingHooks<THREE.Group> | null {
  for (const mod of Object.values(artModules)) {
    const hooks = mod.artBuildingHooks ?? mod.default;
    if (hooks?.version === "campus-art/1") return hooks;
  }
  return null;
}

export type InteriorInspectionAngle = "entry" | "left" | "right" | "back";

export interface InteriorGeometryDiagnostics {
  buildingId: string | null;
  templateKind: string;
  usesArtHook: boolean;
  drawCalls: number;
  doorBlocked: boolean;
  floatingNpcs: string[];
  outOfBoundsObstacles: number;
  npcCount: number;
}

export interface TemplateFacilityCallbacks {
  onSelectStation(stationId: string | null): void;
  onClickNpc(npcId: string): void;
  onClickEcho(): void;
  onNearbyTargetChange(target: SceneProximityTarget | null): void;
  onExitToStreet(): void;
}

type Scholar = { id: string; name: string; role: string };
type Point = THREE.Vector2;
const WIDTH = 36, DEPTH = 28, CEILING = 7.8;
const point = (x: number, z: number) => new THREE.Vector2(x, z);
const bounds = new THREE.Box2(point(.55, .55), point(WIDTH - .55, DEPTH - .55));
const { clamp } = THREE.MathUtils;
const looks: Record<TemplateRoomKind, Look> = {
  "observation-lab": { ...outfits["lab-researcher"], age: "Senior", hair: "Sweep", hairColour: "#b1aca3", accent: "#76ab9a" },
  "immersion-street": { ...outfits["language-fellow"], hair: "Bob", hairColour: "#322c30", accent: "#df986d" },
  "seminar-salon": { ...outfits["academic-scholar"], hair: "Waves", hairColour: "#ac9180", fabric: "#533243", accent: "#dbb878" },
  "generic-seminar": { ...outfits["systems-architect"], hair: "Undercut", fabric: "#30535c", accent: "#72d5cd" },
};

function finish(color: number, metalness = .12) {
  return new THREE.MeshStandardMaterial({ color, metalness, roughness: metalness > .5 ? .39 : .72 });
}

function display(group: THREE.Group, width: number, height: number, y: number, z: number,
  paint: (ctx: CanvasRenderingContext2D) => void) {
  const canvas = document.createElement("canvas");
  canvas.width = 1536;
  canvas.height = 384;
  paint(canvas.getContext("2d")!);
  const map = new THREE.CanvasTexture(canvas);
  map.colorSpace = THREE.SRGBColorSpace;
  map.anisotropy = 8;
  const panel = new THREE.Mesh(new THREE.PlaneGeometry(width, height),
    new THREE.MeshBasicMaterial({ map, toneMapped: false }));
  panel.position.set(0, y, z);
  group.add(panel);
}

function japaneseArcade(group: THREE.Group, parts: Assembly, index: number, wood: THREE.Material,
  frame: THREE.Material, ink: THREE.Material, paper: THREE.Material) {
  const transit = index === 0;
  for (const s of [-1, 1]) {
    parts.box(wood, .15, 3.55, .18, s * 2.25, 1.775, -1.05);
    parts.box(frame, .23, .35, .26, s * 2.25, .175, -1.05);
  }
  parts.box(wood, 5.12, .16, 2.15, 0, 3.58, -.24);
  for (let j = -9; j <= 9; j++) parts.box(ink, .065, .1, 2.24, j * .26, 3.69, -.24);
  parts.box(ink, 4.36, 1.13, .16, 0, 2.91, -1.04);
  display(group, 4.2, 1.05, 2.91, -.955, ctx => {
    ctx.fillStyle = transit ? "#132d38" : "#f4ead6";
    ctx.fillRect(0, 0, 1536, 384);
    ctx.fillStyle = transit ? "#74d6bd" : "#b64f36";
    ctx.fillRect(52, 57, 16, 270);
    ctx.font = 'bold 61px "Hiragino Sans", "Noto Sans JP", sans-serif';
    ctx.fillText(["発車案内    ２番線     10:24", "本日のおすすめ", "大学院    研究棟", "図書館    ２階"][index], 122, 114);
    ctx.fillStyle = transit ? "#fff1c3" : "#423730";
    ctx.font = 'bold 135px "Hiragino Sans", "Noto Sans JP", sans-serif';
    ctx.fillText(["新宿・渋谷 / 各駅停車", "珈琲・抹茶", "ゼミ討論室", "読書コーナー"][index], 112, 290, 1380);
  });

  if (transit) {
    const reader = finish(0x429b95);
    for (const s of [-1, 1]) {
      parts.box(frame, .83, 1.02, 2, s * 1.13, .51, -.25);
      parts.box(ink, .87, .12, 2.04, s * 1.13, 1.07, -.25);
      parts.box(reader, .46, .02, .45, s * 1.13, 1.14, .39);
      parts.box(wood, .57, .54, .07, s * .44, .56, -.55);
    }
  } else if (index === 1) {
    parts.box(ink, 4.1, 1, 1.4, 0, .5, 0);
    for (let i = -15; i <= 15; i++) parts.box(wood, .095, .98, .1, i * .13, .49, .72);
    parts.box(ink, 1.22, .85, .26, .84, 1.54, -.42);
    parts.box(frame, 1.26, .38, .78, .84, 1.83, -.12);
    parts.box(ink, 1.26, .07, .78, .84, 1.16, -.12);
    for (const x of [.58, 1.1]) {
      parts.box(ink, .1, .15, .32, x, 1.57, .21);
      parts.box(paper, .22, .21, .22, x, 1.3, .12);
    }
  } else if (index === 2) {
    for (const x of [-1.22, .14, 1.42]) {
      parts.box(ink, .71, .045, .84, x, 1.14, 0);
      parts.box(paper, .65, .03, .78, x + .02, 1.18, 0);
      parts.box(wood, .025, .03, .53, x + .21, 1.21, .05);
    }
  } else {
    const covers = [wood, paper, frame, finish(0x59786e), finish(0x955950)];
    for (let j = 0; j < 3; j++) {
      const y = 1.14 + j * .39;
      parts.box(wood, 3.62, .06, .47, 0, y, -.61);
      for (let i = 0; i < 28; i++) {
        if (i % 9 === 8) continue;
        const h = .23 + .03 * ((i + j) % 4);
        parts.box(covers[(i * 3 + j) % covers.length], .11, h, .3, i * .125 - 1.69, y + .03 + h / 2, -.6);
      }
    }
  }
}

const layouts = [
  [],
  [[18, 6]],
  [[9, 13], [27, 13]],
  [[18, 6], [9, 18], [27, 18]],
  [[9, 7], [27, 7], [9, 18], [27, 18]],
];

function buildStation(kind: TemplateRoomKind, spec: CourseStationSpec, index: number, count: number, accentHex: string,
  wood: THREE.Material, frame: THREE.Material) {
  const group = new THREE.Group(), parts = new Assembly();
  const [x, z] = layouts[count][index];
  group.position.set(x, 0, z);
  group.userData.station = spec.id;
  const salon = kind === "seminar-salon", lab = kind === "observation-lab";
  const transit = kind === "immersion-street" && index === 0;
  const ink = finish(0x293840);
  const paper = finish(0xf1ead7), felt = finish(lab ? 0x75968a : 0x567885);
  const glow = objectiveLight();
  const rim = new THREE.MeshBasicMaterial();
  const w = salon ? 2.5 : 4.26;
  // Soft contact under the desk, inset inside the slim deck perimeter.
  const shade = new THREE.MeshBasicMaterial({ color: 0x102333, transparent: true, opacity: .12, depthWrite: false });
  for (const spread of [0, .18, .38]) {
    const footprint = new THREE.Mesh(new THREE.PlaneGeometry(w + spread, 1.7 + spread), shade);
    footprint.rotation.x = -Math.PI / 2;
    footprint.position.set(0, .009, 0);
    group.add(footprint);
  }
  for (const s of [-1, 1]) {
    parts.box(ink, 6.2, .01, .075, 0, .006, s * 2.35);
    parts.box(ink, .075, .01, 4.7, s * 3.1, .006, 0);
    if (!transit) {
      parts.box(frame, .11, 1.02, 1.37, s * (w / 2 - .23), .51, 0);
      parts.box(ink, .32, .08, 1.52, s * (w / 2 - .23), .04, 0);
    }
  }
  if (!transit) parts.box(kind === "generic-seminar" ? frame : wood, w, .14, 1.6, 0, 1.045, 0);
  const front = transit ? -1.13 : 0, span = transit ? .83 : w;
  parts.box(ink, span, .32, .1, front, .84, .76);
  parts.box(rim, span, .034, .02, front, .69, .813);
  parts.box(glow, span, .052, .03, front, 1.027, .81);
  const badge = buildChassisBadge(spec.code, accentHex);
  badge.position.set(transit ? front : -span / 2 + .34, .855, .824);
  group.add(badge);

  if (lab) {
    const glass = new THREE.MeshStandardMaterial({ color: 0x98d7da, opacity: .23, transparent: true, depthWrite: false });
    for (const s of [-1, 1]) {
      parts.box(glass, .045, 1.76, 2.5, s * 2.31, 1.02, -.25);
      parts.box(frame, .076, .08, 2.56, s * 2.31, 1.94, -.25);
      parts.box(glow, .08, .03, 2.58, s * 2.31, 1.99, -.25);
      for (const dz of [-1.5, 1]) parts.box(frame, .08, 1.94, .08, s * 2.31, .97, dz);
    }
    parts.box(glass, 4.6, 1.76, .045, 0, 1.02, -1.5);
    parts.box(glow, 4.65, .045, .065, 0, 1.96, -1.5);
    parts.box(ink, .13, .5, .15, 0, 1.36, -.52);
    parts.box(ink, 2.32, .75, .12, 0, 1.75, -.46);
    display(group, 2.2, .63, 1.75, -.395, ctx => {
      ctx.fillStyle = "#1b303b";
      ctx.fillRect(0, 0, 1536, 384);
      ctx.strokeStyle = "#34515a";
      ctx.lineWidth = 3;
      for (let i = 0; i < 24; i++) ctx.strokeRect(i * 64, 0, 64, 384);
      ctx.strokeStyle = "#9cd4bd";
      ctx.lineWidth = 8;
      ctx.beginPath();
      for (let i = 0; i < 1536; i++) ctx.lineTo(i, 192 + Math.sin(i * .055) * (68 + 55 * Math.sin(i * .013 + index)));
      ctx.stroke();
    });
    parts.box(felt, .75, .12, .33, 1.52, 1.18, .23);
    parts.box(paper, .65, .45, .04, 1.52, 1.44, .23);
    for (let i = 0; i < 3; i++) parts.box(felt, .43 - i * .05, .03, .01, 1.5, 1.54 - i * .1, .26);
    parts.box(felt, 1.38, .04, .61, -.42, 1.14, .27);
  } else if (kind === "immersion-street") {
    japaneseArcade(group, parts, index, wood, frame, ink, paper);
  } else if (salon) {
    for (const s of [-1, 1]) {
      parts.box(ink, .71, .064, .95, .34 * s, 1.23, .1, s * .18);
      parts.box(paper, .66, .066, .9, .34 * s, 1.3, .1, s * .18);
    }
    parts.box(frame, .06, .97, .06, .88, 1.6, -.4);
    parts.box(frame, .98, .055, .06, .42, 2.065, -.4);
    parts.box(frame, .86, .13, .41, 0, 2, -.25);
    parts.box(glow, .79, .03, .36, 0, 1.925, -.25);
  } else {
    parts.box(felt, 4.16, 1.8, .15, 0, 1.23, -.92);
    for (let j = -10; j <= 10; j++) parts.box(felt, .094, 1.76, .05, j * .19, 1.23, -.84);
    const slate = new THREE.Mesh(new THREE.BoxGeometry(2.2, 1.06, .11), ink);
    slate.rotation.x = -.42;
    slate.position.set(0, 1.62, -.15);
    group.add(slate);
    for (let j = 0; j < 5; j++) {
      const line = new THREE.Mesh(new THREE.PlaneGeometry(1.52 - j * .17, .031), j ? frame : paper);
      line.position.set(-.08 - j * .085, .3 - j * .15, .057);
      slate.add(line);
    }
  }
  parts.mount(group);
  const candidate: ProximityCandidate = {
    approach: point(x, z + 2.28), focus: point(x, z),
    target: { id: spec.id, kind: "station", label: spec.code, subtitle: spec.title, actionLabel: "研討" },
  };
  return {
    group, spec, candidate,
    obstacle: new THREE.Box2(point(x - (salon ? 1.65 : 2.8), z - 1.96), point(x + (salon ? 1.65 : 2.8), z + 1.45)),
    complete(done: boolean) { rim.color.setHex(done ? 0x62cbb0 : 0x536879); },
    highlight(active: boolean, time: number) {
      glow.visible = active;
      glow.opacity = .78 + .18 * Math.sin(time * 2);
    },
  };
}

export class TemplateFacilityScene {
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(50, 1, .08, 260);
  private readonly renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
  private readonly environment: THREE.WebGLRenderTarget;
  private readonly stage: Stage;
  private readonly horizon = createCampusHorizon({ originOffset: [WIDTH / 2, DEPTH / 2] });
  private readonly back = new THREE.Group();
  private readonly south = new THREE.Group();
  private readonly hall = new THREE.Group();
  private readonly sides = [new THREE.Group(), new THREE.Group()];
  private readonly ceiling = new THREE.Group();
  private readonly exit = new SouthExit(WIDTH / 2, DEPTH - 1.4);
  private readonly guidance = new InteriorGuidance(this.scene, this.south, WIDTH / 2, WIDTH / 2, DEPTH - 1.55);
  private readonly floor = finish(0x314050);
  private hostFloorMesh!: THREE.Mesh;
  private readonly lamp = new THREE.PointLight(0xffdb9d, 0, 1.65);
  private readonly key = new THREE.DirectionalLight(0xfff5e4);
  private readonly sky = new THREE.HemisphereLight(0xe3efff, 0x677685);
  private readonly player = new Walker(point(18, 23));
  private readonly echo = new Walker(point(17, 23.6), "Echo");
  private readonly resident = new Walker(point(18, 14), "Scholar");
  private cast?: Cast;
  private outfit = "academy-cadet";
  private customAppearance: CharacterAppearance | null = loadSavedAppearance();
  private kind: TemplateRoomKind = "generic-seminar";
  private buildingSpec: CampusBuildingSpec | null = null;
  private readonly artHooks = resolveArtHooks();
  private artResult: ArtInteriorBuildResult<THREE.Group> | null = null;
  private artCeilingMat: THREE.MeshStandardMaterial | null = null;
  private artNpcWalkers: Walker[] = [];
  private inspectionAngle: InteriorInspectionAngle | null = null;
  private stations: ReturnType<typeof buildStation>[] = [];
  private candidates: ProximityCandidate[] = [];
  private obstacles: THREE.Box2[] = [];
  private dark = true;
  private walkSpeedMultiplier = 2.8;
  private yaw = 0;
  private pitch = .36;
  private distance = 13;
  private inputEnabled = true;
  private overlaysOpen = false;
  private paused = false;
  private disposed = false;
  private readonly keys = new Set<string>();
  private readonly events = new AbortController();
  private readonly resize: ResizeObserver;
  private readonly raycaster = new THREE.Raycaster();
  private raf = 0;
  private lastTime = performance.now();

  constructor(private host: HTMLElement, private callbacks: TemplateFacilityCallbacks) {
    const renderer = this.renderer;
    this.stage = new Stage(renderer, this.scene, this.camera, { centre: [WIDTH / 2, DEPTH / 2], reach: 21, sun: this.key, indoor: true, open: [this.ceiling, this.back, this.south, ...this.sides] });
    renderer.domElement.style.cssText = "display:block;width:100%;height:100%;touch-action:none";
    host.appendChild(renderer.domElement);
    const generator = new THREE.PMREMGenerator(renderer);
    const room = new RoomEnvironment();
    this.environment = generator.fromScene(room, .04);
    this.scene.environment = this.environment.texture;
    this.scene.environmentIntensity = .5;
    room.dispose();
    generator.dispose();
    this.key.position.set(12, 18, 9);
    // Extend the floor beyond the cutaway walls at high camera angles.
    const floor = new THREE.Mesh(new THREE.BoxGeometry(320, .15, 320), this.floor);
    floor.position.set(18, -.075, 14);
    this.hostFloorMesh = floor;
    buildCurtainWalls(this.back, this.south, WIDTH, DEPTH, CEILING, 18, finish(0x56697b));
    this.scene.add(this.horizon.group, this.back, this.south, floor, this.key, this.sky,
      this.player.root, this.echo.root, this.resident.root);
    this.bindEvents();
    window.addEventListener("lcourse-appearance", (e) => {
      const next = (e as CustomEvent<CharacterAppearance | null>).detail;
      if (next && typeof next === "object") this.applyAppearance(next);
    }, { signal: this.events.signal });
    const fit = () => {
      const w = Math.max(1, host.clientWidth), h = Math.max(1, host.clientHeight);
      this.camera.aspect = w / h;
      this.camera.fov = clamp(73 / this.camera.aspect, 50, 82);
      this.camera.updateProjectionMatrix();
      this.stage.setSize(w, h);
    };
    this.resize = new ResizeObserver(fit);
    this.resize.observe(host);
    fit();
    this.raf = requestAnimationFrame(this.frame);
    void loadCast().then(cast => {
      if (this.disposed) return;
      this.cast = cast;
      this.applyOutfitAccent(this.outfit);
      this.echo.dress(cast, {}, true);
      this.resident.dress(cast, looks[this.kind]);
    }).catch(error => console.warn("Template facility character load failed", error));
  }

  loadTemplate(kind: TemplateRoomKind, stations: CourseStationSpec[], scholar: Scholar,
    accentHex: string, completedStageIds: string[], buildingSpec?: CampusBuildingSpec | null) {
    this.artResult?.dispose?.();
    this.artResult = null;
    for (const w of this.artNpcWalkers) {
      w.root.removeFromParent();
      w.dispose();
    }
    this.artNpcWalkers = [];
    this.inspectionAngle = null;
    release(this.hall);
    this.sides.forEach(wall => wall.clear());
    this.ceiling.clear();
    this.kind = kind;
    this.buildingSpec = buildingSpec ?? null;
    // If @astra-builder has authored this building/template interior in art/index.ts, mount it cleanly
    // WITHOUT double-stacking host industrial ceiling beams or modular side walls on top of Astra's room!
    if (this.buildingSpec && this.artHooks) {
      const art = this.artHooks.buildClassroomInterior(
        this.buildingSpec,
        { width: WIDTH, depth: DEPTH, ceilingHeight: CEILING, doorClearZone: [WIDTH / 2, 2.2, 4.0] },
        { dark: this.dark },
      );
      if (art) {
        this.artResult = art;
        // Drop host floor 6.5cm below y=0 so art interiors' y=0..0.002 floors never z-fight at grazing angles!
        this.hostFloorMesh.position.y = -.14;
        const ceilMat = finish(this.dark ? 0x2d3d4e : 0xeef3f7, .08);
        this.artCeilingMat = ceilMat;
        const plainCeiling = new THREE.Mesh(
          new THREE.BoxGeometry(WIDTH + .4, .16, DEPTH + .4),
          ceilMat,
        );
        plainCeiling.castShadow = false;
        plainCeiling.receiveShadow = false;
        plainCeiling.position.set(WIDTH / 2, CEILING + .35, DEPTH / 2);
        this.ceiling.add(plainCeiling);
        this.hall.add(this.ceiling, art.group);
        this.scene.add(this.hall);
        this.stations = [];
        this.obstacles = (art.obstacles ?? []).map(
          ([x0, z0, x1, z1]) => new THREE.Box2(point(x0, z0), point(x1, z1)),
        );
        this.resident.root.visible = false;
        this.candidates = [this.guidance.exit];
        const skipDuplicateWalkers = Boolean(art.group.userData?.renderedNpcs);
        for (const npc of art.npcs) {
          if (!skipDuplicateWalkers) {
            const w = new Walker(point(npc.position[0], npc.position[2]), npc.name);
            w.facing = npc.yaw;
            w.root.userData.actor = npc.id;
            w.root.position.set(npc.position[0], npc.position[1], npc.position[2]);
            w.root.rotation.y = npc.yaw;
            this.hall.add(w.root);
            if (this.cast) w.dress(this.cast, looks[kind]);
            this.artNpcWalkers.push(w);
          }
          this.candidates.push({
            approach: point(npc.position[0], npc.position[2] + 1.6),
            target: { id: npc.id, kind: "npc", label: npc.name, subtitle: npc.role, actionLabel: "對話" },
          });
        }
        this.applyTheme(this.dark);
        this.guidance.setActiveObjective(null);
        this.placePlayer(18, 23);
        return;
      }
    }
    this.hostFloorMesh.position.y = -.075;
    const salon = kind === "seminar-salon";
    const variant = salon ? "salon" : "datacenter";
    buildModularSideWalls(this.sides, WIDTH, DEPTH, CEILING, variant);
    this.ceiling.add(buildSuspendedCeiling(WIDTH, DEPTH, CEILING, variant));
    this.hall.add(...this.sides, this.ceiling);
    this.scene.add(this.hall);
    this.resident.root.visible = true;

    const parts = new Assembly(), border = finish(0x536575), brass = finish(0xc4a36d, .67);
    const timber = oakFinish();
    timber.color.setHex(salon ? 0x77513b : 0xbe946e);
    if (salon) this.hall.add(this.lamp);
    // Inject the 4 low-cost per-building visual differentiators on fallback rooms too!
    if (this.buildingSpec) {
      const vd = this.buildingSpec.visualDiff;
      const warm = vd.colorTempK < 4400;
      this.key.color.setHex(warm ? 0xffead0 : vd.colorTempK > 5800 ? 0xe0f2ff : 0xf6f8fc);
      display(this.hall, 7.6, 1.9, 4.1, 1.1, (ctx) => {
        ctx.fillStyle = this.dark ? "#132231" : "#eaf1f7";
        ctx.fillRect(0, 0, 1536, 384);
        ctx.fillStyle = vd.accentHex;
        ctx.fillRect(0, 0, 28, 384);
        ctx.fillStyle = this.dark ? "#eaf4ff" : "#162636";
        ctx.font = 'bold 96px "Noto Sans TC", sans-serif';
        ctx.fillText(`${this.buildingSpec!.title}`, 76, 168);
        ctx.fillStyle = this.dark ? "#9ec4dd" : "#44627c";
        ctx.font = '500 52px "Noto Sans TC", sans-serif';
        ctx.fillText(`${vd.npcRoleLabel}`, 76, 276);
      });
    }
    for (let x = 0; x <= WIDTH; x += 3) parts.box(border, .018, .004, DEPTH, x, 0, 14);
    for (let z = 0; z <= DEPTH; z += 2) parts.box(border, WIDTH, .004, .018, 18, 0, z);
    const canopy = new Assembly();
    for (const s of [-1, 1]) {
      parts.box(salon ? brass : border, .07, .007, DEPTH, 18 + s * 4.25, 0, 14);
      if (kind === "immersion-street") {
        for (let j = 0; j < 18; j++) canopy.box(timber, .11, .22, DEPTH, 18 + s * (5 + j * .46), 7.02, 14);
      }
    }
    if (kind === "immersion-street") canopy.mount(this.ceiling);
    if (salon) {
      for (const [r, y, mat] of [[3.9, .075, border], [3.52, .15, timber]] as const) {
        const step = new THREE.Mesh(new THREE.CylinderGeometry(r, r, .078, 64), mat);
        step.position.set(18, y - .039, 13);
        this.hall.add(step);
      }
      // Open to the south so the resident can be approached directly.
      for (let i = -18; i <= 18; i++) {
        const a = i * Math.PI / 30;
        for (const [r, y, w, h, d, mat] of [[2.55, .59, .27, .88, .18, border],
          [2.55, 1.06, .31, .12, .69, timber], [2.9, 1.055, .31, .036, .024, brass]] as const) {
          parts.add(mat, new THREE.Matrix4().makeRotationY(-a).scale(new THREE.Vector3(w, h, d))
            .setPosition(18 + r * Math.sin(a), y, 13 - r * Math.cos(a)));
        }
      }
    } else {
      parts.box(border, 3.4, 1.05, 1.2, 18, .525, 12.42);
      parts.box(timber, 3.65, .14, 1.42, 18, 1.1, 12.42);
      for (let i = -9; i <= 9; i++) parts.box(timber, .09, .94, .045, 18 + i * .16, .54, 13.04);
    }
    parts.mount(this.hall);
    this.resident.root.userData.actor = scholar.id;
    if (this.cast) this.resident.dress(this.cast, looks[kind]);
    const frame = salon || !stations.length ? brass : brushedSill();
    this.stations = stations.slice(0, 4).map((spec, i, list) =>
      buildStation(kind, spec, i, list.length, accentHex, timber, frame));
    this.stations.forEach(station => this.hall.add(station.group));
    this.obstacles = this.stations.map(station => station.obstacle);
    this.obstacles.push(salon ? new THREE.Box2(point(14.6, 9.6), point(21.4, 14.6))
      : new THREE.Box2(point(15.8, 11.3), point(20.2, 13.56)));
    this.candidates = [this.guidance.exit, { approach: this.resident.pos, target: {
      id: scholar.id, kind: "npc", label: scholar.name, subtitle: scholar.role, actionLabel: "對話",
    } }, ...this.stations.map(station => station.candidate)];
    this.updateCompletedStages(completedStageIds);
    this.applyTheme(this.dark);
    this.guidance.setActiveObjective(null);
    this.placePlayer(18, 23);
  }

  applyTheme(dark: boolean) {
    this.stage.theme(dark);
    this.dark = dark;
    this.horizon.applyTheme(dark);
    this.guidance.applyTheme(dark);
    this.artResult?.applyTheme?.({ dark });
    const light = collegeLighting(this.buildingSpec);
    this.artCeilingMat?.color.setHex(dark ? light.ceilDark : light.ceilLight);
    this.scene.background = new THREE.Color(dark ? light.bgDark : light.bgLight);
    this.floor.color.setHex(dark ? 0x314050 : this.kind === "generic-seminar" ? 0xbac8d2 : 0xd5cab6);
    this.key.color.setHex(light.keyColor);
    this.sky.color.setHex(light.skyColor);
    this.sky.groundColor.setHex(light.groundColor);
    // by day the floor must stay under the glow threshold, or it veils the whole room
    this.key.intensity = dark ? light.keyDark : light.keyLight;
    this.sky.intensity = dark ? light.skyDark : light.skyLight;
    this.scene.environmentIntensity = dark ? .47 : .5;
  }

  public setWalkSpeedMultiplier(mult: number): void {
    this.walkSpeedMultiplier = clamp(mult, 1.0, 4.0);
  }

  private effectiveWalkSpeed(): number {
    try {
      const raw = localStorage.getItem("lcourse.walkSpeed.v1") ?? localStorage.getItem("lcourse.walkSpeed");
      if (raw) {
        const parsed = Number(raw);
        if (Number.isFinite(parsed) && parsed >= 1 && parsed <= 4) return parsed;
      }
    } catch { /* ignore storage access errors */ }
    return this.walkSpeedMultiplier;
  }

  applyOutfitAccent(outfitId: string) {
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

  updateCompletedStages(ids: string[]) {
    this.stations.forEach(station => station.complete(ids.includes(station.spec.stageId)));
  }

  setActiveObjective(target: SceneObjectiveTarget | null) {
    this.guidance.setActiveObjective(target);
    this.updateNearbyTarget(performance.now());
  }

  pingGuidance() { this.guidance.ribbon.ping(); }

  private height = (p: Point) => {
    if (this.kind !== "seminar-salon") return 0;
    const r = Math.hypot(p.x - 18, p.y - 13);
    return r < 3.52 ? .15 : r < 3.9 ? .075 : 0;
  };

  private path = (start: Point, end: Point) => route(start, end, this.obstacles, bounds);

  private safePoint(desired: Point) {
    const p = bounds.clampPoint(desired, point(0, 0));
    for (const box of this.obstacles) {
      if (!box.containsPoint(p)) continue;
      return [point(p.x, box.max.y + .04), point(p.x, box.min.y - .04),
        point(box.min.x - .04, p.y), point(box.max.x + .04, p.y)]
        .sort((a, b) => a.distanceTo(p) - b.distanceTo(p))[0];
    }
    return p;
  }

  walkToStation(stationId: string) {
    const station = this.stations.find(s => s.spec.id === stationId);
    if (station) this.player.path = this.path(this.player.pos, station.candidate.approach);
  }

  private updateNearbyTarget(now: number) {
    const target = this.guidance.target;
    const person = target?.kind === "npc" && target.id === this.resident.root.userData.actor ? this.resident.pos : undefined;
    const active = target?.kind === "station" ? this.stations.find(s => s.spec.id === target.id) : undefined;
    this.stations.forEach(s => s.highlight(active === s, now / 1000));
    if (this.kind === "seminar-salon") {
      this.lamp.intensity = active ? 1.35 + .15 * Math.sin(now / 500) : 0;
      if (active) this.lamp.position.set(active.group.position.x, 1.83, active.group.position.z - .16);
    }
    this.guidance.update(now / 1000, this.player.pos, person, active?.candidate.approach, this.path, this.height);
    this.guidance.proximity.update(this.candidates, this.player.pos, this.player.facing, this.camera, target,
      this.callbacks.onNearbyTargetChange);
  }

  private shoulder() {
    const yaw = this.player.facing;
    const forward = point(Math.sin(yaw), Math.cos(yaw));
    const left = point(forward.y, -forward.x);
    const p = this.player.pos.clone().addScaledVector(left, 1.07).addScaledVector(forward, -.55);
    const target = this.safePoint(p);
    if (target.distanceTo(this.player.pos) > .7) return target;
    return this.safePoint(this.player.pos.clone().addScaledVector(forward, -1));
  }

  private movePlayer(dt: number) {
    const held = (key: string) => Number(this.keys.has(key));
    this.yaw += (held("ArrowLeft") - held("ArrowRight")) * dt * 2.1;
    this.pitch = clamp(this.pitch + (held("ArrowUp") - held("ArrowDown")) * dt * 1.2, .13, 1.18);
    const direction = point(held("KeyD") - held("KeyA"), held("KeyS") - held("KeyW"));
    const mult = this.effectiveWalkSpeed();
    const step = (held("ShiftLeft") || held("ShiftRight") ? 14 : 9.8) * mult * dt;
    const player = this.player;
    if (!direction.lengthSq()) return player.advance(step) > .001;
    player.path = [];
    direction.normalize().rotateAround(point(0, 0), -this.yaw);
    const before = player.pos.clone();
    const next = player.pos.clone().addScaledVector(direction, step);
    bounds.clampPoint(next, next);
    for (const axis of ["x", "y"] as const) {
      const trial = player.pos.clone();
      trial[axis] = next[axis];
      if (!this.obstacles.some(box => crosses(player.pos, trial, box))) player.pos.copy(trial);
    }
    player.facing = Math.atan2(direction.x, direction.y);
    return before.distanceTo(player.pos) > .001;
  }

  private updateActors(dt: number, now: number) {
    const player = this.player, echo = this.echo;
    const goal = player.path.at(-1);
    const previousZ = player.pos.y;
    const moving = this.inputEnabled && this.movePlayer(dt);
    if (this.exit.crossed(previousZ, player.pos, moving, now)) this.callbacks.onExitToStreet?.();
    if (goal && !player.path.length && player.pos.equals(goal) &&
        this.stations.some(s => s.candidate.approach === goal)) {
      player.facing = Math.PI;
    }
    player.pose(dt, moving, this.height(player.pos));
    const shoulder = this.shoulder();
    const gap = echo.pos.distanceTo(shoulder);
    if (gap > .035 && (!echo.path.length || echo.path.at(-1)!.distanceTo(shoulder) > .16)) {
      echo.path = this.path(echo.pos, shoulder);
    }
    const following = echo.advance(Math.min(18 * this.effectiveWalkSpeed() * dt, gap * (1 - Math.exp(-12 * dt)))) > .005;
    if (!following || gap < 1.55) echo.facing = player.facing;
    echo.pose(dt, following, this.height(echo.pos));
    this.resident.pose(dt, false, this.height(this.resident.pos));
  }

  private updateCamera() {
    const camera = this.camera;
    if (this.inspectionAngle) {
      camera.clearViewOffset();
      const eyeY = 1.78;
      const cx = WIDTH / 2;
      if (this.inspectionAngle === "entry") {
        camera.position.set(cx, eyeY, DEPTH - 4.2);
        camera.lookAt(cx, 1.75, 4);
      } else if (this.inspectionAngle === "left") {
        camera.position.set(cx + 3.0, eyeY, 15.5);
        camera.lookAt(1.5, 1.75, 14.5);
      } else if (this.inspectionAngle === "right") {
        camera.position.set(cx - 3.0, eyeY, 15.5);
        camera.lookAt(WIDTH - 1.5, 1.75, 14.5);
      } else {
        camera.position.set(cx, eyeY, 15.5);
        camera.lookAt(cx, 1.75, DEPTH - 0.5);
      }
      camera.updateMatrixWorld();
      this.back.visible = this.south.visible = this.sides[0].visible = this.sides[1].visible = this.ceiling.visible = true;
      return;
    }
    const { x, y: z } = this.player.pos;
    const drawer = this.overlaysOpen && this.inputEnabled && !this.paused;
    const distance = drawer ? Math.max(9.5, this.distance) : this.distance;
    const horizontal = Math.cos(this.pitch) * distance;
    camera.position.set(x + Math.sin(this.yaw) * horizontal, 1.55 + Math.sin(this.pitch) * distance,
      z + Math.cos(this.yaw) * horizontal);
    camera.lookAt(x, 1.6 + Math.min(1.65, (distance - 6) * .21), z);
    // Shift the projection without rotating the walk controls or the picking ray.
    const w = this.host.clientWidth, h = this.host.clientHeight;
    if (drawer && w && h) {
      const offset = Math.min(484, w * .45) / 2;
      if (!camera.view?.enabled || camera.view.offsetX !== offset || camera.view.fullWidth !== w || camera.view.fullHeight !== h) {
        camera.setViewOffset(w, h, offset, 0, w, h);
      }
    } else if (camera.view?.enabled) camera.clearViewOffset();
    camera.updateMatrixWorld();
    this.back.visible = camera.position.z > .6;
    this.south.visible = camera.position.z < DEPTH - .2;
    this.sides[0].visible = camera.position.x > .2;
    this.sides[1].visible = camera.position.x < WIDTH - .2;
    this.ceiling.visible = camera.position.y < CEILING - .75;
  }

  private pick(e: PointerEvent) {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const ndc = point((e.clientX - rect.left) / rect.width * 2 - 1, 1 - (e.clientY - rect.top) / rect.height * 2);
    this.raycaster.setFromCamera(ndc, this.camera);
    const targets: THREE.Object3D[] = [];
    const collect = (obj: THREE.Object3D) => {
      if (obj instanceof THREE.Mesh) targets.push(obj);
    };
    this.stations.forEach(s => s.group.traverseVisible(collect));
    for (const actor of [this.echo, this.resident]) {
      if (actor.handle) actor.root.children.forEach(child => {
        if (child instanceof THREE.Mesh && !child.material.visible) targets.push(child);
      });
    }
    const hit = this.raycaster.intersectObjects(targets, false)[0];
    for (let obj: THREE.Object3D | null = hit?.object; obj; obj = obj.parent) {
      if (obj.userData.actor) return { actor: obj.userData.actor as string };
      if (obj.userData.station) return { station: obj.userData.station as string };
    }
    const floor = this.raycaster.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 1, 0)), new THREE.Vector3());
    if (floor && floor.x >= 0 && floor.x <= WIDTH && floor.z >= 0 && floor.z <= DEPTH) {
      return { floor: this.safePoint(point(floor.x, floor.z)) };
    }
    return {};
  }

  private click(e: PointerEvent) {
    const hit = this.pick(e);
    if (hit.actor === "echo") this.callbacks.onClickEcho();
    else if (hit.actor) this.callbacks.onClickNpc(hit.actor);
    else if (hit.station) {
      this.walkToStation(hit.station);
      this.callbacks.onSelectStation(hit.station);
    } else if (hit.floor) {
      this.player.path = this.path(this.player.pos, hit.floor);
      this.callbacks.onSelectStation(null);
    }
  }

  private drag?: { pointerId: number; x: number; y: number; moved: boolean };

  private cancelInput() {
    this.keys.clear();
    this.drag = undefined;
    this.renderer.domElement.style.cursor = "";
  }

  private bindEvents() {
    const options = { signal: this.events.signal };
    const canvas = this.renderer.domElement;
    const moveKeys = ["KeyW", "KeyA", "KeyS", "KeyD"];
    const controls = new Set([...moveKeys, "ShiftLeft", "ShiftRight", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]);
    window.addEventListener("keydown", e => {
      if (!this.inputEnabled || !controls.has(e.code) || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof HTMLElement && (e.target.isContentEditable || e.target.closest("input,textarea,select"))) return;
      if (e.code.startsWith("Arrow")) e.preventDefault();
      this.keys.add(e.code);
      if (moveKeys.includes(e.code)) this.player.path = [];
    }, options);
    window.addEventListener("keyup", e => this.keys.delete(e.code), options);
    window.addEventListener("blur", () => this.cancelInput(), options);
    canvas.addEventListener("pointerdown", e => {
      if (!this.inputEnabled || e.button !== 0 || this.drag) return;
      this.drag = { pointerId: e.pointerId, x: e.clientX, y: e.clientY, moved: false };
      canvas.setPointerCapture(e.pointerId);
    }, options);
    canvas.addEventListener("pointermove", e => {
      if (!this.inputEnabled) return;
      const drag = this.drag;
      if (drag) {
        if (drag.pointerId !== e.pointerId) return;
        const dx = e.clientX - drag.x, dy = e.clientY - drag.y;
        if (!drag.moved && Math.hypot(dx, dy) < 6) return;
        drag.moved = true;
        this.yaw -= dx * .0065;
        this.pitch = clamp(this.pitch + dy * .005, .13, 1.18);
        drag.x = e.clientX;
        drag.y = e.clientY;
        canvas.style.cursor = "grabbing";
      } else {
        const hit = this.pick(e);
        canvas.style.cursor = hit.actor || hit.station ? "pointer" : "";
      }
    }, options);
    canvas.addEventListener("pointerup", e => {
      const drag = this.drag;
      if (!drag || drag.pointerId !== e.pointerId) return;
      this.drag = undefined;
      canvas.style.cursor = "";
      if (this.inputEnabled && !drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 6) this.click(e);
    }, options);
    canvas.addEventListener("lostpointercapture", () => { this.drag = undefined; }, options);
    canvas.addEventListener("wheel", e => {
      if (!this.inputEnabled) return;
      e.preventDefault();
      this.distance = clamp(this.distance + e.deltaY * (e.deltaMode ? .28 : .012), 6, 22);
    }, { ...options, passive: false });
  }

  public setInputEnabled(enabled: boolean): void {
    this.inputEnabled = enabled;
    if (!enabled) this.cancelInput();
  }

  public setOverlayPaused(paused: boolean): void {
    this.paused = paused;
  }

  public setOverlaysOpen(open: boolean): void {
    this.overlaysOpen = open;
    this.updateCamera();
    this.stage.render();
  }

  teleportForTest(x: number, z: number, yaw?: number, dist?: number, pitch?: number) {
    this.placePlayer(x, z, yaw, dist, pitch);
  }

  private placePlayer(x: number, z: number, yaw = 0, distance = 13, pitch = .36) {
    this.cancelInput();
    this.exit.reset();
    this.player.path = [];
    this.echo.path = [];
    this.player.pos.copy(this.safePoint(point(x, z)));
    this.yaw = yaw;
    this.distance = clamp(distance, 6, 22);
    this.pitch = clamp(pitch, .13, 1.18);
    this.player.facing = this.echo.facing = yaw + Math.PI;
    this.player.root.rotation.y = this.echo.root.rotation.y = this.player.facing;
    this.echo.pos.copy(this.shoulder());
    this.updateActors(0, performance.now());
    this.updateCamera();
    this.updateNearbyTarget(performance.now());
    this.stage.render();
  }

  setInspectionCamera(angle: InteriorInspectionAngle | null) {
    this.inspectionAngle = angle;
    this.player.root.visible = !angle;
    this.echo.root.visible = !angle;
    this.updateCamera();
    this.stage.render();
  }

  getGeometryDiagnostics(): InteriorGeometryDiagnostics {
    const doorBox = new THREE.Box2(point(WIDTH / 2 - 2.2, DEPTH - 4.0), point(WIDTH / 2 + 2.2, DEPTH));
    const doorBlocked = this.obstacles.some((box) => box.intersectsBox(doorBox));
    const outOfBoundsObstacles = this.obstacles.filter(
      (box) => box.min.x < 0 || box.max.x > WIDTH || box.min.y < 0 || box.max.y > DEPTH,
    ).length;
    const floatingNpcs: string[] = [];
    for (const npc of this.artResult?.npcs ?? []) {
      const y = npc.position[1];
      if (y < -0.05 || y > 0.25) floatingNpcs.push(`${npc.id}@y=${y.toFixed(2)}`);
    }
    return {
      buildingId: this.buildingSpec?.id ?? null,
      templateKind: this.buildingSpec?.templateId ?? this.kind,
      usesArtHook: Boolean(this.artResult),
      drawCalls: this.renderer.info.render.calls,
      doorBlocked,
      floatingNpcs,
      outOfBoundsObstacles,
      npcCount: this.artResult ? this.artResult.npcs.length : 1,
    };
  }

  getDebugState() {
    return {
      castReady: !!(this.player.handle && this.echo.handle && (this.resident.handle || this.artResult)),
      kind: this.kind,
      buildingId: this.buildingSpec?.id ?? null,
      usesArtHook: Boolean(this.artResult),
      stationCount: this.stations.length,
      playerPos: [this.player.pos.x, this.player.pos.y],
      activeObjectiveId: this.guidance.target?.id ?? null,
    };
  }

  private frame = (now: number) => {
    if (this.disposed) return;
    this.raf = requestAnimationFrame(this.frame);
    if (this.paused) {
      this.lastTime = now;
      return;
    }
    const dt = clamp((now - this.lastTime) / 1000, 0, .3);
    this.lastTime = now;
    this.artResult?.update?.(now / 1000);
    this.updateActors(dt, now);
    this.updateCamera();
    this.updateNearbyTarget(now);
    this.stage.render();
  };

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    cancelAnimationFrame(this.raf);
    this.events.abort();
    this.resize.disconnect();
    this.artResult?.dispose?.();
    for (const w of this.artNpcWalkers) w.dispose();
    this.resident.dispose();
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
