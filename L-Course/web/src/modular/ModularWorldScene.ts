import * as THREE from "three";
import type {
  BuildingInteriorAnchor,
  DistrictBlueprint,
  FixtureAnchor,
  PlacedPiece,
} from "../../../contracts/types";
import { loadCast, type Cast } from "../arrival/cast";
import {
  buildCouncilWireframeArt,
  buildPrefabRoofMonument,
  buildRoadAndPlazaLinework,
  type WireframeMonumentRig,
} from "./CouncilWireframeArt";

export interface WorldCallbacks {
  onLocationChange: (buildingTitle: string | null) => void;
  onSelectFixture: (fixture: FixtureAnchor | null, accentColor: string | null) => void;
  onClickNpc?: (buildingTitle: string) => void;
  onClickEcho?: () => void;
}

const WALKABLE_FLOOR = new Set([
  "road.asphalt-straight",
  "road.sidewalk-slate",
  "road.plaza-hex",
  "floor.interior-tech",
  "floor.interior-warm",
]);

const BLOCKING_Y1 = new Set([
  "wall.concrete-cyber",
  "wall.titanium-panel",
  "wall.glass-facade",
  "wall.warm-stone",
  "equip.control-hub",
  "equip.server-rack",
  "equip.holo-console",
  "equip.lab-bench",
  "equip.medical-scanner",
  "equip.bookshelf",
  "prop.street-lamp",
  "prop.plaza-pillar",
]);

interface BuildingCutaway {
  buildingId: string;
  center: THREE.Vector3;
  roofs: THREE.Object3D[];
  signboards: THREE.Object3D[];
  uppers: THREE.Object3D[];
  walls: Array<{ obj: THREE.Object3D; normalX: number; normalZ: number }>;
  fasciaMats: THREE.MeshStandardMaterial[];
}

interface CastHandle {
  root: THREE.Group;
  pose: (phase: number, moving: boolean) => void;
  dispose: () => void;
}

function makeProceduralTileTexture(
  baseHex: string,
  lineHex: string,
  pattern: "road" | "grid" | "rack" | "panel" | "windows-dark" | "windows-light",
): THREE.CanvasTexture {
  const canvas = document.createElement("canvas");
  canvas.width = 256;
  canvas.height = 256;
  const ctx = canvas.getContext("2d")!;
  ctx.fillStyle = baseHex;
  ctx.fillRect(0, 0, 256, 256);

  if (pattern === "road") {
    ctx.strokeStyle = lineHex;
    ctx.lineWidth = 2;
    ctx.strokeRect(4, 4, 248, 248);
    ctx.fillStyle = lineHex;
    ctx.fillRect(124, 18, 8, 92);
    ctx.fillRect(124, 146, 8, 92);
  } else if (pattern === "grid") {
    ctx.strokeStyle = lineHex;
    ctx.lineWidth = 2;
    for (let i = 0; i <= 256; i += 64) {
      ctx.beginPath();
      ctx.moveTo(i, 0);
      ctx.lineTo(i, 256);
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(0, i);
      ctx.lineTo(256, i);
      ctx.stroke();
    }
  } else if (pattern === "rack") {
    ctx.fillStyle = "rgba(0,0,0,0.34)";
    for (let y = 18; y < 240; y += 26) {
      ctx.fillRect(18, y, 220, 14);
      ctx.fillStyle = lineHex;
      ctx.fillRect(28, y + 4, 22, 6);
      ctx.fillRect(58, y + 4, 10, 6);
      ctx.fillStyle = "rgba(0,0,0,0.34)";
    }
  } else if (pattern === "windows-dark") {
    // Layered Cyber City skyscraper window ribbons (L-Council night atmosphere)
    for (let row = 0; row < 8; row++) {
      const y = 12 + row * 30;
      ctx.fillStyle = "rgba(10, 16, 28, 0.72)";
      ctx.fillRect(10, y, 236, 16);
      for (let col = 0; col < 6; col++) {
        const seed = (row * 13 + col * 7) % 11;
        if (seed < 4) continue;
        ctx.fillStyle = seed === 9 ? "rgba(92, 225, 255, 0.55)" : "rgba(255, 206, 134, 0.42)";
        ctx.fillRect(16 + col * 38, y + 3, 28, 10);
      }
    }
  } else if (pattern === "windows-light") {
    for (let row = 0; row < 6; row++) {
      const y = 14 + row * 40;
      ctx.fillStyle = "rgba(148, 185, 218, 0.45)";
      ctx.fillRect(12, y, 232, 22);
      ctx.strokeStyle = "rgba(255,255,255,0.55)";
      ctx.lineWidth = 2;
      ctx.strokeRect(12, y, 232, 22);
    }
  } else {
    ctx.strokeStyle = lineHex;
    ctx.lineWidth = 3;
    ctx.strokeRect(6, 6, 244, 244);
    ctx.beginPath();
    ctx.moveTo(6, 128);
    ctx.lineTo(250, 128);
    ctx.stroke();
  }

  const tex = new THREE.CanvasTexture(canvas);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}

function makeSignboardTexture(
  title: string,
  powerState: "lit" | "dim" | "alert",
  accentHex: string,
  darkMode: boolean,
): THREE.CanvasTexture {
  const canvas = document.createElement("canvas");
  canvas.width = 512;
  canvas.height = 136;
  const ctx = canvas.getContext("2d")!;

  ctx.fillStyle = darkMode ? "#111b2a" : "#1c2742";
  ctx.fillRect(0, 0, 512, 136);

  const barColor = powerState === "lit" ? accentHex : powerState === "alert" ? "#FB7185" : "#64748B";
  ctx.fillStyle = barColor;
  ctx.fillRect(0, 0, 14, 136);

  ctx.strokeStyle = "rgba(255,255,255,0.22)";
  ctx.lineWidth = 3;
  ctx.strokeRect(2, 2, 508, 132);

  ctx.fillStyle = "#F8FAFC";
  const fontSize = title.length > 5 ? 42 : 52;
  ctx.font = `600 ${fontSize}px "PingFang TC", "Noto Sans TC", sans-serif`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(title, 266, 70, 452);

  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}

export class ModularWorldScene {
  private host: HTMLElement;
  private cb: WorldCallbacks;
  private renderer: THREE.WebGLRenderer;
  private scene: THREE.Scene;
  private camera: THREE.PerspectiveCamera;
  private worldGroup = new THREE.Group();
  private backdropGroup = new THREE.Group();
  private rainGroup = new THREE.Group();
  private avatarGroup = new THREE.Group();
  private echoGroup = new THREE.Group();
  private ambientLight: THREE.AmbientLight;
  private keyLight: THREE.DirectionalLight;
  private hemiLight: THREE.HemisphereLight;
  private avatarLight: THREE.PointLight;
  private skyMesh: THREE.Mesh | null = null;

  private castApi: Cast | null = null;
  private leadCast: CastHandle | null = null;
  private echoCast: CastHandle | null = null;
  private echoHitbox: THREE.Mesh | null = null;
  private echoTagSprite: THREE.Sprite | null = null;
  private overlaysOpen = false;
  private mentorGroup = new THREE.Group();
  private mentorHandles: CastHandle[] = [];
  private mentorHitboxes: THREE.Mesh[] = [];
  private currentOutfitId = "academy-cadet";
  private castReady = false;
  private walkPhase = 0;
  private isMovingNow = false;

  private blueprint: DistrictBlueprint | null = null;
  private darkMode = true;
  private timePhase: "morning" | "afternoon" | "dusk" | "night" = "night";
  private overlayPaused = false;
  private lastPausedRenderAt = 0;
  private stageCleared = false;
  private inputEnabled = true;
  private cellSize = 2.0;
  private walkableSet = new Set<string>();
  private blockedSet = new Set<string>();
  private floorMeshes: THREE.Object3D[] = [];
  private fixtureMeshes: THREE.Mesh[] = [];
  private solidWallMeshes: THREE.Object3D[] = [];
  private buildingCutaways = new Map<string, BuildingCutaway>();
  private hoveredFixtureMesh: THREE.Mesh | null = null;
  private selectedFixtureMesh: THREE.Mesh | null = null;
  private selectionOutline: THREE.LineSegments | null = null;

  // Live animated cyber elements (fault rack pulse, floating hologram, fiber power conduit)
  private faultRackMat: THREE.MeshStandardMaterial | null = null;
  private faultBeaconMat: THREE.MeshStandardMaterial | null = null;
  private holoSpinners: THREE.Mesh[] = [];
  private roofSpinners: THREE.Object3D[] = [];
  private fiberConduitMats: THREE.MeshStandardMaterial[] = [];
  private fiberPulseMesh: THREE.Mesh | null = null;
  private fiberPathPoints: THREE.Vector3[] = [];
  private rainLines: THREE.LineSegments | null = null;
  private wireframeRig: WireframeMonumentRig | null = null;
  private secondarySignboardMesh: THREE.Mesh | null = null;
  private secondaryBuildingTitle = "";

  // Player kinematic state
  private playerPos = new THREE.Vector3(16, 0, 16);
  private echoPos = new THREE.Vector3(14.8, 0, 17.2);
  private playerYaw = Math.PI;
  private pathQueue: THREE.Vector3[] = [];
  private keys = new Set<string>();
  private activeBuildingId: string | null = null;

  // Orbit camera state
  private camYaw = 0;
  private camPitch = 0.29;
  private camDistance = 7.8;
  private isDragging = false;
  private dragMoved = false;
  private lastPointer = { x: 0, y: 0 };

  private raycaster = new THREE.Raycaster();
  private pointerNdc = new THREE.Vector2();
  private rafId = 0;
  private lastTime = performance.now();
  private disposed = false;
  private textureLoader = new THREE.TextureLoader();

  constructor(host: HTMLElement, cb: WorldCallbacks) {
    this.host = host;
    this.cb = cb;

    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(
      48,
      Math.max(1, host.clientWidth) / Math.max(1, host.clientHeight),
      0.1,
      260,
    );

    this.renderer = new THREE.WebGLRenderer({ antialias: true, powerPreference: "high-performance" });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    this.renderer.setSize(host.clientWidth, host.clientHeight);
    this.renderer.shadowMap.enabled = true;
    this.renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping;
    this.renderer.toneMappingExposure = 1.1;
    host.appendChild(this.renderer.domElement);

    this.ambientLight = new THREE.AmbientLight(0x9fb8d4, 0.82);
    this.hemiLight = new THREE.HemisphereLight(0x8bbce6, 0x1a2436, 0.82);
    this.keyLight = new THREE.DirectionalLight(0xeef6ff, 1.0);
    this.keyLight.position.set(16, 30, 18);
    this.keyLight.castShadow = true;
    this.keyLight.shadow.mapSize.set(1024, 1024);

    this.avatarLight = new THREE.PointLight(0xffebd0, 0.55, 8);
    this.avatarLight.position.set(0, 2.2, 0);

    this.scene.add(
      this.ambientLight,
      this.hemiLight,
      this.keyLight,
      this.backdropGroup,
      this.worldGroup,
      this.mentorGroup,
      this.rainGroup,
      this.avatarGroup,
      this.echoGroup,
    );

    this.buildPlaceholderAvatar();
    this.mountLangGameCast();
    this.buildRain();
    this.applyTheme(true);
    this.bindEvents();
    this.loop();
  }

  private buildPlaceholderAvatar() {
    this.avatarGroup.clear();
    const coatMat = new THREE.MeshStandardMaterial({ color: 0x26354d, roughness: 0.55, metalness: 0.18 });
    const headMat = new THREE.MeshStandardMaterial({ color: 0xe8d9cc, roughness: 0.5 });
    const legs = new THREE.Mesh(
      new THREE.CylinderGeometry(0.18, 0.22, 0.72, 12),
      new THREE.MeshStandardMaterial({ color: 0x162032, roughness: 0.65 }),
    );
    legs.position.y = 0.36;
    const torso = new THREE.Mesh(new THREE.CylinderGeometry(0.24, 0.28, 0.72, 12), coatMat);
    torso.position.y = 1.04;
    const head = new THREE.Mesh(new THREE.SphereGeometry(0.21, 16, 14), headMat);
    head.position.y = 1.62;
    this.avatarGroup.add(legs, torso, head, this.avatarLight);
  }

  private async mountLangGameCast() {
    try {
      const cast = await loadCast();
      if (this.disposed) return;
      this.castApi = cast;
      const lead = this.buildLeadWithOutfit(this.currentOutfitId);
      const echo = cast.make(cast.restore(null, true), true);
      if (this.disposed || !lead) {
        lead?.dispose();
        echo.dispose();
        return;
      }
      echo.root.scale.setScalar(1.02);
      echo.root.traverse((o) => {
        if ((o as THREE.Mesh).isMesh) o.castShadow = true;
      });

      this.leadCast = lead;
      this.echoCast = echo;
      this.castReady = true;

      this.avatarGroup.clear();
      this.avatarGroup.add(lead.root, this.avatarLight);
      this.echoGroup.clear();
      this.echoGroup.add(echo.root);

      // Clickable invisible hitbox + subtle hover-only name tag on Echo
      const echoBox = new THREE.Mesh(
        new THREE.CylinderGeometry(0.45, 0.45, 1.8, 8),
        new THREE.MeshBasicMaterial({ visible: false }),
      );
      echoBox.position.y = 0.9;
      echoBox.userData = { kind: "echo" };
      this.echoGroup.add(echoBox);
      this.echoHitbox = echoBox;

      const echoTag = this.makeNpcTagSprite("共學夥伴 · Echo");
      echoTag.position.set(0, 2.02, 0);
      echoTag.scale.set(1.05, 0.28, 1);
      echoTag.visible = false;
      this.echoGroup.add(echoTag);
      this.echoTagSprite = echoTag;

      lead.pose(0, false);
      echo.pose(0, false);

      // Populate real 3D Mentor NPCs inside all currently loaded buildings!
      if (this.blueprint) {
        this.spawnBuildingMentors(this.blueprint);
      }
    } catch (err) {
      console.warn("LangGame character mount fallback:", err);
    }
  }

  private outfitSpec(outfitId: string): Record<string, unknown> {
    const map: Record<string, Record<string, unknown>> = {
      "academy-cadet": {
        jacket: "Cyber",
        trousers: "Tapered",
        fabric: "#24242f",
        bottom: "#21232c",
        accent: "#ffb326",
        bag: "None",
        glasses: "None",
      },
      "systems-architect": {
        jacket: "Trench",
        trousers: "Tapered",
        fabric: "#1c384a",
        bottom: "#151c26",
        accent: "#a3ff12",
        bag: "Satchel",
        glasses: "Square",
      },
      "ops-engineer": {
        jacket: "Bomber",
        trousers: "Cargo",
        fabric: "#3c5244",
        bottom: "#252b27",
        accent: "#f59e0b",
        bag: "Rucksack",
        glasses: "None",
      },
      "lab-researcher": {
        jacket: "Overcoat",
        trousers: "Tapered",
        fabric: "#d6e0eb",
        bottom: "#232c38",
        accent: "#fb923c",
        bag: "None",
        glasses: "Round",
      },
      "academic-scholar": {
        jacket: "Trench",
        trousers: "Pleated",
        fabric: "#33264d",
        bottom: "#1e1a2b",
        accent: "#c084fc",
        bag: "Satchel",
        glasses: "Round",
      },
      "design-craftsman": {
        jacket: "Bomber",
        trousers: "Wide",
        fabric: "#3a3542",
        bottom: "#202028",
        accent: "#f472b6",
        bag: "Satchel",
        glasses: "None",
      },
      "language-fellow": {
        jacket: "Overcoat",
        trousers: "Tapered",
        fabric: "#244366",
        bottom: "#1a2230",
        accent: "#60a5fa",
        bag: "Satchel",
        glasses: "None",
      },
    };
    return map[outfitId] ?? map["academy-cadet"];
  }

  private buildLeadWithOutfit(outfitId: string): CastHandle | null {
    if (!this.castApi) return null;
    const base = this.castApi.restore(null, false);
    const spec = this.outfitSpec(outfitId);
    const look = this.castApi.restore({ ...base, ...spec }, false);
    const handle = this.castApi.make(look, false);
    handle.root.scale.setScalar(1.06);
    handle.root.traverse((o) => {
      if ((o as THREE.Mesh).isMesh) o.castShadow = true;
    });
    return handle;
  }

  private makeNpcTagSprite(name: string): THREE.Sprite {
    const canvas = document.createElement("canvas");
    canvas.width = 320;
    canvas.height = 72;
    const ctx = canvas.getContext("2d")!;
    // Minimal borderless subtle dark scrim — ZERO loud glowing capsule border!
    const grad = ctx.createLinearGradient(24, 0, 296, 0);
    grad.addColorStop(0, "rgba(10, 15, 24, 0)");
    grad.addColorStop(0.18, "rgba(10, 15, 24, 0.72)");
    grad.addColorStop(0.82, "rgba(10, 15, 24, 0.72)");
    grad.addColorStop(1, "rgba(10, 15, 24, 0)");
    ctx.fillStyle = grad;
    ctx.fillRect(24, 16, 272, 40);
    ctx.fillStyle = "#E2E8F0";
    ctx.font = '600 24px "PingFang TC", "Noto Sans TC", sans-serif';
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(name, 160, 36);
    const tex = new THREE.CanvasTexture(canvas);
    tex.colorSpace = THREE.SRGBColorSpace;
    const sprite = new THREE.Sprite(
      new THREE.SpriteMaterial({ map: tex, transparent: true, depthTest: true }),
    );
    sprite.scale.set(1.22, 0.28, 1);
    return sprite;
  }

  private clearBuildingMentors() {
    for (const h of this.mentorHandles) h.dispose();
    this.mentorHandles = [];
    this.mentorHitboxes = [];
    this.mentorGroup.clear();
  }

  private spawnBuildingMentors(bp: DistrictBlueprint) {
    this.clearBuildingMentors();
    if (!this.castApi) return;
    const cs = bp.cellSizeM || 2.0;

    const mentorMeta = (bTitle: string, districtId: string) => {
      if (bTitle === "容器機房") {
        return {
          name: "導師 · 小羽",
          jacket: "Bomber",
          hair: "Ponytail",
          hairColour: "#334155",
          fabric: "#22444d",
          accent: "#2dd4bf",
          glasses: "None",
        };
      }
      if (bTitle === "自癒實驗室") {
        return {
          name: "導師 · 阿凱",
          jacket: "Bomber",
          hair: "Undercut",
          hairColour: "#2d2622",
          fabric: "#4a392b",
          accent: "#f59e0b",
          glasses: "None",
        };
      }
      if (districtId === "kuberay-campaign") {
        return {
          name: "導師 · 陳曜",
          jacket: "Overcoat",
          hair: "Sweep",
          hairColour: "#64748b",
          fabric: "#263c59",
          accent: "#38bdf8",
          glasses: "Round",
        };
      }
      if (districtId === "robotics-control") {
        return {
          name: "導師 · 周衡",
          jacket: "Overcoat",
          hair: "Sweep",
          hairColour: "#334155",
          fabric: "#d5dde8",
          accent: "#fb923c",
          glasses: "Square",
        };
      }
      return {
        name: "導師 · 林深",
        jacket: "Trench",
        hair: "Sweep",
        hairColour: "#cbd5e1",
        fabric: "#25405c",
        accent: "#38bdf8",
        glasses: "Square",
      };
    };

    const base = this.castApi.restore(null, false);
    for (const b of bp.buildings) {
      const m = mentorMeta(b.title, bp.districtId);
      const look = this.castApi.restore(
        {
          ...base,
          age: "Middle-aged",
          jacket: m.jacket,
          trousers: "Tapered",
          hair: m.hair,
          hairColour: m.hairColour,
          fabric: m.fabric,
          bottom: "#161d29",
          accent: m.accent,
          glasses: m.glasses,
          bag: "None",
        },
        false,
      );
      const handle = this.castApi.make(look, false);
      handle.root.scale.setScalar(1.04);
      handle.root.traverse((o) => {
        if ((o as THREE.Mesh).isMesh) o.castShadow = true;
      });
      handle.pose(0, false);

      // Stand neatly beside the central holo-console, facing the doorway!
      const cx = b.interiorCenter[0] * cs;
      const cz = b.interiorCenter[1] * cs;
      const doorX = b.doorCell[0] * cs;
      const doorZ = b.doorCell[1] * cs;
      const dx = doorX - cx;
      const dz = doorZ - cz;
      const len = Math.hypot(dx, dz) || 1;
      const ndx = dx / len;
      const ndz = dz / len;
      // Offset 1.25m behind/beside console toward left-back corner so doorway & racks stay 100% clear
      const sideX = -ndz;
      const sideZ = ndx;
      const mx = cx - ndx * 0.9 + sideX * 1.15;
      const mz = cz - ndz * 0.9 + sideZ * 1.15;

      const holder = new THREE.Group();
      holder.position.set(mx, 0, mz);
      holder.rotation.y = Math.atan2(ndx, ndz);
      holder.add(handle.root);

      const tag = this.makeNpcTagSprite(m.name);
      tag.position.set(0, 2.18, 0);
      tag.scale.set(1.08, 0.3, 1);
      tag.userData = { buildingId: b.buildingId, isMentorTag: true };
      tag.visible = false;
      holder.add(tag);

      const hit = new THREE.Mesh(
        new THREE.CylinderGeometry(0.52, 0.52, 1.9, 8),
        new THREE.MeshBasicMaterial({ visible: false }),
      );
      hit.position.y = 0.95;
      hit.userData = { kind: "npc", buildingTitle: b.title };
      holder.add(hit);

      this.mentorGroup.add(holder);
      this.mentorHandles.push(handle);
      this.mentorHitboxes.push(hit);
    }
  }

  public isCastReady(): boolean {
    return this.castReady;
  }

  private buildRain() {
    const count = 260;
    const positions = new Float32Array(count * 6);
    for (let i = 0; i < count; i++) {
      const x = (Math.random() - 0.5) * 44;
      const y = Math.random() * 18 + 1;
      const z = (Math.random() - 0.5) * 44;
      positions[i * 6] = x;
      positions[i * 6 + 1] = y;
      positions[i * 6 + 2] = z;
      positions[i * 6 + 3] = x - 0.08;
      positions[i * 6 + 4] = y - 0.65;
      positions[i * 6 + 5] = z;
    }
    const geo = new THREE.BufferGeometry();
    geo.setAttribute("position", new THREE.BufferAttribute(positions, 3));
    const mat = new THREE.LineBasicMaterial({
      color: 0x94c5eb,
      transparent: true,
      opacity: 0.16,
    });
    this.rainLines = new THREE.LineSegments(geo, mat);
    this.rainGroup.add(this.rainLines);
  }

  private loadTextureWithFallback(
    mat: THREE.MeshStandardMaterial | THREE.MeshBasicMaterial,
    primaryPath: string,
    fallbackPath?: string,
    repeatX = 1,
    repeatY = 1,
  ) {
    const applyTex = (tex: THREE.Texture) => {
      if (this.disposed) {
        tex.dispose();
        return;
      }
      tex.wrapS = THREE.RepeatWrapping;
      tex.wrapT = THREE.RepeatWrapping;
      tex.repeat.set(repeatX, repeatY);
      tex.colorSpace = THREE.SRGBColorSpace;
      mat.map = tex;
      mat.needsUpdate = true;
    };
    this.textureLoader.load(
      `/art-assets/${primaryPath}`,
      applyTex,
      undefined,
      () => {
        if (fallbackPath) {
          this.textureLoader.load(`/art-assets/${fallbackPath}`, applyTex, undefined, () => {});
        }
      },
    );
  }

  public setInputEnabled(enabled: boolean) {
    this.inputEnabled = enabled;
    if (!enabled) {
      this.keys.clear();
      this.pathQueue = [];
      this.isDragging = false;
    }
  }

  public setStageCleared(cleared: boolean) {
    this.stageCleared = cleared;
    // Keep the server rack chassis realistic dark gunmetal — ONLY update sleek status LED strips & beacon!
    if (this.faultRackMat) {
      this.faultRackMat.emissive.set(cleared ? "#000000" : "#7F1D1D");
      this.faultRackMat.emissiveIntensity = cleared ? 0.0 : 0.08;
    }
    if (this.faultBeaconMat) {
      const col = new THREE.Color(cleared ? "#22C55E" : "#EF4444");
      this.faultBeaconMat.color.copy(col);
      this.faultBeaconMat.emissive.copy(col);
      this.faultBeaconMat.emissiveIntensity = cleared ? 0.75 : 1.1;
    }
    for (const h of this.holoSpinners) {
      const mat = h.material as THREE.MeshBasicMaterial;
      mat.color.set(cleared ? "#A3FF12" : "#FB7185");
    }
    for (const fm of this.fiberConduitMats) {
      const col = new THREE.Color(cleared ? "#A3FF12" : this.darkMode ? "#263447" : "#9FB0C4");
      fm.color.copy(col);
      fm.emissive.copy(col);
      fm.emissiveIntensity = cleared ? 0.98 : 0.06;
    }
    if (this.fiberPulseMesh) {
      this.fiberPulseMesh.visible = cleared;
    }
    if (this.blueprint && this.blueprint.buildings[1]) {
      const b1 = this.blueprint.buildings[1];
      const cut = this.buildingCutaways.get(b1.buildingId);
      if (cut) {
        const col = new THREE.Color(cleared ? "#A3FF12" : this.darkMode ? "#475569" : "#94A3B8");
        for (const m of cut.fasciaMats) {
          m.color.copy(col);
          m.emissive.copy(col);
          m.emissiveIntensity = this.darkMode ? (cleared ? 0.72 : 0.08) : 0.0;
        }
      }
      if (this.secondarySignboardMesh && this.secondaryBuildingTitle) {
        const tex = makeSignboardTexture(
          this.secondaryBuildingTitle,
          cleared ? "lit" : "dim",
          "#A3FF12",
          this.darkMode,
        );
        const mats = this.secondarySignboardMesh.material as THREE.MeshStandardMaterial[];
        if (Array.isArray(mats) && mats[4] && mats[5]) {
          mats[4].map = tex;
          mats[5].map = tex;
          mats[4].needsUpdate = true;
          mats[5].needsUpdate = true;
        }
      }
    }
  }

  public applyTheme(isDark: boolean) {
    const changed = this.darkMode !== isDark;
    this.darkMode = isDark;
    this.rainGroup.visible = isDark && !this.activeBuildingId;

    if (isDark) {
      this.scene.background = new THREE.Color(0x0a101c);
      this.scene.fog = new THREE.FogExp2(0x0a101c, 0.0175);
      this.ambientLight.color.setHex(0x94aec9);
      this.ambientLight.intensity = 0.78;
      this.hemiLight.color.setHex(0x6e9ec9);
      this.hemiLight.groundColor.setHex(0x162030);
      this.hemiLight.intensity = 0.76;
      this.keyLight.color.setHex(0xd8e8fa);
      this.keyLight.intensity = 0.88;
    } else {
      this.scene.background = new THREE.Color(0xdce6f2);
      this.scene.fog = new THREE.FogExp2(0xdce6f2, 0.017);
      this.ambientLight.color.setHex(0xffffff);
      this.ambientLight.intensity = 1.02;
      this.hemiLight.color.setHex(0xf8fafc);
      this.hemiLight.groundColor.setHex(0xb2c0d2);
      this.hemiLight.intensity = 0.92;
      this.keyLight.color.setHex(0xfffbeb);
      this.keyLight.intensity = 1.1;
    }

    this.buildCyberCityBackdrop();
    if (changed && this.blueprint) {
      const prevSelectedId = this.selectedFixtureMesh?.userData.fixture?.id as string | undefined;
      this.loadBlueprint(this.blueprint, { preservePose: true });
      if (prevSelectedId) this.selectFixtureById(prevSelectedId);
    }
  }

  private buildCyberCityBackdrop() {
    if (this.wireframeRig) {
      this.wireframeRig.dispose();
      this.wireframeRig = null;
    }
    this.backdropGroup.clear();
    const center = this.blueprint
      ? new THREE.Vector3(
          (this.blueprint.gridWidth * this.cellSize) / 2,
          0,
          (this.blueprint.gridDepth * this.cellSize) / 2,
        )
      : new THREE.Vector3(16, 0, 16);

    // 1. Subdued 360° Skybox — low-contrast atmospheric canvas so fine-line monuments & foreground doorway shine
    const skyMat = new THREE.MeshBasicMaterial({
      color: this.darkMode ? 0x5c728e : 0xf0f5fb,
      side: THREE.BackSide,
      fog: false,
    });
    this.loadTextureWithFallback(
      skyMat,
      this.darkMode ? "skies/sky-cyber-night-rich.png" : "skies/sky-solarpunk-day-rich.png",
      this.darkMode ? "skies/sky-night.png" : "skies/sky-afternoon.png",
    );
    const sky = new THREE.Mesh(new THREE.SphereGeometry(165, 48, 24), skyMat);
    sky.position.set(center.x, 8, center.z);
    this.skyMesh = sky;
    this.backdropGroup.add(sky);

    // 2. L-Council Procedural Fine-Line Architectural Monuments framing the focal tower skyline!
    const isMedical = this.blueprint?.districtId === "medical-imaging";
    const b0 = this.blueprint?.buildings[0];
    const focalTowerCenter = b0
      ? new THREE.Vector3(b0.interiorCenter[0] * this.cellSize, 0, b0.interiorCenter[1] * this.cellSize)
      : center.clone();
    const rig = buildCouncilWireframeArt({
      center,
      focalTowerCenter,
      darkMode: this.darkMode,
      accentHex: this.blueprint?.accentColor ?? "#A3FF12",
      isMedical,
    });
    this.wireframeRig = rig;
    this.backdropGroup.add(rig.group);

    // 3. Clean surrounding ground plane
    const apron = new THREE.Mesh(
      new THREE.PlaneGeometry(320, 320),
      new THREE.MeshStandardMaterial({
        color: this.darkMode ? 0x0a101c : 0xd3dde9,
        roughness: this.darkMode ? 0.55 : 0.92,
        metalness: this.darkMode ? 0.12 : 0.02,
      }),
    );
    apron.rotation.x = -Math.PI / 2;
    apron.position.set(center.x, -0.08, center.z);
    this.backdropGroup.add(apron);
  }

  private clearSelectionOutline() {
    if (this.selectionOutline) {
      this.worldGroup.remove(this.selectionOutline);
      this.selectionOutline.geometry.dispose();
      (this.selectionOutline.material as THREE.Material).dispose();
      this.selectionOutline = null;
    }
    if (this.selectedFixtureMesh) {
      const m = this.selectedFixtureMesh.material as THREE.MeshStandardMaterial;
      m.emissiveIntensity = this.selectedFixtureMesh.userData.baseEmissive ?? 0.2;
      this.selectedFixtureMesh = null;
    }
  }

  public selectFixtureById(fixtureId: string | null) {
    this.clearSelectionOutline();
    if (!fixtureId) {
      this.cb.onSelectFixture(null, null);
      return;
    }
    const target = this.fixtureMeshes.find((m) => m.userData.fixture?.id === fixtureId) ?? null;
    if (!target) return;
    this.highlightSelectedMesh(target);
  }

  private highlightSelectedMesh(mesh: THREE.Mesh) {
    this.clearSelectionOutline();
    this.selectedFixtureMesh = mesh;
    const mat = mesh.material as THREE.MeshStandardMaterial;
    mat.emissiveIntensity = 0.65;

    const accentHex = (mesh.userData.accentColor as string) || "#38BDF8";
    const edges = new THREE.EdgesGeometry(mesh.geometry);
    const lineMat = new THREE.LineBasicMaterial({ color: new THREE.Color(accentHex) });
    const outline = new THREE.LineSegments(edges, lineMat);
    outline.position.copy(mesh.position);
    outline.scale.setScalar(1.045);
    this.worldGroup.add(outline);
    this.selectionOutline = outline;

    const fixture = mesh.userData.fixture as FixtureAnchor | undefined;
    this.cb.onSelectFixture(fixture ?? null, accentHex);
  }

  public loadBlueprint(bp: DistrictBlueprint, options?: { preservePose?: boolean }) {
    const prevPos = this.playerPos.clone();
    const prevEcho = this.echoPos.clone();
    const prevYaw = this.playerYaw;
    const prevCamYaw = this.camYaw;
    const prevCamPitch = this.camPitch;
    const prevCamDist = this.camDistance;

    this.blueprint = bp;
    this.cellSize = bp.cellSizeM || 2.0;
    this.worldGroup.clear();
    this.floorMeshes = [];
    this.fixtureMeshes = [];
    this.solidWallMeshes = [];
    this.buildingCutaways.clear();
    this.walkableSet.clear();
    this.blockedSet.clear();
    this.selectionOutline = null;
    this.selectedFixtureMesh = null;
    this.hoveredFixtureMesh = null;
    this.faultRackMat = null;
    this.faultBeaconMat = null;
    this.holoSpinners = [];
    this.roofSpinners = [];
    this.fiberConduitMats = [];
    this.fiberPulseMesh = null;
    this.fiberPathPoints = [];
    this.secondarySignboardMesh = null;
    this.secondaryBuildingTitle = bp.buildings[1]?.title ?? "";

    if (!options?.preservePose) {
      this.pathQueue = [];
      this.cb.onSelectFixture(null, null);
    }

    // Shared Pack A Seamless PBR Materials (auto-loaded from Astra's 64-asset library!)
    const roadMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xbecde0 : 0xd5dfec,
      map: makeProceduralTileTexture(
        this.darkMode ? "#1f2b3d" : "#b3c0d1",
        this.darkMode ? "rgba(148,176,208,0.28)" : "rgba(255,255,255,0.45)",
        "road",
      ),
      roughness: this.darkMode ? 0.28 : 0.7,
      metalness: this.darkMode ? 0.24 : 0.05,
    });
    if (this.darkMode) this.loadTextureWithFallback(roadMat, "textures/tex-road-asphalt-wet.png");

    const sidewalkMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xcad7e8 : 0xe2e9f2,
      map: makeProceduralTileTexture(
        this.darkMode ? "#2a384f" : "#c5d1df",
        this.darkMode ? "rgba(186,206,228,0.24)" : "rgba(71,85,105,0.2)",
        "grid",
      ),
      roughness: this.darkMode ? 0.45 : 0.72,
      metalness: this.darkMode ? 0.16 : 0.04,
    });
    if (this.darkMode) this.loadTextureWithFallback(sidewalkMat, "textures/tex-sidewalk-slate.png");

    const plazaMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xc2d4e8 : 0xe4ebf4,
      map: makeProceduralTileTexture(
        this.darkMode ? "#26354a" : "#cdd8e6",
        this.darkMode ? "rgba(92,225,255,0.18)" : "rgba(58,75,176,0.16)",
        "grid",
      ),
      roughness: this.darkMode ? 0.36 : 0.65,
      metalness: this.darkMode ? 0.2 : 0.06,
    });
    if (this.darkMode) this.loadTextureWithFallback(plazaMat, "textures/tex-plaza-hex.png");

    const floorTechMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xd2deec : 0xeef3f9,
      map: makeProceduralTileTexture(
        this.darkMode ? "#303d52" : "#dfe6f0",
        this.darkMode ? "rgba(255,214,153,0.26)" : "rgba(58,75,176,0.16)",
        "grid",
      ),
      roughness: 0.42,
      metalness: 0.18,
    });
    if (this.darkMode) this.loadTextureWithFallback(floorTechMat, "textures/tex-interior-floor-tech.png");

    const wallMetalMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xb4c6dc : 0xf1f5fa,
      map: makeProceduralTileTexture(
        this.darkMode ? "#2d3b52" : "#e8eef5",
        this.darkMode ? "rgba(166,194,224,0.3)" : "rgba(71,85,105,0.24)",
        "panel",
      ),
      roughness: this.darkMode ? 0.52 : 0.72,
      metalness: this.darkMode ? 0.32 : 0.06,
    });
    this.loadTextureWithFallback(
      wallMetalMat,
      this.darkMode ? "textures/tex-wall-titanium-panel.png" : "textures/tex-wall-warm-architectural.png",
    );

    const wallStoneMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xcad6e4 : 0xf7f9fc,
      map: makeProceduralTileTexture(
        this.darkMode ? "#3a4a60" : "#eef2f7",
        this.darkMode ? "rgba(203,213,225,0.28)" : "rgba(100,116,139,0.24)",
        "panel",
      ),
      roughness: 0.7,
      metalness: 0.06,
    });
    this.loadTextureWithFallback(wallStoneMat, "textures/tex-wall-warm-architectural.png");

    const roofMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xaabbd0 : 0xe5ecf4,
      map: makeProceduralTileTexture(
        this.darkMode ? "#232f42" : "#d8e1ec",
        this.darkMode ? "rgba(148,163,184,0.22)" : "rgba(100,116,139,0.22)",
        "panel",
      ),
      roughness: 0.7,
      metalness: 0.2,
    });
    if (this.darkMode) this.loadTextureWithFallback(roofMat, "textures/tex-roof-industrial.png");

    const upperTowerMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0x8da4be : 0xe9eef5,
      map: this.darkMode
        ? makeProceduralTileTexture("#182336", "#5ce1ff", "windows-dark")
        : makeProceduralTileTexture("#e4eaf2", "rgba(100,116,139,0.22)", "panel"),
      roughness: this.darkMode ? 0.55 : 0.78,
      metalness: this.darkMode ? 0.28 : 0.04,
    });
    if (this.darkMode) {
      this.loadTextureWithFallback(
        upperTowerMat,
        "textures/tex-facade-cyber-windows.png",
        "textures/tex-wall-glass-facade.png",
        2,
        1,
      );
    } else {
      this.loadTextureWithFallback(upperTowerMat, "textures/tex-wall-warm-architectural.png", undefined, 2, 1);
    }

    const wallGlassMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0x5d8eb8 : 0x8bb0d1,
      roughness: 0.18,
      metalness: 0.38,
      transparent: true,
      opacity: 0.48,
    });

    const fixtureLookup = new Map<string, { fixture: FixtureAnchor; bldg: BuildingInteriorAnchor }>();
    const buildingById = new Map<string, BuildingInteriorAnchor>();
    const cs = this.cellSize;

    bp.buildings.forEach((b, idx) => {
      buildingById.set(b.buildingId, b);
      const cut: BuildingCutaway = {
        buildingId: b.buildingId,
        center: new THREE.Vector3(b.interiorCenter[0] * cs, 0, b.interiorCenter[1] * cs),
        roofs: [],
        signboards: [],
        uppers: [],
        walls: [],
        fasciaMats: [],
      };
      this.buildingCutaways.set(b.buildingId, cut);

      for (const f of b.fixtures) {
        fixtureLookup.set(`${f.cell[0]},${f.cell[1]}`, { fixture: f, bldg: b });
      }

      // Warm welcoming interior lighting pouring out through the open doorway (illuminates brushed metallic racks cleanly!)
      const warmLight = new THREE.PointLight(0xdce8f8, this.darkMode ? 3.8 : 1.2, 16);
      warmLight.position.set(b.interiorCenter[0] * cs, 3.1, b.interiorCenter[1] * cs);
      this.worldGroup.add(warmLight);

      // Stepped multi-story Cyber Tower superstructure (smoothly cutaway when walking inside!)
      this.buildSteppedSuperstructure(b, idx, cs, upperTowerMat, roofMat, cut);
    });

    let rackCounter = 0;
    for (const p of bp.pieces) {
      const wx = p.x * cs;
      const wz = p.z * cs;
      const k2 = `${p.x},${p.z}`;
      if (p.y === 0 && WALKABLE_FLOOR.has(p.pieceId)) this.walkableSet.add(k2);
      if (p.y === 1 && BLOCKING_Y1.has(p.pieceId)) this.blockedSet.add(k2);

      this.spawnPieceMesh(p, wx, wz, cs, {
        roadMat,
        sidewalkMat,
        plazaMat,
        floorTechMat,
        wallMetalMat,
        wallStoneMat,
        roofMat,
        wallGlassMat,
        buildingById,
        fixtureLookup,
        isFaultRack: () => {
          const isPrimaryBldg = p.buildingId === bp.buildings[0]?.buildingId;
          if (!isPrimaryBldg) return false;
          rackCounter += 1;
          return rackCounter === 2;
        },
        isSecondarySign: p.buildingId === bp.buildings[1]?.buildingId,
      });
    }

    // Add Cyber Streetlamps + Architectural Road/Plaza Linework + Live Fiber-Optic Power Conduit
    this.buildStreetAtmosphereAndFiber(bp, cs);
    const roadLines = buildRoadAndPlazaLinework(bp, cs, this.darkMode, bp.accentColor);
    this.worldGroup.add(roadLines);

    if (options?.preservePose) {
      this.playerPos.copy(prevPos);
      this.echoPos.copy(prevEcho);
      this.playerYaw = prevYaw;
      this.camYaw = prevCamYaw;
      this.camPitch = prevCamPitch;
      this.camDistance = prevCamDist;
    } else {
      this.playerPos.set(bp.spawnCell[0] * cs, 0, bp.spawnCell[1] * cs);
      this.echoPos.set(this.playerPos.x - 1.05, 0, this.playerPos.z + 0.85);
      this.playerYaw = Math.PI;
      this.camYaw = 0;
      this.camPitch = 0.2;
      this.camDistance = bp.layoutPreset === "central-plaza" ? 11.4 : 8.2;
      this.activeBuildingId = null;
      this.cb.onLocationChange(null);
    }

    this.avatarGroup.position.copy(this.playerPos);
    this.avatarGroup.rotation.y = this.playerYaw;
    this.echoGroup.position.copy(this.echoPos);
    this.echoGroup.rotation.y = this.playerYaw;

    this.buildCyberCityBackdrop();
    this.spawnBuildingMentors(bp);
    this.setStageCleared(this.stageCleared);
    this.updateLocationCheck();
    this.updateCutaways();
  }

  private buildSteppedSuperstructure(
    b: BuildingInteriorAnchor,
    index: number,
    cs: number,
    upperMat: THREE.MeshStandardMaterial,
    roofMat: THREE.MeshStandardMaterial,
    cut: BuildingCutaway,
  ) {
    const cx = b.interiorCenter[0] * cs;
    const cz = b.interiorCenter[1] * cs;
    const isFocal = index === 0;
    const isSecondary = index === 1;

    // 1. Restrained architectural cornice trim — NEVER brighter than the open doorway or #A3FF12 conduit!
    const isLit = isFocal || (isSecondary && this.stageCleared) || (index > 1 && b.powerState === "lit");
    const accentHex = !this.darkMode
      ? "#94A3B8"
      : isSecondary && this.stageCleared
        ? "#A3FF12"
        : isLit
          ? "#38BDF8"
          : "#334155";
    const fasciaColor = new THREE.Color(accentHex);
    const fasciaMat = new THREE.MeshStandardMaterial({
      color: fasciaColor,
      emissive: fasciaColor,
      emissiveIntensity: !this.darkMode ? 0.0 : isSecondary && this.stageCleared ? 0.72 : isLit ? 0.2 : 0.06,
      roughness: 0.45,
    });
    cut.fasciaMats.push(fasciaMat);

    const span = 5 * cs;
    const fasciaGroup = new THREE.Group();
    const northTrim = new THREE.Mesh(new THREE.BoxGeometry(span, 0.1, 0.12), fasciaMat);
    northTrim.position.set(cx, 2.98, cz - span / 2);
    const southTrim = new THREE.Mesh(new THREE.BoxGeometry(span, 0.1, 0.12), fasciaMat);
    southTrim.position.set(cx, 2.98, cz + span / 2);
    const eastTrim = new THREE.Mesh(new THREE.BoxGeometry(0.12, 0.1, span), fasciaMat);
    eastTrim.position.set(cx + span / 2, 2.98, cz);
    const westTrim = new THREE.Mesh(new THREE.BoxGeometry(0.12, 0.1, span), fasciaMat);
    westTrim.position.set(cx - span / 2, 2.98, cz);
    fasciaGroup.add(northTrim, southTrim, eastTrim, westTrim);
    this.worldGroup.add(fasciaGroup);
    cut.uppers.push(fasciaGroup);

    // 2. Stepped architectural upper tier + UNIQUE fine-line roof monument per building prefab!
    const upperGroup = new THREE.Group();
    const upperW = isFocal ? 7.2 : 6.4;
    const upperH = isFocal ? 4.2 : 2.1 + (index % 2) * 1.1;
    const upperBody = new THREE.Mesh(new THREE.BoxGeometry(upperW, upperH, upperW), upperMat);
    upperBody.position.set(cx, 3.04 + upperH / 2, cz);
    upperBody.castShadow = true;
    upperGroup.add(upperBody);

    // Subtle crisp architectural hairline edges & mid-level datum line harmonizing buildings with L-Council world
    const upperWire = new THREE.LineSegments(
      new THREE.EdgesGeometry(upperBody.geometry),
      new THREE.LineBasicMaterial({
        color: this.darkMode ? 0x67e8f9 : 0x4f63c4,
        transparent: true,
        opacity: this.darkMode ? 0.28 : 0.22,
      }),
    );
    upperWire.position.copy(upperBody.position);
    upperGroup.add(upperWire);

    // Ground-floor architectural corner verticals + upper cornice frame (NEVER crosses open doorway!)
    const groundWirePts: number[] = [];
    const hs = (5 * cs) / 2 + 0.04;
    const topY = 2.82;
    // Upper perimeter hairline strictly above the doorway lintel
    groundWirePts.push(cx - hs, topY, cz - hs, cx + hs, topY, cz - hs);
    groundWirePts.push(cx + hs, topY, cz - hs, cx + hs, topY, cz + hs);
    groundWirePts.push(cx + hs, topY, cz + hs, cx - hs, topY, cz + hs);
    groundWirePts.push(cx - hs, topY, cz + hs, cx - hs, topY, cz - hs);
    // Crisp vertical architectural corner rails at the 4 building corners
    for (const sx of [-hs, hs]) {
      for (const sz of [-hs, hs]) {
        groundWirePts.push(cx + sx, 0.04, cz + sz, cx + sx, topY, cz + sz);
      }
    }
    const groundWireGeo = new THREE.BufferGeometry();
    groundWireGeo.setAttribute("position", new THREE.Float32BufferAttribute(groundWirePts, 3));
    upperGroup.add(
      new THREE.LineSegments(
        groundWireGeo,
        new THREE.LineBasicMaterial({
          color: this.darkMode ? 0x5ce1ff : 0x475569,
          transparent: true,
          opacity: this.darkMode ? 0.24 : 0.2,
        }),
      ),
    );

    const upperCap = new THREE.Mesh(new THREE.BoxGeometry(upperW + 0.25, 0.2, upperW + 0.25), roofMat);
    upperCap.position.set(cx, 3.04 + upperH + 0.1, cz);
    upperGroup.add(upperCap);

    // Distinct procedural fine-line rooftop monument per building (Hyperboloid Spire / Cooling Stacks / Arch Bridge / Geodesic Dome)
    const monument = buildPrefabRoofMonument({
      prefab: b.prefab,
      index,
      cx,
      cz,
      baseY: 3.04 + upperH + 0.22,
      darkMode: this.darkMode,
      accentHex: this.blueprint?.accentColor ?? "#A3FF12",
    });
    upperGroup.add(monument.group);
    if (monument.spinner) {
      this.roofSpinners.push(monument.spinner);
    }

    // Restrained dark-mode architectural corner ribs on focal tower (25% dimmer so doorway & fine lines lead)
    if (isFocal && this.darkMode) {
      const stripGeo = new THREE.BoxGeometry(0.08, upperH - 0.6, 0.08);
      const softRibMat = new THREE.MeshStandardMaterial({
        color: 0x38bdf8,
        emissive: 0x38bdf8,
        emissiveIntensity: 0.14,
      });
      const sLeft = new THREE.Mesh(stripGeo, softRibMat);
      sLeft.position.set(cx - upperW / 2 + 0.2, 3.04 + upperH / 2, cz + upperW / 2 + 0.04);
      const sRight = new THREE.Mesh(stripGeo, softRibMat);
      sRight.position.set(cx + upperW / 2 - 0.2, 3.04 + upperH / 2, cz + upperW / 2 + 0.04);
      upperGroup.add(sLeft, sRight);
    }

    this.worldGroup.add(upperGroup);
    cut.uppers.push(upperGroup);
  }

  private buildStreetAtmosphereAndFiber(bp: DistrictBlueprint, cs: number) {
    // 1. Sleek streetlamps tucked neatly outside the focal building corners (never blocking sidewalks or cutting front walls!)
    const lampMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0x263449 : 0x94a3b8,
      roughness: 0.45,
      metalness: 0.4,
    });
    const bulbMat = new THREE.MeshStandardMaterial({
      color: this.darkMode ? 0xffdfad : 0xe2e8f0,
      emissive: 0xffcf88,
      emissiveIntensity: this.darkMode ? 0.35 : 0.0,
    });

    const b0 = bp.buildings[0];
    if (b0) {
      const ax = b0.approachCell[0] * cs;
      const az = b0.approachCell[1] * cs;
      for (const offset of [-4.6, 4.6]) {
        const lamp = new THREE.Group();
        lamp.position.set(ax + offset, 0, az - 0.15);
        const pole = new THREE.Mesh(new THREE.CylinderGeometry(0.05, 0.07, 3.2, 8), lampMat);
        pole.position.y = 1.6;
        const head = new THREE.Mesh(new THREE.BoxGeometry(0.45, 0.08, 0.2), bulbMat);
        head.position.set(offset < 0 ? 0.18 : -0.18, 3.16, 0);
        lamp.add(pole, head);
        this.worldGroup.add(lamp);
      }

      // Subtle low-opacity rain sheen puddle in dark mode (never a loud sticker!)
      if (this.darkMode) {
        const puddleMat = new THREE.MeshBasicMaterial({
          transparent: true,
          opacity: 0.13,
          depthWrite: false,
        });
        this.loadTextureWithFallback(puddleMat, "overlays/decal-puddle-reflection.png");
        const puddle = new THREE.Mesh(new THREE.PlaneGeometry(3.2, 3.2), puddleMat);
        puddle.rotation.x = -Math.PI / 2;
        puddle.position.set(ax + 0.5, 0.015, az + 2.8);
        this.worldGroup.add(puddle);
      }
    }

    // 2. Ground Fiber-Optic Power Conduit connecting Building 0 doorway -> Building 1 doorway seamlessly!
    const b1 = bp.buildings[1];
    if (b0 && b1) {
      const door0 = new THREE.Vector3(b0.doorCell[0] * cs, 0.03, b0.doorCell[1] * cs);
      const app0 = new THREE.Vector3(b0.approachCell[0] * cs, 0.03, b0.approachCell[1] * cs);
      const door1 = new THREE.Vector3(b1.doorCell[0] * cs, 0.03, b1.doorCell[1] * cs);
      const app1 = new THREE.Vector3(b1.approachCell[0] * cs, 0.03, b1.approachCell[1] * cs);

      const p0 = door0.clone().lerp(app0, 0.45);
      const p1 = door1.clone().lerp(app1, 0.45);
      const mid = new THREE.Vector3(app0.x, 0.03, app1.z);
      this.fiberPathPoints = [p0, mid, p1];

      const conduitMat = new THREE.MeshStandardMaterial({
        color: this.darkMode ? 0x263447 : 0x9fb0c4,
        emissive: this.darkMode ? 0x263447 : 0x9fb0c4,
        emissiveIntensity: 0.06,
        roughness: 0.35,
      });
      this.fiberConduitMats.push(conduitMat);

      const addSeg = (a: THREE.Vector3, b: THREE.Vector3) => {
        const dist = a.distanceTo(b);
        if (dist < 0.15) return;
        const seg = new THREE.Mesh(new THREE.BoxGeometry(0.24, 0.035, dist), conduitMat);
        seg.position.copy(a).lerp(b, 0.5);
        seg.lookAt(b);
        this.worldGroup.add(seg);
      };
      addSeg(p0, mid);
      addSeg(mid, p1);

      // Clean corner junction pad eliminating L-bend seam gap
      const junction = new THREE.Mesh(new THREE.BoxGeometry(0.24, 0.036, 0.24), conduitMat);
      junction.position.copy(mid);
      this.worldGroup.add(junction);

      // Sleek oriented light pulse aligned along conduit direction (no cross/plus artifact!)
      const pulseMat = new THREE.MeshStandardMaterial({
        color: 0xa3ff12,
        emissive: 0xa3ff12,
        emissiveIntensity: 1.4,
      });
      this.fiberPulseMesh = new THREE.Mesh(new THREE.BoxGeometry(0.28, 0.075, 0.88), pulseMat);
      this.fiberPulseMesh.position.copy(p0);
      this.fiberPulseMesh.lookAt(mid);
      this.fiberPulseMesh.visible = this.stageCleared;
      this.worldGroup.add(this.fiberPulseMesh);
    }
  }

  private registerWallCutaway(p: PlacedPiece, obj: THREE.Object3D, bldg: BuildingInteriorAnchor | undefined) {
    if (!bldg) return;
    const cutaway = this.buildingCutaways.get(bldg.buildingId);
    if (!cutaway) return;

    const [minX, minZ] = bldg.boundsMin;
    const [maxX, maxZ] = bldg.boundsMax;
    let nx = 0;
    let nz = 0;
    if (p.z === maxZ) nz += 1;
    if (p.z === minZ) nz -= 1;
    if (p.x === maxX) nx += 1;
    if (p.x === minX) nx -= 1;
    cutaway.walls.push({ obj, normalX: nx, normalZ: nz });
  }

  private spawnPieceMesh(
    p: PlacedPiece,
    wx: number,
    wz: number,
    cs: number,
    ctx: {
      roadMat: THREE.MeshStandardMaterial;
      sidewalkMat: THREE.MeshStandardMaterial;
      plazaMat: THREE.MeshStandardMaterial;
      floorTechMat: THREE.MeshStandardMaterial;
      wallMetalMat: THREE.MeshStandardMaterial;
      wallStoneMat: THREE.MeshStandardMaterial;
      roofMat: THREE.MeshStandardMaterial;
      wallGlassMat: THREE.MeshStandardMaterial;
      buildingById: Map<string, BuildingInteriorAnchor>;
      fixtureLookup: Map<string, { fixture: FixtureAnchor; bldg: BuildingInteriorAnchor }>;
      isFaultRack: () => boolean;
      isSecondarySign: boolean;
    },
  ) {
    const bldg = p.buildingId ? ctx.buildingById.get(p.buildingId) : undefined;
    const cutaway = p.buildingId ? this.buildingCutaways.get(p.buildingId) : undefined;

    if (p.y === 0) {
      const mat =
        p.pieceId === "road.asphalt-straight"
          ? ctx.roadMat
          : p.pieceId === "road.plaza-hex"
            ? ctx.plazaMat
            : p.pieceId === "floor.interior-tech" || p.pieceId === "floor.interior-warm"
              ? ctx.floorTechMat
              : ctx.sidewalkMat;

      const tile = new THREE.Mesh(new THREE.BoxGeometry(cs, 0.14, cs), mat);
      tile.position.set(wx, -0.07, wz);
      tile.rotation.y = (p.rot * Math.PI) / 180;
      tile.receiveShadow = true;
      tile.userData = { kind: "floor", gx: p.x, gz: p.z };
      this.worldGroup.add(tile);
      this.floorMeshes.push(tile);
      return;
    }

    if (p.pieceId === "shell.roof-slab") {
      const slab = new THREE.Mesh(new THREE.BoxGeometry(cs, 0.24, cs), ctx.roofMat);
      slab.position.set(wx, 2.92, wz);
      slab.receiveShadow = true;
      this.worldGroup.add(slab);
      cutaway?.roofs.push(slab);
      return;
    }

    if (p.pieceId === "wall.titanium-panel" || p.pieceId === "wall.concrete-cyber" || p.pieceId === "wall.warm-stone") {
      const mat = p.pieceId === "wall.warm-stone" ? ctx.wallStoneMat : ctx.wallMetalMat;
      const wall = new THREE.Mesh(new THREE.BoxGeometry(cs, 2.8, cs), mat);
      wall.position.set(wx, 1.4, wz);
      wall.castShadow = true;
      wall.receiveShadow = true;
      this.worldGroup.add(wall);
      this.solidWallMeshes.push(wall);
      this.registerWallCutaway(p, wall, bldg);
      return;
    }

    if (p.pieceId === "wall.glass-facade") {
      const group = new THREE.Group();
      group.position.set(wx, 0, wz);
      group.rotation.y = (p.rot * Math.PI) / 180;

      const glass = new THREE.Mesh(new THREE.BoxGeometry(cs, 2.2, 0.22), ctx.wallGlassMat);
      glass.position.set(0, 1.4, 0);
      const topBeam = new THREE.Mesh(new THREE.BoxGeometry(cs, 0.3, 0.34), ctx.wallMetalMat);
      topBeam.position.set(0, 2.65, 0);
      const lowSill = new THREE.Mesh(new THREE.BoxGeometry(cs, 0.3, 0.34), ctx.wallMetalMat);
      lowSill.position.set(0, 0.15, 0);

      group.add(glass, topBeam, lowSill);
      this.worldGroup.add(group);
      this.solidWallMeshes.push(glass);
      this.registerWallCutaway(p, group, bldg);
      return;
    }

    if (p.pieceId === "shell.open-portal") {
      const group = new THREE.Group();
      group.position.set(wx, 0, wz);
      group.rotation.y = (p.rot * Math.PI) / 180;

      const frameMat = new THREE.MeshStandardMaterial({
        color: this.darkMode ? 0x223045 : 0x475569,
        roughness: 0.42,
        metalness: 0.4,
      });
      const lintel = new THREE.Mesh(new THREE.BoxGeometry(cs, 0.36, 0.46), frameMat);
      lintel.position.set(0, 2.64, 0);

      const postGeo = new THREE.BoxGeometry(0.18, 2.8, 0.44);
      const leftPost = new THREE.Mesh(postGeo, frameMat);
      leftPost.position.set(-cs / 2 + 0.09, 1.4, 0);
      const rightPost = new THREE.Mesh(postGeo, frameMat);
      rightPost.position.set(cs / 2 - 0.09, 1.4, 0);

      const threshold = new THREE.Mesh(
        new THREE.BoxGeometry(cs - 0.36, 0.03, 0.2),
        new THREE.MeshStandardMaterial({
          color: 0xffd58a,
          emissive: 0xffb84d,
          emissiveIntensity: this.darkMode ? 0.65 : 0.25,
        }),
      );
      threshold.position.set(0, 0.02, 0);

      group.add(lintel, leftPost, rightPost, threshold);
      this.worldGroup.add(group);
      this.registerWallCutaway(p, group, bldg);
      return;
    }

    if (p.pieceId === "shell.signboard" && p.label) {
      const state = ctx.isSecondarySign
        ? this.stageCleared
          ? "lit"
          : "dim"
        : bldg?.powerState ?? "lit";
      const tex = makeSignboardTexture(p.label, state, p.tint || "#5CE1FF", this.darkMode);
      const sideMat = new THREE.MeshStandardMaterial({ color: 0x111b2a, roughness: 0.5, metalness: 0.25 });
      const faceMat = new THREE.MeshStandardMaterial({ map: tex, roughness: 0.32, metalness: 0.1 });
      const mats = [sideMat, sideMat, sideMat, sideMat, faceMat, faceMat];
      const sign = new THREE.Mesh(new THREE.BoxGeometry(2.75, 0.74, 0.16), mats);
      sign.position.set(wx, 3.38, wz);
      sign.rotation.y = (p.rot * Math.PI) / 180;
      this.worldGroup.add(sign);
      cutaway?.signboards.push(sign);
      if (ctx.isSecondarySign) {
        this.secondarySignboardMesh = sign;
      }
      return;
    }

    // Indoor multi-part sci-fi teaching fixtures with real Pack A textures + Pack D floating hologram
    let entry = ctx.fixtureLookup.get(`${p.x},${p.z}`);
    if (!entry && bldg && p.role) {
      const match = bldg.fixtures.find((f) => f.role === p.role);
      if (match) entry = { fixture: match, bldg };
    }

    if (p.pieceId === "equip.control-hub" || p.pieceId === "equip.medical-scanner" || p.pieceId === "equip.bookshelf") {
      const accentHex = "#38BDF8";
      const accentColor = new THREE.Color(accentHex);
      const mat = new THREE.MeshStandardMaterial({
        color: this.darkMode ? 0xe6effa : 0x94a3b8,
        map: makeProceduralTileTexture(this.darkMode ? "#263448" : "#334155", accentHex, "rack"),
        roughness: 0.42,
        metalness: 0.34,
        emissive: 0x1d2b3d,
        emissiveIntensity: 0.32,
      });
      this.loadTextureWithFallback(mat, "textures/tex-equip-server-rack.png");
      const mesh = new THREE.Mesh(new THREE.BoxGeometry(1.18, 2.04, 1.18), mat);
      mesh.position.set(wx, 1.02, wz);
      mesh.castShadow = true;
      mesh.userData = {
        kind: "fixture",
        fixture: entry?.fixture,
        bldg: entry?.bldg,
        baseEmissive: 0.32,
        accentColor: accentHex,
      };
      this.worldGroup.add(mesh);
      this.fixtureMeshes.push(mesh);

      // Brushed gunmetal top cap + recessed thin cyan LED indicator line
      const cap = new THREE.Mesh(
        new THREE.BoxGeometry(1.22, 0.08, 1.22),
        new THREE.MeshStandardMaterial({ color: 0x33445c, roughness: 0.38, metalness: 0.45 }),
      );
      cap.position.set(wx, 2.08, wz);
      const ledStrip = new THREE.Mesh(
        new THREE.BoxGeometry(1.21, 0.032, 1.21),
        new THREE.MeshStandardMaterial({
          color: accentColor,
          emissive: accentColor,
          emissiveIntensity: 0.65,
          roughness: 0.25,
        }),
      );
      ledStrip.position.set(wx, 1.98, wz);
      this.worldGroup.add(cap, ledStrip);
      return;
    }

    if (p.pieceId === "equip.server-rack" || p.pieceId === "equip.lab-bench") {
      const isFault = ctx.isFaultRack();
      // Realistic brushed dark steel server rack body — crisp blade details, ZERO pink/candy plastic blocks!
      const mat = new THREE.MeshStandardMaterial({
        color: this.darkMode ? 0xe2ebf5 : 0x94a3b8,
        map: makeProceduralTileTexture(this.darkMode ? "#2a3342" : "#3f4652", "#F59E0B", "rack"),
        roughness: 0.44,
        metalness: 0.34,
        emissive: new THREE.Color(isFault && !this.stageCleared ? "#45181E" : "#1D2634"),
        emissiveIntensity: isFault && !this.stageCleared ? 0.34 : 0.28,
      });
      this.loadTextureWithFallback(
        mat,
        p.pieceId === "equip.lab-bench" ? "textures/tex-equip-lab-bench.png" : "textures/tex-equip-server-rack.png",
      );

      // Brushed titanium top plate + flush recessed LED status bar (NO cheap pudding cone!)
      const cap = new THREE.Mesh(
        new THREE.BoxGeometry(0.98, 0.07, 0.98),
        new THREE.MeshStandardMaterial({ color: 0x303d52, roughness: 0.4, metalness: 0.45 }),
      );
      cap.position.set(wx, 1.57, wz);
      this.worldGroup.add(cap);

      const ledColorHex = isFault ? (this.stageCleared ? "#22C55E" : "#EF4444") : "#F59E0B";
      const ledMat = new THREE.MeshStandardMaterial({
        color: new THREE.Color(ledColorHex),
        emissive: new THREE.Color(ledColorHex),
        emissiveIntensity: isFault ? (this.stageCleared ? 0.65 : 1.05) : 0.55,
        roughness: 0.25,
      });
      const ledBar = new THREE.Mesh(new THREE.BoxGeometry(0.97, 0.036, 0.97), ledMat);
      ledBar.position.set(wx, 1.48, wz);
      this.worldGroup.add(ledBar);

      if (isFault) {
        this.faultRackMat = mat;
        this.faultBeaconMat = ledMat;
        // Flush recessed front diagnostic LED slot strip (industrial blade fault indicator)
        const frontFaultSlot = new THREE.Mesh(new THREE.BoxGeometry(0.68, 0.045, 0.04), ledMat);
        frontFaultSlot.position.set(wx, 1.24, wz + 0.475);
        this.worldGroup.add(frontFaultSlot);
      }

      const mesh = new THREE.Mesh(new THREE.BoxGeometry(0.94, 1.54, 0.94), mat);
      mesh.position.set(wx, 0.77, wz);
      mesh.castShadow = true;
      mesh.userData = {
        kind: "fixture",
        fixture: entry?.fixture,
        bldg: entry?.bldg,
        baseEmissive: isFault && !this.stageCleared ? 0.34 : 0.28,
        accentColor: "#F59E0B",
      };
      this.worldGroup.add(mesh);
      this.fixtureMeshes.push(mesh);
      return;
    }

    if (p.pieceId === "equip.holo-console") {
      const accentHex = p.tint || "#A3FF12";
      const accent = new THREE.Color(accentHex);
      const mat = new THREE.MeshStandardMaterial({
        color: this.darkMode ? 0xdbe6f2 : 0x94a3b8,
        map: makeProceduralTileTexture(this.darkMode ? "#202b3c" : "#334155", accentHex, "rack"),
        roughness: 0.4,
        metalness: 0.42,
        emissive: 0x182334,
        emissiveIntensity: 0.28,
      });
      this.loadTextureWithFallback(mat, "textures/tex-equip-console-panel.png");
      const table = new THREE.Mesh(new THREE.BoxGeometry(1.36, 0.92, 0.9), mat);
      table.position.set(wx, 0.46, wz);
      table.castShadow = true;
      table.userData = {
        kind: "fixture",
        fixture: entry?.fixture,
        bldg: entry?.bldg,
        baseEmissive: 0.28,
        accentColor: accentHex,
      };
      this.worldGroup.add(table);
      this.fixtureMeshes.push(table);

      // Dark obsidian glass desktop plate framed by a razor-thin subtle cyan rim (NEVER a blinding solid cyan slab!)
      const rim = new THREE.Mesh(
        new THREE.BoxGeometry(1.4, 0.025, 0.94),
        new THREE.MeshStandardMaterial({
          color: accent,
          emissive: accent,
          emissiveIntensity: 0.32,
          roughness: 0.28,
        }),
      );
      rim.position.set(wx, 0.925, wz);
      const darkGlassTop = new THREE.Mesh(
        new THREE.BoxGeometry(1.32, 0.036, 0.86),
        new THREE.MeshStandardMaterial({
          color: 0x162233,
          roughness: 0.22,
          metalness: 0.5,
          emissive: 0x0d1826,
          emissiveIntensity: 0.25,
        }),
      );
      darkGlassTop.position.set(wx, 0.935, wz);
      this.worldGroup.add(rim, darkGlassTop);

      // Billboard Pack D Hologram
      const holoMat = new THREE.MeshBasicMaterial({
        color: new THREE.Color(this.stageCleared ? "#A3FF12" : "#38BDF8"),
        transparent: true,
        opacity: 0.9,
        side: THREE.DoubleSide,
        depthWrite: false,
      });
      this.loadTextureWithFallback(holoMat, "overlays/holo-overlay-topology.png");
      const holoDisc = new THREE.Mesh(new THREE.PlaneGeometry(1.42, 1.42), holoMat);
      holoDisc.position.set(wx, 1.62, wz);
      this.worldGroup.add(holoDisc);
      this.holoSpinners.push(holoDisc);
    }
  }

  private updateCutaways() {
    // Stop outdoor rain & hide outdoor skyscraper backdrop while inside a room!
    this.rainGroup.visible = this.darkMode && !this.activeBuildingId;
    this.backdropGroup.visible = !this.activeBuildingId;

    for (const [bldgId, cut] of this.buildingCutaways.entries()) {
      const isInside = this.activeBuildingId === bldgId;
      for (const r of cut.roofs) r.visible = !isInside;
      for (const s of cut.signboards) s.visible = !isInside;
      for (const u of cut.uppers) u.visible = !isInside;

      if (!isInside) {
        for (const w of cut.walls) w.obj.visible = true;
      } else {
        const toCamX = this.camera.position.x - cut.center.x;
        const toCamZ = this.camera.position.z - cut.center.z;
        const len = Math.hypot(toCamX, toCamZ) || 1;
        const dx = toCamX / len;
        const dz = toCamZ / len;
        for (const w of cut.walls) {
          const dot = w.normalX * dx + w.normalZ * dz;
          w.obj.visible = dot <= 0.18;
        }
      }
    }
  }

  private isPassableCell(gx: number, gz: number): boolean {
    const k = `${gx},${gz}`;
    return this.walkableSet.has(k) && !this.blockedSet.has(k);
  }

  private isPassableWorld(wx: number, wz: number, r = 0.38): boolean {
    for (const [ox, oz] of [
      [0, 0],
      [r, 0],
      [-r, 0],
      [0, r],
      [0, -r],
    ]) {
      const gx = Math.round((wx + ox) / this.cellSize);
      const gz = Math.round((wz + oz) / this.cellSize);
      if (!this.isPassableCell(gx, gz)) return false;
    }
    return true;
  }

  public walkToCell(targetGx: number, targetGz: number): boolean {
    if (!this.isPassableCell(targetGx, targetGz)) return false;
    const startGx = Math.round(this.playerPos.x / this.cellSize);
    const startGz = Math.round(this.playerPos.z / this.cellSize);
    if (startGx === targetGx && startGz === targetGz) return true;

    const queue: Array<[number, number]> = [[startGx, startGz]];
    const parent = new Map<string, [number, number] | null>();
    parent.set(`${startGx},${startGz}`, null);

    let found = false;
    while (queue.length > 0) {
      const [cx, cz] = queue.shift()!;
      if (cx === targetGx && cz === targetGz) {
        found = true;
        break;
      }
      for (const [nx, nz] of [
        [cx + 1, cz],
        [cx - 1, cz],
        [cx, cz + 1],
        [cx, cz - 1],
      ]) {
        const nk = `${nx},${nz}`;
        if (this.isPassableCell(nx, nz) && !parent.has(nk)) {
          parent.set(nk, [cx, cz]);
          queue.push([nx, nz]);
        }
      }
    }
    if (!found) return false;

    const cells: Array<[number, number]> = [];
    let cur: [number, number] | null = [targetGx, targetGz];
    while (cur) {
      cells.push(cur);
      cur = parent.get(`${cur[0]},${cur[1]}`) ?? null;
    }
    cells.reverse();
    cells.shift();
    this.pathQueue = cells.map(([gx, gz]) => new THREE.Vector3(gx * this.cellSize, 0, gz * this.cellSize));
    return true;
  }

  public teleportForTest(gx: number, gz: number, yaw = 0, distance = 8.0, pitch = 0.34) {
    this.pathQueue = [];
    this.playerPos.set(gx * this.cellSize, 0, gz * this.cellSize);
    this.echoPos.set(this.playerPos.x - 0.9, 0, this.playerPos.z + 0.75);
    this.avatarGroup.position.copy(this.playerPos);
    this.echoGroup.position.copy(this.echoPos);
    this.camYaw = yaw;
    this.camDistance = distance;
    this.camPitch = pitch;
    this.updateLocationCheck();
    this.updateCamera();
    this.updateCutaways();
    this.renderer.render(this.scene, this.camera);
  }

  public getDebugState() {
    return {
      cell: [Math.round(this.playerPos.x / this.cellSize), Math.round(this.playerPos.z / this.cellSize)],
      activeBuildingId: this.activeBuildingId,
      castReady: this.castReady,
      stageCleared: this.stageCleared,
    };
  }

  private updateLocationCheck() {
    if (!this.blueprint) return;
    const gx = Math.round(this.playerPos.x / this.cellSize);
    const gz = Math.round(this.playerPos.z / this.cellSize);
    const inside = this.blueprint.buildings.find(
      (b) => gx >= b.boundsMin[0] && gx <= b.boundsMax[0] && gz >= b.boundsMin[1] && gz <= b.boundsMax[1],
    );
    const nextId = inside?.buildingId ?? null;
    if (nextId !== this.activeBuildingId) {
      this.activeBuildingId = nextId;
      this.syncFloatingTagVisibility();
      this.cb.onLocationChange(inside?.title ?? null);
      if (!inside && this.selectedFixtureMesh) {
        this.clearSelectionOutline();
        this.cb.onSelectFixture(null, null);
      }
    }
  }

  private isOccludedByVisibleWall(targetDist: number): boolean {
    const visibleWalls = this.solidWallMeshes.filter((w) => {
      let cur: THREE.Object3D | null = w;
      while (cur) {
        if (!cur.visible) return false;
        cur = cur.parent;
      }
      return true;
    });
    const wallHits = this.raycaster.intersectObjects(visibleWalls, false);
    return wallHits.length > 0 && wallHits[0].distance < targetDist - 0.05;
  }

  private bindEvents() {
    const dom = this.renderer.domElement;

    const onKeyDown = (e: KeyboardEvent) => {
      if (!this.inputEnabled) return;
      if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
      // Use physical `e.code` so WASD works seamlessly even under Chinese (Zhuyin/Cangjie) IME!
      this.keys.add(e.code);
      if (["KeyW", "KeyA", "KeyS", "KeyD"].includes(e.code)) {
        this.pathQueue = [];
      }
    };
    const onKeyUp = (e: KeyboardEvent) => {
      this.keys.delete(e.code);
    };

    const onPointerDown = (e: PointerEvent) => {
      if (!this.inputEnabled) return;
      this.isDragging = true;
      this.dragMoved = false;
      this.lastPointer = { x: e.clientX, y: e.clientY };
    };

    const onPointerMove = (e: PointerEvent) => {
      if (!this.inputEnabled) return;
      const rect = dom.getBoundingClientRect();
      this.pointerNdc.set(
        ((e.clientX - rect.left) / rect.width) * 2 - 1,
        -((e.clientY - rect.top) / rect.height) * 2 + 1,
      );

      if (this.isDragging) {
        const dx = e.clientX - this.lastPointer.x;
        const dy = e.clientY - this.lastPointer.y;
        if (Math.hypot(dx, dy) > 4) this.dragMoved = true;
        this.camYaw -= dx * 0.0065;
        this.camPitch = Math.max(0.18, Math.min(1.15, this.camPitch + dy * 0.005));
        this.lastPointer = { x: e.clientX, y: e.clientY };
        return;
      }

      this.raycaster.setFromCamera(this.pointerNdc, this.camera);
      const interactiveChars: THREE.Object3D[] = [
        ...this.mentorHitboxes,
        ...(this.echoHitbox ? [this.echoHitbox] : []),
      ];
      const charHits = this.raycaster.intersectObjects(interactiveChars, false);
      const hoveringEcho =
        !this.overlaysOpen &&
        charHits.length > 0 &&
        charHits[0].object === this.echoHitbox;
      if (this.echoTagSprite) {
        this.echoTagSprite.visible = hoveringEcho;
      }
      if (charHits.length > 0 && !this.isOccludedByVisibleWall(charHits[0].distance)) {
        dom.style.cursor = "pointer";
        return;
      }

      const hits = this.raycaster.intersectObjects(this.fixtureMeshes, false);
      const hitMesh =
        hits.length > 0 && !this.isOccludedByVisibleWall(hits[0].distance) ? (hits[0].object as THREE.Mesh) : null;

      if (hitMesh !== this.hoveredFixtureMesh) {
        if (this.hoveredFixtureMesh && this.hoveredFixtureMesh !== this.selectedFixtureMesh) {
          const m = this.hoveredFixtureMesh.material as THREE.MeshStandardMaterial;
          m.emissiveIntensity = this.hoveredFixtureMesh.userData.baseEmissive ?? 0.2;
        }
        this.hoveredFixtureMesh = hitMesh;
        if (hitMesh) {
          if (hitMesh !== this.selectedFixtureMesh) {
            const m = hitMesh.material as THREE.MeshStandardMaterial;
            m.emissiveIntensity = 0.18;
          }
          dom.style.cursor = "pointer";
        } else {
          dom.style.cursor = "grab";
        }
      }
    };

    const onPointerUp = (e: PointerEvent) => {
      if (!this.inputEnabled) return;
      const wasDrag = this.dragMoved;
      this.isDragging = false;
      if (wasDrag) return;

      const rect = dom.getBoundingClientRect();
      this.pointerNdc.set(
        ((e.clientX - rect.left) / rect.width) * 2 - 1,
        -((e.clientY - rect.top) / rect.height) * 2 + 1,
      );
      this.raycaster.setFromCamera(this.pointerNdc, this.camera);

      // 1. Click on Mentor NPC -> open mentor dialogue directly!
      const npcHits = this.raycaster.intersectObjects(this.mentorHitboxes, false);
      if (npcHits.length > 0 && !this.isOccludedByVisibleWall(npcHits[0].distance)) {
        const bTitle = (npcHits[0].object.userData.buildingTitle as string) || "";
        this.cb.onClickNpc?.(bTitle);
        return;
      }

      // 2. Click on Echo companion -> open Echo companion guide!
      if (this.echoHitbox) {
        const echoHits = this.raycaster.intersectObject(this.echoHitbox, false);
        if (echoHits.length > 0) {
          this.cb.onClickEcho?.();
          return;
        }
      }

      const fixHits = this.raycaster.intersectObjects(this.fixtureMeshes, false);
      if (fixHits.length > 0 && !this.isOccludedByVisibleWall(fixHits[0].distance)) {
        const mesh = fixHits[0].object as THREE.Mesh;
        const fixture = mesh.userData.fixture as FixtureAnchor | undefined;
        if (fixture) {
          this.walkToCell(fixture.standCell[0], fixture.standCell[1]);
          this.highlightSelectedMesh(mesh);
          return;
        }
      }

      const floorHits = this.raycaster.intersectObjects(this.floorMeshes, false);
      if (floorHits.length > 0 && !this.isOccludedByVisibleWall(floorHits[0].distance)) {
        const { gx, gz } = floorHits[0].object.userData;
        this.walkToCell(gx, gz);
      }
    };

    const onWheel = (e: WheelEvent) => {
      if (!this.inputEnabled) return;
      e.preventDefault();
      this.camDistance = Math.max(5.0, Math.min(26, this.camDistance + e.deltaY * 0.012));
    };

    const onResize = () => {
      const w = Math.max(1, this.host.clientWidth);
      const h = Math.max(1, this.host.clientHeight);
      this.camera.aspect = w / h;
      this.camera.updateProjectionMatrix();
      this.renderer.setSize(w, h);
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("resize", onResize);
    dom.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointermove", onPointerMove);
    window.addEventListener("pointerup", onPointerUp);
    dom.addEventListener("wheel", onWheel, { passive: false });

    this.cleanupEvents = () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("resize", onResize);
      dom.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointermove", onPointerMove);
      window.removeEventListener("pointerup", onPointerUp);
      dom.removeEventListener("wheel", onWheel);
    };
  }

  private cleanupEvents: () => void = () => {};

  private updateMovement(dt: number) {
    this.isMovingNow = false;
    if (!this.inputEnabled) return;

    if (this.keys.has("ArrowLeft")) this.camYaw += dt * 2.1;
    if (this.keys.has("ArrowRight")) this.camYaw -= dt * 2.1;
    if (this.keys.has("ArrowUp")) this.camPitch = Math.min(1.15, this.camPitch + dt * 1.2);
    if (this.keys.has("ArrowDown")) this.camPitch = Math.max(0.18, this.camPitch - dt * 1.2);

    const isSprinting = this.keys.has("ShiftLeft") || this.keys.has("ShiftRight");
    const speed = isSprinting ? 14.0 : 9.6;
    let moveX = 0;
    let moveZ = 0;
    const forwardX = -Math.sin(this.camYaw);
    const forwardZ = -Math.cos(this.camYaw);
    const rightX = Math.cos(this.camYaw);
    const rightZ = -Math.sin(this.camYaw);

    if (this.keys.has("KeyW")) {
      moveX += forwardX;
      moveZ += forwardZ;
    }
    if (this.keys.has("KeyS")) {
      moveX -= forwardX;
      moveZ -= forwardZ;
    }
    if (this.keys.has("KeyD")) {
      moveX += rightX;
      moveZ += rightZ;
    }
    if (this.keys.has("KeyA")) {
      moveX -= rightX;
      moveZ -= rightZ;
    }

    if (Math.hypot(moveX, moveZ) > 0.01) {
      const len = Math.hypot(moveX, moveZ);
      const nextX = this.playerPos.x + (moveX / len) * speed * dt;
      const nextZ = this.playerPos.z + (moveZ / len) * speed * dt;
      if (this.isPassableWorld(nextX, this.playerPos.z)) this.playerPos.x = nextX;
      if (this.isPassableWorld(this.playerPos.x, nextZ)) this.playerPos.z = nextZ;
      this.playerYaw = Math.atan2(moveX, moveZ);
      this.isMovingNow = true;
    } else if (this.pathQueue.length > 0) {
      const target = this.pathQueue[0];
      const dx = target.x - this.playerPos.x;
      const dz = target.z - this.playerPos.z;
      const dist = Math.hypot(dx, dz);
      if (dist <= speed * dt + 0.05) {
        this.playerPos.x = target.x;
        this.playerPos.z = target.z;
        this.pathQueue.shift();
      } else {
        this.playerPos.x += (dx / dist) * speed * dt;
        this.playerPos.z += (dz / dist) * speed * dt;
        this.playerYaw = Math.atan2(dx, dz);
        this.isMovingNow = true;
      }
    }

    // Echo follows on player's LEFT shoulder; automatically tucks into single-file behind player when walking through narrow doorways!
    const offsetBack = this.activeBuildingId ? 0.65 : 0.85;
    const offsetLeft = this.activeBuildingId ? 0.72 : 1.05;
    const fwdX = Math.sin(this.playerYaw);
    const fwdZ = Math.cos(this.playerYaw);
    const leftX = Math.cos(this.playerYaw);
    const leftZ = -Math.sin(this.playerYaw);

    let desiredEchoX = this.playerPos.x - fwdX * offsetBack + leftX * offsetLeft;
    let desiredEchoZ = this.playerPos.z - fwdZ * offsetBack + leftZ * offsetLeft;
    if (!this.isPassableWorld(desiredEchoX, desiredEchoZ, 0.28)) {
      // Single-file doorway follow behind player
      desiredEchoX = this.playerPos.x - fwdX * 0.85;
      desiredEchoZ = this.playerPos.z - fwdZ * 0.85;
    }
    const echoDx = desiredEchoX - this.echoPos.x;
    const echoDz = desiredEchoZ - this.echoPos.z;
    const echoMoving = Math.hypot(echoDx, echoDz) > 0.12;
    if (echoMoving) {
      const step = Math.min(1, dt * 8.8);
      const candX = this.echoPos.x + echoDx * step;
      const candZ = this.echoPos.z + echoDz * step;
      if (this.isPassableWorld(candX, this.echoPos.z, 0.26)) this.echoPos.x = candX;
      if (this.isPassableWorld(this.echoPos.x, candZ, 0.26)) this.echoPos.z = candZ;
    }

    this.avatarGroup.position.copy(this.playerPos);
    this.avatarGroup.rotation.y = this.playerYaw;
    this.echoGroup.position.copy(this.echoPos);
    this.echoGroup.rotation.y = this.playerYaw;

    if (this.isMovingNow || echoMoving) {
      this.walkPhase += dt * 7.5;
    }
    this.leadCast?.pose(this.walkPhase, this.isMovingNow);
    this.echoCast?.pose(this.walkPhase + 0.5, echoMoving);

    this.updateLocationCheck();
  }

  private updateAmbientAnimations(dt: number, nowSec: number) {
    // 1. Animate L-Council wireframe astrolabe totems, sky constellation & rooftop orbital halos
    if (this.wireframeRig && this.backdropGroup.visible) {
      this.wireframeRig.update(dt, nowSec);
    }
    for (const rs of this.roofSpinners) {
      rs.rotation.y += dt * 0.24;
    }

    // 2. Billboard Pack D holograms gently bob & always face camera cleanly (never thin edge-on!)
    for (const h of this.holoSpinners) {
      h.lookAt(this.camera.position);
      h.position.y = 1.62 + Math.sin(nowSec * 2.2) * 0.05;
    }

    // 2. Crisp deep crimson pulse ONLY on the compact LED beacon/strip of Worker #2 (never tinting the whole rack pink!)
    if (this.faultBeaconMat && !this.stageCleared) {
      this.faultBeaconMat.emissiveIntensity = 0.75 + Math.sin(nowSec * 4.2) * 0.35;
    }

    // 3. Electric lime power surge traveling along the street fiber conduit — oriented along segment!
    if (this.fiberPulseMesh && this.stageCleared && this.fiberPathPoints.length >= 3) {
      const t = (nowSec * 0.45) % 1;
      const [a, b, c] = this.fiberPathPoints;
      if (t < 0.5) {
        this.fiberPulseMesh.position.lerpVectors(a, b, t * 2);
        this.fiberPulseMesh.lookAt(b);
      } else {
        this.fiberPulseMesh.position.lerpVectors(b, c, (t - 0.5) * 2);
        this.fiberPulseMesh.lookAt(c);
      }
    }

    // 4. Fine cyber rain falling ONLY outside in dark mode
    if (this.rainLines && this.rainGroup.visible) {
      this.rainGroup.position.set(this.playerPos.x, 0, this.playerPos.z);
      const pos = this.rainLines.geometry.attributes.position as THREE.BufferAttribute;
      for (let i = 0; i < pos.count; i += 2) {
        let y0 = pos.getY(i) - dt * 15;
        if (y0 < 0.4) y0 = 18;
        pos.setY(i, y0);
        pos.setY(i + 1, y0 - 0.65);
      }
      pos.needsUpdate = true;
    }
  }

  private updateCamera() {
    const activeCut = this.activeBuildingId ? this.buildingCutaways.get(this.activeBuildingId) : null;

    if (activeCut) {
      const target = activeCut.center.clone();
      target.y = 1.15;
      if (this.selectedFixtureMesh) {
        target.lerp(this.selectedFixtureMesh.position, 0.22);
        target.y = 1.15;
      }
      const dist = Math.min(this.camDistance, 7.6);
      const pitch = Math.max(this.camPitch, 0.56);
      const horiz = Math.cos(pitch) * dist;
      const vert = Math.sin(pitch) * dist + 1.2;
      this.camera.position.set(
        target.x + Math.sin(this.camYaw) * horiz,
        vert,
        target.z + Math.cos(this.camYaw) * horiz,
      );
      this.camera.lookAt(target);
    } else {
      const horiz = Math.cos(this.camPitch) * this.camDistance;
      const vert = Math.sin(this.camPitch) * this.camDistance + 1.5;
      const anchor = new THREE.Vector3(this.playerPos.x, this.playerPos.y + 1.8, this.playerPos.z);
      const desired = new THREE.Vector3(
        this.playerPos.x + Math.sin(this.camYaw) * horiz,
        this.playerPos.y + vert,
        this.playerPos.z + Math.cos(this.camYaw) * horiz,
      );
      // Camera spring-arm occlusion check: pull camera in cleanly if any solid wall blocks the sightline!
      const dir = desired.clone().sub(anchor);
      const maxDist = dir.length();
      if (maxDist > 0.5 && this.solidWallMeshes.length > 0) {
        this.raycaster.set(anchor, dir.normalize());
        this.raycaster.far = maxDist;
        const hits = this.raycaster.intersectObjects(this.solidWallMeshes, false);
        if (hits.length > 0 && hits[0].distance < maxDist - 0.35) {
          desired.copy(anchor).addScaledVector(dir, Math.max(3.6, hits[0].distance - 0.45));
        }
        this.raycaster.far = Infinity;
      }
      this.camera.position.copy(desired);
      this.camera.lookAt(this.playerPos.x, this.playerPos.y + 2.05, this.playerPos.z);
    }
  }

  private loop = () => {
    if (this.disposed) return;
    this.rafId = requestAnimationFrame(this.loop);
    const now = performance.now();
    // M03-02 / M08-V2: Drop WebGL render cadence to ~4 fps when full-screen overlays cover the 3D scene
    if (this.overlayPaused && now - this.lastPausedRenderAt < 250) {
      return;
    }
    this.lastPausedRenderAt = now;
    const dt = Math.min(0.05, (now - this.lastTime) / 1000);
    this.lastTime = now;
    this.updateMovement(dt);
    this.updateAmbientAnimations(dt, now * 0.001);
    this.updateCamera();
    this.updateCutaways();
    this.renderer.render(this.scene, this.camera);
  };

  public setOverlayPaused(paused: boolean) {
    this.overlayPaused = paused;
  }

  public setOverlaysOpen(open: boolean) {
    this.overlaysOpen = open;
    this.syncFloatingTagVisibility();
  }

  private syncFloatingTagVisibility() {
    if (this.echoTagSprite && this.overlaysOpen) {
      this.echoTagSprite.visible = false;
    }
    this.mentorGroup.traverse((o) => {
      if (o.userData?.isMentorTag) {
        o.visible = !this.overlaysOpen && o.userData.buildingId === this.activeBuildingId;
      }
    });
  }

  public setTimePhase(phase: "morning" | "afternoon" | "dusk" | "night") {
    this.timePhase = phase;
    const skyFile: Record<typeof phase, string> = {
      morning: "skies/sky-morning.png",
      afternoon: "skies/sky-solarpunk-day-rich.png",
      dusk: "skies/sky-dusk.png",
      night: "skies/sky-cyber-night-rich.png",
    };
    const keyColors: Record<typeof phase, { hex: number; intensity: number; amb: number }> = {
      morning: { hex: 0xffe4b5, intensity: 1.55, amb: 0.95 },
      afternoon: { hex: 0xffffff, intensity: 1.75, amb: 1.05 },
      dusk: { hex: 0xfdba74, intensity: 1.25, amb: 0.65 },
      night: { hex: 0x8cc8ff, intensity: 1.05, amb: 0.55 },
    };
    const cfg = keyColors[phase];
    this.keyLight.color.setHex(cfg.hex);
    this.keyLight.intensity = cfg.intensity;
    this.ambientLight.intensity = cfg.amb;
    if (this.skyMesh) {
      const mat = this.skyMesh.material as THREE.MeshBasicMaterial;
      this.loadTextureWithFallback(mat, skyFile[phase], undefined, 1, 1);
    }
    this.rainGroup.visible = phase === "night" && this.darkMode && !this.activeBuildingId;
  }

  public getTimePhase() {
    return this.timePhase;
  }

  public walkToBuilding(index: number) {
    const b = this.blueprint?.buildings[index];
    if (!b) return;
    this.walkToCell(b.interiorCenter[0], b.interiorCenter[1]);
  }

  public applyOutfitAccent(outfitId: string, _accentHex: string) {
    this.currentOutfitId = outfitId;
    if (!this.castApi) return;
    const nextLead = this.buildLeadWithOutfit(outfitId);
    if (!nextLead) return;
    this.leadCast?.dispose();
    this.leadCast = nextLead;
    this.avatarGroup.clear();
    this.avatarGroup.add(nextLead.root, this.avatarLight);
    nextLead.pose(this.walkPhase, this.isMovingNow);
  }

  public dispose() {
    this.disposed = true;
    cancelAnimationFrame(this.rafId);
    this.cleanupEvents();
    this.clearBuildingMentors();
    this.leadCast?.dispose();
    this.echoCast?.dispose();
    this.wireframeRig?.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
