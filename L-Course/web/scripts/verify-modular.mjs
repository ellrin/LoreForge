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

  // 5e. Click 聚焦黑板上課 -> Verifies K8s Map Continuity (Kelsey Hightower K8s 01!), then tests PID + K8s full flows!
  await page.getByRole("button", { name: "聚焦黑板上課" }).click();
  await page.waitForTimeout(480);
  const lecInitialText = await page.locator("body").innerText();
  assert.ok(
    lecInitialText.includes("Kubernetes"),
    "Entering 數位講堂 after selecting Kubernetes on Map MUST greet you with Kelsey Hightower's Kubernetes course!",
  );
  // Switch via course picker to PID Control to verify Beat 1 Concept Intro + Hands-on Kd Lab + Light Mode
  await page.locator(".zen-course-title-btn").click();
  await page.waitForTimeout(160);
  await page.getByRole("menuitem", { name: /關節 PID 阻尼/ }).click();
  await page.waitForTimeout(420);
  const lecMathInitial = await page.locator("body").innerText();
  assert.ok(lecMathInitial.includes("機器人關節 PID"), "Switching to PID MUST show PID conceptual intro!");
  assert.equal(await page.locator(".zen-concept-card").count(), 1, "Beat 1 conceptual intro MUST show conceptual prompt BEFORE spoiling Step 1 formula!");
  assert.equal(await page.locator(".zen-sleek-range").count(), 0, "Beat 1 MUST NOT dump uninvited parameter sliders!");
  await page.screenshot({ path: path.join(outDir, "v6-01-zen-math-beat1-dark.png") });

  // Advance line-by-line until the single hands-on Kd slider quietly fades in -> drag Kd = 3.4 -> live reactive pass!
  for (let i = 0; i < 20; i++) {
    if ((await page.locator("#param-kd").count()) > 0) break;
    await page.getByRole("button", { name: /繼續 →/ }).click();
    await page.waitForTimeout(80);
  }
  assert.equal(await page.locator("#param-kd").count(), 1, "Hands-on beat MUST unlock ONLY the single Kd slider!");
  const focusedEqText = await page.locator(".zen-eq-block.is-circled-wide, .zen-eq-block.is-circled-tight").innerText();
  assert.ok(focusedEqText.includes("步驟 2"), "Hands-on Kd lab MUST spotlight Step 2 containing Kd, NOT Step 3 g(q)!");
  await page.locator("#param-kd").fill("3.4");
  await page.locator("#param-kd").dispatchEvent("input");
  await page.waitForTimeout(300);
  const mathBodyText = await page.locator("body").innerText();
  assert.ok(mathBodyText.includes("達成目標") && mathBodyText.includes("成功了"), "Raising Kd MUST trigger concise target pass AND reactive professor celebration citing student numbers!");
  assert.ok(!mathBodyText.includes("右邊曲線") && !mathBodyText.includes("右側副黑板"), "ZERO legacy wrong spatial wording allowed!");
  assert.ok(!mathBodyText.includes("K_d") && !mathBodyText.includes("K_p"), "ZERO raw K_d/K_p underscores allowed!");
  await page.screenshot({ path: path.join(outDir, "v6-02-zen-math-tight-lab.png") });

  // 5e-2. Light Mode Golden-Ratio Classroom (unified textbook palette!)
  await page.getByRole("button", { name: "切換淺色", exact: true }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(280);
  await page.screenshot({ path: path.join(outDir, "v6-05-zen-light-mode.png") });
  await page.getByRole("button", { name: "切換深色", exact: true }).click();
  await page.evaluate(() => (document.activeElement instanceof HTMLElement ? document.activeElement.blur() : null));
  await page.mouse.move(10, 10);
  await page.waitForTimeout(220);

  // 5f. Switch via quiet title dropdown to K8s 01 Original Doc -> Keynote Spotlight + Explicit Ask Q&A!
  await page.locator(".zen-course-title-btn").click();
  await page.waitForTimeout(160);
  await page.getByRole("menuitem", { name: /K8s 01/ }).click();
  await page.waitForTimeout(380);
  for (let i = 0; i < 3; i++) {
    await page.getByRole("button", { name: /繼續 →/ }).click();
    await page.waitForTimeout(90);
  }
  await page.locator(".zen-mic-btn").click();
  await page.waitForTimeout(140);
  await page.locator(".zen-ask-input").fill("如果把 kube-apiserver 拿掉直接連工作節點會發生什麼事？");
  await page.locator(".zen-ask-send").click();
  await page.waitForTimeout(280);
  const qaText = await page.locator(".zen-live-answer").innerText();
  assert.ok(qaText.includes("etcd") || qaText.includes("驗證"), "Q&A reply MUST specifically answer kube-apiserver!");
  await page.screenshot({ path: path.join(outDir, "v6-03-zen-doc-spotlight-blur.png") });

  // 5f-2. Click quiet 課後複習 -> Verify Distilled Notes + Domain-Authentic Adaptive Exam + ZERO viewport clipping!
  await page.getByRole("button", { name: "課後複習" }).click();
  await page.waitForTimeout(260);
  const afterText = await page.locator("body").innerText();
  assert.ok(afterText.includes("課堂筆記"), "After-class view MUST present distilled class notes");
  assert.ok(!afterText.includes("花俏術語"), "Auto-notes MUST NEVER capture opening chit-chat filler!");
  assert.ok(afterText.includes("出自你的提問"), "After-class exam MUST dynamically test student's own asked question!");
  assert.ok(!afterText.includes("系統收斂"), "K8s adaptive quiz MUST NEVER leak control-theory distractors!");
  await page.locator(".zen-quiz-opt").nth(1).click();
  await page.waitForTimeout(220);
  // Assert zero bottom clipping of the two cards & primary button at 1440x900!
  const afterOverflow = await page.evaluate(() => {
    const btn = document.querySelector(".zen-after-actions .zen-next-btn");
    const col = document.querySelector(".zen-afterclass-col");
    return {
      btnBottom: btn ? btn.getBoundingClientRect().bottom : 9999,
      colBottom: col ? col.getBoundingClientRect().bottom : 9999,
      vh: window.innerHeight,
    };
  });
  assert.ok(afterOverflow.btnBottom <= afterOverflow.vh - 14, `After-class CTA clipped at bottom (${afterOverflow.btnBottom} vs ${afterOverflow.vh})`);
  assert.ok(afterOverflow.colBottom <= afterOverflow.vh - 10, `After-class card border clipped at bottom (${afterOverflow.colBottom} vs ${afterOverflow.vh})`);
  await page.screenshot({ path: path.join(outDir, "v6-04-zen-afterclass-notes-quiz.png") });

  // 5g. Return to blackboard (primary CTA when lesson unfinished!) -> Return to 3D Tiered Lecture Hall -> verify 3D professor synced to Kelsey + state preserved!
  await page.getByRole("button", { name: /繼續上課/ }).click();
  await page.waitForTimeout(200);
  await page.getByRole("button", { name: /回到數位講堂/ }).click();
  await page.waitForTimeout(320);
  const lecBack = await page.evaluate(() => window.__MODULAR_WORLD__.getState());
  assert.equal(lecBack.view, "lecture");
  assert.equal(lecBack.lectureFocused, false, "Clicking 回到數位講堂 MUST return cleanly to 3D Tiered Lecture Hall!");
  assert.equal(lecBack.lecture.activeProfessorId, "kelsey", "3D Lecture Hall podium MUST sync to Kelsey Hightower!");
  await page.getByRole("button", { name: "聚焦黑板上課" }).click();
  await page.waitForTimeout(240);
  assert.ok((await page.locator(".zen-live-answer").innerText()).includes("etcd"), "Re-focusing MUST preserve Q&A & lesson state!");
  await page.getByRole("button", { name: /回到數位講堂/ }).click();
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

  // 7. Click "前往數位講堂看雙黑板推導" -> Lands cleanly in Golden-Ratio Classroom for K8s, then returns preserving bay step!
  await page.getByRole("button", { name: /前往數位講堂看雙黑板推導/ }).click();
  await page.waitForTimeout(320);
  const katexCount = await page.locator(".zen-doc-svg, .katex").count();
  assert.ok(katexCount >= 1, `Golden-Ratio classroom MUST render live visual or KaTeX (found ${katexCount})`);

  // 8. Return to Data Center -> Assert Step 1 progress preserved -> Return to Street -> Enter Robotics Foundry!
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
