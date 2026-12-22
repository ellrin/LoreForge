import * as THREE from "three";
import { Assembly } from "./CampusAtmosphere";
import { activeLook } from "./look";
import { skin } from "./skins";

/** What stands behind the three halls: the newest work, the archive, the open questions, and the course's landmark. */
const solid = (color: number, metalness = .3, roughness = .55) => new THREE.MeshStandardMaterial({ color, metalness, roughness });
const glow = (color: THREE.ColorRepresentation, level = 1) => {
  const mat = new THREE.MeshBasicMaterial({ color, toneMapped: false });
  mat.color.multiplyScalar(level);
  return mat;
};
const wire = (color: THREE.ColorRepresentation, opacity: number) =>
  new THREE.LineBasicMaterial({ color, transparent: true, opacity, depthWrite: false });

function edges(parent: THREE.Object3D, mat: THREE.LineBasicMaterial, geo: THREE.BufferGeometry, x: number, y: number, z: number) {
  const mesh = new THREE.LineSegments(new THREE.EdgesGeometry(geo), mat);
  geo.dispose();
  mesh.position.set(x, y, z);
  parent.add(mesh);
}

/** One shape for every paper. Until its lesson can be opened it is only a drawing of itself. */
export function buildPaperStation(root: THREE.Object3D, accent: number, ready: boolean, dark: boolean, w = 4.4, d = 3.4, h = 3.5) {
  const line = wire(accent, ready ? .5 : dark ? .85 : .95);
  edges(root, line, new THREE.BoxGeometry(w, .14, d), 0, h, 0);
  edges(root, line, new THREE.BoxGeometry(w, .1, d), 0, .05, 0);
  if (!ready) {
    edges(root, line, new THREE.BoxGeometry(w - .2, h, d - .2), 0, h / 2, 0);
    edges(root, line, new THREE.BoxGeometry(1.5, 2, .04), 0, 1.6, -.4);
    return;
  }
  const b = new Assembly();
  const steel = skin(solid(dark ? 0x7d93a8 : 0xb9c8d6, .6, .35), "metal"), slate = skin(solid(dark ? 0x22323f : 0x6e8496), "panel");
  const light = glow(accent, dark ? 1.5 : 1);
  b.box(slate, w, .1, d, 0, .05, 0);
  b.box(slate, w - .3, h, .16, 0, h / 2, -d / 2 + .12);
  b.box(steel, w + .3, .16, d + .3, 0, h, 0);
  b.box(light, w + .1, .05, .06, 0, h - .12, d / 2 + .1);
  for (const x of [-1, 1]) {
    b.box(steel, .14, h, .14, x * (w / 2 - .1), h / 2, d / 2 - .1);
    b.box(light, .05, h - .3, .03, x * (w / 2 - .1), h / 2, d / 2 - .02);
    b.box(steel, .05, .5, .05, x * .5, h + .3, 0);
  }
  b.box(steel, 1.2, .3, .7, 0, .25, -.3);
  b.box(light, 1.3, .05, .05, 0, h + .56, 0);
  b.mount(root);
  // the paper itself, standing on the plinth
  const page = document.createElement("canvas");
  page.width = 192; page.height = 256;
  const ctx = page.getContext("2d")!;
  ctx.fillStyle = "#f3f7fa"; ctx.fillRect(0, 0, 192, 256);
  ctx.fillStyle = "#24384a"; ctx.fillRect(28, 24, 136, 9); ctx.fillRect(54, 40, 84, 6);
  ctx.fillStyle = "#9fb2c1";
  for (let y = 64; y < 232; y += 11) for (const x of [18, 102]) if (!(x === 102 && y > 88 && y < 160)) ctx.fillRect(x, y, y % 4 ? 72 : 58, 4);
  ctx.strokeStyle = "#" + new THREE.Color(accent).getHexString(); ctx.lineWidth = 4;
  ctx.beginPath(); ctx.moveTo(106, 152); ctx.bezierCurveTo(124, 150, 134, 98, 172, 96); ctx.stroke();
  const map = new THREE.CanvasTexture(page);
  map.colorSpace = THREE.SRGBColorSpace;
  const sheet = new THREE.Mesh(new THREE.PlaneGeometry(1.5, 2), new THREE.MeshBasicMaterial({ map, color: dark ? 0xc9d6df : 0xffffff }));
  sheet.position.set(0, 1.55, -.3);
  root.add(sheet);
  const lamp = new THREE.PointLight(accent, 8, 6, 2);
  lamp.position.set(0, h - .6, .8);
  root.add(lamp);
}

export function buildArchive(root: THREE.Object3D, dark: boolean, w: number, d: number, h: number) {
  const b = new Assembly();
  const slate = skin(solid(dark ? 0x2a3947 : 0x7f91a0), "panel"), oak = skin(solid(0x9a6843, .05, .6), "wood");
  const books = skin(new THREE.MeshBasicMaterial({ color: dark ? 0x9fb0c0 : 0xffffff }), "books");
  const lamp = glow(0xffdf9d, dark ? 1.3 : 1);
  b.box(slate, w, .1, d, 0, .05, 0);
  b.box(slate, w, h, .2, 0, h / 2, -d / 2 + .1);
  b.box(slate, w + .3, .24, d + .3, 0, h, 0);
  b.box(lamp, w - .4, .05, .08, 0, h - .16, d / 2 - .1);
  for (const x of [-1, 1]) {
    b.box(slate, .2, h, d, x * (w / 2 - .1), h / 2, 0);
    b.box(books, .5, h - .6, d - .7, x * (w / 2 - .5), (h - .4) / 2, -.1);
  }
  b.box(books, w - 1.4, h - .6, .4, 0, (h - .4) / 2, -d / 2 + .4);
  b.box(oak, 1.7, .1, .8, 0, .95, -.3);
  b.box(oak, 1.3, .85, .5, 0, .5, -.3);
  b.mount(root);
  const light = new THREE.PointLight(0xffdfa8, 9, 6, 2);
  light.position.set(0, h - .7, .4);
  root.add(light);
}

function sign(text: string, dark: boolean) {
  const c = document.createElement("canvas");
  c.width = 512; c.height = 128;
  const ctx = c.getContext("2d")!;
  ctx.fillStyle = dark ? "#1b2833" : "#f2f6f9"; ctx.fillRect(0, 0, 512, 128);
  ctx.fillStyle = dark ? "#ffd58a" : "#7a4a10";
  ctx.font = "600 62px system-ui, 'PingFang TC', 'Noto Sans TC', sans-serif";
  ctx.textAlign = "center"; ctx.textBaseline = "middle";
  ctx.fillText(text, 256, 68);
  const map = new THREE.CanvasTexture(c);
  map.colorSpace = THREE.SRGBColorSpace;
  return new THREE.Mesh(new THREE.PlaneGeometry(4.4, 1.1), new THREE.MeshBasicMaterial({ map }));
}

/** The end of the street is a building site: nobody has solved this part yet. */
export function buildOpenQuestions(dark: boolean) {
  const root = new THREE.Group(), b = new Assembly();
  const pole = solid(dark ? 0x6d7f8e : 0x8e9dab, .6, .5), plank = skin(solid(0x8f6a48, .05, .8), "wood"), lamp = glow(0xffc46b, dark ? 1.6 : 1);
  for (let i = 0; i < 6; i++) for (const z of [0, 2.2]) b.box(pole, .09, 9, .09, -7.5 + i * 3, 4.5, z);
  for (const y of [2.4, 4.8, 7.2, 9]) {
    for (const z of [0, 2.2]) b.box(pole, 15, .07, .07, 0, y, z);
    if (y < 9) b.box(plank, y > 7 ? 6 : 15, .08, 1.9, y > 7 ? -4.5 : 0, y + .06, 1.1);
  }
  for (let i = 0; i < 5; i++) for (const s of [-1, 1]) b.box(pole, .06, 3.8, .06, -6 + i * 3, 1.2 + (i % 3) * 2.4, 2.24, s * .9);
  for (const x of [-7.5, -1.5, 4.5]) b.box(lamp, .16, .16, .16, x, 9.12, 2.2);
  b.mount(root);
  const board = sign("未解問題", dark);
  board.position.set(0, 3.7, 2.34);
  root.add(board);
  return root;
}

/** The one large shape that tells courses apart from far away. */
export function buildLandmark(dark: boolean) {
  const root = new THREE.Group(), b = new Assembly();
  const { landmark: kind, accent, facade } = activeLook();
  if (kind === "none") return root;
  const body = skin(solid(dark ? 0x3a4c5e : 0xa9b9c6, .45, .5), facade), light = glow(accent, dark ? 1.8 : 1);
  const add = (geo: THREE.BufferGeometry, mat: THREE.Material, x: number, y: number, z: number, turn?: [number, number, number]) => {
    const mesh = new THREE.Mesh(geo, mat);
    mesh.position.set(x, y, z);
    if (turn) mesh.rotation.set(...turn);
    root.add(mesh);
  };
  if (kind === "tower") {
    for (let i = 0; i < 6; i++) { b.box(body, 8 - i * 1.1, 6, 8 - i * 1.1, 0, 3 + i * 6, 0); b.box(light, 8.1 - i * 1.1, .16, 8.1 - i * 1.1, 0, 6 + i * 6, 0); }
    b.box(light, .2, 9, .2, 0, 40, 0);
  } else if (kind === "arch") {
    add(new THREE.TorusGeometry(15, 1.3, 12, 48, Math.PI), body, 0, 0, 0);
    add(new THREE.TorusGeometry(13.5, .12, 8, 64, Math.PI), light, 0, 0, .4);
  } else if (kind === "dome") {
    add(new THREE.SphereGeometry(13, 32, 16, 0, Math.PI * 2, 0, Math.PI / 2), body, 0, 3, 0);
    add(new THREE.CylinderGeometry(13.2, 13.2, 3, 40), body, 0, 1.5, 0);
    add(new THREE.TorusGeometry(13.3, .12, 8, 64), light, 0, 3, 0, [Math.PI / 2, 0, 0]);
  } else if (kind === "crane") {
    b.box(body, 1.4, 30, 1.4, -6, 15, 0); b.box(body, 26, 1.1, 1.1, 3, 30, 0); b.box(body, 3, 2.4, 2.4, -9, 28.6, 0);
    b.box(light, .1, 14, .1, 11, 23, 0); b.box(light, 26, .12, .12, 3, 30.7, 0); b.box(light, 1.6, .6, 1.6, 11, 16, 0);
  } else if (kind === "tree") {
    add(new THREE.CylinderGeometry(.7, 1.9, 16, 10), body, 0, 8, 0);
    for (let i = 0; i < 9; i++) {
      const a = i * 2.4, r = i ? 5.2 : 0;
      add(new THREE.IcosahedronGeometry(4.2 - (i % 3) * .6, 1), solid(dark ? 0x2b5a50 : 0x6fa36f, 0, .9), Math.cos(a) * r, 18 + (i % 4) * 2.2, Math.sin(a) * r);
      b.box(light, .3, .3, .3, Math.cos(a) * (r + 3), 16 + (i % 5) * 2, Math.sin(a) * (r + 3));
    }
  } else {
    b.box(body, 5, 3, 5, 0, 1.5, 0);
    for (let i = 0; i < 3; i++) add(new THREE.TorusGeometry(12 - i * 3, i ? .25 : .5, 10, 72), i ? light : body, 0, 16, 0, [i * .7, i * .9, 0]);
  }
  b.mount(root);
  return root;
}
