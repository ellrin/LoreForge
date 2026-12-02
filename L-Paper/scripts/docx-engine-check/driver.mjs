// Drives headless Chrome over CDP for scripts/docx-engine-check.sh.
//   node driver.mjs <uiDir> <fixturesDir> <examplesDir> <mode> [probe.js]
// mode "check": opens ui/docx/tests/engine.html, runs window.__run(), prints PASS/FAIL, exits 0 if all pass.
// mode "probe": evaluates the given JS file (an async function body) in the test page and prints its result.
import http from "node:http";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import net from "node:net";
import { spawn, spawnSync } from "node:child_process";

const [uiDir, fixDir, exDir, mode, probeFile] = process.argv.slice(2);
const KNOWN_REFUSED = new Set([]);   // fixtures whose edit docx::patch may refuse (none now)
const CHROME = process.env.CHROME || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const MIME = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css", ".json": "application/json", ".woff2": "font/woff2", ".docx": "application/octet-stream" };

// Static server on a free port: serves ui/ at "/" and the synthetic fixtures at "/fixtures/".
const server = http.createServer((req, res) => {
  const u = decodeURIComponent(req.url.split("?")[0]);
  const base = u.startsWith("/fixtures/") ? fixDir : uiDir;
  const rel = u.startsWith("/fixtures/") ? u.slice(10) : u;
  const p = path.normalize(path.join(base, rel));
  if (!p.startsWith(base) || !fs.existsSync(p) || fs.statSync(p).isDirectory()) { res.writeHead(404); res.end("no"); return; }
  res.writeHead(200, { "content-type": MIME[path.extname(p)] || "application/octet-stream" });
  fs.createReadStream(p).pipe(res);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const port = server.address().port;
const origin = `http://127.0.0.1:${port}`;

const profile = fs.mkdtempSync(path.join(os.tmpdir(), "docx-engine-chrome-"));
const chrome = spawn(CHROME, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-gpu", "--window-size=1200,900", "about:blank"], { stdio: "ignore" });
let code = 1;
const cleanup = () => { try { chrome.kill("SIGTERM"); } catch {} server.close(); try { fs.rmSync(profile, { recursive: true, force: true }); } catch {} };
process.on("exit", cleanup);
process.on("SIGINT", () => process.exit(130));
process.on("SIGTERM", () => process.exit(143));

async function main() {
  // Chrome writes its debugging port to DevToolsActivePort in the profile.
  let dp;
  for (let i = 0; i < 100 && !dp; i++) {
    await new Promise((r) => setTimeout(r, 100));
    try { dp = fs.readFileSync(path.join(profile, "DevToolsActivePort"), "utf8").split("\n"); } catch {}
  }
  if (!dp) throw new Error("Chrome did not start");
  const targets = await (await fetch(`http://127.0.0.1:${dp[0]}/json`)).json();
  const page = targets.find((t) => t.type === "page");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((r) => (ws.onopen = r));
  let id = 0;
  const pending = new Map();
  const external = [], violations = [];
  ws.onmessage = (m) => {
    const d = JSON.parse(m.data);
    if (d.id && pending.has(d.id)) { pending.get(d.id)(d); pending.delete(d.id); }
    else if (d.method === "Network.requestWillBeSent") { const u = d.params.request.url; if (!/^(data:|blob:|about:)/.test(u) && !u.startsWith(origin)) external.push(u); }
    else if (d.method === "Log.entryAdded") { if (/Content Security Policy|Refused to/i.test(d.params.entry.text)) violations.push(d.params.entry.text); }
    else if (d.method === "Runtime.consoleAPICalled" && process.env.DEBUG_CONSOLE) console.error("[console]", d.params.args.map((a) => a.value ?? a.description).join(" "));
    else if (d.method === "Runtime.exceptionThrown") console.error("[exception]", d.params.exceptionDetails.exception?.description || d.params.exceptionDetails.text);
  };
  const send = (method, params = {}) => new Promise((r) => { const i = ++id; pending.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
  const evalJs = async (expr) => {
    const r = await send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || r.result.exceptionDetails.text);
    return r.result.result.value;
  };
  await send("Runtime.enable");
  await send("Page.enable");
  await send("Network.enable");
  await send("Log.enable");
  await send("Page.navigate", { url: `${origin}/docx/tests/engine.html` });
  for (let i = 0; i < 100; i++) { if (await evalJs("typeof window.__run === 'function'")) break; await new Promise((r) => setTimeout(r, 100)); }

  if (mode === "probe") {
    const body = fs.readFileSync(probeFile, "utf8");
    console.log(JSON.stringify(await evalJs(`(async()=>{${body}})()`), null, 1));
    code = 0;
    return;
  }

  const fixtures = fs.readdirSync(fixDir).filter((f) => f.endsWith(".docx")).sort();
  const result = JSON.parse(await evalJs(`window.__run(${JSON.stringify(fixtures)}).then(JSON.stringify)`));
  let fails = 0;
  const report = (name, ok, note = "") => { if (!ok) fails++; console.log(`${ok ? "PASS" : "FAIL"} ${name}${note ? "  " + note : ""}`); };
  for (const c of result.checks) report(c.name, c.ok, c.note);

  report("network: no request outside 127.0.0.1", external.length === 0, external.join(", "));
  report("CSP: no violation logged", violations.length === 0, violations.slice(0, 3).join(" | "));

  // docx_patch checks: original vs first/second export (changed 0) and vs edited export (changed 1).
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "docx-engine-out-"));
  for (const e of result.exports) {
    const orig = path.join(fixDir, e.fixture);
    const w = (n, b64) => { const p = path.join(tmp, e.fixture + "." + n); fs.writeFileSync(p, Buffer.from(b64, "base64")); return p; };
    const first = w("first", e.first), second = w("second", e.second), edited = w("edited", e.edited);
    const patch = (b, ed) => spawnSync(path.join(exDir, "docx_patch"), [orig, b, ed, path.join(tmp, "out.docx")], { encoding: "utf8" });
    const changed = (r) => { try { return JSON.parse(r.stdout).changed; } catch { return `refused: ${r.stdout.trim()}`; } };
    const a = changed(patch(first, second));
    report(`patch ${e.fixture} first vs second: changed 0`, a === 0, a === 0 ? "" : String(a));
    if (!e.editedOk) {
      console.log(`SKIP patch ${e.fixture} first vs edited: the document has no editable text`);
    } else {
      const b = changed(patch(first, edited));
      // Known: docx::patch cannot yet map an edit in a paragraph beside an OMML equation (the editor's
      // export is right: same paraId, only the word changed). Shown, not hidden; reported to the caller.
      if (KNOWN_REFUSED.has(e.fixture) && typeof b === "string") console.log(`KNOWN patch ${e.fixture} first vs edited: ${b}`);
      else report(`patch ${e.fixture} first vs edited: changed 1`, b === 1, b === 1 ? "" : String(b));
    }
  }
  if (result.marginExport) {
    const me = result.marginExport;
    const orig = path.join(fixDir, me.fixture);
    const first = path.join(tmp, "margin.first.docx");
    const edited = path.join(tmp, "margin.edited.docx");
    fs.writeFileSync(first, Buffer.from(me.first, "base64"));
    fs.writeFileSync(edited, Buffer.from(me.edited, "base64"));
    const r = spawnSync(path.join(exDir, "docx_patch"), [orig, first, edited, path.join(tmp, "margin.out.docx")], { encoding: "utf8" });
    let j = null;
    try { j = JSON.parse(r.stdout); } catch {}
    report("patch margins-only edit succeeds (margins_changed: true, changed: 0)", !!(j && j.margins_changed === true && j.changed === 0), r.stdout.trim());
  }
  fs.rmSync(tmp, { recursive: true, force: true });
  console.log(fails ? `${fails} FAILED` : "ALL PASS");
  code = fails ? 1 : 0;
}

try { await main(); } catch (e) { console.error("driver error:", e.message); code = 1; }
process.exit(code);
