import * as THREE from "three";
import { CAMPUS_ROAD_GRAPH } from "../../roadGraph";
import { DECK_Y, WALL_Z } from "./boulevard";
import { MINT, NEON } from "./palette";

/**
 * Campus life details: holographic guide kiosks at every junction, the south campus gate (twin porcelain
 * pylons + glowing arch + LORE 大學城 holo sign) with reflecting pools and fountain jets.
 * Everything is instanced / merged: ~12 draw calls total.
 */
export const GATE_HALF = 8;

function holoTexture() {
  const canvas = document.createElement("canvas");
  canvas.width = 256;
  canvas.height = 160;
  const c = canvas.getContext("2d")!;
  const g = c.createLinearGradient(0, 0, 0, 160);
  g.addColorStop(0, "rgba(255,255,255,0.55)");
  g.addColorStop(1, "rgba(255,255,255,0.18)");
  c.fillStyle = g;
  c.beginPath();
  c.roundRect(6, 6, 244, 148, 18);
  c.fill();
  c.strokeStyle = "rgba(255,255,255,0.95)";
  c.lineWidth = 5;
  c.stroke();
  // tiny campus grid map + pin
  c.lineWidth = 3;
  for (let i = 0; i < 4; i++) {
    c.beginPath();
    c.moveTo(28 + i * 34, 34);
    c.lineTo(28 + i * 34, 126);
    c.stroke();
  }
  for (let j = 0; j < 3; j++) {
    c.beginPath();
    c.moveTo(28, 34 + j * 46);
    c.lineTo(130, 34 + j * 46);
    c.stroke();
  }
  c.fillStyle = "rgba(255,255,255,1)";
  c.beginPath();
  c.arc(96, 80, 9, 0, Math.PI * 2);
  c.fill();
  for (let k = 0; k < 4; k++) c.fillRect(152, 40 + k * 22, 70 - k * 12, 8);
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  return tex;
}

function signTexture(dark: boolean) {
  const canvas = document.createElement("canvas");
  canvas.width = 1024;
  canvas.height = 192;
  const c = canvas.getContext("2d")!;
  c.clearRect(0, 0, 1024, 192);
  c.font = '800 112px "PingFang TC","Noto Sans TC","Microsoft JhengHei",sans-serif';
  c.textAlign = "center";
  c.textBaseline = "middle";
  c.shadowColor = dark ? "rgba(192,132,252,0.95)" : "rgba(45,212,191,0.6)";
  c.shadowBlur = dark ? 26 : 10;
  c.fillStyle = dark ? "#f5f0ff" : "#0e3a40";
  c.fillText("LORE 大學城", 512, 100);
  const tex = new THREE.CanvasTexture(canvas);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.anisotropy = 8;
  return tex;
}

const m4 = (x: number, y: number, z: number, sx = 1, sy = 1, sz = 1, yaw = 0) =>
  new THREE.Matrix4().compose(
    new THREE.Vector3(x, y, z),
    new THREE.Quaternion().setFromAxisAngle(new THREE.Vector3(0, 1, 0), yaw),
    new THREE.Vector3(sx, sy, sz),
  );

function instanced(geo: THREE.BufferGeometry, mat: THREE.Material, list: THREE.Matrix4[], name: string) {
  const mesh = new THREE.InstancedMesh(geo, mat, list.length);
  list.forEach((m, i) => mesh.setMatrixAt(i, m));
  mesh.name = name;
  mesh.computeBoundingSphere();
  return mesh;
}

export interface CampusPlaza {
  group: THREE.Group;
  applyTheme(dark: boolean): void;
  update(t: number): void;
  dispose(): void;
}

export function buildCampusPlaza(): CampusPlaza {
  const group = new THREE.Group();
  group.name = "campus-plaza";
  const porcelain = new THREE.MeshStandardMaterial({ roughness: 0.34, metalness: 0.06 });
  const silver = new THREE.MeshStandardMaterial({ roughness: 0.26, metalness: 0.8 });
  const glow = new THREE.MeshBasicMaterial({ color: 0xffffff, toneMapped: false });
  const holoTex = holoTexture();
  const holo = new THREE.MeshBasicMaterial({
    map: holoTex, transparent: true, depthWrite: false, toneMapped: false, side: THREE.DoubleSide,
  });
  const water = new THREE.MeshStandardMaterial({ roughness: 0.06, metalness: 0.7 });
  const jet = new THREE.MeshBasicMaterial({ color: 0xffffff, transparent: true, opacity: 0.45, depthWrite: false, toneMapped: false });
  const signMat = new THREE.MeshBasicMaterial({ transparent: true, depthWrite: false, toneMapped: false, side: THREE.DoubleSide });

  // ---- holographic guide kiosks at every junction (NE corner of the plaza, facing its centre) ----
  const bases: THREE.Matrix4[] = [], posts: THREE.Matrix4[] = [], panels: THREE.Matrix4[] = [], caps: THREE.Matrix4[] = [];
  for (const n of CAMPUS_ROAD_GRAPH.nodes) {
    const x = n.x + 4.7, z = n.z - 4.7;
    const yaw = Math.atan2(n.x - x, n.z - z);
    bases.push(m4(x, DECK_Y + 0.06, z));
    posts.push(m4(x, DECK_Y + 0.12, z, 1, 1.45, 1));
    caps.push(m4(x, DECK_Y + 1.58, z, 1, 1, 1, yaw));
    panels.push(m4(x, DECK_Y + 2.05, z, 1, 1, 1, yaw));
  }
  group.add(
    instanced(new THREE.CylinderGeometry(0.36, 0.4, 0.12, 28), porcelain, bases, "kiosk-bases"),
    instanced(new THREE.CylinderGeometry(0.06, 0.08, 1, 12).translate(0, 0.5, 0), silver, posts, "kiosk-posts"),
    instanced(new THREE.BoxGeometry(0.7, 0.05, 0.12), glow, caps, "kiosk-caps"),
    instanced(new THREE.PlaneGeometry(1.15, 0.72), holo, panels, "kiosk-holo"),
  );

  // ---- south campus gate: pylons + arch + glow arch + sign ----
  const gz = WALL_Z;
  const gate = new THREE.Group();
  gate.name = "campus-gate";
  const pylonGeo = new THREE.CapsuleGeometry(0.85, 7.2, 8, 24).translate(0, 4.45, 0);
  for (const s of [-1, 1]) {
    const p = new THREE.Mesh(pylonGeo, porcelain);
    p.position.set(s * GATE_HALF, 0, gz);
    gate.add(p);
    const band = new THREE.Mesh(new THREE.TorusGeometry(0.88, 0.05, 8, 40).rotateX(Math.PI / 2), glow);
    band.position.set(s * GATE_HALF, 2.2, gz);
    const band2 = band.clone();
    band2.position.y = 6.4;
    gate.add(band, band2);
  }
  const arch = new THREE.Mesh(new THREE.TorusGeometry(GATE_HALF, 0.34, 14, 72, Math.PI), porcelain);
  arch.position.set(0, 7.6, gz);
  const archGlowN = new THREE.Mesh(new THREE.TorusGeometry(GATE_HALF, 0.06, 8, 96, Math.PI), glow);
  archGlowN.position.set(0, 7.6, gz - 0.36);
  const archGlowS = archGlowN.clone();
  archGlowS.position.z = gz + 0.36;
  const sign = new THREE.Mesh(new THREE.PlaneGeometry(9.6, 1.8), signMat);
  sign.position.set(0, 10.1, gz);
  gate.add(arch, archGlowN, archGlowS, sign);
  group.add(gate);

  // ---- reflecting pools with fountain jets flanking the gate on the south promenade ----
  const pz = gz - 4.1;
  const rims: THREE.Matrix4[] = [], waters: THREE.Matrix4[] = [], rimGlow: THREE.Matrix4[] = [], jets: THREE.Matrix4[] = [];
  for (const s of [-1, 1]) {
    const px = s * 17;
    for (const e of [-1, 1]) {
      rims.push(m4(px, DECK_Y + 0.16, pz + e * 1.85, 11.6, 0.32, 0.3));
      rims.push(m4(px + e * 5.65, DECK_Y + 0.16, pz, 0.3, 0.32, 3.4));
      rimGlow.push(m4(px, DECK_Y + 0.27, pz + e * 1.68, 11.0, 0.03, 0.05));
    }
    waters.push(m4(px, DECK_Y + 0.22, pz, 11.0, 1, 3.4));
    for (let k = 0; k < 7; k++) jets.push(m4(px - 4.5 + k * 1.5, DECK_Y + 0.22, pz, 1, 1, 1));
  }
  const jetMesh = instanced(new THREE.CylinderGeometry(0.035, 0.07, 1, 8, 1, true).translate(0, 0.5, 0), jet, jets, "fountain-jets");
  group.add(
    instanced(new THREE.BoxGeometry(1, 1, 1), porcelain, rims, "pool-rims"),
    instanced(new THREE.PlaneGeometry(1, 1).rotateX(-Math.PI / 2), water, waters, "pool-water"),
    instanced(new THREE.BoxGeometry(1, 1, 1), glow, rimGlow, "pool-glow"),
    jetMesh,
  );
  for (const o of group.children) o.raycast = () => undefined;
  gate.traverse((o) => { o.raycast = () => undefined; });

  let dark = true;
  function applyTheme(isDark: boolean) {
    dark = isDark;
    porcelain.color.setHex(dark ? 0x2a3150 : 0xeef3f5);
    porcelain.roughness = dark ? 0.5 : 0.34;
    silver.color.setHex(dark ? 0x5b6585 : 0xc9d4da);
    silver.metalness = dark ? 0.5 : 0.8;
    glow.color.setHex(dark ? NEON.violet : MINT.teal);
    if (dark) glow.color.multiplyScalar(1.15);
    holo.color.setHex(dark ? NEON.cyan : 0x16a394);
    holo.opacity = dark ? 0.85 : 0.9;
    water.color.setHex(dark ? 0x1d2a66 : 0x7fd3df);
    water.emissive.setHex(dark ? 0x231a5c : 0x0b3d44);
    water.emissiveIntensity = dark ? 0.6 : 0.15;
    jet.color.setHex(dark ? 0xc7b5ff : 0xe6fffb);
    signMat.map?.dispose();
    signMat.map = signTexture(dark);
    signMat.needsUpdate = true;
  }
  const scratch = new THREE.Matrix4();
  function update(t: number) {
    // fountain jets breathe in a travelling wave
    jets.forEach((base, i) => {
      const h = 0.7 + 0.55 * (0.5 + 0.5 * Math.sin(t * 2.2 - i * 0.7));
      scratch.copy(base).multiply(new THREE.Matrix4().makeScale(1, h, 1));
      jetMesh.setMatrixAt(i, scratch);
    });
    jetMesh.instanceMatrix.needsUpdate = true;
  }
  function dispose() {
    holoTex.dispose();
    signMat.map?.dispose();
  }
  return { group, applyTheme, update, dispose };
}
