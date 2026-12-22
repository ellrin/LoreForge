// Try something in the whole app: node scripts/walk.mjs steps.mjs
// steps.mjs: export default async ({ page, url, api, shot }) => { … }
// Settings: scripts/app.mjs (LIVE=1 for network and models, DATA=<folder> to keep the data).
import { mkdirSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { openApp } from "./app.mjs";

const steps = (await import(pathToFileURL(path.resolve(process.argv[2])).href)).default;
const out = process.env.MODULAR_SHOT_DIR ?? path.dirname(path.resolve(process.argv[2]));
mkdirSync(out, { recursive: true });
const app = await openApp({ scale: Number(process.env.DPR ?? 1), log: true });
try {
  await app.page.goto(app.url, { waitUntil: "load" });
  await app.page.waitForFunction(() => Boolean(window.__MODULAR_WORLD__));
  await steps({ ...app, shot: (name) => app.page.screenshot({ path: path.join(out, `${name}.png`), timeout: 120_000 }) });
  if (app.errors.length) console.log("errors:", app.errors.join("\n"));
} finally {
  await app.close();
}
