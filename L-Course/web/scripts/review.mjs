// Exercise production UI using a disposable browser profile, never the local service.
// --capture writes WebP review images only; it never approves the manual's slots.
import { responses } from "./course-sample.mjs";
import { chromium } from "playwright";
import { preview } from "vite";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";

const capture = process.argv.includes("--capture");
const shots = fileURLToPath(new URL("../../docs/art/review/", import.meta.url));
if (capture) mkdirSync(shots, { recursive: true });
const server = await preview({
  preview: { host: "127.0.0.1", port: 0, open: false, proxy: {} },
});
const host = "http://127.0.0.1:" + server.httpServer.address().port;
const errors = [];
let browser;
try {
  browser = await chromium.launch({
    channel: process.env.LC_BROWSER || "chrome",
    headless: true,
  });
  for (const theme of ["shibuya", "giftbox"]) {
    const light = theme === "giftbox";
    const page = await browser.newPage({
      viewport: { width: 1440, height: 900 },
      locale: "zh-TW",
      reducedMotion: "reduce",
    });
    page.setDefaultTimeout(6000);
    page.on("pageerror", (e) => errors.push(String(e)));
    page.on("response", (r) => {
      if (r.status() >= 400) errors.push(r.status() + " " + r.url());
    });
    let catalogue = "blocked";
    const visited = new Set();
    await page.route("**/*", (r) => {
      const u = new URL(r.request().url());
      if (
        catalogue !== "blocked" &&
        u.origin === host &&
        r.request().method() === "GET" &&
        Object.hasOwn(responses, u.pathname)
      ) {
        visited.add(u.pathname);
        return r.fulfill({
          json: catalogue === "bad" ? {} : responses[u.pathname],
        });
      }
      if (
        u.origin !== host ||
        u.pathname.startsWith("/api/") ||
        r.request().method() !== "GET"
      ) {
        errors.push("Unexpected request: " + u.pathname);
        return r.abort();
      }
      return r.continue();
    });
    await page.addInitScript(
      (t) => localStorage.setItem("l-course.theme", JSON.stringify(t)),
      theme,
    );
    const el = (s) => page.locator(s);
    const button = (name) => page.getByRole("button", { name });
    const click = (name) => button(name).first().click();
    const flag = (key) =>
      page.evaluate(
        (k) =>
          !!JSON.parse(localStorage.getItem("l-course.progress") || "{}")[k],
        key,
      );
    async function enter(route, width = 1440, height = 900) {
      await page.setViewportSize({ width, height });
      await page.goto(host + "/?edition=1&screen=" + route + "#" + route);
      await el("main button").first().waitFor();
      assert.equal(await el("html").getAttribute("data-theme"), theme);
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth > innerWidth,
        ),
        false,
        route + ": horizontal overflow",
      );
    }
    async function snap(id, region) {
      if (!capture) return;
      await page.evaluate(async () => {
        await document.fonts.ready;
        await Promise.all([...document.images].map((i) => i.decode()));
      });
      await page.waitForTimeout(140);
      const options = { animations: "disabled", caret: "hide", type: "png" };
      const png = region
        ? await el(region).screenshot(options)
        : await page.screenshot(options);
      execFileSync(
        "cwebp",
        [
          "-quiet",
          "-m",
          "4",
          "-q",
          "86",
          "-sharp_yuv",
          "-o",
          shots + id + (light ? "-light" : "") + ".webp",
          "--",
          "-",
        ],
        { input: png },
      );
    }
    await enter("home");
    await snap("home");
    await click(/外觀設定/);
    assert.equal(await el("#lc-palette option").count(), 20);
    await snap("settings");
    if (!light) {
      for (const value of [
        ...(await el("#lc-palette option").evaluateAll((o) =>
          o.map((x) => x.value),
        )),
        theme,
      ]) {
        await el("#lc-palette").selectOption(value);
        assert.equal(await el("html").getAttribute("data-theme"), value);
      }
    }
    await page.keyboard.press("Escape");
    await click(/前往調度塔/);
    await el(".lc-door").waitFor();
    await snap("street");
    await click(/學院電台/);
    await snap("radio");
    await click(/學院電台/);
    if (capture || process.env.LC_WEBGL === "1") {
      await click(/街區漫步/);
      await el(".lc-roamcanvas canvas, canvas.lc-roamcanvas").waitFor();
      await page.waitForTimeout(600);
      await snap("roam");
      await click(/返回塔前/);
    }
    if (light) await el(".lc-door").click();
    else await page.keyboard.press("e");
    await el(".ls-pin.p0").waitFor();
    await snap("room");
    await el(".ls-pin.p0").click();
    await snap("vocab");
    await click(/收入本機待審箱/);
    await click(/查看本機待審箱/);
    await snap("terms");
    await click(/移出/);
    await click(/關閉待審箱/);
    await el(".ls-pin.p0").click();
    await click(/點讀工作節點/);
    assert((await flag("seenControl")) && (await flag("seenWorker")));
    await click(/前往操作台/);
    await el(".ls-terminal input").fill("test-unlisted");
    await el(".ls-terminal input").press("Enter");
    assert(!(await flag("passed")));
    await snap("retry");
    await click(/檢視工作負載/);
    assert(await flag("passed"));
    await snap("console");
    await click(/與 Echo 核對觀察/);
    await el(".ls-options button").first().waitFor();
    await snap("dialogue");
    await click(/模擬語音回應/);
    await page.getByLabel("模擬逐字稿").fill("是誰能看到整個叢集？");
    await snap("voice");
    await click(/結束聆聽/);
    await el(".ls-options button").nth(1).click();
    assert(!(await flag("blueprint")));
    await page
      .getByText(/靜候回答/)
      .first()
      .waitFor();
    await snap("hint");
    await click(/控制平面的排程器/);
    await el(".ls-reward").waitFor();
    await page
      .getByText(/靜候回答/)
      .first()
      .waitFor();
    await snap("award");
    await click(/收下藍圖/);
    await click(/查看道具庫/);
    await el(".ls-kit-grid").waitFor();
    await page.reload();
    await el(".ls-kit-grid").waitFor();
    assert(await flag("blueprint"));
    await snap("inventory");
    await el(".ls-item").nth(4).click();
    await click(/裝備道具/);
    assert(await flag("equip4"));
    await snap("equipped");
    await page.getByRole("switch").click();
    assert((await flag("master")) && !(await flag("equip4")));
    await snap("master");
    await enter("cabinet", 1280, 720);
    await click(/投入一顆精力骰/);
    await el(".ls-drill button").first().click();
    assert(await flag("focus0"));
    await snap("cabinet");
    await enter("manual");
    await el("textarea").fill("先決定由誰處理，再看工作是否已在節點上啟動。");
    await click(/儲存邊註/);
    await page.reload();
    assert.match(await el("textarea").inputValue(), /先決定/);
    await snap("manual");
    await click(/下一組頁面/);
    await snap("manual2");
    await click(/展開傳聞板/);
    const link = async (seq) => {
      for (const [i, j] of seq.entries()) {
        await el(".ls-rum-col:not(.right) button").nth(i).click();
        await el(".ls-rum-col.right button").nth(j).click();
      }
      await click(/聯立驗證/);
    };
    await link([0, 1, 2]);
    assert(!(await flag("linked")));
    await snap("rebuild");
    await click(/重建/);
    await link([2, 0, 1]);
    assert(await flag("linked"));
    await snap("rumor");
    await enter("quests");
    await snap("quests");
    await click(/每週挑戰/);
    await snap("weekly");
    await click(/每月計畫/);
    await snap("monthly");
    await enter("district", 1280, 800);
    await snap("district");
    await click(/教案門禁/);
    await snap("gates");
    await click(/失敗示例/);
    await snap("warning");
    await page.keyboard.press("Escape");
    await click(/算力港灣特區/);
    await snap("locked");
    await enter("map");
    await snap("map");
    await click(/清晨/);
    await snap("dawn");
    await click(/黃昏/);
    await snap("dusk");
    await click(/白晝/);
    await click(/雨夜/);
    await enter("buildings", 1600, 900);
    assert.equal(await el(".lc-building").count(), 8);
    await snap("buildings");
    await click(/休眠/);
    await snap("dim");
    await click(/紅警/);
    await snap("alert");
    await enter("drawer");
    await snap("drawer");
    for (const app of [
      "Brain",
      "Chron",
      "Paper",
      "Reader",
      "Shelf",
      "Echo",
      "Slide",
      "Deck",
    ]) {
      await el(".drawer-tabs button").filter({ hasText: app }).click();
      await snap("drawer-" + app.toLowerCase());
    }
    await enter("widget");
    const box = await el(".deck-widget").boundingBox();
    assert.equal(Math.round(box.width), 380);
    assert.equal(Math.round(box.height), 240);
    await snap("widget", ".deck-widget");
    await enter("scholar");
    await snap("debate");
    await el(".debate-choices button").first().click();
    await snap("scholar");
    await click(/L-Reader/);
    await el(".citation-panel blockquote").waitFor();
    await snap("citation");
    await click(/演進收件匣/);
    await snap("inbox");
    await click(/核准並合併/);
    assert(await flag("merged"));
    await snap("merged");
    await click(/復原合併/);
    assert(!(await flag("merged")));
    await enter("medical");
    await snap("medical");
    await click(/隱藏 ROI/);
    await snap("scan");
    assert.equal(await el(".scan-stage svg").count(), 0);
    const slider = el("input[type=range]");
    await slider.press("Home");
    for (let i = 0; i < 12; i++) await slider.press("ArrowRight");
    assert.equal(await el(".dice-stat strong").innerText(), "1.000");
    await page.evaluate(() => localStorage.removeItem("l-course.progress"));
    await enter("analytics", 1280, 800);
    await snap("analytics");
    catalogue = "bad";
    await enter("home");
    await click(/外觀設定/);
    await page.getByLabel("使用本機課程目錄").check();
    await click(/讀取本機課程目錄/);
    await button(/重新連線/).waitFor();
    await snap("offline");
    catalogue = "ready";
    await click(/重新連線/);
    await el(".lc-liveinfo ol button").waitFor();
    await snap("catalogue");
    await el(".lc-liveinfo ol button").click();
    await el(".lr-tabs").waitFor();
    assert.deepEqual(visited, new Set(Object.keys(responses)));
    for (const [index, id] of [
      "reader",
      "speech",
      "concepts",
      "example",
      "quiz",
    ].entries()) {
      await el(".lr-tabs button").nth(index).click();
      if (id === "quiz") {
        await el(".lr-options button").first().click();
        await el(".lr-pane [role=status]")
          .filter({ hasText: "再試一次" })
          .waitFor();
        await el(".lr-options button").last().click();
        await el(".lr-pane [role=status]")
          .filter({ hasText: "答對了" })
          .waitFor();
      }
      await snap(id);
    }
    await page.keyboard.press("Escape");
    await el(".lr-tabs").waitFor({ state: "hidden" });
    await click(/返回離線學院/);
    console.log(
      theme,
      "completed 19 screens, lesson progress, equipment, graph, merge/undo and ROI",
    );
    await page.close();
  }
  assert.deepEqual(errors, []);
} finally {
  await browser?.close();
  await new Promise((resolve) => server.httpServer.close(resolve));
}
