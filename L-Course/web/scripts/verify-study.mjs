/** After class: the whole lesson, the quiz, telling Echo in the study, and the notes on the shelf. */
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { openApp } from "./app.mjs";

const app = await openApp();
const { page, url, api, errors } = app;
const outDir = process.env.MODULAR_SHOT_DIR || path.join(os.tmpdir(), "l-course-modular-shots");
mkdirSync(outDir, { recursive: true });
const shot = (name) => page.screenshot({ path: path.join(outDir, `${name}.png`), timeout: 60_000 });
const step = (s) => console.log(`· ${s} (${Math.round(performance.now() / 1000)} s)`);
const button = (name) => page.getByRole("button", { name });
const until = async (what, ok, tries = 60, wait = 250) => {
  for (let i = 0; i < tries; i++) { const v = await ok(); if (v) return v; await page.waitForTimeout(wait); }
  assert.fail(what);
};

try {
  // a smaller window: the room is drawn without a graphics card here
  await page.setViewportSize({ width: 1080, height: 675 });
  await page.goto(url, { waitUntil: "domcontentloaded" });
  await page.waitForFunction(() => Boolean(window.__MODULAR_WORLD__));
  // no model here: Echo cannot judge, so the learner ticks what was said
  await page.route("**/api/teachback", (r) => r.fulfill({ status: 503, json: { error: "沒有可用的模型" } }));

  step("a lesson to its end");
  await page.evaluate(() => window.__MODULAR_WORLD__.setView("lecture"));
  await button("聚焦黑板上課").click();
  await page.locator(".zen-course-title-btn").click();
  await page.getByRole("menuitem", { name: /K8s 01 · 為什麼/ }).click();
  await page.waitForTimeout(400);
  await until("the lesson never ended", async () => {
    if (await page.locator(".zen-afterclass-stage").count()) return true;
    await page.locator(".zen-pace-footer button").last().click();
    return false;
  }, 90, 90);
  const names = await page.locator(".zen-afterclass-stage .note-row summary").allTextContents();
  assert.ok(names.length >= 3 && names.length <= 11, `${names.length} notes`);
  assert.ok(names.every((n) => n.length <= 40 && !/^第 \d+ 段/.test(n)), `names, not sentences: ${names}`);
  await shot("study-1-after-class");

  step("quiz, then to the study");
  for (const quiz of await page.locator(".zen-quiz-block").all()) await quiz.locator(".zen-quiz-opts button").first().click();
  await button(/講給 Echo 聽/).click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().view === "homebase");
  await page.getByLabel("用自己的話說").fill("控制平面決定要做什麼，工作節點負責真的把容器跑起來。");
  await page.waitForTimeout(1500);
  await shot("study-2-echo");
  await button("講完了").click();
  const points = page.locator(".teach-points input");
  await points.first().waitFor();
  const total = await points.count();
  assert.ok(total >= 3 && total <= 5);
  await points.first().check();
  await button("講完了").click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().view === "lecture");
  const heard = await until("what was told was not kept", async () => Object.values((await (await fetch(`${api}/api/world`)).json()).player.learning ?? {}).flatMap((l) => Object.values(l.teachBacks ?? {}))[0]);
  assert.deepEqual(heard, { right: 1, total });

  step("the notes are on the shelf");
  await page.evaluate(() => window.__MODULAR_WORLD__.setView("homebase"));
  await button("上課筆記 1").click();
  const book = page.locator(".study-book");
  assert.ok((await book.textContent()).includes(`${Math.round(100 / total)}%`));
  step("one note");
  await book.click();
  assert.deepEqual(await page.locator(".note-row summary").allTextContents(), names);
  await page.locator(".note-row summary").first().click();
  await page.locator(".note-row summary").nth(1).click();
  assert.equal(await page.locator(".note-row[open]").count(), 1, "one note is open at a time");
  await shot("study-3-notes");
  await button("← 書房").click();
  step("another outfit, and out");
  await button("衣櫃").click();
  await button(/系統架構師大衣/).click();
  await button("← 書房").click();
  await button("← 學院大道").click();
  await page.waitForFunction(() => window.__MODULAR_WORLD__.getState().view === "street");

  assert.deepEqual(errors.filter((e) => e !== "503 /api/teachback"), []);
  console.log("OK · study");
} catch (e) {
  await shot("study-failed").catch(() => {});
  throw e;
} finally {
  await app.close();
}
