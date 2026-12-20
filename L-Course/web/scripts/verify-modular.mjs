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
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.world?.castReady === true, { timeout: 8000 }).catch(() => {});
  await page.waitForTimeout(700);

  // 1. Cyber City Avenue — UX-07 progressive disclosure: cold-start street shows ONLY quiet scene/theme controls!
  const s0 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(s0.validation.passed, true);
  assert.equal(s0.buildingTitle, null);
  assert.equal(s0.rpgToolsUnlocked, false);
  await page.screenshot({ path: path.join(outDir, "01-cyber-street-langgame.png") });

  // 2. Real W-key walk straight through open portal into 調度塔 -> unlocks RPG tools & inspect real fixture
  await page.keyboard.down("w");
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.buildingTitle === "調度塔", { timeout: 9000 });
  await page.waitForTimeout(450);
  await page.keyboard.up("w");
  await page.waitForTimeout(250);
  await page.evaluate(() => window.__MODULAR_WORLD__.selectFixtureByRole("control-hub"));
  await page.waitForTimeout(200);
  const s1 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(s1.buildingTitle, "調度塔");
  assert.equal(s1.rpgToolsUnlocked, true);
  assert.equal(s1.inspectedCount, 1);

  // 3. Constrained-Branch NPC Dialogue -> pick correct answer -> close & reopen to verify state continuity!
  await page.evaluate(() => window.__MODULAR_WORLD__.openDialogue(true));
  await page.waitForTimeout(220);
  await page.getByRole("button", { name: /送到控制平面的 kube-apiserver/ }).click();
  await page.waitForTimeout(200);
  await page.evaluate(() => window.__MODULAR_WORLD__.openDialogue(false));
  await page.waitForTimeout(120);
  await page.evaluate(() => window.__MODULAR_WORLD__.openDialogue(true));
  await page.waitForTimeout(220);
  const sDiag = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sDiag.talkedToMentor, true);
  assert.equal(sDiag.pickedOptionId, "opt-apiserver");
  assert.ok(sDiag.decodedCount >= 4, "Correct NPC answer should decode K8s terms");
  await page.screenshot({ path: path.join(outDir, "02-npc-dialogue.png") });

  // 4. Quest Log Drawer (real checkmarks + smart next-step CTA "開啟全息操作台"!)
  await page.evaluate(() => window.__MODULAR_WORLD__.openQuest(true));
  await page.waitForTimeout(250);
  await page.getByRole("button", { name: "開啟全息操作台" }).waitFor({ state: "visible", timeout: 2000 });
  await page.screenshot({ path: path.join(outDir, "03-quest-log.png") });

  // 5. Complete Stage 1 crisis & claim Pack B artifact -> inspect 4-Category Vault + Pack F Outfits
  await page.evaluate(() => window.__MODULAR_WORLD__.completeStageForTest());
  await page.waitForTimeout(350);
  await page.getByRole("button", { name: "收進背包" }).click();
  await page.waitForTimeout(200);
  await page.evaluate(() => window.__MODULAR_WORLD__.openInventory(true));
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(outDir, "04-inventory-packb.png") });

  await page.getByRole("button", { name: "職業服裝" }).click();
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(outDir, "05-outfits-packf.png") });
  await page.evaluate(() => window.__MODULAR_WORLD__.openInventory(false));

  // 6. Switch to Robotics Control cross-domain district (Branching Campus) -> 3D + Light Tunic Field Manual
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.setDistrict("robotics-control");
    window.__MODULAR_WORLD__.setTheme(false);
  });
  await page.waitForTimeout(600);
  const sRob = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sRob.validation.passed, true);
  await page.screenshot({ path: path.join(outDir, "07-robotics-branching-3d.png") });

  await page.evaluate(() => window.__MODULAR_WORLD__.openManual(true));
  await page.waitForTimeout(350);
  await page.locator("#manual-margin-note").fill("D 項阻尼抑制振盪；負重改變時先查連桿剛度。");
  await page.waitForTimeout(200);
  await page.screenshot({ path: path.join(outDir, "06-manual-robotics-light.png") });
  await page.evaluate(() => window.__MODULAR_WORLD__.openManual(false));

  // 7. Review & LEAM & Lore Bridge (Course->Chron Study Plan) & Obra Dinn Rumor Board
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.setDistrict("k8s-campaign");
    window.__MODULAR_WORLD__.setTheme(true);
    window.__MODULAR_WORLD__.openReview(true);
  });
  await page.waitForTimeout(300);
  await page.getByRole("button", { name: "顯示解答" }).click();
  await page.waitForTimeout(200);
  await page.screenshot({ path: path.join(outDir, "08-review-fsrs.png") });

  await page.getByRole("button", { name: "記得" }).click();
  await page.waitForTimeout(200);
  const sRev = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(sRev.reviewedCount, 1);

  await page.getByRole("button", { name: "學習分析" }).click();
  await page.waitForTimeout(250);
  await page.screenshot({ path: path.join(outDir, "09-leam-heatmap.png") });

  await page.getByRole("button", { name: "Lore 連動" }).click();
  await page.waitForTimeout(250);
  await page.locator("#chron-deadline").fill("2027-01-15");
  await page.getByRole("button", { name: "建立 L-Chron 計畫" }).click();
  await page.waitForTimeout(250);
  await page.screenshot({ path: path.join(outDir, "10-lore-chron-plan.png") });

  await page.getByRole("button", { name: "概念連線" }).click();
  await page.waitForTimeout(250);
  await page.screenshot({ path: path.join(outDir, "11-rumor-triple-lock.png") });

  assert.deepEqual(errors, [], `Unexpected browser errors: ${errors.join("; ")}`);
  console.log(
    "CYBER_VERIFY_OK",
    JSON.stringify({
      castReady: s0.world.castReady,
      walkedInto: s1.buildingTitle,
      decodedCount: sDiag.decodedCount,
      roboticsOk: sRob.validation.passed,
      reviewedCount: sRev.reviewedCount,
    }),
  );
} finally {
  await browser.close();
  server.httpServer.close();
}
