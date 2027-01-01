// The whole app for a browser check: the built page, a real crs-server on throwaway data, one page.
//   LC_CHROME=<path>   the browser (default: installed Chrome; cloud sessions: /opt/pw-browsers/chromium)
//   CRS_SERVER=<path>  a built server (default: `cargo run`)
//   LIVE=1             network and models on (uses the author's own quota); default --mock: neither
//   DATA=<folder>      keep the data there between runs
//   TIER=0|1|2         picture quality (default 1)
import { chromium } from "playwright";
import { preview } from "vite";
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const web = fileURLToPath(new URL("..", import.meta.url));
const freePort = () => new Promise((ok) => { const s = net.createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => ok(port)); }); });

export async function openApp({ width = 1440, height = 900, scale = 1, log = false } = {}) {
  const data = process.env.DATA ?? mkdtempSync(path.join(os.tmpdir(), "l-course-check-"));
  // its own home as well: no real L-Brain, L-Chron, L-Reader or keychain is ever reached
  for (const d of ["home", "private"]) mkdirSync(path.join(data, d), { recursive: true });
  const live = process.env.LIVE === "1";
  const port = await freePort();
  const args = [...(live ? [] : ["--mock"]), "--port", String(port)];
  const [cmd, all] = process.env.CRS_SERVER ? [process.env.CRS_SERVER, args] : ["cargo", ["run", "-q", "-p", "crs-server", "--", ...args]];
  const env = {
    ...process.env, HOME: path.join(data, "home"), LOREFORGE_PRIVATE: path.join(data, "private"),
    CARGO_HOME: process.env.CARGO_HOME ?? path.join(os.homedir(), ".cargo"), RUSTUP_HOME: process.env.RUSTUP_HOME ?? path.join(os.homedir(), ".rustup"),
  };
  const server = spawn(cmd, all, { cwd: path.join(web, ".."), env, stdio: ["ignore", "ignore", log ? "inherit" : "ignore"] });
  const api = `http://127.0.0.1:${port}`;
  const page0 = await preview({
    root: web,
    preview: {
      host: "127.0.0.1",
      port: 0,
      open: false,
      proxy: {
        "/api": api,
        "/icons.js": api,
        "/shell.js": api,
        "/focus.js": api,
        "/research.js": api,
        "/theme.css": api,
      },
    },
  });
  const url = `http://127.0.0.1:${page0.httpServer.address().port}/`;
  const chrome = process.env.LC_CHROME;
  const browser = await chromium.launch({ ...(chrome ? { executablePath: chrome } : { channel: "chrome" }), args: ["--use-gl=angle", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
  const close = async () => {
    await browser.close();
    page0.httpServer.close();
    server.kill();
    if (!process.env.DATA) rmSync(data, { recursive: true, force: true });
  };
  const until = Date.now() + 300_000;
  while (!(await fetch(`${api}/api/world`).then((r) => r.ok, () => false))) {
    if (server.exitCode !== null || Date.now() > until) { await close(); throw new Error("crs-server did not start"); }
    await new Promise((ok) => setTimeout(ok, 300));
  }
  const page = await browser.newPage({ locale: "zh-TW", viewport: { width, height }, deviceScaleFactor: scale });
  // a slow software renderer must not change the picture half-way through a check
  await page.addInitScript((tier) => { try { localStorage.setItem("lcourse.quality.v1", JSON.stringify({ tier, at: Date.now(), fixed: true })); } catch { /* no storage here */ } }, Number(process.env.TIER ?? 1));
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("response", (r) => {
    if (r.status() >= 400) errors.push(`${r.status()} ${new URL(r.url()).pathname}`);
    if (log && r.url().includes("/api/")) console.log(r.request().method(), new URL(r.url()).pathname, r.status());
  });
  return { page, url, api, errors, close };
}
