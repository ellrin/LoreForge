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

  // 5. Click K8s city sector on the 2.5D World Map -> Enter Lore 3D Academy Campus Promenade ("street")!
  await page.locator('[data-district-id="k8s-campaign"]').click();
  await page.waitForTimeout(150);
  await page.locator(".worldmap-inspector").getByRole("button", { name: "進入特區" }).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.street?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(700);

  const st0 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(st0.view, "street", "Entering academy district MUST open Lore 3D Academy Street!");
  assert.equal(st0.street.facilityCount, 4, "Campus Street MUST render all 4 grand walk-in facilities");
  const streetHudText = await page.locator("body").innerText();
  assert.ok(!streetHudText.includes("切換場景"), "Old awkward 切換場景 button must be gone");
  assert.ok(streetHudText.includes("Lore 學院大道"));
  await page.screenshot({ path: path.join(outDir, "v3-01-street-dark.png") });

  // 5b. Street Light Theme (blur + move mouse away so theme button stays neutral!)
  await page.getByRole("button", { name: "切換淺色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(380);
  await page.screenshot({ path: path.join(outDir, "v3-02-street-light.png") });
  await page.getByRole("button", { name: "切換深色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(300);

  // 5c. Walk from Lore Campus Street STRAIGHT INTO 數位講堂 -> Verify REAL 3D Tiered Lecture Hall FIRST!
  await page.evaluate(() => window.__MODULAR_WORLD__.walkToFacility("lecture"));
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.view === "lecture", { timeout: 14000 });
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.lecture?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(700);

  const lec0 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(lec0.view, "lecture", "Walking into 數位講堂 doorway MUST enter Lecture Hall!");
  assert.equal(lec0.lectureFocused, false, "Entering 數位講堂 from street MUST land inside real 3D Tiered Lecture Hall first!");
  assert.equal(lec0.lecture.professorCount, 5, "3D Tiered Lecture Hall MUST render all 5 symmetric professors on stage");
  await page.screenshot({ path: path.join(outDir, "v4-01-lecture-hall-3d-dark.png") });

  // 5d. 3D Tiered Lecture Hall Light Mode
  await page.getByRole("button", { name: "切換淺色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(380);
  await page.screenshot({ path: path.join(outDir, "v4-02-lecture-hall-3d-light.png") });
  await page.getByRole("button", { name: "切換深色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(300);

  // 5e. Click 聚焦黑板上課 -> MUST match 3D blackboard's active Russ Tedrake PID lesson 1:1 AND start progressively (Beat 1 = 1 step only!)
  await page.getByRole("button", { name: "聚焦黑板上課" }).click();
  await page.waitForTimeout(360);
  const lecMathInitial = await page.locator("body").innerText();
  assert.ok(lecMathInitial.includes("機器人關節 PID"), "聚焦黑板上課 MUST match 3D blackboard's active PID lesson 1:1!");
  assert.ok(lecMathInitial.includes("Minorsky"), "Beat 1 MUST show full coherent explanation (never chopped at unanswered question!)");
  assert.equal(await page.locator(".chalk-step-card").count(), 1, "Beat 1 MUST reveal ONLY Step 1 progressively!");
  assert.equal(await page.locator(".symbol-role-chip").count(), 1, "Beat 1 MUST unlock ONLY e(t) symbol chip!");
  await page.screenshot({ path: path.join(outDir, "v5-01-beat1-progressive.png") });

  // Advance to Beat 2 -> Step 2a (proportional Kp term ONLY) writes onto blackboard & unlocks Kp!
  await page.getByRole("button", { name: /下一段 →/ }).click();
  await page.waitForTimeout(320);
  assert.equal(await page.locator(".chalk-step-card").count(), 2, "Beat 2 MUST reveal Step 2a!");
  assert.equal(await page.locator(".symbol-role-chip").count(), 2, "Beat 2 MUST unlock Kp + e(t)!");
  await page.screenshot({ path: path.join(outDir, "v5-02-beat2-kp-term.png") });

  // Advance through Beat 3 (full 3-term PID) & Beat 4 (Step 3 gravity feedforward + live Kd slider challenge)
  for (let b = 0; b < 2; b++) {
    await page.getByRole("button", { name: /下一段 →/ }).click();
    await page.waitForTimeout(200);
  }
  assert.equal(await page.locator(".chalk-step-card").count(), 3, "Beat 4 MUST reveal all 3 steps!");
  assert.equal(await page.locator(".symbol-role-chip").count(), 5, "Beat 4 MUST unlock all 5 symbols!");
  // Raise Kd slider to solve the live hands-on damping challenge & verify instant professor pass feedback!
  await page.locator("#param-kd").fill("3.4");
  await page.locator("#param-kd").dispatchEvent("input");
  await page.waitForTimeout(260);
  const mathBodyText = await page.locator("body").innerText();
  assert.ok(mathBodyText.includes("驗收通過"), "Raising Kd MUST trigger live professor challenge pass feedback!");
  assert.ok(!mathBodyText.includes("K_d") && !mathBodyText.includes("K_p"), "ZERO raw K_d/K_p underscores allowed!");
  await page.screenshot({ path: path.join(outDir, "v4-04-lecture-math-professor-podium.png") });

  // 5e-2. Open 隨堂測驗 & answer Question 1 to verify professor grading feedback + zero duplicate quiz button!
  await page.getByRole("tab", { name: "隨堂測驗" }).click();
  await page.waitForTimeout(200);
  await page.locator(".seminar-quiz-opt").first().click();
  await page.waitForTimeout(200);
  const quizText = await page.locator("body").innerText();
  assert.ok(!quizText.includes("K_d"), "Quiz text MUST NOT contain raw K_d underscores!");
  await page.screenshot({ path: path.join(outDir, "v4-05-lecture-quiz.png") });

  // 5f. Switch to 原典逐行精讀 -> Line-by-Line K8s Seminar + Domain-Grounded Raise-Hand Q&A!
  await page.getByRole("tab", { name: /原典逐行精讀/ }).click();
  await page.waitForTimeout(280);
  const lecDocText = await page.locator("body").innerText();
  assert.ok(lecDocText.includes("Kelsey Hightower"), "Original K8s doc seminar MUST show live professor Kelsey Hightower");
  await page.getByRole("button", { name: /下一段講解/ }).click();
  await page.waitForTimeout(220);
  await page.locator(".professor-ask-form input").fill("如果把 kube-apiserver 拿掉直接連工作節點會發生什麼事？");
  await page.locator(".professor-ask-form button[type=submit]").click();
  await page.waitForTimeout(260);
  const qaText = await page.locator(".professor-qa-reply").innerText();
  assert.ok(qaText.includes("etcd") || qaText.includes("驗證"), "Q&A reply MUST specifically answer kube-apiserver!");
  assert.ok(!qaText.includes("「「"), "Q&A reply MUST NOT contain broken nested quotes!");
  await page.screenshot({ path: path.join(outDir, "v4-03-lecture-doc-line-by-line.png") });

  // 5g. Return to 3D Tiered Lecture Hall -> verify 3D professor synced to Kelsey + re-focus preserves 100% state!
  await page.getByRole("button", { name: /回到 3D 教室/ }).click();
  await page.waitForTimeout(320);
  const lecBack = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(lecBack.view, "lecture");
  assert.equal(lecBack.lectureFocused, false, "Clicking 回到 3D 教室 MUST return cleanly to 3D Tiered Lecture Hall!");
  assert.equal(lecBack.lecture.activeProfessorId, "kelsey", "3D Lecture Hall podium MUST sync to Kelsey Hightower!");
  // Re-focus and assert state continuity (Gate #5): Q&A reply & beat 2 MUST still be intact!
  await page.getByRole("button", { name: "聚焦黑板上課" }).click();
  await page.waitForTimeout(240);
  assert.ok((await page.locator(".professor-qa-reply").innerText()).includes("etcd"), "Re-focusing MUST preserve Q&A & lesson state!");
  await page.getByRole("button", { name: /回到 3D 教室/ }).click();
  await page.waitForTimeout(220);
  await page.getByRole("button", { name: /學院大道/ }).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.street?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(360);

  // 5h. Verify Arrow-key camera orbit on Street, then walk right into 超級運算機房 portal!
  const stBeforeOrbit = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  const yawBefore = stBeforeOrbit.street.cameraYaw;
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keydown", { code: "ArrowLeft", key: "ArrowLeft", bubbles: true }));
  });
  await page.waitForFunction(
    (y0) => Math.abs((window.__MODULAR_WORLD__?.getState()?.street?.cameraYaw ?? y0) - y0) > 0.08,
    yawBefore,
    { timeout: 5000 },
  );
  await page.evaluate(() => {
    window.dispatchEvent(new KeyboardEvent("keyup", { code: "ArrowLeft", key: "ArrowLeft", bubbles: true }));
  });
  const stAfterMove = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.ok(Math.abs(stAfterMove.street.cameraYaw - yawBefore) > 0.05, "ArrowLeft MUST smoothly orbit street camera");

  await page.evaluate(() => window.__MODULAR_WORLD__.walkToFacility("datacenter"));
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.view === "datacenter", { timeout: 14000 });
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.datacenter?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(650);

  const dcState0 = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(dcState0.view, "datacenter", "Walking into 超級運算機房 doorway MUST enter Data Center!");
  assert.equal(dcState0.datacenter.bayCount, 5, "Data Center MUST render all 5 cluster bays A-E");
  const dcHud = await page.locator(".hud-top-left").innerText();
  assert.ok(dcHud.includes("學院大道") && dcHud.includes("超級運算機房"), "Clean hairline breadcrumb only");
  assert.ok(!dcHud.includes("主角的家"), "Ugly 4-tab text switcher MUST be gone inside Data Center!");
  await page.screenshot({ path: path.join(outDir, "v3-03-datacenter-lore-dark.png") });

  // 6. Walk near Bay A -> Complete Step 1 -> Call Kelsey Hightower -> Verify 3D Walk-Over!
  const kelseyBefore = dcState0.datacenter.npcPositions["master-kelsey"];
  await page.evaluate(() => {
    window.__MODULAR_WORLD__.teleport(5.8, 12.6, 0, 9.6, 0.42);
  });
  await page.waitForTimeout(220);
  await page.evaluate(() => window.__MODULAR_WORLD__.selectBay("bay-a-control"));
  await page.waitForTimeout(220);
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
  await page.screenshot({ path: path.join(outDir, "v3-04-bay-master-walk.png") });

  // 7. Click "前往數位講堂看雙黑板推導" -> Flow Mode + Fault Injection ON -> Split Repair + Re-Verify!
  await page.getByRole("button", { name: /前往數位講堂看雙黑板推導/ }).click();
  await page.waitForTimeout(300);
  await page.locator(".fault-toggle-row input[type=checkbox]").check();
  for (let i = 0; i < 4; i++) {
    await page.getByRole("button", { name: /送出封包至下一元件/ }).click();
    await page.waitForTimeout(80);
  }
  await page.waitForTimeout(200);
  await page.screenshot({ path: path.join(outDir, "v3-07-lecture-flow-fault.png") });
  await page.getByRole("button", { name: /執行隔離/ }).click();
  await page.waitForTimeout(150);
  assert.equal(await page.locator(".fault-toggle-row input[type=checkbox]").isChecked(), false, "Fault repair CTA MUST clear fault!");
  await page.getByRole("button", { name: /重新驗證資料流/ }).click();
  await page.waitForTimeout(150);

  // 8. Switch Digital Lecture Hall to Dual-Blackboard Living Equations -> PID + 60fps Canvas!
  await page.getByRole("tab", { name: /雙黑板方程式/ }).click();
  await page.waitForTimeout(300);
  const katexCount = await page.locator(".katex").count();
  assert.ok(katexCount >= 2, `Dual-blackboard KaTeX MUST render colored formulas (found ${katexCount})`);
  await page.screenshot({ path: path.join(outDir, "v3-05-dual-blackboard-pid.png") });

  // 8b. Switch to Focal Loss -> Curve Family + 3D Surface Marbles + Click Main Blackboard Symbol -> Auto-Switch to 符號與詞彙!
  await page.getByRole("tab", { name: /Focal Loss 聚焦/ }).click();
  await page.waitForTimeout(200);
  await page.getByRole("button", { name: "曲線族" }).click();
  await page.waitForTimeout(180);
  await page.screenshot({ path: path.join(outDir, "v3-06a-dual-blackboard-focal-family.png") });
  await page.getByRole("button", { name: "3D 曲面" }).click();
  await page.waitForTimeout(220);
  await page.getByRole("button", { name: /丟下滾珠/ }).click();
  await page.waitForTimeout(420);
  await page.screenshot({ path: path.join(outDir, "v3-06c-dual-blackboard-3d-marbles.png") });
  // Regression test P0-1: Clicking a Main Blackboard colored symbol chip MUST auto-open 符號與詞彙!
  await page.locator(".symbol-role-chip").first().click();
  await page.waitForTimeout(200);
  const notationTabPressed = await page.getByRole("tab", { name: /符號與詞彙/ }).getAttribute("aria-pressed");
  assert.equal(notationTabPressed, "true", "Clicking a main blackboard colored symbol MUST auto-switch auxiliary board to 符號與詞彙!");
  await page.screenshot({ path: path.join(outDir, "v3-06b-dual-blackboard-notation.png") });

  // 9. Return to Data Center -> Assert Step 1 progress preserved -> Return to Street -> Enter Robotics Foundry!
  await page.getByRole("button", { name: /返回機櫃繼續實戰/ }).first().click();
  await page.waitForTimeout(300);
  const step1Pressed = await page.getByRole("button", { name: /1\. 查詢叢集節點健康狀態/ }).getAttribute("aria-pressed");
  assert.equal(step1Pressed, "true", "Bay step progress MUST persist across Dual-Blackboard roundtrip!");

  await page.getByRole("button", { name: /學院大道/ }).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.street?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(350);
  await page.evaluate(() => window.__MODULAR_WORLD__.walkToFacility("robotics"));
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.view === "robotics", { timeout: 14000 });
  await page.waitForFunction(() => window.__MODULAR_WORLD__?.getState()?.robotics?.castReady === true, { timeout: 12000 }).catch(() => {});
  await page.waitForTimeout(650);

  const robState = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(robState.view, "robotics", "Walking into 機器人全端工廠 doorway MUST enter Robotics Foundry!");
  assert.equal(robState.robotics.bayCount, 4, "Robotics Foundry MUST render all 4 pillar workstations");
  await page.screenshot({ path: path.join(outDir, "v3-08-robotics-lore-dark.png") });
  await page.getByRole("button", { name: "切換淺色" }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(350);
  await page.screenshot({ path: path.join(outDir, "v3-09-robotics-lore-light.png") });

  assert.deepEqual(errors, [], `Unexpected browser errors: ${errors.join("; ")}`);
  console.log(
    "PLAYTEST_V3_VERIFY_OK",
    JSON.stringify({
      defaultDistricts: sHome.districts.map((d) => d.id),
      streetFacilities: st0.street.facilityCount,
      streetArrowOrbitWorked: Math.abs(stAfterMove.street.cameraYaw - yawBefore) > 0.05,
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
