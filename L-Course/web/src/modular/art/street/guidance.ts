import * as THREE from "three";
import {
  CAMPUS_BLOCK_SPACING_M as L,
  CAMPUS_BUILDINGS,
  CAMPUS_BUILDING_VISUAL_SCALE as S,
  CAMPUS_ROAD_GRAPH,
} from "../../roadGraph";
import { LINE_Y } from "./boulevard";

/**
 * Course guidance on the boulevard:
 *  · glowing centre line on all 58 road segments (lit sequentially by the scene)
 *  · junction node discs that light when any connected segment is lit (no seams at crossings)
 *  · per-hall branch: T-node on the centre line → straight glowing spur with flowing chevrons →
 *    luminous ground frame around the door mat, so every lit route visibly *enters* its halls
 *  · floating overhead indicators: primary holo-diamond + inverted arrow + double halo + beam + label
 *    for the next hall; softer single-halo diamonds for the other halls on the course.
 */

/** Door mat (walk-in trigger) in scaled world metres, measured from the façade plane. */
export const DOOR_MAT = { start: 0.45 * S + 0.06, depth: 1.75, halfWidth: 1.95 } as const;

const CENTER_W = 0.42;
const TEE_Y = LINE_Y + 0.004;
const BRANCH_Y = LINE_Y + 0.003;
const FRAME_Y = LINE_Y + 0.006;

function decal<M extends THREE.Material>(mat: M, units: number): M {
  mat.polygonOffset = true;
  mat.polygonOffsetFactor = -units * 0.5;
  mat.polygonOffsetUnits = -units * 2;
  return mat;
}

const flat = (w = 1, d = 1) => new THREE.PlaneGeometry(w, d).rotateX(-Math.PI / 2);
const compose = (x: number, y: number, z: number, sx: number, sz: number) =>
  new THREE.Matrix4().compose(new THREE.Vector3(x, y, z), new THREE.Quaternion(), new THREE.Vector3(sx, 1, sz));
const HIDDEN = new THREE.Matrix4().makeScale(0, 0, 0);

function chevronTexture() {
  const canvas = document.createElement("canvas");
  canvas.width = 64;
  canvas.height = 128;
  const c = canvas.getContext("2d")!;
  c.clearRect(0, 0, 64, 128);
  // soft side falloff
  const g = c.createLinearGradient(0, 0, 64, 0);
  g.addColorStop(0, "rgba(255,255,255,0)");
  g.addColorStop(0.5, "rgba(255,255,255,0.22)");
  g.addColorStop(1, "rgba(255,255,255,0)");
  c.fillStyle = g;
  c.fillRect(0, 0, 64, 128);
  // chevron pointing to canvas top (→ toward the door)
  c.strokeStyle = "rgba(255,255,255,0.95)";
  c.lineWidth = 9;
  c.lineCap = "round";
  c.lineJoin = "round";
  c.beginPath();
  c.moveTo(10, 78);
  c.lineTo(32, 50);
  c.lineTo(54, 78);
  c.stroke();
  const tex = new THREE.CanvasTexture(canvas);
  tex.wrapS = THREE.ClampToEdgeWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.anisotropy = 8;
  return tex;
}

function beamTexture() {
  const canvas = document.createElement("canvas");
  canvas.width = 8;
  canvas.height = 128;
  const c = canvas.getContext("2d")!;
  const g = c.createLinearGradient(0, 0, 0, 128);
  g.addColorStop(0, "rgba(255,255,255,0.9)");
  g.addColorStop(1, "rgba(255,255,255,0)");
  c.fillStyle = g;
  c.fillRect(0, 0, 8, 128);
  return new THREE.CanvasTexture(canvas);
}

function labelTexture(text: string, accent: string, dark: boolean) {
  const canvas = document.createElement("canvas");
  canvas.width = 1024;
  canvas.height = 224;
  const c = canvas.getContext("2d")!;
  const r = 96;
  c.beginPath();
  c.roundRect(16, 16, 992, 192, r);
  c.fillStyle = dark ? "rgba(14,10,36,0.82)" : "rgba(255,255,255,0.9)";
  c.fill();
  c.lineWidth = 8;
  c.strokeStyle = accent;
  c.stroke();
  c.fillStyle = accent;
  c.beginPath();
  c.arc(122, 112, 30, 0, Math.PI * 2);
  c.fill();
  c.font = '700 92px "PingFang TC","Noto Sans TC","Microsoft JhengHei",sans-serif';
  c.textBaseline = "middle";
  c.fillStyle = dark ? "#f5f3ff" : "#0f2a33";
  c.fillText(text, 186, 116, 790);
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.anisotropy = 8;
  return tex;
}

interface MarkerMats {
  coreNext: THREE.MeshBasicMaterial;
  coreRoute: THREE.MeshBasicMaterial;
  ringNext: THREE.MeshBasicMaterial;
  ringRoute: THREE.MeshBasicMaterial;
  beamNext: THREE.MeshBasicMaterial;
  beamRoute: THREE.MeshBasicMaterial;
  pulse: THREE.MeshBasicMaterial;
  edge: THREE.LineBasicMaterial;
}

const diamondGeo = new THREE.OctahedronGeometry(1, 0);
const diamondEdges = new THREE.EdgesGeometry(diamondGeo);
const arrowGeo = new THREE.ConeGeometry(0.62, 1.05, 4, 1).rotateX(Math.PI).rotateY(Math.PI / 4);
const ringGeo = new THREE.TorusGeometry(1, 0.045, 8, 72).rotateX(Math.PI / 2);
const beamGeo = new THREE.CylinderGeometry(0.07, 0.07, 1, 10, 1, true).translate(0, 0.5, 0);

class Marker {
  readonly group = new THREE.Group();
  private readonly spin = new THREE.Group();
  private readonly diamond: THREE.Mesh;
  private readonly edges: THREE.LineSegments;
  private readonly arrow: THREE.Mesh;
  private readonly rings: THREE.Mesh[];
  private readonly beam: THREE.Mesh;
  level: 0 | 1 | 2 = 0;
  private readonly roof: number;
  constructor(private readonly mats: MarkerMats, x: number, roof: number, z: number, front: number, private readonly phase: number) {
    // Always above the sculpture's true highest point (domes, crowns, antennas included).
    void front;
    this.roof = roof;
    this.group.position.set(x, this.roof, z);
    this.diamond = new THREE.Mesh(diamondGeo, mats.coreRoute);
    this.diamond.scale.set(0.78, 1.25, 0.78);
    this.edges = new THREE.LineSegments(diamondEdges, mats.edge);
    this.edges.scale.copy(this.diamond.scale).multiplyScalar(1.015);
    this.arrow = new THREE.Mesh(arrowGeo, mats.coreRoute);
    this.spin.add(this.diamond, this.edges, this.arrow);
    this.rings = [0, 1].map(() => new THREE.Mesh(ringGeo, mats.ringRoute));
    this.beam = new THREE.Mesh(beamGeo, mats.beamRoute);
    this.group.add(this.beam, this.spin, ...this.rings);
    this.group.visible = false;
    for (const o of [this.diamond, this.edges, this.arrow, this.beam, ...this.rings]) {
      o.raycast = () => undefined;
      o.renderOrder = 6;
    }
  }
  setLevel(level: 0 | 1 | 2) {
    this.level = level;
    this.group.visible = level > 0;
    const next = level === 2;
    this.diamond.material = this.arrow.material = next ? this.mats.coreNext : this.mats.coreRoute;
    this.rings[0].material = next ? this.mats.ringNext : this.mats.ringRoute;
    this.rings[1].material = this.mats.pulse;
    this.beam.material = next ? this.mats.beamNext : this.mats.beamRoute;
    this.rings[1].visible = next;
    this.edges.visible = next;
    this.arrow.visible = true;
  }
  get roofY() {
    return this.roof;
  }
  /** Height of the floating diamond centre above ground (for the label). */
  get crest() {
    const next = this.level === 2;
    return this.roof + this.spin.position.y + 1.25 * (next ? 1.05 : 0.68);
  }
  update(t: number) {
    if (!this.level) return;
    const next = this.level === 2;
    const s = next ? 1.05 : 0.68;
    // ≥ 1.5 m clear air between the roof and the diamond; the arrow tip never touches the roof.
    const lift = (next ? 3.1 : 2.3) + Math.sin(t * 1.6 + this.phase) * (next ? 0.22 : 0.12);
    this.spin.position.y = lift;
    this.spin.scale.setScalar(s * (next ? 1 + 0.05 * Math.sin(t * 3.1) : 1));
    this.spin.rotation.y = t * (next ? 0.9 : 0.55) + this.phase;
    this.arrow.position.y = -1.6;
    this.rings[0].position.y = lift - 0.35 * s;
    this.rings[0].scale.setScalar((next ? 1.9 : 1.3) * (1 + 0.04 * Math.sin(t * 2 + this.phase)));
    this.rings[0].rotation.set(0.12 * Math.sin(t * 0.8 + this.phase), t * -0.6, 0.12 * Math.cos(t * 0.7));
    if (next) {
      const k = (t * 0.45) % 1;
      this.rings[1].position.y = lift - 2.6 * k;
      this.rings[1].scale.setScalar(1.2 + 1.8 * k);
      (this.rings[1].material as THREE.MeshBasicMaterial).opacity = 0.85 * (1 - k);
    }
    this.beam.scale.set(next ? 1.4 : 0.8, Math.max(0.5, lift - 2.4 * s), next ? 1.4 : 0.8);
  }
}

export class CampusGuidance {
  readonly group = new THREE.Group();
  readonly centerline: THREE.InstancedMesh;
  readonly edgeIndexById = new Map<string, number>();
  private readonly nodes: THREE.InstancedMesh;
  private readonly nodeRings: THREE.InstancedMesh;
  private readonly nodeRingMat: THREE.MeshBasicMaterial;
  private readonly nodeEdges: number[][] = [];
  private readonly branchCore: THREE.InstancedMesh;
  private readonly branchFlow: THREE.InstancedMesh;
  private readonly frames: THREE.InstancedMesh;
  private readonly tees: THREE.InstancedMesh;
  private readonly flowTex = chevronTexture();
  private readonly flowMat: THREE.MeshBasicMaterial;
  private readonly branchMats: THREE.Matrix4[][] = [];
  private readonly index = new Map<string, number>();
  private readonly markers = new Map<string, Marker>();
  private readonly mats: MarkerMats;
  private readonly label: THREE.Sprite;
  private labelKey = "";
  private route = new Set<string>();
  private next: string | null = null;
  private accent = new THREE.Color("#38BDF8");
  private dark = true;
  private readonly scratch = new THREE.Color();
  private culled = new Set<string>();

  /** Halls currently ghosted as camera occluders: their beacons step aside too. */
  setCulled(ids: Set<string>) {
    this.culled = ids;
  }

  constructor(fronts: Map<string, number>, roofs: Map<string, number>, beaconZ: Map<string, number> = new Map()) {
    this.group.name = "campus-guidance";
    const nodeMap = new Map(CAMPUS_ROAD_GRAPH.nodes.map((n, i) => [n.id, { n, i }]));
    CAMPUS_ROAD_GRAPH.nodes.forEach(() => this.nodeEdges.push([]));

    // Centre line: one instanced flat strip per segment; stops short of node centres (disc covers the joint).
    const lineMat = decal(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 4);
    this.centerline = new THREE.InstancedMesh(flat(), lineMat, CAMPUS_ROAD_GRAPH.edges.length);
    this.centerline.name = "road-centerline";
    CAMPUS_ROAD_GRAPH.edges.forEach((e, i) => {
      this.edgeIndexById.set(e.id, i);
      const a = nodeMap.get(e.fromNodeId)!, b = nodeMap.get(e.toNodeId)!;
      this.nodeEdges[a.i].push(i);
      this.nodeEdges[b.i].push(i);
      const h = e.orientation === "horizontal";
      const len = e.lengthM - 1.0;
      this.centerline.setMatrixAt(i, compose((a.n.x + b.n.x) / 2, LINE_Y, (a.n.z + b.n.z) / 2, h ? len : CENTER_W, h ? CENTER_W : len));
      this.centerline.setColorAt(i, new THREE.Color(0x222244));
    });
    const nodeMat = decal(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 5);
    this.nodes = new THREE.InstancedMesh(new THREE.CircleGeometry(0.62, 40).rotateX(-Math.PI / 2), nodeMat, CAMPUS_ROAD_GRAPH.nodes.length);
    this.nodes.name = "road-nodes";
    CAMPUS_ROAD_GRAPH.nodes.forEach((n, i) => {
      this.nodes.setMatrixAt(i, compose(n.x, TEE_Y, n.z, 1, 1));
      this.nodes.setColorAt(i, new THREE.Color(0x222244));
    });
    // Crisp tech-node collar around every junction disc (day teal / night dim violet) — no flat patches.
    this.nodeRingMat = decal(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 6);
    this.nodeRings = new THREE.InstancedMesh(new THREE.RingGeometry(0.66, 0.78, 48).rotateX(-Math.PI / 2), this.nodeRingMat, CAMPUS_ROAD_GRAPH.nodes.length);
    this.nodeRings.name = "road-node-rings";
    CAMPUS_ROAD_GRAPH.nodes.forEach((n, i) => this.nodeRings.setMatrixAt(i, compose(n.x, TEE_Y + 0.001, n.z, 1, 1)));

    // Branches into every hall door (24 each, hidden until the hall is on the active course)
    const coreMat = decal(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 5);
    this.flowMat = decal(new THREE.MeshBasicMaterial({
      color: 0xffffff, map: this.flowTex, transparent: true, depthWrite: false, toneMapped: false,
    }), 6);
    const frameMat = decal(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 6);
    const teeMat = decal(new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false }), 7);
    const n = CAMPUS_BUILDINGS.length;
    this.branchCore = new THREE.InstancedMesh(flat(), coreMat, n);
    this.branchFlow = new THREE.InstancedMesh(flat(), this.flowMat, n);
    this.frames = new THREE.InstancedMesh(frameGeometry(), frameMat, n);
    this.tees = new THREE.InstancedMesh(new THREE.RingGeometry(0.52, 0.86, 48).rotateX(-Math.PI / 2), teeMat, n);
    this.branchCore.name = "door-branch-core";
    this.branchFlow.name = "door-branch-flow";
    this.frames.name = "door-frames";
    this.tees.name = "door-tees";
    this.flowTex.repeat.set(1, 7);

    this.mats = {
      coreNext: new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false, transparent: true, opacity: 0.96 }),
      coreRoute: new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false, transparent: true, opacity: 0.5 }),
      ringNext: new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false, transparent: true, opacity: 0.9, depthWrite: false }),
      ringRoute: new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false, transparent: true, opacity: 0.38, depthWrite: false }),
      beamNext: new THREE.MeshBasicMaterial({ color: 0xffffff, map: beamTexture(), transparent: true, opacity: 0.55, depthWrite: false, toneMapped: false, blending: THREE.AdditiveBlending, side: THREE.DoubleSide }),
      beamRoute: new THREE.MeshBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.18, depthWrite: false, toneMapped: false, blending: THREE.AdditiveBlending, side: THREE.DoubleSide }),
      pulse: new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false, transparent: true, opacity: 0.8, depthWrite: false }),
      edge: new THREE.LineBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.9 }),
    };
    this.mats.beamRoute.map = this.mats.beamNext.map;

    CAMPUS_BUILDINGS.forEach((spec, i) => {
      this.index.set(spec.id, i);
      const [cx, cz] = spec.worldCenter;
      const front = fronts.get(spec.id) ?? cz + (spec.footprint[1] / 2) * S;
      const roadZ = cz + L / 2;
      const frameOuter = front + DOOR_MAT.start + DOOR_MAT.depth;
      const z0 = roadZ - 0.3, z1 = frameOuter + 0.02;
      const len = Math.max(0.5, z0 - z1);
      const core = compose(cx, BRANCH_Y, (z0 + z1) / 2, 0.3, len);
      const flow = compose(cx, BRANCH_Y + 0.002, (z0 + z1) / 2, 1.15, len);
      const frame = compose(cx, FRAME_Y, front + DOOR_MAT.start + DOOR_MAT.depth / 2, 1, 1);
      const tee = compose(cx, TEE_Y + 0.001, roadZ, 1, 1);
      this.branchMats.push([core, flow, frame, tee]);
      for (const m of [this.branchCore, this.branchFlow, this.frames, this.tees]) {
        m.setMatrixAt(i, HIDDEN);
        m.setColorAt(i, new THREE.Color(0xffffff));
      }
      const marker = new Marker(this.mats, cx, roofs.get(spec.id) ?? spec.height * S, cz, beaconZ.get(spec.id) ?? front, i * 0.73);
      this.markers.set(spec.id, marker);
      this.group.add(marker.group);
    });
    for (const m of this.markers.values()) m.setLevel(0);

    this.label = new THREE.Sprite(new THREE.SpriteMaterial({ transparent: true, depthWrite: false, toneMapped: false }));
    this.label.visible = false;
    this.label.renderOrder = 8;
    this.label.raycast = () => undefined;

    for (const m of [this.centerline, this.nodes, this.nodeRings, this.branchCore, this.branchFlow, this.frames, this.tees]) {
      m.frustumCulled = false;
      m.raycast = () => undefined;
      m.instanceMatrix.needsUpdate = true;
      if (m.instanceColor) m.instanceColor.needsUpdate = true;
    }
    this.group.add(this.centerline, this.nodes, this.nodeRings, this.branchCore, this.branchFlow, this.frames, this.tees, this.label);
  }
  setRoute(routeIds: Iterable<string>, nextId: string | null, accent: THREE.Color, dark: boolean) {
    this.route = new Set(routeIds);
    if (nextId) this.route.add(nextId);
    this.next = nextId;
    this.accent.copy(accent);
    this.dark = dark;
    CAMPUS_BUILDINGS.forEach((spec, i) => {
      const on = this.route.has(spec.id);
      const [core, flow, frame, tee] = this.branchMats[i];
      this.branchCore.setMatrixAt(i, on ? core : HIDDEN);
      this.branchFlow.setMatrixAt(i, on ? flow : HIDDEN);
      this.frames.setMatrixAt(i, on ? frame : HIDDEN);
      this.tees.setMatrixAt(i, on ? tee : HIDDEN);
      this.markers.get(spec.id)!.setLevel(!on ? 0 : spec.id === nextId ? 2 : 1);
    });
    for (const m of [this.branchCore, this.branchFlow, this.frames, this.tees]) m.instanceMatrix.needsUpdate = true;
    this.nodeRingMat.color.setHex(dark ? 0x4b4f9a : 0x2dd4bf);
    this.paintMarkers();
    this.paintBranches(0);
    this.updateLabel();
  }

  private tone(c: THREE.Color, strength: number) {
    // Night: hot neon for bloom. Day: deepened accent so it reads against white paving and pale sky.
    if (this.dark) return c.copy(this.accent).lerp(new THREE.Color(0xffffff), 0.18 * strength).multiplyScalar(0.75 + 0.75 * strength);
    return c.copy(this.accent).lerp(new THREE.Color(0x0b3b44), 0.22 * (1 - strength)).multiplyScalar(0.9 + 0.1 * strength);
  }

  private paintMarkers() {
    this.tone(this.mats.coreNext.color, 1);
    // Secondary halls: calmer, desaturated echo of the course colour; primary: full neon + white edges.
    this.tone(this.mats.coreRoute.color, 0.35).lerp(new THREE.Color(this.dark ? 0x8a8fb8 : 0x9fb4bb), 0.35);
    this.tone(this.mats.ringNext.color, 1);
    this.tone(this.mats.pulse.color, 1);
    this.tone(this.mats.ringRoute.color, 0.35).lerp(new THREE.Color(this.dark ? 0x8a8fb8 : 0x9fb4bb), 0.35);
    this.tone(this.mats.beamNext.color, 1);
    this.tone(this.mats.beamRoute.color, 0.5);
    this.mats.edge.color.setHex(this.dark ? 0xffffff : 0xffffff);
    this.mats.edge.opacity = this.dark ? 0.85 : 1;
  }

  private paintBranches(t: number) {
    const pulse = 0.82 + 0.18 * Math.sin(t * 3.6);
    CAMPUS_BUILDINGS.forEach((spec, i) => {
      if (!this.route.has(spec.id)) return;
      const next = spec.id === this.next;
      this.tone(this.scratch, next ? pulse : 0.55);
      this.branchCore.setColorAt(i, this.scratch);
      this.frames.setColorAt(i, this.scratch);
      this.tees.setColorAt(i, this.scratch);
      this.tone(this.scratch, next ? 1 : 0.4);
      this.branchFlow.setColorAt(i, this.scratch);
    });
    for (const m of [this.branchCore, this.branchFlow, this.frames, this.tees]) if (m.instanceColor) m.instanceColor.needsUpdate = true;
  }

  private updateLabel() {
    const spec = this.next ? CAMPUS_BUILDINGS.find((b) => b.id === this.next) : undefined;
    this.label.visible = Boolean(spec);
    if (!spec) return;
    const accentHex = "#" + this.tone(new THREE.Color(), 1).getHexString();
    const key = `${spec.id}|${this.dark}|${accentHex}`;
    if (key === this.labelKey) return;
    this.labelKey = key;
    const mat = this.label.material;
    mat.map?.dispose();
    mat.map = labelTexture(`下一站 · ${spec.shortTitle}`, "#" + this.accent.getHexString(), this.dark);
    mat.needsUpdate = true;
    this.label.scale.set(6.2, 1.36, 1);
  }

  /** Junction discs follow the brightest connected centre-line segment. */
  syncNodes() {
    const c = new THREE.Color(), best = new THREE.Color();
    this.nodeEdges.forEach((edges, i) => {
      let lum = -1;
      for (const e of edges) {
        this.centerline.getColorAt(e, c);
        const l = c.r + c.g + c.b;
        if (l > lum) { lum = l; best.copy(c); }
      }
      this.nodes.setColorAt(i, best);
    });
    if (this.nodes.instanceColor) this.nodes.instanceColor.needsUpdate = true;
  }

  update(t: number, camera?: THREE.Camera) {
    this.flowTex.offset.y = -(t * 0.9) % 1;
    this.paintBranches(t);
    const probe = new THREE.Vector3();
    for (const [id, m] of this.markers) {
      m.update(t);
      if (!m.level) continue;
      // Never let a beacon fill the lens: hide it for occluded buildings or when the camera is right at it.
      probe.set(m.group.position.x, m.crest - 1.3, m.group.position.z);
      const near = camera ? camera.position.distanceTo(probe) < 13 : false;
      m.group.visible = !near && !this.culled.has(id);
    }
    if (this.next) {
      const m = this.markers.get(this.next)!;
      this.label.visible = m.group.visible;
    } else {
      this.label.visible = false;
    }
    if (this.next && this.label.visible) {
      const m = this.markers.get(this.next)!;
      // Label rides beside the primary diamond at its own height (moves with the bob, never detaches)
      // and always opens toward the screen centre so it can't slide under the HUD or off the frame.
      const y = m.crest - 1.25 * 1.05;
      this.label.position.set(m.group.position.x, y, m.group.position.z);
      if (camera) {
        // If the diamond rides above the frame (tall towers at eye level), slide the label down its
        // light beam toward the roof so it stays on screen, below the HUD band.
        const probe = this.label.position.clone();
        if (probe.project(camera).y > 0.7) {
          let lo = m.roofY, hi = y;
          for (let k = 0; k < 10; k++) {
            const mid = (lo + hi) / 2;
            probe.set(m.group.position.x, mid, m.group.position.z).project(camera);
            if (probe.y > 0.7) hi = mid; else lo = mid;
          }
          this.label.position.y = lo;
        }
        // Cap on-screen size: never larger than a hall's name sign when the camera is close.
        const d = camera.position.distanceTo(this.label.position);
        const h = Math.min(1.36, d * 0.042);
        this.label.scale.set(h * 4.56, h, 1);
        const ndc = this.label.position.clone().project(camera);
        const right = ndc.x < 0.15;
        this.label.center.set(right ? -0.16 : 1.16, 0.5);
        if (ndc.y > 0.62) this.label.center.y = 0.5 + (ndc.y - 0.62) * 3.2;
      }
    }
  }

  dispose() {
    this.flowTex.dispose();
    this.label.material.map?.dispose();
    this.mats.beamNext.map?.dispose();
  }
}

/** Unit door frame (outline around the mat) — merged into one geometry so it costs one instance. */
function frameGeometry() {
  const w = DOOR_MAT.halfWidth * 2 + 0.16, d = DOOR_MAT.depth, t = 0.1;
  const parts: THREE.BufferGeometry[] = [];
  const bar = (sx: number, sz: number, x: number, z: number) => parts.push(flat(sx, sz).translate(x, 0, z));
  bar(w, t * 1.6, 0, -d / 2 + t * 0.8); // threshold edge (against the hall plinth) – brightest, widest
  bar(w, t, 0, d / 2 - t / 2);
  for (const s of [-1, 1]) bar(t, d, s * (w / 2 - t / 2), 0);
  // chevron pair on the mat pointing at the door
  for (const k of [0, 1]) {
    const z = 0.25 - k * 0.5;
    for (const s of [-1, 1]) {
      const g = flat(0.78, 0.08);
      g.rotateY(s * 0.6);
      g.translate(s * 0.31, 0, z);
      parts.push(g);
    }
  }
  const merged = mergeFlat(parts);
  parts.forEach((p) => p.dispose());
  return merged;
}

function mergeFlat(parts: THREE.BufferGeometry[]) {
  const positions: number[] = [], normals: number[] = [], uvs: number[] = [], index: number[] = [];
  let offset = 0;
  for (const p of parts) {
    const pos = p.getAttribute("position"), nor = p.getAttribute("normal"), uv = p.getAttribute("uv");
    for (let i = 0; i < pos.count; i++) {
      positions.push(pos.getX(i), pos.getY(i), pos.getZ(i));
      normals.push(nor.getX(i), nor.getY(i), nor.getZ(i));
      uvs.push(uv.getX(i), uv.getY(i));
    }
    const idx = p.getIndex()!;
    for (let i = 0; i < idx.count; i++) index.push(idx.getX(i) + offset);
    offset += pos.count;
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute("position", new THREE.Float32BufferAttribute(positions, 3));
  g.setAttribute("normal", new THREE.Float32BufferAttribute(normals, 3));
  g.setAttribute("uv", new THREE.Float32BufferAttribute(uvs, 2));
  g.setIndex(index);
  return g;
}
