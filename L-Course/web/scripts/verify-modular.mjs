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
  const createText = await page.locator(".create-course-modal").innerText();
  assert.ok(createText.includes("場館與導師配置"), "CreateCourseModal MUST show clean Chinese facility & mentor preview");
  assert.ok(!createText.includes("缺口標籤"), "CreateCourseModal MUST NOT leak raw backend slug jargon");
  await page.screenshot({ path: path.join(outDir, "v2-07-create-course-tag-match.png") });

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

  // 5. Click K8s city sector on the 2.5D World Map -> Enter Bright 3D Supercompute Data Center!
  await page.locator('[data-district-id="k8s-campaign"]').click();
  await page.waitForTimeout(150);
  await page.locator(".worldmap-inspector").getByRole("button", { name: "進入特區" }).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.datacenter?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(700);

  const dcState0 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(dcState0.view, "datacenter", "Entering K8s MUST open the Bright Shared Supercompute Data Center!");
  assert.equal(dcState0.datacenter.bayCount, 5, "Data Center MUST render all 5 cluster bays A-E");
  const hudText = await page.locator("body").innerText();
  assert.ok(!hudText.includes("切換場景"), "Old awkward 切換場景 button must be gone");
  assert.ok(hudText.includes("運算機房") && hudText.includes("數位講堂") && hudText.includes("主角的家"));
  await page.screenshot({ path: path.join(outDir, "v2-01-datacenter-dark.png") });

  // 5b. Light Mode Cloud Lab Data Center! (blur + move mouse away so theme button stays neutral!)
  await page.getByRole("button", { name: "切換淺色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(outDir, "v2-02-datacenter-light.png") });
  await page.getByRole("button", { name: "切換深色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(300);

  // 6. Walk near Bay A (front-left 5.8, 10.2) -> Complete Step 1 -> Call Kelsey Hightower -> Verify 3D Walk-Over!
  const kelseyBefore = dcState0.datacenter.npcPositions["master-kelsey"];
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.teleport(5.8, 12.6, 0, 9.6, 0.42);
  });
  await page.waitForTimeout(250);
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyW", key: "ㄊ", bubbles: true }));
  });
  await page.waitForTimeout(180);
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keyup", { code: "KeyW", key: "ㄊ", bubbles: true }));
  });
  await page.evaluate(() => window.__MODULAR_WORLD__.selectBay("bay-a-control"));
  await page.waitForTimeout(220);
  // Execute Step 1 so we can also assert state continuity across Lecture Hall roundtrip!
  await page.getByRole("button", { name: /1\. 查詢叢集節點健康狀態/ }).click();
  await page.waitForTimeout(120);
  await page.getByRole("button", { name: /呼叫 Kelsey Hightower 過來指導/ }).click();
  await page.waitForFunction(
    () => window.__MODULAR_WORLD__?.getState()?.masterWalkState === "arrived",
    { timeout: 12000 },
  );
  await page.waitForTimeout(350);
  const dcStateAfterWalk = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  const kelseyAfter = dcStateAfterWalk.datacenter.npcPositions["master-kelsey"];
  const walkedDist = Math.hypot(kelseyAfter[0] - kelseyBefore[0], kelseyAfter[1] - kelseyBefore[1]);
  assert.ok(walkedDist > 3.5, `Kelsey Hightower MUST physically walk across aisle (walked ${walkedDist.toFixed(2)}m)`);
  await page.screenshot({ path: path.join(outDir, "v2-03-bay-junior-master-walk.png") });

  // 7. Click "前往數位講堂看白板演示" -> Flow Mode + Fault Injection ON!
  await page.getByRole("button", { name: /前往數位講堂看白板演示/ }).click();
  await page.waitForTimeout(300);
  await page.locator(".fault-toggle-row input[type=checkbox]").check();
  for (let i = 0; i < 4; i++) {
    await page.getByRole("button", { name: /送出封包至下一元件/ }).click();
    await page.waitForTimeout(80);
  }
  await page.waitForTimeout(200);
  await page.screenshot({ path: path.join(outDir, "v2-04-lecture-flow-fault.png") });
  // Verify the fault primary button ACTUALLY resolves the fault on click (never a dead button!)
  await page.getByRole("button", { name: /解除故障並驗證通過/ }).click();
  await page.waitForTimeout(150);
  assert.equal(await page.locator(".fault-toggle-row input[type=checkbox]").isChecked(), false, "Fault CTA MUST clear fault!");

  // 8. Switch Digital Lecture Hall to Offline KaTeX Math Mode -> Robotics PID + Live Step Response SVG!
  await page.getByRole("tab", { name: /LaTeX 數學推導/ }).click();
  await page.waitForTimeout(200);
  await page.getByRole("button", { name: /關節 PID 阻尼/ }).click();
  await page.waitForTimeout(250);
  const katexCount = await page.locator(".katex").count();
  assert.ok(katexCount >= 3, `Offline KaTeX MUST render formulas cleanly (found ${katexCount})`);
  await page.screenshot({ path: path.join(outDir, "v2-05-lecture-katex-pid.png") });

  // 9. Return to Data Center -> Assert Step 1 progress was PRESERVED across Lecture roundtrip!
  await page.getByRole("button", { name: /返回機櫃繼續實戰/ }).first().click();
  await page.waitForTimeout(300);
  const step1Pressed = await page.getByRole("button", { name: /1\. 查詢叢集節點健康狀態/ }).getAttribute("aria-pressed");
  assert.equal(step1Pressed, "true", "Bay step progress MUST persist across Digital Lecture Hall roundtrip!");

  // 10. Switch to 主角的家 -> View Symmetrical 3x2 學院設施導覽 (ZERO English tag slugs!)
  await page.getByRole("button", { name: "主角的家" }).click();
  await page.waitForTimeout(250);
  await page.getByRole("tab", { name: /學院設施導覽/ }).click();
  await page.waitForTimeout(200);
  const homeCampusText = await page.locator(".homebase-content").innerText();
  assert.ok(!homeCampusText.includes("Phase 2") && !homeCampusText.includes("llm-infra"), "ZERO dev phase or raw English slugs in HomeBase!");
  await page.screenshot({ path: path.join(outDir, "v2-06-homebase-campus.png") });

  // 11. Click directly on "機器人全端工廠" card inside HomeBase -> Enter Bright 3D Robotics Full-Stack Foundry!
  await page.getByRole("button", { name: /機器人全端工廠/ }).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.robotics?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(700);
  const robState = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(robState.view, "robotics", "Clicking 機器人全端工廠 MUST navigate straight into 3D Robotics Foundry!");
  assert.equal(robState.robotics.bayCount, 4, "Robotics Foundry MUST render all 4 pillar workstations");
  await page.screenshot({ path: path.join(outDir, "v2-08-robotics-foundry-dark.png") });
  await page.getByRole("button", { name: "切換淺色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(outDir, "v2-09-robotics-foundry-light.png") });

  assert.deepEqual(errors, [], `Unexpected browser errors: ${errors.join("; ")}`);
  console.log(
    "PLAYTEST_V2_VERIFY_OK",
    JSON.stringify({
      defaultDistricts: sHome.districts.map((d) => d.id),
      chronSyncedOnCreate: sAfterCreate.hasChronPlan,
      deleteGuardPassed: sAfterDelete.districts.length === 2,
      dcBayCount: dcState0.datacenter.bayCount,
      kelseyWalkedMeters: Number(walkedDist.toFixed(2)),
      katexRenderedCount: katexCount,
      stepPreservedAcrossLecture: step1Pressed === "true",
      roboticsBayCount: robState.robotics.bayCount,
      shotsDir: outDir,
    }),
  );
} finally {
  await browser.close();
  server.httpServer.close();
}
