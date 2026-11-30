// node L-Reader/web/tests/gestures.mjs <chrome debugging port> <page url> — the ordinary gestures on the real page:
// a drag selects, one click on a colour highlights, ⌘Z takes the highlight back (page and file), a double press on
// a word selects the word and opens no text box, a drag into the margin stays within its line. Needs an isolated
// server with the synthetic paper (cargo run -p lr-server --example isolated_server -- <empty dir> 7991, import
// synth_pdf's demo.pdf) and Chrome started with --headless=new --remote-debugging-port=<port>. Prints what it saw.
const [port, url] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let tabs; for (let i = 0; i < 40; i++) { try { tabs = await (await fetch(`http://127.0.0.1:${port}/json`)).json(); if (tabs.length) break; } catch {} await sleep(250); }
const ws = new WebSocket(tabs.find((t) => t.type === "page").webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0; const wait = new Map();
ws.onmessage = (m) => { const d = JSON.parse(m.data); if (d.id && wait.has(d.id)) { wait.get(d.id)(d); wait.delete(d.id); } };
const send = (method, params = {}) => new Promise((r) => { const i = ++id; wait.set(i, r); ws.send(JSON.stringify({ id: i, method, params })); });
const ev = async (expression) => { const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }); if (r.result.exceptionDetails) throw new Error(JSON.stringify(r.result.exceptionDetails).slice(0, 400)); return r.result.result.value; };
await send("Page.navigate", { url });
for (let i = 0; i < 60; i++) { if (await ev(`document.querySelectorAll("#pages .textLayer span").length`) > 5) break; await sleep(300); }
await sleep(800);
const out = {};
// a span of the first page: its box, to drive the mouse like a person
const box = await ev(`(() => { const s = [...document.querySelectorAll("#pages .textLayer span")].find((x) => x.textContent.trim().split(" ").length > 4); const r = s.getBoundingClientRect(); return { x: r.left, y: r.top + r.height / 2, w: r.width, text: s.textContent }; })()`);
const mouse = (type, x, y, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, ...extra });
// 1. drag across part of the line, press the first highlight colour, then ⌘Z
await mouse("mousePressed", box.x + 4, box.y); await mouse("mouseMoved", box.x + box.w * 0.5, box.y); await mouse("mouseReleased", box.x + box.w * 0.5, box.y);
await sleep(400);
out.selected = await ev(`getSelection().toString()`);
out.barShown = await ev(`!document.querySelector("#selBar").hidden`);
const sw = await ev(`(() => { const b = document.querySelector("#selBar .sw"); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
await mouse("mousePressed", sw.x, sw.y); await mouse("mouseReleased", sw.x, sw.y);
await sleep(700);
out.highlightsAfterOneClick = await ev(`document.querySelectorAll("#pages .hl").length`);
// a click on the highlight (nothing selected) shows its card: the paper's words and 加註記 · 移除
{
  const hb = await ev(`(() => { const r = document.querySelector("#pages .hl").getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await ev(`getSelection().removeAllRanges()`);
  await mouse("mousePressed", hb.x, hb.y); await mouse("mouseReleased", hb.x, hb.y);
  await sleep(400);
  out.clickOnHighlight = await ev(`(() => { const p = document.querySelector("#pop"); return p.hidden ? "nothing" : [...p.querySelectorAll("button")].map((b) => b.textContent).join(" · "); })()`);
  out.rowInList = await ev(`!!document.querySelector("#side .item.flash")`);
  await mouse("mousePressed", 5, 300); await mouse("mouseReleased", 5, 300);   // elsewhere: the card closes
  await sleep(200);
}
// the text on a highlight selected again: the bar offers 移除螢光, one click removes it; ⌘Z brings it back
{
  await mouse("mousePressed", box.x + 4, box.y); await mouse("mouseMoved", box.x + box.w * 0.4, box.y); await mouse("mouseReleased", box.x + box.w * 0.4, box.y);
  await sleep(400);
  out.barOnHighlight = await ev(`[...document.querySelectorAll("#selBar button:not(.sw)")].map((b) => b.getAttribute("aria-label"))`);
  const rb = await ev(`(() => { const b = document.querySelector('#selBar button[aria-label="移除螢光"]'); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (rb) { await mouse("mousePressed", rb.x, rb.y); await mouse("mouseReleased", rb.x, rb.y); }
  await sleep(600);
  out.highlightsAfterBarRemove = await ev(`document.querySelectorAll("#pages .hl").length`);
  await send("Input.dispatchKeyEvent", { type: "keyDown", key: "z", code: "KeyZ", modifiers: 4, windowsVirtualKeyCode: 90 });
  await send("Input.dispatchKeyEvent", { type: "keyUp", key: "z", code: "KeyZ", modifiers: 4, windowsVirtualKeyCode: 90 });
  await sleep(600);
  out.highlightsAfterUndoBarRemove = await ev(`document.querySelectorAll("#pages .hl").length`);
}
// 右鍵 on the highlight → 移除螢光; ⌘Z brings it back; then ⌘Z again takes the new one away
{
  const hb = await ev(`(() => { const r = document.querySelector("#pages .hl").getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await ev(`getSelection().removeAllRanges()`);
  await send("Input.dispatchMouseEvent", { type: "mousePressed", x: hb.x, y: hb.y, button: "right", buttons: 2, clickCount: 1 });
  await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: hb.x, y: hb.y, button: "right", buttons: 0, clickCount: 1 });
  await sleep(300);
  out.menuOnHighlight = await ev(`[...document.querySelectorAll("#ctxMenu [role=menuitem]")].map((b) => b.textContent)`);
  const rm = await ev(`(() => { const b = [...document.querySelectorAll("#ctxMenu [role=menuitem]")].find((b) => b.textContent.includes("移除")); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await mouse("mousePressed", rm.x, rm.y); await mouse("mouseReleased", rm.x, rm.y);
  await sleep(600);
  out.highlightsAfterRemove = await ev(`document.querySelectorAll("#pages .hl").length`);
  await send("Input.dispatchKeyEvent", { type: "keyDown", key: "z", code: "KeyZ", modifiers: 4, windowsVirtualKeyCode: 90 });
  await send("Input.dispatchKeyEvent", { type: "keyUp", key: "z", code: "KeyZ", modifiers: 4, windowsVirtualKeyCode: 90 });
  await sleep(600);
  out.highlightsAfterUndoRemove = await ev(`document.querySelectorAll("#pages .hl").length`);
}
await send("Input.dispatchKeyEvent", { type: "keyDown", key: "z", code: "KeyZ", modifiers: 4, windowsVirtualKeyCode: 90 });
await send("Input.dispatchKeyEvent", { type: "keyUp", key: "z", code: "KeyZ", modifiers: 4, windowsVirtualKeyCode: 90 });
await sleep(700);
out.highlightsAfterUndo = await ev(`document.querySelectorAll("#pages .hl").length`);
out.storedAfterUndo = await ev(`fetch(location.origin + "/api/papers/" + new URLSearchParams(location.search).get("paper") + "/annotations").then((r) => r.json()).then((v) => v.annotations.length)`);
// 2. a double press on a word selects the word and opens no text box
await mouse("mousePressed", box.x + 20, box.y, { clickCount: 1 }); await mouse("mouseReleased", box.x + 20, box.y, { clickCount: 1 });
await mouse("mousePressed", box.x + 20, box.y, { clickCount: 2 }); await mouse("mouseReleased", box.x + 20, box.y, { clickCount: 2 });
await sleep(400);
out.doublePressSelected = await ev(`getSelection().toString()`);
out.textBoxes = await ev(`document.querySelectorAll(".tn").length`);
// 3. a drag that ends in the empty margin right of the line stays within the line
await ev(`getSelection().removeAllRanges()`);
const vw = await ev(`document.querySelector("#pages .page").getBoundingClientRect().right`);
await mouse("mousePressed", box.x + 4, box.y); await mouse("mouseMoved", box.x + box.w * 0.6, box.y); await mouse("mouseMoved", vw - 12, box.y + 2); await sleep(150);
out.dragIntoMargin = (await ev(`getSelection().toString()`)).length;
await mouse("mouseReleased", vw - 12, box.y + 2);
out.lineLength = box.text.length;
console.log(JSON.stringify(out, null, 1));
ws.close(); process.exit(0);
