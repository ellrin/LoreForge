// Drives the built page in headless Chrome with real clicks: `node site/check.mjs apps|functions|phone [picture folder]`; the three can run at once.
import { spawn } from "node:child_process"; import fs from "node:fs"; import os from "node:os"; import path from "node:path"; import http from "node:http";
const mode = process.argv[2] || "apps", out = process.argv[3], phone = mode === "phone", [W, H] = phone ? [390, 844] : [1440, 900], dist = path.join(import.meta.dirname, "dist");
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png" };
const srv = http.createServer((q, r) => { const f = path.join(dist, q.url === "/" ? "index.html" : path.normalize(q.url.split("?")[0])); fs.readFile(f, (e, b) => { r.writeHead(e ? 404 : 200, { "content-type": types[path.extname(f)] || "text/plain" }); r.end(b); }); });
await new Promise((r) => srv.listen(0, "127.0.0.1", r)); const base = `http://127.0.0.1:${srv.address().port}/`;
const prof = fs.mkdtempSync(path.join(os.tmpdir(), "lore-site-")), port = { apps: 9391, functions: 9392, phone: 9393 }[mode], wait = (ms) => new Promise((r) => setTimeout(r, ms)), bad = [];
const ch = spawn(process.env.CHROME || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", ["--headless=new", `--remote-debugging-port=${port}`, `--user-data-dir=${prof}`, "about:blank"], { stdio: "ignore" });
let t; for (let i = 0; i < 60 && !t; i++) { await wait(200); try { t = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((x) => x.type === "page"); } catch {} }
const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise((r) => (ws.onopen = r)); let n = 0; const w = {};
ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) w[d.id](d.result ?? d); else if (d.method === "Runtime.exceptionThrown") bad.push(d.params.exceptionDetails.exception?.description); else if (d.method === "Network.responseReceived" && d.params.response.status >= 400) bad.push("missing " + d.params.response.url); };
const c = (method, params = {}) => new Promise((r) => { w[++n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
const ev = async (e) => { const r = await c("Runtime.evaluate", { expression: e, returnByValue: true }); if (r.exceptionDetails) throw Error(r.exceptionDetails.exception.description); return r.result.value; };
const shot = async (f) => out && fs.writeFileSync(path.join(out, `${mode}-${f}.png`), Buffer.from((await c("Page.captureScreenshot", { format: "png" })).data, "base64"));
const mouse = (type, x, y, buttons) => c("Input.dispatchMouseEvent", { type, x, y, button: buttons || type === "mouseReleased" ? "left" : "none", buttons, clickCount: 1 });
const click = async (x, y) => { await mouse("mouseMoved", x, y, 0); await mouse("mousePressed", x, y, 1); await mouse("mouseReleased", x, y, 0); await wait(1500); };
const press = async (q) => click(...(await ev(`(()=>{const e=document.querySelector(${JSON.stringify(q)});e.scrollIntoView({block:"nearest",inline:"center"});const r=e.getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()`)));
const st = () => ev("__t.s"), ok = (name, v) => { console.log(v ? "ok  " : "FAIL", name); if (!v) bad.push(name); };
await c("Runtime.enable"); await c("Network.enable"); await c("Page.enable"); await c("Emulation.setDeviceMetricsOverride", { width: W, height: H, deviceScaleFactor: phone ? 2 : 1, mobile: phone }); await c("Page.navigate", { url: base }); await wait(1800);
const over = `(()=>{const b=[...document.querySelectorAll(".lb")].filter(l=>+l.style.opacity>.5&&l.querySelector("svg").getBoundingClientRect().width).map(l=>[l.textContent,l.querySelector("svg").getBoundingClientRect(),l.getAttribute("aria-label")]),o=[];for(let i=0;i<b.length;i++)for(let j=0;j<i;j++){const p=b[i][1],q=b[j][1];if(p.left<q.right&&q.left<p.right&&p.top<q.bottom&&q.top<p.bottom)o.push(b[i][2]+"/"+b[j][2])}for(const x of b)if(x[1].left<0||x[1].right>innerWidth)o.push(x[2]+" cut");return o.join()})()`;
await shot("overview"); const o = await ev(over); ok("names apart " + o, !o);
const ids = await ev("Object.keys(__t.N)");
const lost = await ev(`[...Object.values(KINDS).map(k=>k.name),...Object.values(APPS).map(a=>a.line),...LINKS.map(l=>l[3]),...FLOWS.flatMap(f=>[f.name,f.line,...f.steps.map(s=>s[1])]),...[...document.querySelectorAll("[data-en]")].map(e=>e.dataset.en)].filter(s=>s!=="L-Echo"&&!ZH[s]).join(" | ")`); ok("all in Chinese " + lost, !lost);
await press("#lang"); ok("Chinese", (await ev(`document.documentElement.lang+document.querySelector("#flows h1").textContent`)).includes("zh-Hant從")); await shot("zh"); await press("[data-id=all]"); await shot("zh-all"); await press("#panel .x"); await press("#lang"); ok("English again", (await ev(`document.querySelector("#flows h1").textContent`)).startsWith("From"));
if (mode !== "functions") {
for (const k of phone ? ["paper"] : ids) { const s = await ev(`(()=>{const s=__t.N.${k}.s;return [s.x,s.y]})()`); await click(...s); ok("app " + k, (await st()).sel?.id === k); if (k === "paper") await shot("app"); await press("#panel .x"); await wait(300); }
const p = await ev(`(()=>{for(const e of __t.E)if(__t.E.filter(o=>o.key===e.key).length>1)for(let i=8;i<20;i++){const q=e.scr[i];if(document.elementFromPoint(q.x,q.y)?.id==="gl"&&!Object.values(__t.N).some(n=>Math.hypot(n.s.x-q.x,n.s.y-q.y)<n.s.r+45))return [q.x,q.y]}})()`);
if (p) { await click(...p); ok("link", (await st()).sel?.t === "edge"); await shot("link"); await press(".ot"); ok("the other link", (await st()).sel?.t === "edge"); await press("#panel .x"); } else ok("a link can be clicked", false);
}
if (mode !== "apps") {
for (const f of await ev("FLOWS.map(f=>f.id)")) { await press(`[data-id=${f}]`); const x = await ev(over); ok(`function ${f} ${x}`, (await st()).flow === f && !x); if (f === "all" || f === "lecture") await shot(f); if (await ev(`!!document.querySelector(".nx")`)) { await press(".nx"); ok("next step", (await st()).step === 1); } }
await press("#panel .x"); }
await wait(500); const a = await ev("__t.N.lab.s.x"); await mouse("mousePressed", W / 2, H * .82, 1); for (let i = 1; i <= 8; i++) { await mouse("mouseMoved", W / 2 + i * 14, H * .82, 1); await wait(16); } await mouse("mouseReleased", W / 2 + 112, H * .82, 0); await wait(300); ok("drag turns it", Math.abs((await ev("__t.N.lab.s.x")) - a) > 8);
console.log(bad.length ? "problems: " + bad.join(" | ") : "all fine"); ch.kill(); srv.close(); await wait(300); fs.rmSync(prof, { recursive: true, force: true }); process.exit(bad.length ? 1 : 0);
