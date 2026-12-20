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
const url = `http://127.0.0.1:${port}/modular.html`;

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
  // Wait for LangGame 3D cast + textures to settle
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.world?.castReady === true, { timeout: 8000 }).catch(() => {});
  await page.waitForTimeout(700);

  // 1. Cyber City Avenue with Real LangGame Protagonist + Echo + Pack A/E textures + Stepped Tower
  const s0 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(s0.validation.passed, true);
  assert.equal(s0.buildingTitle, null);
  await page.screenshot({ path: path.join(outDir, "01-cyber-street-langgame.png") });

  // 2. Real W-key walk straight through open portal into 調度塔 (cutaway reveals amber fault rack + floating Pack D hologram)
  await page.keyboard.down("w");
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.buildingTitle === "調度塔", { timeout: 9000 });
  await page.waitForTimeout(450);
  await page.keyboard.up("w");
  await page.waitForTimeout(300);
  const s1 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(s1.buildingTitle, "調度塔");
  await page.screenshot({ path: path.join(outDir, "02-interior-fault-hologram.png") });

  // 3. Complete Stage 1 crisis -> Reward Card with Astra Pack B artifact-prism-core.png + #A3FF12 lit fiber conduit!
  await page.evaluate(() => window.__MODULAR_WORLD__.completeStageForTest());
  await page.waitForTimeout(450);
  await page.screenshot({ path: path.join(outDir, "03-reward-and-restored.png") });

  // 4. Claim reward & step back onto the avenue to witness the glowing #A3FF12 power conduit + unlocked 容器機房!
  await page.getByRole("button", { name: "收進背包" }).click();
  await page.waitForTimeout(200);
  await page.evaluate(() => window.__MODULAR_WORLD__.teleport(8, 9, 0.34, 12.2, 0.4));
  await page.waitForTimeout(450);
  await page.screenshot({ path: path.join(outDir, "04-powered-conduit-street.png") });

  // 5. Central Plaza elevated showcase (concentric radial plaza linework + varied fine-line building crowns + L-Council skyline!)
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.setLayout("central-plaza");
  });
  await page.waitForTimeout(550);
  await page.evaluate(() => window.__MODULAR_WORLD__.teleport(11, 11, 0.22, 10.6, 0.44));
  await page.waitForTimeout(450);
  await page.screenshot({ path: path.join(outDir, "06-plaza-council-linework.png") });

  // 6. Light Solar-Punk Medical Imaging Branching Campus
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.setDistrict("medical-imaging");
    window.__MODULAR_WORLD__.setLayout("branching-campus");
    window.__MODULAR_WORLD__.setTheme(false);
  });
  await page.waitForTimeout(600);
  const sMed = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sMed.validation.passed, true);
  await page.screenshot({ path: path.join(outDir, "05-solarpunk-medical-light.png") });

  assert.deepEqual(errors, [], `Unexpected browser errors: ${errors.join("; ")}`);
  console.log(
    "CYBER_VERIFY_OK",
    JSON.stringify({
      castReady: s0.world.castReady,
      walkedInto: s1.buildingTitle,
      medOk: sMed.validation.passed,
    }),
  );
} finally {
  await browser.close();
  server.httpServer.close();
}
