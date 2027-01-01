// Run with node preflight.mjs --render for geometry, projection and WebGL checks.
// Add --images to also emit the contact sheets as data URLs.
import { build } from "esbuild";
import { chromium } from "playwright";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
process.chdir(fileURLToPath(new URL(".", import.meta.url)));
process.env.TMPDIR = process.cwd();
const bundle = await build({
  stdin: {
    contents:
      'import * as T from "three";import hooks from "./index";import {CAMPUS_BUILDINGS as specs} from "../roadGraph";Object.assign(window,{T,hooks,specs})',
    resolveDir: process.cwd(),
  },
  bundle: true,
  write: false,
});
const browser = await chromium.launch({ channel: "chrome", args: ["--enable-unsafe-swiftshader"] });
try {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text().slice(0, 300));
  });
  await page.route("**/*", async (route) => {
    const file = new URL(route.request().url()).pathname;
    if (/^\/art-assets\/textures\/[a-z0-9-]+\.png$/.test(file))
      return route.fulfill({
        body: await readFile("../../../../docs/art/assets/" + file.slice("/art-assets/".length)),
        contentType: "image/png",
      });
    return route.fulfill({ body: "<body></body>", contentType: "text/html" });
  });
  await page.goto("http://localhost/");
  await page.addScriptTag({ content: bundle.outputFiles[0].text });
  const results = await page.evaluate(async (render) => {
    const { T, hooks, specs } = window,
      ctx = { dark: false },
      issues = [],
      summary = [];
    const scene = new T.Scene(),
      key = new T.DirectionalLight(0xfff5e4, 1.15);
    key.position.set(12, 18, 9);
    scene.add(key, new T.HemisphereLight(0xe3efff, 0x677685, 1.5));
    scene.background = new T.Color(0xc5d7e2);
    const renderer = render ? new T.WebGLRenderer({ antialias: true }) : null;
    renderer?.setSize(640, 360);
    const sheet = document.createElement("canvas");
    sheet.width = 1280;
    sheet.height = 720;
    if (specs.length !== 24) issues.push(["exterior count", specs.length]);
    let batches = 0;
    const outside = document.createElement("canvas");
    outside.width = 1440;
    outside.height = 540;
    const exteriorCamera = new T.PerspectiveCamera(40, 16 / 9, 0.08, 260);

    for (const spec of specs) {
      const b = hooks.buildBuildingExterior(spec, ctx),
        bounds = new T.Box3().setFromObject(b.group, true);
      batches = Math.max(batches, b.batchCount);
      if (b.batchCount > 8 || bounds.min.y !== 0) issues.push([spec.id, b.batchCount, bounds.min.y]);
      if (renderer) {
        scene.add(b.group);
        const n = specs.indexOf(spec);
        exteriorCamera.position.set(6, 9, 14);
        exteriorCamera.lookAt(0, 3, 0);
        b.applyTheme({ dark: true });
        renderer.render(scene, exteriorCamera);
        if (!renderer.info.render.calls) issues.push([spec.id, "empty dark exterior"]);
        b.applyTheme(ctx);
        renderer.render(scene, exteriorCamera);
        outside.getContext("2d").drawImage(renderer.domElement, (n % 6) * 240, Math.floor(n / 6) * 135, 240, 135);
      }
      b.dispose();
    }
    summary.push([specs.length, batches]);
    const shots = [];
    const overview = document.createElement("canvas");
    overview.width = 1920;
    overview.height = 1620;
    for (const key of ["wallChart", "windowView", "centerpieceProp"])
      if (new Set(specs.map((s) => s.visualDiff[key])).size !== 24) issues.push(["duplicate", key]);
    const pixels = [new Set(), new Set()],
      models = new Set();
    const templates = new Set(specs.map((b) => b.templateId));
    if (templates.size !== 8 || [...templates].some((t) => !hooks.supportedTemplates.includes(t)))
      issues.push(["template coverage"]);
    for (const k of [1, 0.8, 1.15])
      for (const spec of specs) {
        const id = spec.id;
        const room = { width: 36 * k, depth: 28 * k, ceilingHeight: 7.8 * k, doorClearZone: [18 * k, 2.2 * k, 4 * k] };
        const b = hooks.buildClassroomInterior(spec, room, ctx);
        if (!b?.group) {
          issues.push([id, k, "fallback"]);
          continue;
        }
        const g = b.group;
        scene.add(g);
        b.update(2);
        g.updateMatrixWorld(true);
        const bad = (...a) => issues.push([id, k, ...a]);
        const bounds = new T.Box3().setFromObject(g, true);
        if (
          bounds.min.x < -0.001 ||
          bounds.min.z < -0.001 ||
          bounds.min.y < -0.001 ||
          bounds.max.x > room.width + 0.001 ||
          bounds.max.z > room.depth + 0.001 ||
          bounds.max.y > room.ceilingHeight
        )
          bad("bounds", bounds.min.toArray(), bounds.max.toArray());
        const obs = b.obstacles;
        const overlap = ([a, b, c, d], [u, v, w, h]) =>
          a < w - 0.0001 && c > u + 0.0001 && b < h - 0.0001 && d > v + 0.0001;
        const door = [15.8 * k, 24 * k, 20.2 * k, 28 * k];
        obs.forEach((o, i) => {
          if (o[0] < 0 || o[1] < 0 || o[2] > room.width || o[3] > room.depth) bad("obstacle bounds", i);
          if (overlap(o, door)) bad("door", i);
          for (let j = 0; j < i; j++) if (overlap(o, obs[j])) bad("overlap", i, j);
        });
        const persons = g.children.filter((o) => o.userData.artNpc);
        const added = ["seminar-salon", "immersion-street", "generic-seminar", "home-base"].includes(spec.templateId);
        if (
          persons.length !== b.npcs.length ||
          (added
            ? persons.length !== (id === "home-base" ? 2 : 7)
            : persons.length < (spec.templateId === "lecture-hall" ? 7 : 8))
        )
          bad("NPC count", persons.length);
        const boxes = persons.map((o) => new T.Box3().setFromObject(o, true));
        for (const t of [0, 1, 4, 7, 10]) {
          b.update(t);
          g.updateMatrixWorld(true);
          persons.forEach((o, i) => boxes[i].union(new T.Box3().setFromObject(o, true)));
        }
        b.update(2);
        g.updateMatrixWorld(true);
        boxes.forEach(({ min, max }, i) => {
          const name = persons[i].name;
          if (Math.abs(min.y - b.npcs[i].position[1]) > 0.001 || min.y < -0.001 || min.y > (added ? 0.2001 : 0.2201))
            bad("feet", name, min.y);
          obs.forEach((o, j) => {
            if (min.y < 0.01 && overlap([min.x, min.z, max.x, max.z], o)) bad("collision", name, j);
          });
          boxes.slice(0, i).forEach((h) => {
            if (h.intersectsBox(boxes[i])) bad("pair", name);
          });
        });
        const supported = new Set();
        const floor = new T.Box3().setFromObject(g.getObjectByName("floor-slab"), true);
        if (
          Math.abs(floor.max.y - 0.008) > 0.0001 ||
          Math.abs(floor.min.y - 0.002) > 0.0001 ||
          floor.min.z > 0.001 ||
          floor.max.z < room.depth - 0.001
        )
          bad("floor");
        boxes.forEach(({ min, max }, j) => {
          if (
            Math.abs(min.y - floor.max.y) < 0.001 &&
            min.x >= floor.min.x &&
            max.x <= floor.max.x &&
            min.z >= floor.min.z &&
            max.z <= floor.max.z
          )
            supported.add(j);
        });
        let slots = 0,
          roof = 0,
          beams = 0,
          highest = 0;
        for (const m of g.children)
          if (m.isInstancedMesh)
            for (let i = 0; i < m.count; i++) {
              const a = new T.Matrix4();
              m.getMatrixAt(i, a);
              const box = new T.Box3(new T.Vector3(-0.5, -0.5, -0.5), new T.Vector3(0.5, 0.5, 0.5)).applyMatrix4(a);
              const world = box.clone().applyMatrix4(g.matrixWorld);
              boxes.forEach((body, j) => {
                if (
                  Math.abs(world.max.y - body.min.y) < 0.005 &&
                  overlap(
                    [world.min.x, world.min.z, world.max.x, world.max.z],
                    [body.min.x, body.min.z, body.max.x, body.max.z],
                  )
                )
                  supported.add(j);
                if (world.max.y > body.min.y + 0.01 && world.intersectsBox(body))
                  bad(
                    "mesh",
                    persons[j].name,
                    box.min.toArray().map((v) => v.toFixed(2)),
                  );
              });
              const { min: l, max: h } = box;
              if (overlap([l.x, l.z, h.x, h.z], [15.8, 24, 20.2, 28])) bad("door mesh", i);
              if (l.y >= 4.5 && h.z - l.z > 1 && h.x - l.x > 30 && h.z - l.z < 1.4) slots++;
              if (added) {
                highest = Math.max(highest, h.y);
                const underside = id === "home-base" ? 3.55 : 4.55;
                if (Math.abs(l.y - underside) < 0.001 && h.x - l.x > 35 && h.z - l.z >= 23.99) roof++;
                if (
                  Math.abs(h.y - 3.55) < 0.001 &&
                  Math.abs(h.x - l.x - 22) < 0.001 &&
                  Math.abs(h.z - l.z - 0.32) < 0.001
                )
                  beams++;
              } else if (
                l.y >= 4.5 &&
                ((h.z - l.z > 4 && h.x - l.x < 0.1) ||
                  (h.x - l.x > 4 && h.z - l.z < 0.1) ||
                  Math.abs(a.elements[1]) + Math.abs(a.elements[2]) + Math.abs(a.elements[6]) > 0.001)
              )
                bad("ceiling", i);
            }
        if (supported.size !== persons.length) bad("support", supported.size);
        if (slots !== (added ? 0 : 3)) bad("slots", slots);
        if (added && (id === "dept-lang" ? highest < 6 : roof !== 1)) bad("roof", roof, highest);
        if (id === "home-base" && beams !== 3) bad("home beams", beams);
        const board = g.getObjectByName(spec.visualDiff.wallChart);
        if (!board || !g.getObjectByName(spec.visualDiff.windowView)) {
          bad("missing chart or window");
          b.dispose();
          continue;
        }
        if (
          spec.templateId === "observation-lab" &&
          id !== "dept-psy" &&
          (g.getObjectByName("reading-rug") || g.getObjectByName("coding"))
        )
          bad("play area");

        if (k === 1) {
          const view = g.getObjectByName(spec.visualDiff.windowView);
          for (const [i, m] of [board, view].entries()) {
            const canvas = m.material.map.image;
            const preview = document.createElement("canvas");
            preview.width = 128;
            preview.height = 32;
            preview.getContext("2d").drawImage(canvas, 0, 0, 128, 32);
            pixels[i].add(preview.toDataURL());
          }
          // Compare real teaching-area geometry, ignoring backdrop, signage, people and lobby.
          const instances = g.children.filter((m) => m.isInstancedMesh);
          let hash = 0;
          for (const m of instances) {
            const a = m.instanceMatrix.array;
            for (let n = 0; n < a.length; n += 16) {
              if (a[n + 12] < 9 || a[n + 12] > 27 || a[n + 13] > 4 || a[n + 14] < 3 || a[n + 14] > 16) continue;
              for (let j = n; j < n + 16; j++) hash = (Math.imul(hash, 31) + Math.round(a[j] * 1000)) | 0;
            }
          }
          models.add(hash);
          if (!b.npcs.some((n) => n.name === spec.visualDiff.npcRoleLabel)) bad("role");
          if (g.userData.colorTempK !== spec.visualDiff.colorTempK) bad("temperature");
        }
        {
          const chartBounds = new T.Box3().setFromObject(board, true);
          const [low, high] =
            id === "home-base" ? [1.65, 3.03] : spec.templateId === "seminar-salon" ? [1.6, 4.15] : [1.48, 4.25];
          if (Math.abs(chartBounds.min.y - low) > 0.001 || Math.abs(chartBounds.max.y - high) > 0.001)
            bad("chart height");
          if (!g.getObjectByName(spec.visualDiff.windowView) || g.name !== spec.visualDiff.centerpieceProp)
            bad("motif");
          if (id === "home-base" && !b.npcs.some((p) => p.role === "mentor" && p.styleKey === "echo")) bad("Echo");
        }
        const eye = new T.Vector3(18 * k, 1.78, 23.8 * k);
        const ray = new T.Raycaster(),
          hits = [];
        const blockers = [];
        g.traverse((m) => {
          if (!m.isMesh || m === board) return;
          if (m.isInstancedMesh) {
            for (let i = 0; i < m.count; i++) {
              const a = new T.Matrix4();
              m.getMatrixAt(i, a);
              a.premultiply(m.matrixWorld);
              const bb = new T.Box3(new T.Vector3(-0.5, -0.5, -0.5), new T.Vector3(0.5, 0.5, 0.5)).applyMatrix4(a);
              if (bb.max.y < 1.37 || bb.max.z < 0.54 * k || bb.min.z > eye.z) continue;
              const instance = new T.Mesh(m.geometry, m.material);
              instance.matrixWorld.copy(a);
              blockers.push(instance);
            }
          } else blockers.push(m);
        });
        for (let i = 0; i <= 128; i++)
          for (let j = 0; j <= 32; j++) {
            const p = board.localToWorld(new T.Vector3((i / 128 - 0.5) * 0.999, (j / 32 - 0.5) * 0.999, 0));
            ray.set(eye, p.clone().sub(eye).normalize());
            ray.far = p.distanceTo(eye) - 0.001;
            const hit = ray.intersectObjects(blockers, false)[0];
            if (hit) hits.push(hit.point.toArray());
          }
        if (hits.length) bad("chart", hits.length, hits[0]);
        if (renderer && k === 1) await new Promise((done) => setTimeout(done, 100));
        for (const [i, [x, z, u, v]] of [
          [18, 23.8, 18, 4],
          [21, 15.5, 1.5, 14.5],
          [15, 15.5, 34.5, 14.5],
          [18, 15.5, 18, 27.5],
        ].entries()) {
          const cam = new T.PerspectiveCamera(50, 16 / 9, 0.08, 260);
          cam.position.set(x * k, 1.78, z * k);
          cam.lookAt(u * k, 1.75, v * k);
          cam.updateMatrixWorld();
          boxes.forEach(({ min, max }, j) => {
            const bb = new T.Box3();
            for (const x of [min.x, max.x])
              for (const y of [min.y, max.y])
                for (const z of [min.z, max.z]) {
                  const p = new T.Vector3(x, y, z).project(cam);
                  if (p.z < 1 && p.z > 0) bb.expandByPoint(p);
                }
            if (bb.max.x > -1 && bb.min.x < 1 && (bb.min.x < -1 || bb.max.x > 1 || bb.min.y < -1 || bb.max.y > 1))
              bad("crop", i, persons[j].name);
          });
          if (renderer) {
            b.applyTheme({ dark: true });
            renderer.render(scene, cam);
            if (!renderer.info.render.calls) bad("empty dark frame", i);
            b.applyTheme(ctx);
            renderer.render(scene, cam);
            if (!renderer.info.render.calls) bad("empty frame", i);
            const n = specs.indexOf(spec);
            if (k === 1 && i === 0)
              overview
                .getContext("2d")
                .drawImage(renderer.domElement, (n % 4) * 480, Math.floor(n / 4) * 270, 480, 270);
            sheet.getContext("2d").drawImage(renderer.domElement, (i % 2) * 640, Math.floor(i / 2) * 360);
          }
        }
        if (renderer && k === 1) shots.push(sheet.toDataURL("image/jpeg", 0.87));
        summary.push([id, k, obs.length, boxes.length]);
        b.dispose();
      }
    for (const set of [...pixels, models]) if (set.size !== 24) issues.push(["repeated artwork", set.size]);
    summary.push(["distinct charts, views, layouts", ...pixels.map((p) => p.size), models.size]);
    if (renderer) shots.push(outside.toDataURL("image/jpeg", 0.86), overview.toDataURL("image/jpeg", 0.9));
    return { issues, summary, shots };
  }, process.argv.includes("--render"));
  results.issues.push(...errors);
  if (process.argv.includes("--images")) {
    const selection = process.argv
      .find((arg) => arg.startsWith("--sheets="))
      ?.slice(9)
      .split(",")
      .map(Number);
    results.shots.forEach((shot, i) => {
      if (!selection || selection.includes(i)) console.log(shot);
    });
  }
  console.log(JSON.stringify(results.summary), JSON.stringify(results.issues));
  process.exitCode = Number(results.issues.length > 0);
} finally {
  await browser.close();
}
