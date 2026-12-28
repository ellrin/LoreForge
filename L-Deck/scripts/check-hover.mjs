// Two screens side by side in headless Chrome, joined the way DeckController.swift joins them: `node L-Deck/scripts/check-hover.mjs [desktop folder]`.
import { spawn } from "node:child_process"; import fs from "node:fs"; import os from "node:os"; import path from "node:path"; import http from "node:http";
const root = path.resolve(process.argv[2] || path.join(import.meta.dirname, "../desktop")), wait = (ms) => new Promise((r) => setTimeout(r, ms));
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json" };
const host = `<body style="margin:0;background:#123"><iframe id=a src="/index.html"></iframe><iframe id=b src="/index.html"></iframe><style>iframe{width:1400px;height:900px;border:0}</style><script>
  // Same rule as "syncState" in DeckController.swift: an empty value removes its key, the rest goes to every other screen.
  const shared = {}, frames = () => [a.contentWindow, b.contentWindow];
  window.sync = (from, patch) => { for (const k in patch) patch[k] === null ? delete shared[k] : shared[k] = patch[k]; frames().filter(f => f !== from).forEach(f => f.__deck?.receive({ c: "syncState", p: structuredClone(shared) })); };
  const scr = i => frames()[i];
  window.hover = (i, q) => { const w = scr(i), r = q && w.document.querySelector(q).getBoundingClientRect(); w.__deck.receive({ c: "nativeHover", p: q ? { x: r.x + r.width / 2, y: r.y + Math.min(20, r.height / 2), inside: true } : { x: 1300, y: 800, inside: false } }); };
  window.edge = i => scr(i).__deck.receive({ c: "nativeHover", p: { x: 1300 + Math.random() * 9, y: 800, inside: true } });
  window.open_ = () => frames().map(f => f.document.querySelector(".mz-slot.active")?.dataset.rail || "-").join();
</script>`;
const inject = `if (parent !== window) window.webkit = { messageHandlers: { deck: { postMessage: async ({ method, params }) => {
  if (method === "syncState") { parent.sync(window, params); return true; }
  window.__m ||= (await import("/core/mock.js")).createMock((c, p) => window.__deck.receive({ c, p })); return window.__m(method, params); } } } };`;
const srv = http.createServer((q, r) => { const u = q.url.split("?")[0]; if (u === "/host") { r.writeHead(200, { "content-type": "text/html" }); return r.end(host); } if (u === "/themes/" || u === "/widgets/") { r.writeHead(200, { "content-type": "text/html" }); return r.end(fs.readdirSync(path.join(root, u)).map((f) => `<a href="${f}">`).join("")); }
  if (u === "/layout.json") { r.writeHead(404); return r.end(); } // the user's own layout is never read here
  fs.readFile(path.join(root, path.normalize(u)), (e, d) => { r.writeHead(e ? 404 : 200, { "content-type": types[path.extname(u)] || "text/plain" }); r.end(d); }); });
await new Promise((r) => srv.listen(0, "127.0.0.1", r));
const prof = fs.mkdtempSync(path.join(os.tmpdir(), "lore-deck-"));
const ch = spawn(process.env.CHROME || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", ["--headless=new", "--remote-debugging-port=9397", `--user-data-dir=${prof}`, "--window-size=2900,950", "about:blank"], { stdio: "ignore" });
let t; for (let i = 0; i < 60 && !t; i++) { await wait(200); try { t = (await (await fetch("http://127.0.0.1:9397/json")).json()).find((x) => x.type === "page"); } catch {} }
const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise((r) => (ws.onopen = r)); let n = 0; const w = {}; ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id) w[d.id](d.result ?? d); };
const c = (method, params = {}) => new Promise((r) => { w[++n] = r; ws.send(JSON.stringify({ id: n, method, params })); });
const ev = async (e) => { const r = await c("Runtime.evaluate", { expression: e, returnByValue: true, awaitPromise: true }); if (r.exceptionDetails) { ch.kill(); throw Error(r.exceptionDetails.exception?.description); } return r.result.value; };
await c("Page.enable"); await c("Page.addScriptToEvaluateOnNewDocument", { source: inject }); await c("Page.navigate", { url: `http://127.0.0.1:${srv.address().port}/host` }); await wait(2500);
let bad = 0; const is = async (name, want) => { const got = await ev("open_()"), v = got === want; console.log(v ? "ok  " : "FAIL", name, v ? "" : `(${got}, expected ${want})`); if (!v) bad++; };
const slots = await ev(`[...a.contentDocument.querySelectorAll(".mz-slot")].map(s=>s.dataset.rail)`), [x, y] = slots, on = (r) => `'[data-rail=${r}].mz-slot'`, both = (r) => `${r},${r}`;
await is("closed at start", "-,-");
await ev(`hover(0,${on(x)})`); await is("opens on both", both(x));
await ev("hover(0)"); await wait(500); await is("still there after 0.5 s", both(x)); await wait(500); await is("gone on both after 1 s", "-,-");
await ev(`hover(1,${on(y)})`); await is("opens from the other screen", both(y)); await ev("hover(1)"); await wait(1000); await is("and is gone on both", "-,-");
await ev(`hover(0,${on(x)})`); await ev("hover(0)"); await wait(400); await ev("hover(0,'.mz-drawer')"); await wait(1100); await is("coming back in time keeps it", both(x));
await ev("hover(0)"); await wait(400); await ev("hover(1,'.mz-drawer')"); await wait(1100); await is("moving to the other screen's panel keeps it", both(x)); await ev("hover(1)"); await wait(1000); await is("leaving that one closes both", "-,-");
await ev(`hover(0,${on(x)})`); for (let i = 0; i < 10; i++) { await ev("edge(0)"); await wait(100); } await is("moving about just outside does not delay it", "-,-");
await ev(`hover(0,${on(x)})`); await ev(`a.contentDocument.querySelector('.mz-d-pin').click()`); await ev("hover(0)"); await wait(1100); await is("a pinned panel stays", both(x)); await ev(`hover(0,'.mz-drawer');a.contentDocument.querySelector('.mz-d-pin').click();hover(0)`); await wait(1000); await is("unpinned it goes", "-,-");
await ev(`hover(0,${on(x)});(()=>{const d=a.contentDocument,i=d.createElement('input');i.id='t';i.value='half';d.querySelector('.mz-pane.active').append(i);i.focus()})();hover(0)`); await wait(1100); await is("half-typed text keeps it", both(x)); await ev("a.contentDocument.querySelector('#t').value=''"); await wait(1000); await is("cleared, it goes", "-,-");
console.log(bad ? `${bad} problems` : "all fine"); ch.kill(); srv.close(); await wait(300); fs.rmSync(prof, { recursive: true, force: true }); process.exit(bad ? 1 : 0);
