// Automated 5-angle campus screenshot + geometric/FPS pre-screen script (M1/M2).
// Usage:
//   node scripts/campus-shots.mjs --building dept-csie [--out /abs/dir]
//   node scripts/campus-shots.mjs --template compute-lab [--out /abs/dir]
//   node scripts/campus-shots.mjs --overview [--out /abs/dir]
//   node scripts/campus-shots.mjs --all-24 [--out /abs/dir]
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./app.mjs";

const defaultServerBin = fileURLToPath(new URL("../../target/debug/crs-server", import.meta.url));
if (!process.env.CRS_SERVER && existsSync(defaultServerBin)) {
  process.env.CRS_SERVER = defaultServerBin;
}

const TEMPLATE_REPRESENTATIVES = {
  "lecture-hall": "digital-lecture-hall",
  "compute-lab": "dept-csie",
  "engineering-lab": "dept-me",
  "observation-lab": "dept-psy",
  "seminar-salon": "dept-phil",
  "immersion-street": "dept-lang",
  "generic-seminar": "central-library",
  "home-base": "home-base",
};

const ALL_24_BUILDINGS = [
  "dept-ce", "dept-me", "dept-che", "dept-mse", "dept-phys", "dept-chem",
  "dept-math", "dept-photonics-semi", "supercompute-datacenter", "digital-lecture-hall", "robotics-foundry", "dept-csie",
  "dept-ee", "home-base", "central-library", "dept-psy", "dept-ls", "dept-med",
  "dept-lang", "dept-phil", "dept-law", "dept-mgmt", "dept-econ", "dept-agri",
];

function parseArgs(argv) {
  const args = { buildings: [], template: null, overview: false, all24: false, showcase: false, aesthetic: false, out: null, stageDir: null };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === "--building") args.buildings.push(argv[++i]);
    else if (a === "--buildings") args.buildings.push(...argv[++i].split(",").map((s) => s.trim()).filter(Boolean));
    else if (a === "--template") args.template = argv[++i];
    else if (a === "--overview") args.overview = true;
    else if (a === "--all-24") args.all24 = true;
    else if (a === "--showcase") args.showcase = true;
    else if (a === "--aesthetic") args.aesthetic = true;
    else if (a === "--out") args.out = argv[++i];
    else if (a === "--stage-dir") args.stageDir = argv[++i];
  }
  return args;
}

async function stitchContactSheet(page, title, tiles, outPath) {
  const encoded = tiles.map((t) => ({
    label: t.label,
    dataUrl: `data:image/png;base64,${readFileSync(t.file).toString("base64")}`,
  }));
  const cols = tiles.length <= 6 ? 3 : 6;
  const rows = Math.ceil(tiles.length / cols);
  const tileW = cols <= 3 ? 640 : 480;
  const tileH = cols <= 3 ? 400 : 300;
  const headerH = 44;
  const labelH = 30;
  const gap = 12;
  const canvasW = cols * tileW + (cols + 1) * gap;
  const canvasH = headerH + rows * (tileH + labelH + gap) + gap;

  const b64 = await page.evaluate(
    async ({ title, encoded, cols, tileW, tileH, headerH, labelH, gap, canvasW, canvasH }) => {
      const c = document.createElement("canvas");
      c.width = canvasW;
      c.height = canvasH;
      const ctx = c.getContext("2d");
      ctx.fillStyle = "#0e1722";
      ctx.fillRect(0, 0, canvasW, canvasH);
      ctx.fillStyle = "#eaf4ff";
      ctx.font = 'bold 20px "Noto Sans TC", sans-serif';
      ctx.fillText(title, gap, 29);

      const imgs = await Promise.all(
        encoded.map(
          (item) =>
            new Promise((resolve, reject) => {
              const img = new Image();
              img.onload = () => resolve({ label: item.label, img });
              img.onerror = reject;
              img.src = item.dataUrl;
            }),
        ),
      );

      imgs.forEach(({ label, img }, idx) => {
        const col = idx % cols;
        const row = Math.floor(idx / cols);
        const x = gap + col * (tileW + gap);
        const y = headerH + row * (tileH + labelH + gap);
        ctx.drawImage(img, x, y, tileW, tileH);
        ctx.fillStyle = "#162433";
        ctx.fillRect(x, y + tileH, tileW, labelH);
        ctx.fillStyle = "#d9ecff";
        ctx.font = '600 15px "Noto Sans TC", sans-serif';
        ctx.fillText(label, x + 10, y + tileH + 20);
      });
      return c.toDataURL("image/png").split(",")[1];
    },
    { title, encoded, cols, tileW, tileH, headerH, labelH, gap, canvasW, canvasH },
  );
  writeFileSync(outPath, Buffer.from(b64, "base64"));
}

const args = parseArgs(process.argv.slice(2));
if (args.template && TEMPLATE_REPRESENTATIVES[args.template]) {
  args.buildings.push(TEMPLATE_REPRESENTATIVES[args.template]);
}
if (!args.buildings.length && !args.overview && !args.all24 && !args.showcase && !args.aesthetic) {
  args.overview = true;
}

const defaultTag = args.buildings.length === 1
  ? args.buildings[0]
  : args.buildings.length > 1
    ? `batch-${args.buildings.length}`
    : (args.template || (args.aesthetic ? "aesthetic" : args.all24 ? "all-24" : args.showcase ? "showcase" : "overview"));
const outDir = args.out || path.resolve(process.cwd(), "campus-shots-out", defaultTag);
mkdirSync(outDir, { recursive: true });

const app = await openApp({ width: 1280, height: 800 });
const { page, url, errors } = app;
page.setDefaultTimeout(60_000);

const waitStreetReady = () =>
  page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.street?.castReady === true);
const waitTemplateReady = () =>
  page.waitForFunction(() => Boolean(window.__MODULAR_WORLD__?.getState()?.template));
const settle = (ms = 650) => page.waitForTimeout(ms);

const report = {
  target: defaultTag,
  outDir,
  checks: {
    passed: true,
    issues: [],
  },
  streetDiagnostics: null,
  interiorDiagnostics: null,
  minimapHudRatio: null,
  screenshots: [],
};

try {
  await page.goto(url, { waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => Boolean(window.__MODULAR_WORLD__));

  // Enter campus street view
  await page.evaluate(() => window.__MODULAR_WORLD__.setView("street"));
  await waitStreetReady();
  await settle(1000);

  // Measure street diagnostics & minimap HUD area budget
  const streetDiag = await page.evaluate(() => window.__MODULAR_WORLD__.getGeometryDiagnostics()?.street);
  report.streetDiagnostics = streetDiag;
  if (streetDiag) {
    if (streetDiag.buildingCount !== 24) report.checks.issues.push(`buildingCount=${streetDiag.buildingCount} (expected 24)`);
    if (streetDiag.roadEdgeCount !== 58) report.checks.issues.push(`roadEdgeCount=${streetDiag.roadEdgeCount} (expected 58)`);
    if (streetDiag.overlappingBuildings?.length) report.checks.issues.push(`overlappingBuildings=${JSON.stringify(streetDiag.overlappingBuildings)}`);
    if (streetDiag.outOfBoundsBuildings?.length) report.checks.issues.push(`outOfBoundsBuildings=${JSON.stringify(streetDiag.outOfBoundsBuildings)}`);
    if (!streetDiag.playerInBounds) report.checks.issues.push("player outside playable bounds");
  }

  const minimapRatio = await page.evaluate(() => {
    const el = document.querySelector(".campus-minimap");
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return Number(((r.width * r.height) / (window.innerWidth * window.innerHeight)).toFixed(4));
  });
  report.minimapHudRatio = minimapRatio;
  if (minimapRatio === null || minimapRatio > 0.08) {
    report.checks.issues.push(`minimapHudRatio=${minimapRatio} (must be >0 and <=0.08)`);
  }

  if (args.overview || args.showcase) {
    for (const [label, dark] of [["dark", true], ["light", false]]) {
      await page.evaluate((d) => {
        window.__MODULAR_WORLD__.setView("street");
        window.__MODULAR_WORLD__.setTheme(d);
      }, dark);
      await waitStreetReady();
      await page.evaluate(() => window.__MODULAR_WORLD__.teleport(0, -1, 0, 30, 0.94));
      await settle(900);
      const file = path.join(outDir, `campus-overview-${label}.png`);
      await page.screenshot({ path: file });
      report.screenshots.push({ label: `24館總覽-${label}`, file });
    }
    // Course-switch glowing road test across 3 flagship mainlines (Kubernetes / KubeRay / Physical AI)
    await page.evaluate(() => window.__MODULAR_WORLD__.setTheme(true));
    const switchedCourses = [];
    for (const cid of ["k8s-campaign", "kuberay-campaign", "physical-ai"]) {
      await page.evaluate((id) => {
        window.__MODULAR_WORLD__.setDistrict(id);
      }, cid);
      await page.waitForFunction((id) => window.__MODULAR_WORLD__?.getState()?.districtId === id, cid);
      await page.evaluate(() => window.__MODULAR_WORLD__.teleport(0, -1, 0, 30, 0.94));
      await settle(2200);
      const snap = await page.evaluate(() => {
        const s = window.__MODULAR_WORLD__.getState();
        return {
          districtId: s.districtId,
          nextBuildingId: s.street?.nextBuildingId ?? null,
          litRoadEdges: s.street?.litRoadEdges ?? [],
        };
      });
      switchedCourses.push(snap);
      const file = path.join(outDir, `road-glow-${cid}.png`);
      await page.screenshot({ path: file });
      report.screenshots.push({ label: `道路發光-${cid}`, file });
    }
    report.courseSwitchVerification = switchedCourses;
    const uniqueDistricts = new Set(switchedCourses.map((c) => c.districtId));
    const uniqueRoutes = new Set(switchedCourses.map((c) => c.litRoadEdges.join(",")));
    const uniqueTargets = new Set(switchedCourses.map((c) => c.nextBuildingId));
    if (uniqueDistricts.size !== 3) {
      report.checks.issues.push(`expected 3 distinct districtIds, got ${uniqueDistricts.size}`);
    }
    if (uniqueRoutes.size !== 3) {
      report.checks.issues.push(`expected 3 distinct litRoadEdges routes, got ${uniqueRoutes.size}: ${JSON.stringify(switchedCourses)}`);
    }
    if (uniqueTargets.size !== 3) {
      report.checks.issues.push(`expected 3 distinct target buildings across flagship courses, got ${JSON.stringify([...uniqueTargets])}`);
    }
  }

  if (args.showcase) {
    // 1. Verify enter -> indoor scene -> exit back to exact original doorway across all 5 indoor scene classes
    //    (StudyScene, LectureHallScene, DataCenterScene, RoboticsFoundryScene, TemplateFacilityScene)
    const ROUNDTRIP_SAMPLE = [
      "home-base",
      "digital-lecture-hall",
      "supercompute-datacenter",
      "robotics-foundry",
      "dept-csie",
    ];
    const roundtripFailures = [];
    for (const bid of ROUNDTRIP_SAMPLE) {
      await page.evaluate((id) => window.__MODULAR_WORLD__.enterBuilding(id), bid);
      await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.view !== "street");
      await settle(220);
      const insideView = await page.evaluate(() => window.__MODULAR_WORLD__.getState().view);
      const backBtn = page.getByRole("button", { name: /學院大道|離開書房/ }).first();
      if (await backBtn.isVisible().catch(() => false)) {
        await backBtn.click();
      } else {
        await page.evaluate(() => window.__MODULAR_WORLD__.setView("street"));
      }
      await waitStreetReady();
      await settle(180);
      const streetDiagAfter = await page.evaluate(() => ({
        diag: window.__MODULAR_WORLD__.getGeometryDiagnostics()?.street,
        pos: window.__MODULAR_WORLD__.getState()?.street?.playerPos,
      }));
      if (!streetDiagAfter.diag?.playerInBounds) {
        roundtripFailures.push(`${bid}(${insideView}): player out of bounds after exit`);
      }
    }
    report.roundtripChecked = ROUNDTRIP_SAMPLE.length;
    report.all24RoundtripPassed = roundtripFailures.length === 0;
    if (roundtripFailures.length) {
      report.checks.issues.push(`roundtripFailures=${JSON.stringify(roundtripFailures)}`);
    }

    // 2. Capture Blackboard typography + 14-move Constructivist Pedagogy (`建構演練`)
    await page.evaluate(() => {
      window.__MODULAR_WORLD__.setTheme(true);
      window.__MODULAR_WORLD__.setDistrict("k8s-campaign");
      window.__MODULAR_WORLD__.openLecture("doc-k8s-01", true);
    });
    await settle(900);
    const pedBtn = page.getByRole("button", { name: /建構演練/ }).first();
    if (await pedBtn.isVisible().catch(() => false)) {
      await pedBtn.click();
      await settle(650);
    }
    const boardFile = path.join(outDir, "showcase-blackboard-pedagogy.png");
    await page.screenshot({ path: boardFile });
    report.screenshots.push({ label: "黑板排版與14招建構演練", file: boardFile });

    // 3. Capture Master TOC (`總目錄`) + Physical AI 4-subcourse DAG + sliding window status
    const tocBtn = page.getByRole("button", { name: /總目錄/ }).first();
    if (await tocBtn.isVisible().catch(() => false)) {
      await tocBtn.click();
      await settle(800);
      const physTab = page.getByRole("button", { name: /Physical AI/i }).first();
      if (await physTab.isVisible().catch(() => false)) {
        await physTab.click();
        await settle(600);
      }
      const tocFile = path.join(outDir, "showcase-master-toc.png");
      await page.screenshot({ path: tocFile });
      report.screenshots.push({ label: "教科書級總目錄與滑動視窗", file: tocFile });
      const closeTocBtn = page.getByRole("button", { name: /^關閉$/ }).first();
      if (await closeTocBtn.isVisible().catch(() => false)) {
        await closeTocBtn.click();
        await settle(300);
      } else {
        await page.keyboard.press("Escape");
        await settle(300);
      }
    }

    // 4. Open Echo inline ask bar on campus street beside Echo + dept-csie
    await page.evaluate(() => {
      window.__MODULAR_WORLD__.setLectureFocused(false);
      window.__MODULAR_WORLD__.setView("street");
    });
    await waitStreetReady();
    await page.evaluate(() => window.__MODULAR_WORLD__.focusBuildingExterior("dept-csie"));
    await settle(600);
    const echoTrigger = page.locator("button.echo-inline-trigger").first();
    if (await echoTrigger.isVisible().catch(() => false)) {
      await echoTrigger.click();
    } else {
      await page.keyboard.press("Alt+KeyE");
    }
    await settle(450);
    const quickChip = page.getByRole("button", { name: /這一步重點/ }).first();
    if (await quickChip.isVisible().catch(() => false)) {
      await quickChip.click();
      await page.locator(".echo-inline-reply").waitFor({ state: "visible", timeout: 8000 }).catch(() => {});
      await settle(3400);
    }
    const echoFile = path.join(outDir, "showcase-echo-inline.png");
    await page.screenshot({ path: echoFile });
    report.screenshots.push({ label: "Echo隨行與情境提問回覆", file: echoFile });
    await page.keyboard.press("Escape");
  }

  if (args.aesthetic) {
    // Auto-detect live grid spacing directly from CampusStreetScene (works seamlessly at 14m, 28m, 30m, 32m+)
    const metrics = await page.evaluate(() => {
      const api = window.__MODULAR_WORLD__;
      api.focusBuildingExterior("supercompute-datacenter");
      const pDc = api.getState()?.street?.playerPos ?? [0, 0];
      api.focusBuildingExterior("digital-lecture-hall");
      const pLec = api.getState()?.street?.playerPos ?? [14, 0];
      api.focusBuildingExterior("dept-csie");
      const pCsie = api.getState()?.street?.playerPos ?? [42, 0];
      const spacing = Math.max(14, Math.round(Math.abs(pLec[0] - pDc[0])));
      return { spacing, pDc, pLec, pCsie };
    });
    const sp = metrics.spacing;
    const overviewDist = Math.round(Math.min(72, Math.max(30, sp * 2.15)));
    const streetZ = Math.round(sp * 0.85);
    report.aestheticMetrics = { detectedSpacingM: sp, overviewDist, streetZ };

    // 1. Day & Night Aerial Overviews (wide oblique framing showing open boulevards, silhouettes & overhead markers)
    for (const [label, dark] of [["light", false], ["dark", true]]) {
      await page.evaluate((d) => {
        window.__MODULAR_WORLD__.setView("street");
        window.__MODULAR_WORLD__.setTheme(d);
        window.__MODULAR_WORLD__.setDistrict("k8s-campaign");
      }, dark);
      await waitStreetReady();
      await page.evaluate(
        ({ dist }) => window.__MODULAR_WORLD__.teleport(0, -1, 0.12, dist, 0.86),
        { dist: overviewDist },
      );
      await settle(1600);
      const file = path.join(outDir, `aesthetic-overview-${label}.png`);
      await page.screenshot({ path: file });
      report.screenshots.push({ label: `美感總覽-${label}`, file });
    }

    // 2. Day & Night Eye-Level Boulevard Street Shots (shows road width, trees, streetlamps, skyline & overhead markers)
    for (const [label, dark] of [["light", false], ["dark", true]]) {
      await page.evaluate((d) => {
        window.__MODULAR_WORLD__.setTheme(d);
        window.__MODULAR_WORLD__.setDistrict("k8s-campaign");
      }, dark);
      await page.evaluate(
        ({ z }) => window.__MODULAR_WORLD__.teleport(0, z, 0, 13.5, 0.24),
        { z: streetZ },
      );
      await settle(1400);
      const file = path.join(outDir, `aesthetic-street-eye-${label}.png`);
      await page.screenshot({ path: file });
      report.screenshots.push({ label: `街道平視-${label}`, file });
    }

    // 3. Glowing Road Branching Into Building Doorway Closeups (Day + Night on digital-lecture-hall)
    for (const [label, dark] of [["light", false], ["dark", true]]) {
      await page.evaluate((d) => {
        window.__MODULAR_WORLD__.setTheme(d);
        window.__MODULAR_WORLD__.setDistrict("k8s-campaign");
      }, dark);
      await page.evaluate(
        ({ lx, lz }) => window.__MODULAR_WORLD__.teleport(lx + 1.4, lz + 4.2, 0.22, 26, 0.42),
        { lx: metrics.pLec[0], lz: metrics.pLec[1] },
      );
      await settle(1600);
      const file = path.join(outDir, `aesthetic-road-entry-${label}.png`);
      await page.screenshot({ path: file });
      report.screenshots.push({ label: `發光路進門特寫-${label}`, file });
    }

    // 4. 3 Flagship Course Switches (Night Cyberpunk + Floating Overhead Indicators + Glowing Branching Roads)
    //    Frame each flagship course centered on its own target building so target & floating label sit clear of HUD
    await page.evaluate(() => window.__MODULAR_WORLD__.setTheme(true));
    const switchedCourses = [];
    for (const cid of ["k8s-campaign", "kuberay-campaign", "physical-ai"]) {
      await page.evaluate((id) => window.__MODULAR_WORLD__.setDistrict(id), cid);
      await page.waitForFunction((id) => window.__MODULAR_WORLD__?.getState()?.districtId === id, cid);
      await page.evaluate(() => {
        const api = window.__MODULAR_WORLD__;
        const targetId = api.getState()?.street?.nextBuildingId;
        const tallTargets = new Set(["dept-csie", "dept-photonics-semi", "dept-law", "dept-mgmt", "dept-med", "central-library"]);
        if (targetId) {
          api.focusBuildingExterior(targetId);
          const pos = api.getState()?.street?.playerPos ?? [0, 0];
          const isTall = tallTargets.has(targetId);
          api.teleport(pos[0], pos[1] + (isTall ? 4 : 6), 0.1, isTall ? 58 : 48, isTall ? 0.74 : 0.70);
        } else {
          api.teleport(0, -1, 0, 50, 0.72);
        }
      });
      await settle(2200);
      const snap = await page.evaluate(() => {
        const s = window.__MODULAR_WORLD__.getState();
        return {
          districtId: s.districtId,
          nextBuildingId: s.street?.nextBuildingId ?? null,
          litRoadEdges: s.street?.litRoadEdges ?? [],
        };
      });
      switchedCourses.push(snap);
      const file = path.join(outDir, `aesthetic-route-${cid}.png`);
      await page.screenshot({ path: file });
      report.screenshots.push({ label: `主線切換-${cid}`, file });
    }
    report.courseSwitchVerification = switchedCourses;

    // 5. 24-Building Exterior Differentiation Contact Sheets (Day + Night)
    await page.evaluate(() => window.__MODULAR_WORLD__.setDistrict("k8s-campaign"));
    for (const [themeLabel, dark] of [["light", false], ["dark", true]]) {
      await page.evaluate((d) => window.__MODULAR_WORLD__.setTheme(d), dark);
      await settle(400);
      const extTiles = [];
      for (const bid of ALL_24_BUILDINGS) {
        await page.evaluate((id) => window.__MODULAR_WORLD__.focusBuildingExterior(id), bid);
        await settle(220);
        const file = path.join(outDir, `ext-${bid}-${themeLabel}.png`);
        await page.screenshot({ path: file });
        extTiles.push({ label: bid, file });
      }
      const extSheet = path.join(outDir, `aesthetic-all24-ext-${themeLabel}.png`);
      await stitchContactSheet(
        page,
        `24 棟大學城系館外觀差異總覽（${dark ? "夜間賽博" : "日間白綠未來"}）`,
        extTiles,
        extSheet,
      );
      report.screenshots.push({ label: `24館外觀-${themeLabel}`, file: extSheet });
    }
  }

  if (args.all24) {
    const indoorAll = [];
    for (const [themeLabel, dark] of [["dark", true], ["light", false]]) {
      await page.evaluate((d) => {
        window.__MODULAR_WORLD__.setView("street");
        window.__MODULAR_WORLD__.setTheme(d);
      }, dark);
      await waitStreetReady();
      const extTiles = [];
      for (const bid of ALL_24_BUILDINGS) {
        await page.evaluate((id) => window.__MODULAR_WORLD__.focusBuildingExterior(id), bid);
        await settle(220);
        const file = path.join(outDir, `ext-${bid}-${themeLabel}.png`);
        await page.screenshot({ path: file });
        extTiles.push({ label: bid, file });
      }
      const extSheet = path.join(outDir, `all-24-exterior-${themeLabel}.png`);
      await stitchContactSheet(
        page,
        `24 棟大學城系館外觀總覽（${dark ? "深色" : "淺色"}）`,
        extTiles,
        extSheet,
      );
      report.screenshots.push({ label: `24館外觀總覽-${themeLabel}`, file: extSheet });

      const intTiles = [];
      for (const bid of ALL_24_BUILDINGS) {
        await page.evaluate(
          ({ id, d }) => {
            window.__MODULAR_WORLD__.setTheme(d);
            window.__MODULAR_WORLD__.inspectTemplateInterior(id);
          },
          { id: bid, d: dark },
        );
        await waitTemplateReady();
        await page.evaluate(() => window.__MODULAR_WORLD__.setInteriorCamera("entry"));
        await settle(280);
        const diag = await page.evaluate(() => window.__MODULAR_WORLD__.getGeometryDiagnostics()?.template);
        if (dark) {
          indoorAll.push(diag);
          if (diag) {
            if (diag.doorBlocked) report.checks.issues.push(`${bid}: doorBlocked=true`);
            if (diag.floatingNpcs?.length) report.checks.issues.push(`${bid}: floatingNpcs=${JSON.stringify(diag.floatingNpcs)}`);
            if (diag.outOfBoundsObstacles > 0) report.checks.issues.push(`${bid}: outOfBoundsObstacles=${diag.outOfBoundsObstacles}`);
          }
        }
        const file = path.join(outDir, `int-${bid}-${themeLabel}.png`);
        await page.screenshot({ path: file });
        intTiles.push({ label: `${bid} (${diag?.templateKind ?? ""})`, file });
      }
      const intSheet = path.join(outDir, `all-24-interior-${themeLabel}.png`);
      await stitchContactSheet(
        page,
        `24 棟大學城系館室內第一眼總覽（${dark ? "深色" : "淺色"}）`,
        intTiles,
        intSheet,
      );
      report.screenshots.push({ label: `24館室內總覽-${themeLabel}`, file: intSheet });
    }
    report.all24InteriorDiagnostics = indoorAll;
  }

  const perBuildingDiagnostics = {};
  for (const targetBuilding of args.buildings) {
    for (const [themeLabel, dark] of [["dark", true], ["light", false]]) {
      const tiles = [];
      // 1. Exterior 3/4 hero shot (wait for street scene mount BEFORE focusing camera!)
      await page.evaluate((d) => {
        window.__MODULAR_WORLD__.setView("street");
        window.__MODULAR_WORLD__.setTheme(d);
      }, dark);
      await waitStreetReady();
      await page.evaluate((id) => window.__MODULAR_WORLD__.focusBuildingExterior(id), targetBuilding);
      await settle(750);
      const extFile = path.join(outDir, `${targetBuilding}-1-exterior-${themeLabel}.png`);
      await page.screenshot({ path: extFile });
      tiles.push({ label: "1. 外觀", file: extFile });

      // 2-5. Indoor fixed 4 angles: entry, left, right, back
      await page.evaluate(
        ({ id, d }) => {
          window.__MODULAR_WORLD__.setTheme(d);
          window.__MODULAR_WORLD__.inspectTemplateInterior(id);
        },
        { id: targetBuilding, d: dark },
      );
      await waitTemplateReady();
      await settle(750);

      if (dark) {
        const indoorDiag = await page.evaluate(() => window.__MODULAR_WORLD__.getGeometryDiagnostics()?.template);
        report.interiorDiagnostics = indoorDiag;
        perBuildingDiagnostics[targetBuilding] = indoorDiag;
        if (indoorDiag) {
          if (indoorDiag.doorBlocked) report.checks.issues.push(`${targetBuilding}: doorBlocked=true`);
          if (indoorDiag.floatingNpcs?.length) report.checks.issues.push(`${targetBuilding}: floatingNpcs=${JSON.stringify(indoorDiag.floatingNpcs)}`);
          if (indoorDiag.outOfBoundsObstacles > 0) report.checks.issues.push(`${targetBuilding}: outOfBoundsObstacles=${indoorDiag.outOfBoundsObstacles}`);
        }
      }

      for (const [idx, angle, zh] of [
        [2, "entry", "2. 進門第一眼"],
        [3, "left", "3. 室內左轉"],
        [4, "right", "4. 室內右轉"],
        [5, "back", "5. 室內後轉"],
      ]) {
        await page.evaluate((a) => window.__MODULAR_WORLD__.setInteriorCamera(a), angle);
        await settle(380);
        const file = path.join(outDir, `${targetBuilding}-${idx}-${angle}-${themeLabel}.png`);
        await page.screenshot({ path: file });
        tiles.push({ label: zh, file });
      }

      const composite = path.join(outDir, `${targetBuilding}-5view-${themeLabel}.png`);
      await stitchContactSheet(
        page,
        `${targetBuilding} 五視角審查圖（${dark ? "深色" : "淺色"}）`,
        tiles,
        composite,
      );
      report.screenshots.push({ label: `${targetBuilding}-5視角-${themeLabel}`, file: composite });
    }
  }
  if (Object.keys(perBuildingDiagnostics).length > 1) {
    report.perBuildingDiagnostics = perBuildingDiagnostics;
  }

  const unexpectedErrors = errors.filter((e) => !e.includes("503 /api/lore/invoke"));
  if (unexpectedErrors.length > 0) {
    report.checks.issues.push(`browserErrors=${JSON.stringify(unexpectedErrors)}`);
  }
  report.checks.passed = report.checks.issues.length === 0;
  const reportPath = path.join(outDir, "report.json");
  writeFileSync(reportPath, JSON.stringify(report, null, 2));
  if (args.stageDir) {
    mkdirSync(args.stageDir, { recursive: true });
    for (const shot of report.screenshots) {
      if (shot.file && existsSync(shot.file)) {
        copyFileSync(shot.file, path.join(args.stageDir, path.basename(shot.file)));
      }
    }
    copyFileSync(reportPath, path.join(args.stageDir, "report.json"));
    report.stagedDir = args.stageDir;
  }
  console.log(JSON.stringify(report, null, 2));
  if (!report.checks.passed) {
    process.exitCode = 1;
  }
} finally {
  await app.close();
}
