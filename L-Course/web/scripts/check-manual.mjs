import { chromium } from "playwright";
import { readdirSync } from "node:fs";
import assert from "node:assert/strict";

const manual = new URL("../../l-course-master-plan.html", import.meta.url);
const review = new URL("docs/art/review/", manual);
const browser = await chromium.launch({
  channel: process.env.LC_BROWSER || "chrome",
});
try {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
    reducedMotion: "reduce",
  });
  page.setDefaultTimeout(5000);
  const issues = [];
  page.on("pageerror", (e) => issues.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") issues.push(m.text());
  });
  await page.goto(manual.href + "#sec-inv-2");
  const grid = page.locator("#review-grid a");
  assert.equal(await grid.count(), 16);
  await grid.first().waitFor();
  assert.equal(await page.locator(".chapter").count(), 19);
  assert.equal(await page.locator("[data-chk]").count(), 40);
  assert.equal(await page.locator("#invArtTableBody tr").count(), 17);
  assert.equal(await page.locator("#gmArt").textContent(), "17/17");
  const checkboxes = await page.locator("[data-chk]:checked").count();
  const files = new Set();
  for (const anchor of await grid.all()) {
    const id = await anchor.getAttribute("href");
    const card = page.locator(id);
    await anchor.click();
    await card.waitFor();
    assert.equal(await card.getAttribute("data-status"), "captured");
    if (id === "#ART-M03-02") {
      const arrival = card.locator(".arrival-proof");
      assert(await arrival.isVisible());
      await card.locator(".appearance-review summary").click();
      for (const link of [arrival, card.locator(".appearance-review .proof")]) {
        const img = link.locator("img");
        assert.equal(await link.getAttribute("href"), await img.getAttribute("src"));
        assert.deepEqual(await img.evaluate(async el => {
          await el.decode();
          return [el.naturalWidth, el.naturalHeight];
        }), [1440, 900]);
      }
      await card.locator(".appearance-review summary").click();
      await card.locator(".first-edition summary").first().click();
    }
    for (const tone of ["dark", "light"]) {
      await card.locator("[data-tone=" + tone + "]").click();
      for (const btn of await card.locator("[data-state]").all()) {
        const key = await btn.getAttribute("data-state");
        const name = key + (tone === "dark" ? "" : "-light") + ".webp";
        await btn.click();
        assert.equal(
          await card.locator(".current").getAttribute("href"),
          "docs/art/review/" + name,
        );
        const [width, height] = await card
          .locator(".current img")
          .evaluate(async (img) => {
            await img.decode();
            return [img.naturalWidth, img.naturalHeight];
          });
        assert.ok(width >= 380 && height >= 240, name);
        assert.ok(
          (await card.locator("figcaption span").innerText()).includes(
            width + " × " + height,
          ),
          name,
        );
        files.add(name);
      }
    }
    await card.locator("figcaption a").click();
    await grid.first().waitFor();
  }
  assert.deepEqual(
    files,
    new Set(readdirSync(review).filter((f) => f.endsWith(".webp"))),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  for (const id of ["sec-inv-2", "ART-M02-01", "ART-M03-02", "ART-M08-01"]) {
    await page.goto(manual.href + "#" + id);
    await page.locator("#" + id).waitFor();
    const width = await page.evaluate(
      () => document.documentElement.scrollWidth,
    );
    assert(width <= 390, id + " is " + width + "px wide");
  }
  assert.equal(await page.locator("[data-chk]:checked").count(), checkboxes);
  assert.deepEqual(issues, []);
  console.log(
    files.size +
      " review files decoded. Verified deep links, variants, themes, mobile width and unchanged checklist.",
  );
} finally {
  await browser.close();
}
