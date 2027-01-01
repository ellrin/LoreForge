// One walk through the whole app in a browser, on throwaway data without network or models.
//   npm run build && npm run verify            (settings: scripts/app.mjs; pictures: MODULAR_SHOT_DIR)
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { openApp } from "./app.mjs";

const outDir = process.env.MODULAR_SHOT_DIR || path.join(os.tmpdir(), "l-course-modular-shots");
mkdirSync(outDir, { recursive: true });

const app = await openApp();
const { page, url, api, errors } = app;
page.setDefaultTimeout(60_000);
const state = () => page.evaluate(() => window.__MODULAR_WORLD__.getState());
const world = () => fetch(`${api}/api/world`).then((r) => r.json());
const body = () => page.locator("body").innerText();
const button = (name, exact = false) => page.getByRole("button", { name, exact });
const shot = (name) => page.screenshot({ path: path.join(outDir, `${name}.png`), timeout: 120_000 });
const step = (name) => console.log(`· ${name}`);
const ready = (scene) => page.waitForFunction((s) => window.__MODULAR_WORLD__?.getState()?.[s]?.castReady === true, scene);
const calm = async (ms = 400) => { await page.evaluate(() => document.activeElement?.blur?.()); await page.mouse.move(10, 10); await page.waitForTimeout(ms); };
const lightAndBack = async (name) => {
  await button("切換淺色").click();
  await calm(900);
  await shot(name);
  await button("切換深色").click();
  await calm();
};
const walkInto = async (hall, view = hall) => {
  await page.evaluate((h) => window.__MODULAR_WORLD__.walkToFacility(h), hall);
  await page.waitForFunction((v) => window.__MODULAR_WORLD__?.getState()?.view === v, view);
  await ready(view);
};
const say = async (until, most = 30) => {
  for (let i = 0; i < most && !(await until()); i++) {
    await page.locator(".zen-pace-footer button").last().click();
    await page.waitForTimeout(90);
  }
  assert.ok(await until(), "the lesson did not get there");
};

try {
  const open = async () => {
    await page.goto(url, { waitUntil: "domcontentloaded" });
    await page.waitForFunction(() => Boolean(window.__MODULAR_WORLD__));
  };
  await open();

  step("home");
  const home = await state();
  assert.equal(home.view, "home");
  assert.deepEqual(home.districts.map((d) => d.id), ["k8s-campaign"]);
  assert.ok(await button("繼續今天的學習").isVisible());
  await shot("01-home");

  step("map: a course from a template lands on the chosen place, deleting it moves nothing");
  await button("進入學院地圖").click();
  const at = (id) => page.locator(`[data-district-id="${id}"]`).getAttribute("data-hex-coord");
  const k8sAt = await at("k8s-campaign");
  const frontier = page.locator("[data-frontier-hex]").first();
  const chosen = await frontier.getAttribute("data-frontier-hex");
  await frontier.click();
  await shot("02-add");
  await button("從範本建立特區").click();
  await page.locator(".create-course-modal").waitFor();
  assert.ok(!(await page.locator(".create-course-modal").innerText()).includes("缺口標籤"));
  const plan = page.locator(".create-course-modal input[type=checkbox]").first();
  if (await plan.isChecked()) await plan.uncheck(); // L-Chron is not reachable here
  await button(/^建立特區/).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().districts.length === 2);
  assert.equal(await at("robotics-control"), chosen);
  await lightAndBack("03-map-light");
  await page.locator(".worldmap-inspector").getByRole("button", { name: "管理特區" }).click();
  await page.getByRole("menuitem", { name: "刪除特區" }).click();
  const remove = button("確認刪除");
  await page.locator(".delete-guard-modal .text-input").fill("錯誤名稱");
  assert.ok(await remove.isDisabled());
  await page.locator(".delete-guard-modal .text-input").fill("機器人控制工程");
  await remove.click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().districts.length === 1);
  assert.equal(await at("k8s-campaign"), k8sAt);

  step("street");
  await page.locator('[data-district-id="k8s-campaign"]').click();
  await page.locator(".worldmap-inspector").getByRole("button", { name: "進入特區" }).click();
  await ready("street");
  assert.equal((await state()).street.buildingCount, 24);
  assert.equal((await state()).street.roadEdgeCount, 58);
  await calm(1500);
  await shot("04-street-dark");
  await lightAndBack("05-street-light");
  const yaw = (await state()).street.cameraYaw;
  await page.keyboard.down("ArrowLeft");
  await page.waitForFunction((y) => Math.abs(window.__MODULAR_WORLD__.getState().street.cameraYaw - y) > 0.08, yaw);
  await page.keyboard.up("ArrowLeft");

  step("lecture hall: hands-on beat, a guess before the answer, a question, after class");
  await walkInto("lecture");
  assert.equal((await state()).lecture.professorCount, 5);
  await calm(1200);
  await shot("06-lecture-hall");
  await button("聚焦黑板上課").click();
  assert.ok((await body()).includes("Kubernetes"), "the course chosen on the map greets the learner");
  await page.locator(".zen-course-title-btn").click();
  await page.getByRole("menuitem", { name: /關節 PID 阻尼/ }).click();
  await page.waitForTimeout(400);
  assert.equal(await page.locator(".zen-sleek-range").count(), 0, "no sliders before their step");
  await say(async () => (await page.locator("#param-kd").count()) > 0);
  await page.locator("#param-kd").fill("3.4");
  await page.waitForTimeout(400);
  assert.ok((await body()).includes("達成目標"));
  await shot("07-hands-on");
  await page.locator(".zen-course-title-btn").click();
  await page.getByRole("menuitem", { name: /K8s 01 · 為什麼/ }).click();
  await page.waitForTimeout(400);
  const guess = page.locator(".predict-card");
  await say(async () => (await guess.count()) > 0);
  await shot("08-guess");
  await button("課後複習").waitFor();
  await page.locator(".zen-mic-btn").click();
  await page.locator(".zen-ask-input").fill("如果把 kube-apiserver 拿掉直接連工作節點會發生什麼事？");
  await page.locator(".zen-ask-send").click();
  await page.locator(".zen-live-answer").waitFor();
  await button("課後複習").click();
  assert.ok((await body()).includes("課堂筆記"));
  const low = await page.evaluate(() => Math.max(...[...document.querySelectorAll(".zen-afterclass-col, .zen-after-actions button")].map((e) => e.getBoundingClientRect().bottom)) - innerHeight);
  assert.ok(low <= -10, `after class runs over the bottom by ${low}`);
  await shot("09-after-class");
  await button(/繼續上課/).click();
  await button(/回到數位講堂/).click();
  assert.equal((await state()).lectureFocused, false);
  await button(/學院大道/).first().click();
  await ready("street");

  step("machine room: call the master, find the cause, repair, and the server knows");
  await walkInto("datacenter");
  const before = await state();
  assert.equal(before.datacenter.bayCount, 5);
  await calm(1200);
  await shot("10-machine-room");
  await page.evaluate(() => { window.__MODULAR_WORLD__.teleport(5.8, 12.6, 0, 9.6, 0.42); window.__MODULAR_WORLD__.selectBay("bay-a-control"); });
  await button(/過來指導/).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().masterWalkState === "arrived");
  const master = Object.keys(before.datacenter.npcPositions).find((k) => k.startsWith("master-tower"));
  const [a, b] = [before, await state()].map((s) => s.datacenter.npcPositions[master]);
  assert.ok(Math.hypot(b[0] - a[0], b[1] - a[1]) > 3.5, "the master walks over");
  const drawer = page.locator(".bay-mission-drawer");
  await drawer.locator(".bay-step-btn").first().click();
  await shot("11-diagnosis");
  await button("我知道原因了").click();
  const finish = button(/點亮機櫃/);
  for (let i = 0; i < 8 && !(await finish.count()); i++) {
    await drawer.locator(".bay-step-btn:not([disabled])").first().click();
    await page.waitForTimeout(120);
  }
  await finish.click();
  let saved = await world();
  for (let i = 0; i < 40 && !saved.player.learning["k8s-campaign"]?.concepts?.length; i++) {
    await page.waitForTimeout(250);
    saved = await world();
  }
  assert.equal(saved.player.districtProgress["k8s-campaign"].completedStages.length, 1);
  assert.ok(saved.player.learning["k8s-campaign"]?.concepts?.length > 0, "a cleared stage leaves concepts to review");

  step("progress is there after a reload");
  await open();
  await button("繼續今天的學習").click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().view !== "home");
  await ready("street");
  await button("複習", true).first().click();
  await button("概念連線").click();
  await shot("12-review");
  await page.keyboard.press("Escape");

  step("robotics hall");
  await walkInto("robotics");
  assert.equal((await state()).robotics.bayCount, 4);
  await calm(1200);
  await shot("13-robotics");

  assert.deepEqual(
    errors.filter((e) => e !== "503 /api/lecture/ask"),
    [],
  );
  console.log(`OK · pictures in ${outDir}`);
} catch (e) {
  await shot("failed").catch(() => {});
  throw e;
} finally {
  await app.close();
}
