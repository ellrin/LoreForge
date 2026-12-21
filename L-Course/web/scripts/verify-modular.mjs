import { chromium } from "playwright";
import { preview } from "vite";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const webRoot = fileURLToPath(new URL("..", import.meta.url));
const outDir = process.env.MODULAR_SHOT_DIR || path.join(os.tmpdir(), "l-course-modular-shots");
mkdirSync(outDir, { recursive: true });

const server = await preview({
  root: webRoot,
  preview: { host: "127.0.0.1", port: 0, open: false, proxy: {} },
});
const port = server.httpServer.address().port;
const url = `http://127.0.0.1:${port}/`;

const browser = await chromium.launch({
  channel: process.env.LC_BROWSER || "chrome",
  args: ["--use-gl=angle", "--use-angle=swiftshader"],
});

const errors = [];
try {
  const page = await browser.newPage({
    locale: "zh-TW",
    viewport: { width: 1440, height: 900 },
  });
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (msg) => {
    if (
      msg.type() === "error" &&
      !msg.text().includes("status of 404") &&
      !msg.text().includes("/art-assets/") &&
      !msg.text().includes("/api/")
    ) {
      errors.push(`console.error: ${msg.text()}`);
    }
  });

  await page.goto(url, { waitUntil: "networkidle" });
  await page.waitForFunction(() => Boolean(window.__MODULAR_WORLD__));
  await page.waitForTimeout(300);

  // 1. L-Course Home View (no medical imaging, starts on real Home screen!)
  const sHome = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sHome.view, "home");
  assert.equal(sHome.districts.length, 2);
  assert.ok(!sHome.districts.some((d) => d.id === "medical-imaging"));
  await page.screenshot({ path: path.join(outDir, "01-home.png") });

  // 2. Academy World Map View — 2-course dark continuous tactical map
  await page.getByRole("button", { name: "進入學院地圖" }).click();
  await page.waitForTimeout(350);
  const mapText = await page.locator("body").innerText();
  assert.ok(mapText.includes("Kubernetes"));
  assert.ok(mapText.includes("KubeRay"));
  assert.ok(!mapText.includes("醫學影像"));
  const k8sCoordBefore = await page.locator('[data-district-id="k8s-campaign"]').getAttribute("data-hex-coord");
  const rayCoordBefore = await page.locator('[data-district-id="kuberay-campaign"]').getAttribute("data-hex-coord");
  await page.screenshot({ path: path.join(outDir, "02a-map-2courses-dark.png") });

  // 3. Click a specific Frontier Hex on the map -> Create Robotics Course + Sync L-Chron on THAT exact hex!
  const firstFrontier = page.locator("[data-frontier-hex]").first();
  const targetFrontierHex = await firstFrontier.getAttribute("data-frontier-hex");
  await firstFrontier.click();
  await page.waitForTimeout(220);
  await page.locator("#create-chron-deadline").fill("2027-02-01");
  await page.waitForTimeout(150);
  await page.screenshot({ path: path.join(outDir, "03-create-course-chron.png") });

  await page.getByRole("button", { name: "建立特區並同步時間軸" }).click();
  await page.waitForTimeout(350);
  const sAfterCreate = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sAfterCreate.districts.length, 3);
  assert.equal(sAfterCreate.hasChronPlan, true);
  const placedRobHex = await page.locator('[data-district-id="robotics-control"]').getAttribute("data-hex-coord");
  assert.equal(placedRobHex, targetFrontierHex, "New district MUST land on the exact clicked frontier hex!");
  await page.getByRole("button", { name: "全覽", exact: true }).click();
  await page.waitForTimeout(220);
  await page.screenshot({ path: path.join(outDir, "02b-map-frontier-created.png") });

  // 3b. Switch to Light Theme Warm Architectural Masterplan screenshot!
  await page.getByRole("button", { name: "切換淺色" }).click();
  await page.mouse.move(10, 10);
  await page.waitForTimeout(250);
  await page.screenshot({ path: path.join(outDir, "02c-map-light-masterplan.png") });
  await page.getByRole("button", { name: "切換深色" }).click();
  await page.waitForTimeout(200);

  // 4. Foolproof Delete District Guardrail (tucked inside quiet '⋯' management menu) + verify remaining districts NEVER shift hexCoord!
  await page.locator(".worldmap-inspector").getByRole("button", { name: "管理特區" }).click();
  await page.waitForTimeout(120);
  await page.getByRole("menuitem", { name: "刪除特區" }).click();
  await page.waitForTimeout(200);
  const confirmDelBtn = page.getByRole("button", { name: "確認刪除" });
  assert.equal(await confirmDelBtn.isDisabled(), true, "Delete button MUST stay disabled until exact name typed");
  await page.locator(".delete-guard-modal .text-input").fill("錯誤名稱");
  assert.equal(await confirmDelBtn.isDisabled(), true, "Wrong name MUST keep delete disabled");
  await page.screenshot({ path: path.join(outDir, "04-delete-guard.png") });

  await page.locator(".delete-guard-modal .text-input").fill("機器人控制工程");
  assert.equal(await confirmDelBtn.isDisabled(), false, "Exact title unlocks delete");
  await confirmDelBtn.click();
  await page.waitForTimeout(200);
  const sAfterDelete = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sAfterDelete.districts.length, 2);
  assert.equal(
    await page.locator('[data-district-id="k8s-campaign"]').getAttribute("data-hex-coord"),
    k8sCoordBefore,
    "Deleting another district MUST NOT shift K8s hexCoord",
  );
  assert.equal(
    await page.locator('[data-district-id="kuberay-campaign"]').getAttribute("data-hex-coord"),
    rayCoordBefore,
    "Deleting another district MUST NOT shift KubeRay hexCoord",
  );

  // 5. Click K8s city sector on the Isometric World Map -> Enter 3D District -> verify IME-safe KeyW walk into 調度塔
  await page.locator('[data-district-id="k8s-campaign"]').click();
  await page.waitForTimeout(150);
  await page.locator(".worldmap-inspector").getByRole("button", { name: "進入特區" }).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.world?.castReady === true, { timeout: 9000 }).catch(() => {});
  await page.waitForTimeout(600);

  const hudText = await page.locator("body").innerText();
  assert.ok(!hudText.includes("切換場景"), "Old awkward 切換場景 button must be gone");
  assert.ok(hudText.includes("學院地圖"));

  // Simulate Chinese IME keydown (physical KeyW while key emits Zhuyin "ㄊ") -> must walk smoothly & fast!
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyW", key: "ㄊ", bubbles: true }));
  });
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.buildingTitle === "調度塔", { timeout: 6000 });
  await page.waitForTimeout(250);
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keyup", { code: "KeyW", key: "ㄊ", bubbles: true }));
  });
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(outDir, "05-interior-real-racks-npc.png") });

  // 6. Switch outfit to ops-engineer (must NOT turn protagonist into glowing orange man!) + inspect Echo
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.selectOutfitForTest("ops-engineer");
    window.__MODULAR_WORLD__.teleport(8, 7.2, 0, 5.2, 0.25);
  });
  await page.waitForTimeout(450);
  await page.screenshot({ path: path.join(outDir, "06-outfit-fixed-street.png") });

  await page.evaluate(() => window.__MODULAR_WORLD__.openEcho(true));
  await page.waitForTimeout(250);
  await page.screenshot({ path: path.join(outDir, "07-echo-companion.png") });

  assert.deepEqual(errors, [], `Unexpected browser errors: ${errors.join("; ")}`);
  console.log(
    "PLAYTEST_V2_VERIFY_OK",
    JSON.stringify({
      defaultDistricts: sHome.districts.map((d) => d.id),
      chronSyncedOnCreate: sAfterCreate.hasChronPlan,
      deleteGuardPassed: sAfterDelete.districts.length === 2,
      imeWalkedInto: "調度塔",
      shotsDir: outDir,
    }),
  );
} finally {
  await browser.close();
  server.httpServer.close();
}
