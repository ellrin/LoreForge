// Run from the production build in a fresh profile, without the course server.
import { chromium } from "playwright";
import { preview } from "vite";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const server = await preview({
  preview: { host: "127.0.0.1", port: 0, open: false, proxy: {} },
});
const host = "http://127.0.0.1:" + server.httpServer.address().port;
const browser = await chromium.launch({
  channel: process.env.LC_BROWSER || "chrome",
});
const custom = existsSync(
  new URL("../src/character/index.tsx", import.meta.url),
);
const capture = process.argv.includes("--capture");
const errors = [];
try {
  const p = await browser.newPage({
    locale: "zh-TW",
    viewport: { width: 1440, height: 900 },
    reducedMotion: "reduce",
  });
  p.setDefaultTimeout(9000);
  p.on("pageerror", (e) => errors.push(e.message));
  p.on("response", (r) => {
    if (r.status() >= 400) errors.push(r.url());
  });
  await p.route("**/*", (r) => {
    const u = new URL(r.request().url());
    if (
      u.origin === host &&
      !u.pathname.startsWith("/api/") &&
      r.request().method() === "GET"
    )
      return r.continue();
    errors.push(u.pathname);
    return r.abort();
  });
  const button = (name) => p.getByRole("button", { name, exact: true }).first();
  const click = (name) => button(name).click();
  const ready = () =>
    p.locator(".street-cast[data-ready=true] canvas").waitFor();
  async function shot(name) {
    if (!capture) return;
    if (!custom)
      throw Error("The character provider used in the manual is not installed");
    await p.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map((i) => i.decode()));
    });
    await p.waitForTimeout(450);
    const dest = fileURLToPath(
      new URL("../../docs/art/" + name + ".webp", import.meta.url),
    );
    execFileSync(
      "cwebp",
      ["-quiet", "-sharp_yuv", "-q", "93", "-o", dest, "--", "-"],
      { input: await p.screenshot({ animations: "disabled" }) },
    );
  }
  await p.goto(host + "/#street");
  await ready();
  const rect = await p.locator(".voice").boundingBox();
  assert(rect.x > 835, "dialogue overlaps the tower entrance");
  assert.equal(await button("角色外觀").count(), Number(custom));
  await shot("ART-M03-02-v2");
  await p.keyboard.press("e");
  await p.getByText(/十台都得/).waitFor();
  await p.keyboard.press("Escape");
  await click("學院電台");
  await p.locator(".bulletin").waitFor();
  await click("學院電台");
  if (custom) {
    await click("角色外觀");
    const editor = p.getByRole("dialog");
    await editor.locator("canvas").waitFor();
    assert(await button("套用外觀").isDisabled());
    await click("同行者");
    await editor.locator(".studio-preset").nth(1).click();
    await editor.getByText(/試穿中.*夜行信使/).waitFor();
    await shot("ART-M03-02-looks");
    await click("我的角色");
    await click("髮型");
    const hair = editor.locator("input[type=color]").first();
    await hair.fill("#cb6c39");
    await p.keyboard.down("w");
    await p.waitForTimeout(180);
    await p.keyboard.up("w");
    assert(p.url().endsWith("#street"));
    await click("同行者");
    await editor.getByText(/試穿中.*夜行信使/).waitFor();
    await click("套用外觀");
    await editor.locator("h2").getByText("我的角色").waitFor();
    await click("套用外觀");
    await editor.waitFor({ state: "hidden" });
    await p.reload();
    await ready();
    const saved = await p.evaluate(() =>
      ["player", "companion"].map((id) =>
        JSON.parse(localStorage.getItem("l-course.street." + id)),
      ),
    );
    assert.equal(saved[0].hairColour, "#cb6c39");
    assert.equal(saved[1].hairColour, "#382859");
    await click("角色外觀");
    await click("同行者");
    await editor.getByText(/目前穿著.*夜行信使/).waitFor();
    await editor.locator(".studio-preset").first().click();
    await click("還原");
    assert(await button("套用外觀").isDisabled());
    await p.keyboard.press("Escape");
  }
  await p.keyboard.down("w");
  await p.waitForURL(url => url.hash === "#room");
  await p.keyboard.up("w");
  await p.goto(host + "/?return#street");
  await ready();
  await p.mouse.click(713, 440);
  await p.waitForURL(url => url.hash === "#room");
  assert.deepEqual(errors, []);
  console.log(
    "Walk, point-to-enter, radio and patrol passed.",
    custom
      ? "Both character drafts, independent outfits and reload passed."
      : "Public fallback passed.",
  );
} finally {
  await browser.close();
  await server.close();
}
