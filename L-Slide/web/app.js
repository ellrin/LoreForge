// L-Slide editor: state, server sync, slide sorter, canvas interactions
// (select / move / resize / rotate / snap / draw / connect / crop / text editing),
// keyboard shortcuts. Side panels and dialogs are in panels.js.
"use strict";

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const EMU = SC.EMU_PX;
const IN = 914400;
const clone = (x) => structuredClone(x);

const S = {
  info: null, name: null, deck: null, style: null, backdrops: [], status: {},
  cur: null, sel: [], zoom: 1, fit: true, snap: true, grid: false, tool: "select",
  editing: null, editingCell: null, crop: null, latex: new Map(), latexWant: new Set(),
  thumbs: new WeakMap(), picks: [], clip: null, copiedStyle: null, composing: false, textSel: null,
};

// ── Server ────────────────────────────────────────────────────────────────
async function api(path, opts = {}) {
  const init = { method: opts.method ?? (opts.body !== undefined ? "POST" : "GET"), headers: {} };
  if (opts.body !== undefined) {
    if (opts.raw) init.body = opts.body;
    else { init.body = JSON.stringify(opts.body); init.headers["content-type"] = "application/json"; }
  }
  let r;
  try { r = await fetch(path, init); } catch { throw new Error("連不到 L-Slide 伺服器，請確認它還在執行。"); }
  const ct = r.headers.get("content-type") ?? "";
  const j = ct.includes("json") ? await r.json() : null;
  if (!r.ok) throw new Error(humanError(j?.error ?? `${r.status} ${r.statusText}`));
  return j;
}

/** Server / OS / pandoc messages → a short Traditional Chinese sentence. */
function humanError(msg) {
  const m = String(msg ?? "");
  const os = (t) => t
    .replace(/No such file or directory \(os error 2\)/, "檔案或資料夾不存在")
    .replace(/Permission denied \(os error 13\)/, "沒有權限讀寫")
    .replace(/File exists \(os error 17\)/, "檔案已存在")
    .replace(/Is a directory \(os error 21\)/, "這是資料夾，不是檔案");
  if (/pandoc not found/i.test(m)) return "找不到 pandoc，無法轉換方程式。請先安裝 pandoc（brew install pandoc）。";
  if (/pandoc failed/i.test(m)) return "方程式轉換失敗：LaTeX 語法可能有誤（例如括號沒有成對）。";
  if (/no math found/i.test(m)) return "方程式轉換失敗：pandoc 沒有產生方程式。";
  let x;
  if ((x = /^(.*\.pptx): (.*)$/i.exec(m))) return `無法讀取 ${x[1]}：${os(x[2])}`;
  if (/^(方程式：)?(檔案讀寫失敗|無法讀取)/.test(m)) return os(m);
  if ((x = /^io: (.*)$/.exec(m))) return `檔案讀寫失敗：${os(x[1])}`;
  if ((x = /^pptx: (.*)$/.exec(m))) return `這個檔案不是可讀取的 PPTX（${x[1]}）`;
  if (/^json: /.test(m)) return "資料格式錯誤，無法讀取。";
  if (/^(4|5)\d\d /.test(m)) return `伺服器回應錯誤（${m}）`;
  return os(m);
}
const deckApi = (p) => `/api/decks/${encodeURIComponent(S.name)}${p}`;

/** The shared shell's toast; (msg, true) = error, as before. */
const toast = (msg, err = false) => LoreShell.toast(msg, typeof err === "object" ? err : { err });

// Every server transaction goes through one queue, in order (a later op never
// races an earlier one; undo waits for pending edits).
let queue = Promise.resolve();
function serial(fn) {
  const p = queue.then(fn, fn);
  queue = p.catch(() => {});
  return p;
}

/** Apply ops on the server (validated, undoable: one step); refresh the slides it returns.
 *  true, or why the server refused (already shown). */
async function commit(ops, label) {
  flushNudge();
  if (!ops.length) return;
  return serial(async () => {
    try {
      absorb(await api(deckApi("/ops"), { body: { ops, label } }));
      return true;
    } catch (e) {
      toast(e.message, true);
      renderAll();
      return e.message;
    }
  });
}

function absorb(r, { edited = true } = {}) {
  // local frames not yet sent (arrow-key nudges) survive the refresh
  const pending = nudgeBuf.ids.size ? [...nudgeBuf.ids].map((id) => [id, findObj(id, S.deck.slides.find((x) => x.uid === nudgeBuf.uid)?.objects ?? [])?.frame]) : [];
  const byUid = new Map(S.deck.slides.map((s) => [s.uid, s]));
  for (const s of r.slides) byUid.set(s.uid, s);
  S.deck.slides = r.order.map((u) => byUid.get(u)).filter(Boolean);
  if (r.defaults) S.deck.defaults = r.defaults;
  S.status = r.status;
  for (const [id, f] of pending) { const o = f && findObj(id, S.deck.slides.find((x) => x.uid === nudgeBuf.uid)?.objects ?? []); if (o) o.frame = f; }
  if (!S.deck.slides.some((s) => s.uid === S.cur)) S.cur = S.deck.slides[0]?.uid ?? null;
  const sl = slide();
  if (sl) S.sel = S.sel.filter((id) => sl.objects.some((o) => o.id === id));
  rebindDrag();
  if (edited) savedChip();
  else undoButtons();
  if ("file" in r) setFile(r.file);
  renderAll();
}

function savedChip() {
  if (!S.file) shell.setStatus("saved");
  undoButtons();
}
function undoButtons() {
  shell.setUndo({ undo: S.status.undo, redo: S.status.redo });
}

// an undo / redo is not a selection to hand to L-Echo (commons/ui/selection.js)
const quietly = (fn) => (window.LoreSelection?.quiet ? LoreSelection.quiet(fn) : fn());
async function undo() { return quietly(async () => { await exitEdit(); flushNudge(); return serial(async () => { try { absorb(await api(deckApi("/undo"), { body: {} })); } catch (e) { toast(e.message, true); } }); }); }
async function redo() { return quietly(async () => { await exitEdit(); flushNudge(); return serial(async () => { try { absorb(await api(deckApi("/redo"), { body: {} })); } catch (e) { toast(e.message, true); } }); }); }

// ── The .pptx the deck is bound to: autosave back into it ─────────────────
// The server writes deck.json on every edit; the file itself is written
// after a short pause (debounce), never over a file changed elsewhere.
const FILE = { timer: 0, busy: null, asked: false };
// the bound .pptx → the shell's one status chip
const FILE_CHIP = {
  saved: ["saved"],
  pending: ["saving"],
  saving: ["saving"],
  changed: ["error", { label: "已在別處修改", action: () => { $(".ext-bar")?.remove(); changedOnDisk(); } }],
  missing: ["error", { label: "找不到檔案", action: () => askConflict() }],
  error: ["error", { action: () => writeFile() }],
};
function setFile(f) {
  S.file = f ?? null;
  if (S.file?.state !== "changed") $(".ext-bar")?.remove();
  if (!S.file) { shell.setStatus(document.body.classList.contains("at-home") ? null : "saved"); return; } // an unbound deck is saved on every edit
  const st = S.file.state;
  const [kind, o] = FILE_CHIP[st] ?? ["error"];
  shell.setStatus(kind, { ...o, title: S.file.path });
  if (st === "pending") scheduleWrite();
  if (st === "changed") changedOnDisk();
  else if (st === "missing" && !FILE.asked) askConflict();
}
/** The bound file changed elsewhere: no unsaved edits → reload by itself; else a bar lets the author choose. */
function changedOnDisk() {
  if (!S.file.dirty && !FILE.busy && !S.editing && !S.editingCell) { reloadFile(true); return; }
  if ($(".ext-bar")) return;
  const done = (fn) => async () => { $(".ext-bar")?.remove(); await fn(); };
  const bar = h("div", { class: "ext-bar", role: "alert" },
    h("span", {}, `${S.file.file} 已在別處修改`),
    h("button", { class: "btn small", onclick: done(() => reloadFile()) }, h("span", { "data-icon": "refresh" }), "重新載入"),
    h("button", { class: "btn small primary", onclick: done(() => writeFile(true)) }, h("span", { "data-icon": "save" }), "保留我的版本"));
  $(".top").after(bar);
  paintIcons(bar);
}
let watching = 0;
/** Look at the bound file every few seconds (and when the window gets focus) for changes made elsewhere. */
function watchFile() {
  if (watching) return;
  const look = async () => {
    if (document.hidden || !S.file || !S.name || FILE.looking) return;
    if (!["saved", "changed"].includes(S.file.state)) return;
    FILE.looking = true;
    const name = S.name;
    try {
      const r = await api(`/api/decks/${encodeURIComponent(name)}/file`);
      if (S.name === name && r.file && ["saved", "changed", "missing"].includes(S.file?.state) && (r.file.state !== S.file.state || r.file.dirty !== S.file.dirty)) setFile(r.file);
    } catch {}
    FILE.looking = false;
  };
  watching = setInterval(look, 2500);
  addEventListener("focus", look);
}
function scheduleWrite(ms = 900) {
  clearTimeout(FILE.timer);
  FILE.timer = setTimeout(writeFile, ms);
}
async function writeFile(force = false) {
  clearTimeout(FILE.timer);
  if (!S.file || !S.name) return;
  if (FILE.busy) { await FILE.busy; if (!force && S.file?.state !== "pending") return; }
  const name = S.name;
  setFile({ ...S.file, state: "saving" });
  FILE.busy = api(`/api/decks/${encodeURIComponent(name)}/file/write`, { body: { force } })
    .then((r) => { if (S.name === name) { setFile(r.file); if (r.warning) toast(r.warning, true); } })
    .catch((e) => { if (S.name === name) { setFile({ ...S.file, state: "error" }); toast(e.message, true); } })
    .finally(() => { FILE.busy = null; });
  return FILE.busy;
}
/** Leaving the page inside the debounce: hand the write to the server anyway. */
function flushFileOnLeave() {
  if (!S.file || !S.name || !["pending", "saving"].includes(S.file.state)) return;
  navigator.sendBeacon?.(deckApi("/file/write"), new Blob(["{}"], { type: "application/json" }));
}
/** The file changed elsewhere (or vanished): the author decides. Esc / clicking away keeps everything as is. */
async function askConflict() {
  FILE.asked = true;
  const missing = S.file.state === "missing";
  const v = await LoreShell.ask($(".top .fstate"), [missing ? `找不到 ${S.file.file}` : `${S.file.file} 已在別處修改`, S.file.path], [
    { label: "取消", value: null },
    ...(missing ? [] : [{ label: "重新載入", icon: "refresh", value: "reload" }]),
    { label: missing ? "寫回原位置" : "保留我的版本，覆蓋", icon: "save", value: "force" },
    { label: "另存新檔…", icon: "save", value: "saveas", primary: true },
  ]);
  FILE.asked = false; // asked again on the next save
  if (v === "reload") await reloadFile();
  else if (v === "force") await writeFile(true);
  else if (v === "saveas") await saveAs();
}
async function reloadFile(auto = false) {
  if (FILE.reloading) return;
  FILE.reloading = true;
  try {
    await api(deckApi("/file/reload"), { body: {} });
    await openDeck(S.name);
    if (auto) toast("檔案已在別處修改，已重新載入");
  } catch (e) { toast(e.message, true); } finally { FILE.reloading = false; }
}
async function shellDialog(kind, name) {
  if (S.info?.shell !== "desktop") return undefined;
  const r = await api("/api/shell/dialog", { body: { kind, name } });
  return r.path ?? null;
}
/** 開啟…: a .pptx where it lives (native dialog), bound to its deck. Browser: import a copy. */
async function openFile() {
  S.info ??= await api("/api/info");
  if (S.info.shell !== "desktop") { $("#impFile").click(); return; }
  try {
    const path = await shellDialog("open");
    if (!path) return;
    const r = await api("/api/files/open", { body: { path } });
    openByName(r.name);
  } catch (e) { toast(e.message, true); }
}
/** 另存新檔…: bind the deck to a chosen .pptx and write it there. Browser: download. */
async function saveAs() {
  S.info ??= await api("/api/info");
  const base = S.file?.file?.replace(/\.pptx$/i, "") ?? S.name;
  if (S.info.shell !== "desktop") {
    const a = document.createElement("a");
    a.href = deckApi("/pptx");
    a.download = `${base}.pptx`;
    a.click();
    return;
  }
  try {
    const path = await shellDialog("save", `${base}.pptx`);
    if (!path) return;
    setFile({ ...(S.file ?? { path, file: path.split("/").pop() }), state: "saving" });
    const r = await api(deckApi("/file/save-as"), { body: { path } });
    setFile(r.file);
    if (r.warning) toast(r.warning, true);
  } catch (e) { toast(e.message, true); if (S.file?.state === "saving") setFile({ ...S.file, state: "error" }); }
}

// ── Model helpers ─────────────────────────────────────────────────────────
const slide = () => S.deck?.slides.find((s) => s.uid === S.cur);
const slideNo = (uid) => S.deck.slides.findIndex((s) => s.uid === uid) + 1;
function findObj(id, list = slide()?.objects ?? []) {
  for (const o of list) {
    if (o.id === id) return o;
    if (o.type === "group") { const f = findObj(id, o.children); if (f) return f; }
  }
  return null;
}
function maxId(sl = slide()) {
  let m = 1;
  const walk = (v) => v.forEach((o) => { m = Math.max(m, o.id); if (o.type === "group") walk(o.children); });
  walk(sl.objects);
  return m;
}
const selObjs = () => S.sel.map((id) => findObj(id)).filter(Boolean);
/** DOM element of a slide object on the canvas — only in the slide's own object
 *  layer (layout/backdrop objects reuse the same ids). */
const objEl = (id) => $(`#paper .objects .obj[data-id="${id}"]`);
const setObj = (id, path, value) => ({ op: "set_obj", slide: S.cur, id, path, value });

function tagLook(tag, em, keepSize) {
  const t = S.style?.tags?.[tag];
  if (!t) return null;
  const l = { font: t.font, ea_font: t.ea_font ?? t.font, size: t.size, bold: !!t.bold, color: (t.color ?? "000000").toUpperCase() };
  if (keepSize && t.size_range && keepSize >= t.size_range[0] && keepSize <= t.size_range[1]) l.size = keepSize;
  if (em === "ghost") l.color = S.style.ghost.text_color.toUpperCase();
  else if (em && S.style.emphasis?.[em]) {
    const e = S.style.emphasis[em];
    if (e.color) l.color = e.color.toUpperCase();
    l.bold = l.bold || !!e.bold;
  }
  return l;
}
const defaultTag = () => (S.style?.tags?.body ? "body" : Object.keys(S.style?.tags ?? {})[0]);
/** The style tag whose look matches (empty paragraphs remember their tag only as a look). */
function tagForLook(l) {
  if (!l || !S.style) return defaultTag();
  for (const t of Object.keys(S.style.tags)) {
    const x = tagLook(t);
    if (x && x.size === l.size && x.bold === !!l.bold && x.color === (l.color ?? "").toUpperCase() && (x.font === l.font || x.ea_font === l.ea_font)) return t;
  }
  return defaultTag();
}
function newRun(text, tag = defaultTag(), em = null) {
  return { kind: "text", text, tag, em, look: tagLook(tag, em) ?? { font: "Calibri", size: 14, color: "000000" } };
}
function newPara(runs, tag = defaultTag()) {
  return { align: "l", level: 0, bullet: { kind: "none" }, mar_l: 0, indent: 0, runs, end: tagLook(tag) ?? { font: "Calibri", size: 14, color: "000000" } };
}
function paletteHex() {
  const p = S.style?.palette ?? {};
  const out = [];
  const add = (h, name) => { h = h.toUpperCase(); if (!out.some((x) => x.hex === h)) out.push({ hex: h, name }); };
  for (const [n, h] of Object.entries(p.colors ?? {})) add(h, n);
  for (const [n, t] of Object.entries(p.tints ?? {})) add(t.hex, `${n}：${t.meaning ?? ""}`);
  for (const [n, seq] of Object.entries(p.sequences ?? {})) seq.forEach((h, i) => add(h, `${n}[${i}]`));
  if (!out.length) ["000000", "FFFFFF", "FF0000", "A6A6A6"].forEach((h) => add(h, h));
  return out;
}
/** New shapes use palette colours only: a light tint to fill, the line/ink role to outline. */
function defaultFill() {
  const p = S.style?.palette ?? {};
  const t = p.tints ?? {};
  const h = t.neutral?.hex ?? t.card?.hex ?? Object.values(t)[0]?.hex ?? p.colors?.surface ?? paletteHex().at(-1)?.hex ?? "FFFFFF";
  return { kind: "solid", color: h.toUpperCase() };
}
function luminance(hex) {
  const n = parseInt(hex, 16);
  return 0.2126 * ((n >> 16) & 255) + 0.7152 * ((n >> 8) & 255) + 0.0722 * (n & 255);
}
function inkColor() {
  const c = S.style?.palette?.colors ?? {};
  const h = c.ink ?? c.line ?? [...paletteHex()].sort((a, b) => luminance(a.hex) - luminance(b.hex))[0]?.hex ?? "000000";
  return h.toUpperCase();
}

// ── Rendering ─────────────────────────────────────────────────────────────
function ctxFor(sl, extra = {}) {
  return {
    size: S.deck.size, backdrops: S.backdrops, slideNo: slideNo(sl.uid), siblings: sl.objects,
    assetUrl: (a) => `${deckApi("/asset")}?id=${encodeURIComponent(a)}`,
    latex: (omml) => S.latex.get(omml),
    needLatex: (omml) => { if (omml && !S.latex.has(omml)) { S.latexWant.add(omml); queueLatex(); } },
    learn: LEARN.on, // 不熟 marks (the show passes learn: false)
    ...extra,
  };
}

// ── 不熟 (em `learn`): top-bar toggle 標示我不熟的／報告模式, thumbnail badge ──────────
const LEARN = { on: true, seg: null };
try { LEARN.on = localStorage.getItem("sc.learnMarks") !== "0"; } catch {}
const deckHasLearn = () => !!S.deck?.slides.some((s) => SC.hasLearn(s));
/** The toggle sits in the top bar's lead only while the open deck has marks. */
function learnToggle() {
  if (!S.deck || !deckHasLearn()) { LEARN.seg?.remove(); return; }
  if (!LEARN.seg) {
    LEARN.seg = h("div", { class: "seg", id: "learnSeg", role: "group", "aria-label": "不熟標示" },
      h("button", { type: "button", "data-v": "1" }, "標示我不熟的"),
      h("button", { type: "button", "data-v": "0" }, "報告模式"));
    LEARN.seg.addEventListener("click", (e) => {
      const b = e.target.closest("button");
      if (!b || (b.dataset.v === "1") === LEARN.on) return;
      LEARN.on = b.dataset.v === "1";
      try { localStorage.setItem("sc.learnMarks", LEARN.on ? "1" : "0"); } catch {}
      learnToggle();
      renderThumbs(true);
      renderCanvas();
    });
  }
  if (!LEARN.seg.isConnected) shell.slots.lead.prepend(LEARN.seg);
  LEARN.seg.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String((b.dataset.v === "1") === LEARN.on)));
}
/** Red corner badge on a thumbnail whose slide is mostly 不熟 (≥ half its text). */
function learnBadge(t, sl) {
  let b = t.querySelector(".learn-badge");
  const on = LEARN.on && SC.learnShare(sl) >= 0.5;
  if (!on) { b?.remove(); return; }
  if (!b) {
    b = document.createElement("span");
    b.className = "learn-badge";
    b.textContent = "不熟";
    b.title = "這頁大部分是不熟的內容";
    t.querySelector(".frame").append(b); // styles: learn.css
  }
}

let latexTimer = null;
function queueLatex() {
  clearTimeout(latexTimer);
  latexTimer = setTimeout(async () => {
    const want = [...S.latexWant].filter((m) => !S.latex.has(m));
    S.latexWant.clear();
    if (!want.length) return;
    try {
      const r = await api(deckApi("/latex"), { body: { omml: want } });
      r.results.forEach((x, i) => S.latex.set(want[i], x.latex ?? "\\text{?}"));
      renderCanvas();
      renderThumbs(true);
    } catch (e) { want.forEach((m) => S.latex.set(m, "\\text{(pandoc?)}")); }
  }, 60);
}

function renderAll() {
  learnToggle(); // 不熟
  renderThumbs();
  renderCanvas();
  renderSide();
  const sl = slide();
  const n = $("#notes");
  if (sl && document.activeElement !== n) n.value = sl.notes ?? "";
  $("#slideCount").textContent = `${S.deck.slides.length} 頁`;
  statusLine();
}

function renderThumbs(force = false) {
  const box = $("#thumbs");
  const W = SC.px(S.deck.size.w);
  const scale = 180 / W;
  const keep = new Map($$(".thumb", box).map((t) => [t.dataset.uid, t]));
  box.textContent = "";
  S.deck.slides.forEach((sl, i) => {
    let t = keep.get(sl.uid);
    const cached = S.thumbs.get(sl);
    if (!t || !cached || force) {
      t = document.createElement("div");
      t.className = "thumb";
      t.dataset.uid = sl.uid;
      t.draggable = true;
      t.innerHTML = `<span class="no"></span><div class="frame"></div>`;
      const node = SC.renderSlide(sl, ctxFor(sl));
      node.style.transform = `scale(${scale})`;
      t.querySelector(".frame").append(node);
      S.thumbs.set(sl, node);
    }
    t.querySelector(".no").textContent = i + 1;
    t.classList.toggle("hidden-slide", !!sl.hidden);
    t.classList.toggle("picked", S.picks.includes(sl.uid)); // also selected for a hand-off (⌘ / Shift click)
    learnBadge(t, sl); // 不熟
    t.setAttribute("aria-current", sl.uid === S.cur ? "true" : "false");
    box.append(t);
  });
}

/** Zoom to z around the viewport point (cx, cy) (client coordinates; default the centre). */
function zoomAt(z, cx, cy) {
  const wrap = $("#paperWrap"), vp = $("#viewport");
  if (!wrap || !S.deck) return;
  const r = vp.getBoundingClientRect();
  if (cx == null) { cx = r.left + r.width / 2; cy = r.top + r.height / 2; }
  const r0 = wrap.getBoundingClientRect();
  const lx = (cx - r0.left) / S.zoom, ly = (cy - r0.top) / S.zoom;
  S.fit = false;
  S.zoom = Math.min(4, Math.max(0.2, z));
  renderCanvas();
  const r1 = wrap.getBoundingClientRect();
  vp.scrollLeft += r1.left + lx * S.zoom - cx;
  vp.scrollTop += r1.top + ly * S.zoom - cy;
}
/** Pinch / ⌘ or Ctrl + wheel / ⌘ + − 0 (100%); one re-render per frame. */
function wireZoomGestures() {
  const vp = $("#viewport");
  let want = null, raf = 0;
  const go = (z, e) => {
    want = { z, x: e?.clientX, y: e?.clientY };
    if (!raf) raf = requestAnimationFrame(() => { raf = 0; const w = want; want = null; if (w) zoomAt(w.z, w.x, w.y); });
  };
  const cur = () => want?.z ?? S.zoom;
  document.addEventListener("wheel", (e) => {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    if (!vp.contains(e.target)) return;
    const dy = e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? 400 : 1);
    go(cur() * Math.exp(-Math.max(-60, Math.min(60, dy)) * 0.01), e);
  }, { passive: false });
  let start = 1;
  document.addEventListener("gesturestart", (e) => { e.preventDefault(); start = cur(); });
  document.addEventListener("gesturechange", (e) => { e.preventDefault(); if (vp.contains(e.target)) go(start * e.scale, e); });
  document.addEventListener("gestureend", (e) => e.preventDefault());
  document.addEventListener("keydown", (e) => {
    if (!(e.metaKey || e.ctrlKey) || e.altKey || !S.deck || document.querySelector("dialog[open]")) return;
    const up = e.key === "=" || e.key === "+" || e.code === "NumpadAdd", down = e.key === "-" || e.key === "_" || e.code === "NumpadSubtract", zero = e.key === "0" || e.code === "Numpad0";
    if (!up && !down && !zero) return;
    e.preventDefault();
    zoomAt(zero ? 1 : up ? S.zoom * 1.25 : S.zoom / 1.25);
  });
}

function fitZoom() {
  const vp = $("#viewport");
  const W = SC.px(S.deck.size.w), H = SC.px(S.deck.size.h);
  return Math.max(0.2, Math.min((vp.clientWidth - 64) / W, (vp.clientHeight - 64) / H));
}

function renderCanvas() {
  const sl = slide();
  const paper = $("#paper");
  paper.textContent = "";
  if (!sl) return;
  if (S.fit) S.zoom = fitZoom();
  const W = SC.px(S.deck.size.w), H = SC.px(S.deck.size.h);
  const wrap = $("#paperWrap");
  wrap.style.width = `${W * S.zoom}px`;
  wrap.style.height = `${H * S.zoom}px`;
  paper.style.transform = `scale(${S.zoom})`;
  paper.style.width = `${W}px`;
  paper.style.height = `${H}px`;
  const node = SC.renderSlide(sl, ctxFor(sl, { editing: S.editing, editingCell: S.editingCell }));
  paper.append(node);
  if (S.grid) paper.append(Object.assign(document.createElement("div"), { className: "gridlines", style: `background-size:${SC.px(IN / 4)}px ${SC.px(IN / 4)}px` }));
  $("#zoomChip").textContent = `${Math.round(S.zoom * 100)}%`;
  statusLine();
  if (S.editing) mountEditor();
  if (S.editingCell) mountCellEditor();
  renderGuides();
  window.SCPlot?.warm?.(sl);
  renderOverlay();
  if (typeof paintFind === "function") paintFind(); // ⌘F highlights (find.js)
}

/** Screen box (in the overlay's px) of a frame. */
const sx = (emu) => (emu / EMU) * S.zoom;

function renderOverlay(guides = [], overrideObjs = null) {
  const ov = $("#overlay");
  ov.textContent = "";
  const sl = slide();
  if (!sl) return;
  const objs = overrideObjs ?? selObjs().filter((o) => sl.objects.includes(o));
  if (!overrideObjs && objs.length && S.focus !== "canvas") setFocus("canvas");
  for (const o of objs) {
    const f = o.frame;
    const b = document.createElement("div");
    b.className = "sel-box";
    Object.assign(b.style, { left: `${sx(f.x)}px`, top: `${sx(f.y)}px`, width: `${sx(f.w)}px`, height: `${sx(f.h)}px`, transform: f.rot ? `rotate(${f.rot}deg)` : "" });
    ov.append(b);
    if (objs.length === 1 && !S.editing && !overrideObjs) {
      if (o.type === "connector") {
        const [a, c] = connPoints(f);
        const at = [o.start, o.end];
        [a, c].forEach((p, i) => {
          const h = handle(ov, `end${at[i] ? " attached" : ""}`, sx(p[0]), sx(p[1]));
          h.dataset.end = i;
          h.style.cursor = "crosshair";
        });
        // elbow / curved connectors: the middle segment moves (adj1, like PowerPoint's yellow handle)
        if (/^(bent|curved)Connector3$/.test(o.geom)) {
          const [mx, my] = connMid(o);
          const h = handle(ov, "adj", sx(mx), sx(my));
          h.dataset.adj = "adj1";
          h.style.cursor = Math.abs(f.rot % 180) === 90 ? "ns-resize" : "ew-resize";
        }
        // Floating 1-click connector geometry & arrow toggle bar (#7)
        const midPt = /^(bent|curved)Connector3$/.test(o.geom) ? connMid(o) : [(a[0] + c[0]) / 2, (a[1] + c[1]) / 2];
        const bar = document.createElement("div");
        bar.className = "conn-bar";
        bar.addEventListener("pointerdown", (e) => e.stopPropagation());
        bar.addEventListener("dblclick", (e) => e.stopPropagation());
        const line = o.line ?? { color: inkColor(), width_pt: 1.5, dash: "solid", head: "none", tail: "triangle" };
        const defTail = (line.tail && line.tail !== "none") ? line.tail : (S.style?.arrows?.default?.tail ?? "triangle");
        const defHead = (line.head && line.head !== "none") ? line.head : defTail;
        const hasH = !!(line.head && line.head !== "none");
        const hasT = !!(line.tail && line.tail !== "none");
        const addBtn = (label, pressed, onClick) => {
          const btn = document.createElement("button");
          btn.type = "button";
          btn.textContent = label;
          btn.setAttribute("aria-pressed", String(pressed));
          btn.onclick = (e) => { e.stopPropagation(); onClick(); };
          bar.append(btn);
        };
        for (const [gVal, gLbl] of [["straightConnector1", "直線"], ["bentConnector3", "肘形"], ["curvedConnector3", "曲線"]]) {
          addBtn(gLbl, o.geom === gVal, () => commit([setObj(o.id, "/geom", gVal)], "連接線種類"));
        }
        const sep = document.createElement("span");
        sep.className = "conn-sep";
        bar.append(sep);
        addBtn("無", !hasH && !hasT, () => commit([setObj(o.id, "/line", { ...line, head: "none", tail: "none" })], "箭頭"));
        addBtn("單向 →", !hasH && hasT, () => commit([setObj(o.id, "/line", { ...line, head: "none", tail: defTail })], "箭頭"));
        addBtn("雙向 ↔", hasH && hasT, () => commit([setObj(o.id, "/line", { ...line, head: defHead, tail: defTail })], "箭頭"));
        const slideW = sx(S.deck.size.w), slideH = sx(S.deck.size.h);
        const cx = Math.max(130, Math.min(slideW - 130, sx(midPt[0])));
        const cy = Math.max(40, Math.min(slideH - 12, sx(midPt[1]) - 18));
        bar.style.left = `${cx}px`;
        bar.style.top = `${cy}px`;
        ov.append(bar);
      } else if (S.crop === o.id) {
        for (const [k, x, y] of cropHandles(o)) { const h = handle(ov, "crop", x, y); h.dataset.crop = k; }
      } else {
        const pts = { nw: [0, 0], n: [0.5, 0], ne: [1, 0], e: [1, 0.5], se: [1, 1], s: [0.5, 1], sw: [0, 1], w: [0, 0.5] };
        for (const [k, [u, v]] of Object.entries(pts)) {
          const [x, y] = rotPt(f, f.x + u * f.w, f.y + v * f.h);
          const h = handle(ov, "", sx(x), sx(y));
          h.dataset.resize = k;
          h.style.cursor = cursorFor(k, f.rot);
        }
        const [rx, ry] = rotPt(f, f.x + f.w / 2, f.y - (22 / S.zoom) * EMU);
        handle(ov, "rot", sx(rx), sx(ry)).dataset.rotate = "1";
        // Quick-add flow handles: one click extends a connected next box in that direction
        if ((o.type === "shape" || o.type === "text") && !o.equation && !isEmptySlot(o)) {
          const pad = (22 / S.zoom) * EMU;
          const dirs = [
            ["e", f.x + f.w + pad, f.y + f.h / 2, "向右延伸節點"],
            ["s", f.x + f.w / 2, f.y + f.h + pad, "向下延伸節點"],
            ["w", f.x - pad, f.y + f.h / 2, "向左延伸節點"],
            ["n", f.x + f.w / 2, f.y - pad - (16 / S.zoom) * EMU, "向上延伸節點"],
          ];
          for (const [dir, ux, uy, label] of dirs) {
            const [ax, ay] = rotPt(f, ux, uy);
            const b = document.createElement("button");
            b.type = "button";
            b.className = "flow-add";
            b.dataset.dir = dir;
            b.title = label;
            b.setAttribute("aria-label", label);
            b.textContent = "+";
            b.style.left = `${sx(ax)}px`;
            b.style.top = `${sx(ay)}px`;
            b.addEventListener("pointerdown", (e) => e.stopPropagation());
            b.addEventListener("dblclick", (e) => e.stopPropagation());
            b.onclick = (e) => { e.stopPropagation(); quickBranch(o, dir); };
            ov.append(b);
          }
        }
        // a figure a tool made (圖表, 流程圖): L-Shelf glass pill inside the top-right corner
        for (const a of window.SC_FIGURE_TOOLS ?? []) {
          const t = a.match(o);
          if (!t) continue;
          const [bx, by] = rotPt(f, f.x + f.w, f.y);
          const b = document.createElement("button");
          b.type = "button";
          b.className = "fig-edit";
          b.setAttribute("aria-label", t.label);
          b.title = t.label;
          b.append(icon(t.icon), document.createTextNode(t.label));
          const slideW = sx(S.deck.size.w), slideH = sx(S.deck.size.h);
          const pillRight = Math.min(slideW - 8, Math.max(116, sx(bx) - 8));
          const top = Math.max(8, Math.min(slideH - 38, sx(by) + 8));
          Object.assign(b.style, { right: `${Math.max(8, slideW - pillRight)}px`, top: `${top}px` });
          b.addEventListener("pointerdown", (e) => e.stopPropagation());
          b.addEventListener("dblclick", (e) => e.stopPropagation());
          b.onclick = (e) => { e.stopPropagation(); a.open(o); };
          ov.append(b);
          break;
        }
      }
    }
  }
  if (objs.length > 1) {
    const b = bbox(objs.map((o) => o.frame));
    const d = document.createElement("div");
    d.className = "sel-box";
    d.style.cssText = `left:${sx(b.x) - 3}px;top:${sx(b.y) - 3}px;width:${sx(b.w) + 6}px;height:${sx(b.h) + 6}px;border-style:dashed`;
    ov.append(d);
  }
  for (const g of guides) if (g.bars) gapMarks(ov, g);
  guides = guides.filter(g => !g.bars);
  for (const g of guides) {
    if (g.spacing) {
      const d = document.createElement("div");
      d.className = `spacing-guide ${g.axis}`;
      if (g.axis === "h") {
        const left = sx(Math.min(g.x1, g.x2));
        const width = Math.max(1, sx(Math.abs(g.x2 - g.x1)));
        Object.assign(d.style, { left: `${left}px`, top: `${sx(g.y1)}px`, width: `${width}px` });
      } else {
        const top = sx(Math.min(g.y1, g.y2));
        const height = Math.max(1, sx(Math.abs(g.y2 - g.y1)));
        Object.assign(d.style, { left: `${sx(g.x1)}px`, top: `${top}px`, height: `${height}px` });
      }
      const badge = document.createElement("span");
      badge.className = "spacing-badge";
      badge.textContent = `${g.cm} cm`;
      d.append(badge);
      ov.append(d);
      continue;
    }
    const d = document.createElement("div");
    d.className = `guide ${g.v != null ? "v" : "h"}`;
    if (g.v != null) d.style.left = `${sx(g.v)}px`; else d.style.top = `${sx(g.h)}px`;
    ov.append(d);
  }
}
function handle(ov, cls, x, y) {
  const h = document.createElement("div");
  h.className = `handle ${cls}`;
  h.style.left = `${x}px`;
  h.style.top = `${y}px`;
  ov.append(h);
  return h;
}
function cursorFor(k, rot = 0) {
  const dirs = ["n", "ne", "e", "se", "s", "sw", "w", "nw"];
  const i = (dirs.indexOf(k) + Math.round(((rot % 360) + 360) % 360 / 45)) % 8;
  return ["ns-resize", "nesw-resize", "ew-resize", "nwse-resize", "ns-resize", "nesw-resize", "ew-resize", "nwse-resize"][i];
}
function rotPt(f, x, y) {
  if (!f.rot) return [x, y];
  const cx = f.x + f.w / 2, cy = f.y + f.h / 2, t = (f.rot * Math.PI) / 180;
  const dx = x - cx, dy = y - cy;
  return [cx + dx * Math.cos(t) - dy * Math.sin(t), cy + dx * Math.sin(t) + dy * Math.cos(t)];
}
function bbox(fs) {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const f of fs) { x0 = Math.min(x0, f.x); y0 = Math.min(y0, f.y); x1 = Math.max(x1, f.x + f.w); y1 = Math.max(y1, f.y + f.h); }
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}
function connPoints(f) {
  const x0 = f.flip_h ? f.x + f.w : f.x, x1 = f.flip_h ? f.x : f.x + f.w;
  const y0 = f.flip_v ? f.y + f.h : f.y, y1 = f.flip_v ? f.y : f.y + f.h;
  return [rotPt(f, x0, y0), rotPt(f, x1, y1)];
}
/** A point in the frame's own (unrotated, unflipped) 0..1 space → slide space, and back. */
function framePt(f, u, v) {
  const x = f.x + (f.flip_h ? 1 - u : u) * f.w, y = f.y + (f.flip_v ? 1 - v : v) * f.h;
  return rotPt(f, x, y);
}
function frameUV(f, p) {
  const c = [f.x + f.w / 2, f.y + f.h / 2], t = (-(f.rot ?? 0) * Math.PI) / 180;
  const dx = p[0] - c[0], dy = p[1] - c[1];
  const x = c[0] + dx * Math.cos(t) - dy * Math.sin(t), y = c[1] + dx * Math.sin(t) + dy * Math.cos(t);
  let u = f.w ? (x - f.x) / f.w : 0.5, v = f.h ? (y - f.y) / f.h : 0.5;
  if (f.flip_h) u = 1 - u;
  if (f.flip_v) v = 1 - v;
  return [u, v];
}
function connMid(o) {
  return framePt(o.frame, (o.adj?.adj1 ?? 50000) / 100000, 0.5);
}
function connFrame(a, b) {
  return { x: Math.round(Math.min(a[0], b[0])), y: Math.round(Math.min(a[1], b[1])), w: Math.round(Math.abs(b[0] - a[0])), h: Math.round(Math.abs(b[1] - a[1])), flip_h: b[0] < a[0], flip_v: b[1] < a[1] };
}
// sites:path-begin
/** Vertices of a custom path (0..1 box): one connection site each, same order as lore-canvas geom::path_vertices. */
function pathVertices(path) {
  const toks = path.replace(/,/g, " ").match(/[A-Za-z]|-?[\d.]+(?:e-?\d+)?/g) ?? [];
  const out = [];
  let i = 0, start = null;
  const same = (a, b) => a && b && Math.abs(a[0] - b[0]) < 1e-9 && Math.abs(a[1] - b[1]) < 1e-9;
  while (i < toks.length) {
    const c = toks[i++];
    const pairs = { M: 1, L: 1, Q: 2, C: 3 }[c];
    if (c === "Z" || c === "z") { if (out.length > 1 && same(start, out.at(-1))) out.pop(); continue; }
    if (!pairs) continue;
    let last = [0, 0];
    for (let k = 0; k < pairs; k++) { last = [+toks[i] || 0, +toks[i + 1] || 0]; i += 2; }
    if (c === "M") start = last;
    if (!same(out.at(-1), last)) out.push(last);
  }
  return out;
}
// sites:path-end
// sites:begin
// (web/tests/sites.test.js loads this block and checks it against the Rust numbers)
/** The rectangle's sixteen sites in the unit box, in the frozen order of lore_flow::figure::SITES:
 *  0 top middle, 1 left middle, 2 bottom middle, 3 right middle (PowerPoint's order),
 *  then clockwise from the top-left corner: 4 top-left, 5 top 1/4, 6 top 3/4, 7 top-right,
 *  8 right 1/4, 9 right 3/4, 10 bottom-right, 11 bottom 3/4, 12 bottom 1/4, 13 bottom-left,
 *  14 left 3/4, 15 left 1/4 (1/4 and 3/4 left to right on top and bottom, top to bottom on the sides). */
const RECT_UNIT = [
  [0.5, 0], [0, 0.5], [0.5, 1], [1, 0.5],
  [0, 0], [0.25, 0], [0.75, 0], [1, 0],
  [1, 0.25], [1, 0.75], [1, 1],
  [0.75, 1], [0.25, 1], [0, 1],
  [0, 0.75], [0, 0.25],
];
/** Outline of a preset in the unit box (same table as lore-canvas geom::outline), or null for a
 *  preset not known. w, h = the frame's size (adjust values relative to the short side need it). */
function presetOutline(prst, adj, w, h) {
  if (!(w > 0 && h > 0)) return null;
  const a = (k, d) => (adj && typeof adj[k] === "number" ? adj[k] : d);
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  const ss = Math.min(w, h), uw = ss / w, uh = ss / h, k = 1 / 100000;
  const star = (inner) => {
    const cx = 0.5, cy = 0.5 * 1.10557, rx = 0.5 * 1.05146, ry = 0.5 * 1.10557;
    const n = inner < 0 ? 5 : 10;
    return [...Array(n)].map((_, i) => {
      const ang = inner < 0 ? -90 + 72 * i : -90 + 36 * i, r = inner < 0 ? 1 : i % 2 === 0 ? 1 : inner;
      const t = (ang * Math.PI) / 180;
      return [cx + rx * r * Math.cos(t), cy + ry * r * Math.sin(t)];
    });
  };
  switch (prst) {
    case "triangle": { const x = clamp(a("adj", 50000), 0, 100000) * k; return [[0, 1], [x, 0], [1, 1]]; }
    case "rtTriangle": return [[0, 0], [0, 1], [1, 1]];
    case "diamond": return [[0.5, 0], [1, 0.5], [0.5, 1], [0, 0.5]];
    case "parallelogram": { const x2 = Math.min(1, clamp(a("adj", 25000), 0, (100000 * w) / ss) * k * uw); return [[0, 1], [x2, 0], [1, 0], [1 - x2, 1]]; }
    case "trapezoid": { const x2 = Math.min(0.5, clamp(a("adj", 25000), 0, (50000 * w) / ss) * k * uw); return [[0, 1], [x2, 0], [1 - x2, 0], [1, 1]]; }
    case "pentagon": return star(-1);
    case "star5": return star(clamp(a("adj", 19098), 0, 50000) / 50000);
    case "hexagon": { const x1 = Math.min(0.5, clamp(a("adj", 25000), 0, (50000 * w) / ss) * k * uw); return [[0, 0.5], [x1, 0], [1 - x1, 0], [1, 0.5], [1 - x1, 1], [x1, 1]]; }
    case "octagon": { const v = clamp(a("adj", 29289), 0, 50000) * k, x = v * uw, y = v * uh; return [[0, y], [x, 0], [1 - x, 0], [1, y], [1, 1 - y], [1 - x, 1], [x, 1], [0, 1 - y]]; }
    case "chevron": { const x1 = Math.min(1, clamp(a("adj", 50000), 0, (100000 * w) / ss) * k * uw); return [[0, 0], [1 - x1, 0], [1, 0.5], [1 - x1, 1], [0, 1], [x1, 0.5]]; }
    case "homePlate": { const d = Math.min(1, clamp(a("adj", 50000), 0, (100000 * w) / ss) * k * uw); return [[0, 0], [1 - d, 0], [1, 0.5], [1 - d, 1], [0, 1]]; }
    case "rightArrow": case "leftArrow": {
      const half = (clamp(a("adj1", 50000), 0, 100000) * k) / 2, d = Math.min(1, clamp(a("adj2", 50000), 0, (100000 * w) / ss) * k * uw);
      const y1 = 0.5 - half, y2 = 0.5 + half;
      const p = [[0, y1], [1 - d, y1], [1 - d, 0], [1, 0.5], [1 - d, 1], [1 - d, y2], [0, y2]];
      return prst === "leftArrow" ? p.map(([x, y]) => [1 - x, y]) : p;
    }
    case "upArrow": case "downArrow": {
      const half = (clamp(a("adj1", 50000), 0, 100000) * k) / 2, d = Math.min(1, clamp(a("adj2", 50000), 0, (100000 * h) / ss) * k * uh);
      const x1 = 0.5 - half, x2 = 0.5 + half;
      const p = [[0, d], [x1, d], [x1, 1], [x2, 1], [x2, d], [1, d], [0.5, 0]];
      return prst === "downArrow" ? p.map(([x, y]) => [x, 1 - y]) : p;
    }
    case "leftRightArrow": {
      const half = (clamp(a("adj1", 50000), 0, 100000) * k) / 2, d = Math.min(0.5, clamp(a("adj2", 50000), 0, (50000 * w) / ss) * k * uw);
      const y1 = 0.5 - half, y2 = 0.5 + half;
      return [[0, 0.5], [d, 0], [d, y1], [1 - d, y1], [1 - d, 0], [1, 0.5], [1 - d, 1], [1 - d, y2], [d, y2], [d, 1]];
    }
    case "plus": { const v = clamp(a("adj", 25000), 0, 50000) * k, x = v * uw, y = v * uh; return [[0, y], [x, y], [x, 0], [1 - x, 0], [1 - x, y], [1, y], [1, 1 - y], [1 - x, 1 - y], [1 - x, 1], [x, 1], [x, 1 - y], [0, 1 - y]]; }
    case "can": {
      const ry = Math.min(0.5, (clamp(a("adj", 25000), 0, (50000 * h) / ss) * k * uh) / 2), n = 24, p = [];
      for (let i = 0; i <= n; i++) { const t = Math.PI * (1 + i / n); p.push([0.5 + 0.5 * Math.cos(t), ry + ry * Math.sin(t)]); }
      for (let i = 0; i <= n; i++) { const t = (Math.PI * i) / n; p.push([0.5 + 0.5 * Math.cos(t), 1 - ry + ry * Math.sin(t)]); }
      return p;
    }
    case "cube": { const v = clamp(a("adj", 25000), 0, 100000) * k, x = v * uw, y = v * uh; return [[0, y], [x, 0], [1, 0], [1, 1 - y], [1 - x, 1], [0, 1]]; }
    case "cloud": return [...Array(360)].map((_, i) => { const t = (i * Math.PI) / 180; return [0.5 + 0.5 * Math.cos(t), 0.5 + 0.5 * Math.sin(t)]; });
    default: return null;
  }
}
/** Where the ray from `c` through `target` leaves the polygon (the farthest crossing); a ray that
 *  leaves nowhere ends at `c` when that is on the outline, else at the outline point nearest `target`. */
function leavePolygon(poly, c, target) {
  const d = [target[0] - c[0], target[1] - c[1]];
  const cross = (p, q) => p[0] * q[1] - p[1] * q[0];
  let best = null;
  for (let i = 0; i < poly.length; i++) {
    const p = poly[i], q = poly[(i + 1) % poly.length], e = [q[0] - p[0], q[1] - p[1]];
    const den = cross(d, e);
    if (Math.abs(den) < 1e-14) continue;
    const pc = [p[0] - c[0], p[1] - c[1]], t = cross(pc, e) / den, s = cross(pc, d) / den;
    if (s >= -1e-9 && s <= 1 + 1e-9 && t > 1e-9 && (best === null || t > best)) best = t;
  }
  if (best !== null) return [c[0] + best * d[0], c[1] + best * d[1]];
  let nearest = [Infinity, c];
  for (let i = 0; i < poly.length; i++) {
    const p = poly[i], q = poly[(i + 1) % poly.length], ex = q[0] - p[0], ey = q[1] - p[1], l2 = ex * ex + ey * ey;
    for (const r of [c, target]) {
      const t = l2 === 0 ? 0 : clampUnit(((r[0] - p[0]) * ex + (r[1] - p[1]) * ey) / l2);
      const n = [p[0] + t * ex, p[1] + t * ey], dist = Math.hypot(n[0] - r[0], n[1] - r[1]);
      if (r === c && dist < 1e-9) return c;
      if (r === target && dist < nearest[0]) nearest = [dist, n];
    }
  }
  return nearest[1];
}
function clampUnit(t) { return Math.min(1, Math.max(0, t)); }
/** The sixteen sites of a preset in the unit box (same numbering as lore-canvas geom::preset_sites_unit):
 *  an ellipse 0-7 counter-clockwise from the top in 45 degree steps, 8-15 half way between in the same
 *  order; any other known preset where the ray from the centre to the rectangle's site of that number
 *  leaves the outline (flips mirror the outline). null for a preset not known. */
function presetSitesUnit(prst, adj, w, h, flipH, flipV) {
  if (prst === "ellipse") {
    const at = (deg) => { const t = (deg * Math.PI) / 180; return [0.5 + 0.5 * Math.cos(t), 0.5 + 0.5 * Math.sin(t)]; };
    return [...[...Array(8)].map((_, i) => at(-90 - 45 * i)), ...[...Array(8)].map((_, i) => at(-90 - 22.5 - 45 * i))];
  }
  let poly = presetOutline(prst, adj, w, h);
  if (!poly) return null;
  poly = poly.map(([x, y]) => [flipH ? 1 - x : x, flipV ? 1 - y : y]);
  const c = prst === "rtTriangle" ? [poly.reduce((s, p) => s + p[0], 0) / poly.length, poly.reduce((s, p) => s + p[1], 0) / poly.length] : [0.5, 0.5];
  return RECT_UNIT.map((t) => leavePolygon(poly, c, t));
}
/** Connection sites of an object (same order and count as lore-canvas geom::sites).
 *  Rectangles (rect, roundRect, text boxes) and objects without a shape of their own (pictures,
 *  groups, tables): sixteen in RECT_UNIT's order. Ellipses and every other known preset (triangle,
 *  diamond, trapezoid, parallelogram, pentagon, hexagon, octagon, chevron, homePlate, the arrows,
 *  can, cube, star5, plus, cloud): sixteen, see presetSitesUnit. Custom paths: one per vertex.
 *  A preset not known: 4 (0-3). */
function sites(o) {
  let f = o.frame;
  // a group that names one child `port` (a flow block: the drawn picture without its words)
  // connects at that child's rectangle
  const port = o.type === "group" && o.ch && o.ch.w > 0 && o.ch.h > 0 ? (o.children || []).find((c) => c.name === "port" || (c.name || "").endsWith("/port")) : null;
  if (port) {
    const sx = f.w / o.ch.w, sy = f.h / o.ch.h, p = port.frame;
    f = { ...f, x: f.x + (p.x - o.ch.x) * sx, y: f.y + (p.y - o.ch.y) * sy, w: p.w * sx, h: p.h * sy };
  }
  let pts;
  const verts = o.type !== "connector" && o.geom?.prst === "custom" && o.geom.path ? pathVertices(o.geom.path) : [];
  const prst = o.type === "connector" ? null : o.geom?.prst;
  const rectLike = !o.geom || prst === "rect" || prst === "roundRect" || prst == null;
  const unit = verts.length || rectLike ? null : presetSitesUnit(prst, o.geom.adj, f.w, f.h, !!f.flip_h, !!f.flip_v);
  if (verts.length) {
    pts = verts.map(([u, v]) => [f.x + (f.flip_h ? 1 - u : u) * f.w, f.y + (f.flip_v ? 1 - v : v) * f.h]);
  } else if (unit) {
    pts = unit.map(([u, v]) => [f.x + u * f.w, f.y + v * f.h]);
  } else {
    pts = (rectLike ? RECT_UNIT : RECT_UNIT.slice(0, 4)).map(([u, v]) => [f.x + u * f.w, f.y + v * f.h]);
  }
  return pts.map(([x, y]) => rotPt(f, x, y));
}
// sites:end
/** The connection site of `o` closest to `toward`. */
function closestSite(o, toward) {
  let best = null;
  sites(o).forEach((q, i) => {
    const d = Math.hypot(q[0] - toward[0], q[1] - toward[1]);
    if (!best || d < best.d) best = { d, id: o.id, site: i, p: q };
  });
  return best;
}
/** The site a pointer at `p` means: within 12 px of one, else (`loose`) the nearest site of the
 *  shape the pointer is over, marked `loose` so the other end can re-aim it (centre-facing). */
function nearestSite(p, exclude, loose = false) {
  const tol = (12 / S.zoom) * EMU;
  let best = null;
  const cands = slide().objects.filter((o) => o.id !== exclude && o.type !== "connector" && !o.hidden);
  for (const o of cands) {
    sites(o).forEach((q, i) => {
      const d = Math.hypot(q[0] - p[0], q[1] - p[1]);
      if (d < tol && (!best || d < best.d)) best = { d, id: o.id, site: i, p: q };
    });
  }
  if (best || !loose) return best;
  for (const o of [...cands].reverse()) {
    const [u, v] = frameUV(o.frame, p);
    if (u >= 0 && u <= 1 && v >= 0 && v <= 1) return { ...closestSite(o, p), loose: true };
  }
  return null;
}
/** Both ends of a connector being drawn: loose ends face each other. `a0` = where the start is when unglued. */
function connEnds(start, a0, end, p) {
  let a = start, b = end;
  const centre = (h) => { const f = findObj(h.id).frame; return [f.x + f.w / 2, f.y + f.h / 2]; };
  if (b?.loose) b = closestSite(findObj(b.id), a ? centre(a) : a0);
  if (a?.loose) a = closestSite(findObj(a.id), b ? b.p : p);
  return { a, b, p0: a ? a.p : a0, p: b ? b.p : p };
}
/** Connection sites of the shape under the pointer (the hot one filled). */
function showSites(hot, exclude, only = hot?.id) {
  const ov = $("#overlay");
  $$(".site", ov).forEach((s) => s.remove());
  if (only == null) return;
  for (const o of slide().objects) {
    if (o.id === exclude || o.type === "connector" || o.id !== only) continue;
    sites(o).forEach((q, i) => {
      const d = document.createElement("div");
      d.className = "site" + (hot && hot.id === o.id && hot.site === i && !hot.loose ? " hot" : "");
      d.style.left = `${sx(q[0])}px`;
      d.style.top = `${sx(q[1])}px`;
      ov.append(d);
    });
  }
}
function cropHandles(o) {
  const f = o.frame;
  return [["l", f.x, f.y + f.h / 2], ["r", f.x + f.w, f.y + f.h / 2], ["t", f.x + f.w / 2, f.y], ["b", f.x + f.w / 2, f.y + f.h]].map(([k, x, y]) => [k, sx(x), sx(y)]);
}

// ── Pointer interaction ───────────────────────────────────────────────────
function toEmu(ev) {
  const r = $("#paperWrap").getBoundingClientRect();
  return [((ev.clientX - r.left) / S.zoom) * EMU, ((ev.clientY - r.top) / S.zoom) * EMU];
}
function topObjEl(target) {
  let e = target.closest?.(".objects .obj");
  if (!e) return null;
  while (e.parentElement && !e.parentElement.classList.contains("objects")) {
    const up = e.parentElement.closest(".obj");
    if (!up) break;
    e = up;
  }
  return e;
}

/** Snap candidates from objects not being moved. */
function snapLines(skip) {
  const xs = [0, S.deck.size.w / 2, S.deck.size.w], ys = [0, S.deck.size.h / 2, S.deck.size.h];
  for (const o of slide().objects) {
    if (skip.has(o.id) || o.hidden) continue;
    const f = o.frame;
    xs.push(f.x, f.x + f.w / 2, f.x + f.w);
    ys.push(f.y, f.y + f.h / 2, f.y + f.h);
  }
  return { xs, ys };
}
// Match the free space between the two closest neighbours of a selection.
// Require a common row/column, not just a pair of similar coordinates.
function betweenGap(m, frames, axis, tol) {
  const [x, y, w, h] = axis === "h" ? ["x", "y", "w", "h"] : ["y", "x", "h", "w"];
  let l = null, r = null;
  for (const f of frames) {
    if (f[y] >= m[y] + m[h] || f[y] + f[h] <= m[y]) continue;
    if (f[x] + f[w] <= m[x]) {
      if (!l || f[x] + f[w] > l[x] + l[w]) l = f;
    } else if (f[x] >= m[x] + m[w]) {
      if (!r || f[x] < r[x]) r = f;
    } else return null;
  }
  if (!l || !r || l.rot || r.rot) return null;
  const low = Math.max(l[y], r[y], m[y]);
  const high = Math.min(l[y] + l[h], r[y] + r[h], m[y] + m[h]);
  const start = l[x] + l[w];
  const gap = (r[x] - start - m[w]) / 2;
  const d = Math.round(start + gap - m[x]);
  if (low >= high || gap <= 0 || Math.abs(d) > tol) return null;
  return { spacing: true, axis, d, gap, bars: [start, r[x] - gap], center: (low + high) / 2 };
}

function gapMarks(ov, g) {
  for (const a of g.bars) {
    const el = document.createElement("div");
    el.className = "gap-mark " + g.axis;
    const style = g.axis === "h"
      ? { left: sx(a), top: sx(g.center), width: sx(g.gap) }
      : { left: sx(g.center), top: sx(a), height: sx(g.gap) };
    for (const [k, v] of Object.entries(style)) el.style[k] = v + "px";
    ov.append(el);
  }
}

function snap1(vals, cands, tol) {
  let best = null;
  for (const v of vals) for (const c of cands) {
    const d = c - v;
    if (Math.abs(d) <= tol && (!best || Math.abs(d) < Math.abs(best.d))) best = { d, line: c };
  }
  return best;
}
const gridStep = IN / 8;

let drag = null;

function onPointerDown(ev) {
  if (drag || ev.button !== 0 || !slide()) return;
  const vp = $("#viewport");
  const onPaper = $("#paperWrap").contains(ev.target);
  if (!onPaper && ev.target !== vp) return;
  // a notes / panel field keeps focus otherwise (the canvas prevents default): commit it now
  const ae = document.activeElement;
  if (ae && ae !== document.body && !$("#paper").contains(ae)) ae.blur();
  if (S.editing || S.editingCell) {
    if (ev.target.closest(".obj.editing") || ev.target.closest("td[data-editing]")) return;
    exitEdit();
    return;
  }
  const p = toEmu(ev);
  if (!onPaper) {
    // grey area around the slide: marquee (select tool) or nothing
    if (S.tool !== "select" || poly) return;
    ev.preventDefault();
    S.crop = null;
    startMarquee(ev, p);
    return;
  }
  // handles
  const h = ev.target.closest(".handle");
  if (h) {
    const o = selObjs()[0];
    ev.preventDefault();
    if (h.dataset.resize) drag = { kind: "resize", k: h.dataset.resize, o, f0: { ...o.frame }, p0: p };
    else if (h.dataset.rotate) drag = { kind: "rotate", o, f0: { ...o.frame } };
    else if (h.dataset.end) drag = { kind: "end", end: +h.dataset.end, o, f0: { ...o.frame }, pts: connPoints(o.frame) };
    else if (h.dataset.adj) drag = { kind: "adj", key: h.dataset.adj, o, a0: { ...(o.adj ?? {}) } };
    else if (h.dataset.crop) drag = { kind: "crop", k: h.dataset.crop, o, f0: { ...o.frame }, c0: { ...o.crop }, p0: p };
    capture(ev);
    return;
  }
  // drawing tools
  if (S.tool !== "select") {
    ev.preventDefault();
    if (S.tool === "polygon") { polygonClick(p, ev); return; }
    const conn = /^(line|arrow|conn-)/.test(S.tool);
    const st = conn && S.tool.startsWith("conn") ? nearestSite(p, null, true) : null;
    drag = { kind: "draw", tool: S.tool, p0: st ? st.p : p, a0: p, start: st, p };
    capture(ev);
    return;
  }
  const oel = topObjEl(ev.target);
  if (!oel) { startMarquee(ev, p); return; }
  const id = +oel.dataset.id;
  if (ev.metaKey || ev.ctrlKey) {
    // ⌘-drag: marquee even over objects; ⌘-click (no drag): toggle this object
    ev.preventDefault();
    drag = { kind: "marquee", p0: p, p, add: [...S.sel], toggle: id, live: false };
    capture(ev);
    return;
  }
  if (ev.shiftKey) {
    S.sel = S.sel.includes(id) ? S.sel.filter((x) => x !== id) : [...S.sel, id];
  } else if (!S.sel.includes(id)) {
    S.sel = [id];
    if (S.crop && S.crop !== id) S.crop = null;
  }
  renderOverlay();
  renderSide();
  ev.preventDefault();
  drag = { kind: "move", p0: p, altDup: !!ev.altKey, duped: false, starts: selObjs().filter((o) => slide().objects.includes(o)).map((o) => ({ o, f: { ...o.frame } })), moved: false };
  capture(ev);
}
function startMarquee(ev, p) {
  ev.preventDefault();
  window.getSelection?.()?.removeAllRanges();
  const previous = [...S.sel];
  if (!ev.shiftKey) S.sel = [];
  drag = { kind: "marquee", previous, p0: p, p, add: ev.shiftKey ? [...S.sel] : [], live: true };
  renderOverlay();
  renderSide();
  capture(ev);
}
function capture(ev) {
  drag.pointer = ev.pointerId;
  if (drag.kind === "adj" || drag.kind === "crop") {
    drag.hadValue = Object.hasOwn(drag.o, drag.kind);
    drag.oldValue = drag.o[drag.kind];
  }
  document.body.classList.add("dragging");
  window.getSelection?.()?.removeAllRanges();
  try { $("#viewport").setPointerCapture(ev.pointerId); } catch {}
}
/** After a server refresh during a drag: point the drag at the new objects, keep the live frames. */
function rebindDrag() {
  if (!drag) return;
  const re = (o) => {
    const n = o && findObj(o.id);
    if (!n || n === o) return o;
    n.frame = o.frame;
    if (o.crop) n.crop = o.crop;
    return n;
  };
  drag.starts?.forEach((s) => (s.o = re(s.o)));
  if (drag.o) drag.o = re(drag.o);
}

/** Attached connectors follow the objects being dragged (display only, throttled;
 *  the server re-routes them for real in the commit). */
function liveConnectors(d) {
  const sl = slide();
  if (!d.conns) {
    const ids = new Set(d.starts ? d.starts.map((s) => s.o.id) : [d.o.id]);
    d.movedIds = ids;
    d.conns = sl.objects.filter((o) => o.type === "connector" && !ids.has(o.id) && ((o.start && ids.has(o.start.id)) || (o.end && ids.has(o.end.id))));
  }
  if (!d.conns.length) return;
  const now = performance.now();
  if (d.connT && now - d.connT < 32) { clearTimeout(d.connTimer); d.connTimer = setTimeout(() => liveConnectors(d), 34); return; }
  d.connT = now;
  const ctx = ctxFor(sl);
  for (const c of d.conns) {
    let [a, b] = connPoints(c.frame);
    const site = (at) => { const t = sl.objects.find((x) => x.id === at.id); return t ? sites(t)[at.site] : null; };
    if (c.start) a = site(c.start) ?? a;
    if (c.end) b = site(c.end) ?? b;
    const e = objEl(c.id);
    if (e) e.replaceWith(SC.renderObject({ ...c, frame: { ...connFrame(a, b), rot: 0 } }, ctx));
  }
}

function onPointerMove(ev) {
  if (drag?.pointer != null && drag.pointer !== ev.pointerId) return;
  if (!drag) {
    if (S.tool === "polygon" && poly?.length && slide() && $("#paperWrap").contains(ev.target)) {
      drawPolyDraft(toEmu(ev));
      return;
    }
    if (S.tool.startsWith("conn") && slide() && $("#paperWrap").contains(ev.target)) showSites(nearestSite(toEmu(ev), null, true));
    return;
  }
  const p = toEmu(ev);
  const noSnap = ev.altKey || !S.snap;
  const tol = (6 / S.zoom) * EMU;
  if (drag.kind === "move") {
    let dx = p[0] - drag.p0[0], dy = p[1] - drag.p0[1];
    if (!drag.moved && Math.hypot(dx, dy) < (3 / S.zoom) * EMU) return;
    drag.moved = true;
    // Alt+Drag in-place duplicate: only triggers once past the deadzone
    if (drag.altDup && !drag.duped) {
      drag.duped = true;
      const copies = cloneWithRemap(drag.starts.map((s) => s.o), maxId(), 0, 0);
      const layer = $("#paper .objects");
      const ctx = ctxFor(slide());
      drag.cloneObjs = copies;
      drag.cloneEls = [];
      drag.cloneStarts = copies.map((o, i) => {
        const el = SC.renderObject(o, ctx);
        layer?.append(el);
        drag.cloneEls.push(el);
        return { o, f: { ...drag.starts[i].f }, el };
      });
    }
    const lockY = ev.shiftKey && Math.abs(dx) > Math.abs(dy);
    const lockX = ev.shiftKey && !lockY;
    if (lockY) dy = 0;
    if (lockX) dx = 0;
    const b = bbox(drag.starts.map((s) => s.f));
    const guides = [];
    const rawX = dx, rawY = dy;
    const skipSnap = drag.duped ? !S.snap : noSnap;
    if (!skipSnap) {
      const skipIds = drag.duped ? new Set() : new Set(drag.starts.map((s) => s.o.id));
      const L = snapLines(skipIds);
      const sxv = snap1([b.x + dx, b.x + dx + b.w / 2, b.x + dx + b.w], L.xs, tol);
      const syv = snap1([b.y + dy, b.y + dy + b.h / 2, b.y + dy + b.h], L.ys, tol);
      if (sxv) { dx += sxv.d; guides.push({ v: sxv.line }); }
      if (syv) { dy += syv.d; guides.push({ h: syv.line }); }
      const movingCount = drag.duped ? drag.cloneStarts.length : drag.starts.length;
      if (movingCount === 1 && typeof computeSpacingGuides === "function" && (!sxv || !syv)) {
        const others = slide().objects
          .filter((o) => !skipIds.has(o.id) && !o.hidden && o.type !== "connector")
          .map((o) => o.frame);
        const candFrame = { x: b.x + dx, y: b.y + dy, w: b.w, h: b.h };
        const sp = computeSpacingGuides(candFrame, others, tol, { snapX: !sxv, snapY: !syv });
        if (sp.dx) dx += sp.dx;
        if (sp.dy) dy += sp.dy;
        if (sp.guides.length) guides.push(...sp.guides);
      }
      if (!sxv && S.grid && !guides.some((g) => g.spacing && g.axis === "h")) dx = Math.round((b.x + dx) / gridStep) * gridStep - b.x;
      if (!syv && S.grid && !guides.some((g) => g.spacing && g.axis === "v")) dy = Math.round((b.y + dy) / gridStep) * gridStep - b.y;
    }
    // Snap to the closest target. Existing edges win ties, grid comes last.
    // An optional single-object spacing tool already handles that case.
    if (!skipSnap && (drag.starts.length > 1 || typeof computeSpacingGuides !== "function")
        && drag.starts.every(s => !s.f.rot && s.o.type !== "connector")) {
      const ids = new Set(drag.duped ? [] : drag.starts.map(s => s.o.id));
      const others = slide().objects.filter(o => !ids.has(o.id) && !o.hidden && o.type !== "connector").map(o => o.frame);
      const prefer = (gap, key, correction) => {
        if (!gap) return false;
        const i = guides.findIndex(g => g[key] != null);
        if (i !== -1 && Math.abs(correction) <= Math.abs(gap.d)) return false;
        if (i !== -1) guides.splice(i, 1);
        guides.push(gap);
        return true;
      };
      const x = !lockX && betweenGap({ ...b, x: b.x + rawX, y: b.y + dy }, others, "h", tol);
      if (prefer(x, "v", dx - rawX)) dx = rawX + x.d;
      const y = !lockY && betweenGap({ ...b, x: b.x + dx, y: b.y + rawY }, others, "v", tol);
      if (prefer(y, "h", dy - rawY)) dy = rawY + y.d;
    }
    // Shift constrains the final position, even after snapping a copy or group.
    if (lockX || lockY) {
      if (lockX) dx = 0;
      if (lockY) dy = 0;
      for (let i = guides.length - 1; i >= 0; --i) {
        const g = guides[i];
        const adjustsX = g.spacing ? g.axis === "h" : g.v != null;
        if (adjustsX ? lockX : lockY) guides.splice(i, 1);
      }
    }
    if (drag.duped) {
      for (const s of drag.cloneStarts) {
        s.o.frame = { ...s.f, x: Math.round(s.f.x + dx), y: Math.round(s.f.y + dy) };
        if (s.el) { s.el.style.left = `${SC.px(s.o.frame.x)}px`; s.el.style.top = `${SC.px(s.o.frame.y)}px`; }
      }
      renderOverlay(guides, drag.cloneObjs);
    } else {
      for (const s of drag.starts) {
        s.o.frame = { ...s.f, x: Math.round(s.f.x + dx), y: Math.round(s.f.y + dy) };
        const e = objEl(s.o.id);
        if (e) { e.style.left = `${SC.px(s.o.frame.x)}px`; e.style.top = `${SC.px(s.o.frame.y)}px`; }
      }
      liveConnectors(drag);
      renderOverlay(guides);
    }
  } else if (drag.kind === "marquee") {
    if (!drag.live) {
      if (Math.hypot(p[0] - drag.p0[0], p[1] - drag.p0[1]) < (3 / S.zoom) * EMU) return;
      drag.live = true;
    }
    drag.p = p;
    const r = rectOf(drag.p0, p);
    const ids = slide().objects.filter((o) => !o.hidden && o.frame.x >= r.x && o.frame.y >= r.y && o.frame.x + o.frame.w <= r.x + r.w && o.frame.y + o.frame.h <= r.y + r.h).map((o) => o.id);
    S.sel = [...new Set([...drag.add, ...ids])];
    renderOverlay();
    const m = document.createElement("div");
    m.className = "marquee";
    Object.assign(m.style, { left: `${sx(r.x)}px`, top: `${sx(r.y)}px`, width: `${sx(r.w)}px`, height: `${sx(r.h)}px` });
    $("#overlay").append(m);
  } else if (drag.kind === "resize") {
    resizeTo(drag, p, ev.shiftKey !== (drag.o.type === "picture" && drag.k.length === 2), noSnap ? 0 : tol);
  } else if (drag.kind === "rotate") {
    const f = drag.f0, cx = f.x + f.w / 2, cy = f.y + f.h / 2;
    let a = (Math.atan2(p[1] - cy, p[0] - cx) * 180) / Math.PI + 90;
    a = ((a % 360) + 360) % 360;
    if (ev.shiftKey || !noSnap) { const s = ev.shiftKey ? 15 : 5; const r = Math.round(a / s) * s; if (ev.shiftKey || Math.abs(r - a) < 2) a = r; }
    drag.o.frame = { ...f, rot: a % 360 };
    liveFrame(drag.o);
    liveConnectors(drag);
  } else if (drag.kind === "adj") {
    const [u] = frameUV(drag.o.frame, p);
    drag.o.adj = { ...drag.a0, [drag.key]: Math.round(u * 100000) };
    liveFrame(drag.o, true);
  } else if (drag.kind === "end") {
    let hot = nearestSite(p, drag.o.id, true);
    if (hot?.loose) hot = closestSite(findObj(hot.id), drag.pts[1 - drag.end]);
    const pts = [...drag.pts];
    pts[drag.end] = hot ? hot.p : p;
    drag.hot = hot;
    drag.o.frame = { ...connFrame(pts[0], pts[1]), rot: 0 };
    liveFrame(drag.o, true);
    showSites(hot, drag.o.id);
  } else if (drag.kind === "draw") {
    let q = p;
    const conn = /^(line|arrow|conn-)/.test(drag.tool);
    let hot = null;
    if (conn) {
      if (drag.tool.startsWith("conn")) {
        hot = nearestSite(p, null, true);
        const e = connEnds(drag.start, drag.a0, hot, p);
        drag.p0 = e.p0;
        q = e.p;
        drag.end = e.b;
        drag.startR = e.a;
      }
      if (ev.shiftKey && !hot) { const dx = q[0] - drag.p0[0], dy = q[1] - drag.p0[1]; if (Math.abs(dx) > Math.abs(dy)) q = [q[0], drag.p0[1]]; else q = [drag.p0[0], q[1]]; }
    }
    drag.p = q;
    renderOverlay();
    if (hot) showSites(hot);
    const d = document.createElement("div");
    d.className = "draft";
    const r = rectOf(drag.p0, q);
    Object.assign(d.style, { left: `${sx(r.x)}px`, top: `${sx(r.y)}px`, width: `${sx(r.w)}px`, height: `${sx(r.h)}px` });
    if (conn) { d.style.border = "0"; d.innerHTML = `<svg width="${sx(r.w) + 2}" height="${sx(r.h) + 2}" style="overflow:visible;position:absolute"><line x1="${sx(drag.p0[0] - r.x)}" y1="${sx(drag.p0[1] - r.y)}" x2="${sx(q[0] - r.x)}" y2="${sx(q[1] - r.y)}" stroke="#3b82f6" stroke-width="2"/></svg>`; }
    $("#overlay").append(d);
  } else if (drag.kind === "crop") {
    cropTo(drag, p);
  }
}

function rectOf(a, b) {
  return { x: Math.min(a[0], b[0]), y: Math.min(a[1], b[1]), w: Math.abs(b[0] - a[0]), h: Math.abs(b[1] - a[1]) };
}

function liveFrame(o, rerender) {
  if (rerender) {
    const e = objEl(o.id);
    if (e) e.replaceWith(SC.renderObject(o, ctxFor(slide())));
  } else {
    const e = objEl(o.id);
    if (e) { const f = o.frame; Object.assign(e.style, { left: `${SC.px(f.x)}px`, top: `${SC.px(f.y)}px`, width: `${SC.px(f.w)}px`, height: `${SC.px(f.h)}px`, transform: f.rot ? `rotate(${f.rot}deg)` : "" }); }
  }
  renderOverlay();
}

function resizeTo(d, p, keepAspect, tol) {
  const f = d.f0, t = ((f.rot ?? 0) * Math.PI) / 180;
  const ddx = p[0] - d.p0[0], ddy = p[1] - d.p0[1];
  // pointer delta in the object's local axes
  let lx = ddx * Math.cos(t) + ddy * Math.sin(t), ly = -ddx * Math.sin(t) + ddy * Math.cos(t);
  let l = -f.w / 2, r = f.w / 2, tp = -f.h / 2, b = f.h / 2;
  if (d.k.includes("w")) l += lx;
  if (d.k.includes("e")) r += lx;
  if (d.k.includes("n")) tp += ly;
  if (d.k.includes("s")) b += ly;
  const guides = [];
  if (tol && !f.rot) {
    // snap the moving edges
    const L = snapLines(new Set([d.o.id]));
    const cx0 = f.x + f.w / 2, cy0 = f.y + f.h / 2;
    if (d.k.includes("w")) { const s = snap1([cx0 + l], L.xs, tol); if (s) { l += s.d; guides.push({ v: s.line }); } }
    if (d.k.includes("e")) { const s = snap1([cx0 + r], L.xs, tol); if (s) { r += s.d; guides.push({ v: s.line }); } }
    if (d.k.includes("n")) { const s = snap1([cy0 + tp], L.ys, tol); if (s) { tp += s.d; guides.push({ h: s.line }); } }
    if (d.k.includes("s")) { const s = snap1([cy0 + b], L.ys, tol); if (s) { b += s.d; guides.push({ h: s.line }); } }
  }
  let w = Math.max(EMU, r - l), h = Math.max(EMU, b - tp);
  // one picture (a figure group): the aspect is kept from the side handles too, centred on the other axis
  if (d.o.lock_aspect && d.k.length === 1 && f.w && f.h) {
    const ar = f.w / f.h;
    if (d.k === "e" || d.k === "w") { h = w / ar; tp = -h / 2; b = h / 2; } else { w = h * ar; l = -w / 2; r = w / 2; }
  }
  if ((keepAspect || d.o.lock_aspect) && d.k.length === 2 && f.w && f.h) {
    const ar = f.w / f.h;
    if (w / h > ar) h = w / ar; else w = h * ar;
    if (d.k.includes("w")) l = r - w; else r = l + w;
    if (d.k.includes("n")) tp = b - h; else b = tp + h;
  }
  const mcx = (l + r) / 2, mcy = (tp + b) / 2;
  const cx = f.x + f.w / 2 + mcx * Math.cos(t) - mcy * Math.sin(t);
  const cy = f.y + f.h / 2 + mcx * Math.sin(t) + mcy * Math.cos(t);
  d.o.frame = { ...f, x: Math.round(cx - w / 2), y: Math.round(cy - h / 2), w: Math.round(w), h: Math.round(h) };
  liveFrame(d.o, d.o.type === "group" || d.o.type === "table" || d.o.type === "connector" || d.o.type === "shape" || d.o.type === "text" || d.o.type === "picture");
  liveConnectors(d);
  renderOverlay(guides);
}

function cropTo(d, p) {
  const f = d.f0, c = d.c0;
  const fullW = f.w / (1 - c.l - c.r), fullH = f.h / (1 - c.t - c.b);
  const fullX = f.x - c.l * fullW, fullY = f.y - c.t * fullH;
  const nf = { ...f }, nc = { ...c };
  if (d.k === "l") { const x = Math.min(Math.max(p[0], fullX), f.x + f.w - EMU); nc.l = (x - fullX) / fullW; nf.x = x; nf.w = f.x + f.w - x; }
  if (d.k === "r") { const x = Math.max(Math.min(p[0], fullX + fullW), f.x + EMU); nc.r = (fullX + fullW - x) / fullW; nf.w = x - f.x; }
  if (d.k === "t") { const y = Math.min(Math.max(p[1], fullY), f.y + f.h - EMU); nc.t = (y - fullY) / fullH; nf.y = y; nf.h = f.y + f.h - y; }
  if (d.k === "b") { const y = Math.max(Math.min(p[1], fullY + fullH), f.y + EMU); nc.b = (fullY + fullH - y) / fullH; nf.h = y - f.y; }
  nf.x = Math.round(nf.x); nf.y = Math.round(nf.y); nf.w = Math.round(nf.w); nf.h = Math.round(nf.h);
  d.o.frame = nf;
  d.o.crop = nc;
  liveFrame(d.o, true);
  // ghost of the full image
  const g = document.createElement("img");
  g.className = "crop-ghost";
  g.src = ctxFor(slide()).assetUrl(d.o.asset);
  Object.assign(g.style, { left: `${sx(fullX)}px`, top: `${sx(fullY)}px`, width: `${sx(fullW)}px`, height: `${sx(fullH)}px` });
  $("#overlay").prepend(g);
}

// Cancel live edits locally. Committing an interrupted gesture would also
// destroy the redo stack and can create a stray shape on a touch device.
function cancelDrag(d) {
  d.cloneEls?.forEach(el => el.remove());
  if (d.kind === "move" && !d.duped) {
    for (const s of d.starts) s.o.frame = s.f;
  }
  if (d.f0) d.o.frame = d.f0;
  if (d.kind === "adj" || d.kind === "crop") {
    if (d.hadValue) d.o[d.kind] = d.oldValue;
    else delete d.o[d.kind];
  }
  if (d.kind === "marquee") S.sel = d.previous ?? d.add;
  renderCanvas();
  renderSide();
}
async function onPointerUp(ev) {
  if (drag?.pointer != null && drag.pointer !== ev?.pointerId) return;
  document.body.classList.remove("dragging");
  if (!drag) return;
  const d = drag;
  drag = null;
  clearTimeout(d.connTimer);
  $$(".site").forEach((s) => s.remove());
  if (ev?.type === "pointercancel" || ev?.type === "lostpointercapture") return cancelDrag(d);
  if (d.kind === "move" && d.duped) {
    d.cloneEls?.forEach((el) => el.remove());
    if (!d.moved) { renderOverlay(); return; }
    const ops = d.cloneObjs.map((o) => ({ op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj: o }));
    const ok = await commit(ops, "拖曳再製");
    if (ok === true) {
      const ids = d.cloneObjs.map((o) => o.id);
      S.sel = ids;
      setFocus("canvas");
      const origBox = bbox(d.starts.map((s) => s.f));
      const newBox = bbox(d.cloneObjs.map((o) => o.frame));
      dupChain = { uid: S.cur, ids: [...ids], basePos: [origBox.x, origBox.y], lastPos: [newBox.x, newBox.y], dx: newBox.x - origBox.x, dy: newBox.y - origBox.y };
      renderOverlay();
      renderSide();
    }
    return;
  }
  if (d.kind === "move" && d.moved) {
    await commit(d.starts.map((s) => setObj(s.o.id, "/frame", s.o.frame)), "移動");
  } else if (d.kind === "resize" && d.o.lock_aspect && !d.o.frame.rot) {
    // one picture: text sizes, line widths and arrowheads scale with it (server-side, one undo step)
    await commit([{ op: "scale", slide: S.cur, id: d.o.id, x: d.o.frame.x, y: d.o.frame.y, w: d.o.frame.w }], "縮放");
  } else if (d.kind === "resize" || d.kind === "rotate") {
    await commit([setObj(d.o.id, "/frame", d.o.frame)], d.kind === "resize" ? "縮放" : "旋轉");
  } else if (d.kind === "end") {
    const key = d.end === 0 ? "start" : "end";
    await commit([setObj(d.o.id, "/frame", d.o.frame), setObj(d.o.id, `/${key}`, d.hot ? { id: d.hot.id, site: d.hot.site } : null)], "調整連接線");
  } else if (d.kind === "adj") {
    await commit([setObj(d.o.id, "/adj", d.o.adj)], "調整連接線中段");
  } else if (d.kind === "crop") {
    await commit([setObj(d.o.id, "/frame", d.o.frame), setObj(d.o.id, "/crop", d.o.crop)], "裁切");
  } else if (d.kind === "marquee") {
    if (!d.live && d.toggle != null) S.sel = S.sel.includes(d.toggle) ? S.sel.filter((x) => x !== d.toggle) : [...S.sel, d.toggle];
    renderOverlay();
    renderSide();
  } else if (d.kind === "draw") {
    await finishDraw(d);
  } else {
    renderOverlay();
  }
}

// ── Creating objects ──────────────────────────────────────────────────────
function baseObj(type, frame, name) {
  return { id: maxId() + 1, name, frame: { ...frame, rot: 0 }, type };
}
function defaultLine() { return { color: inkColor(), width_pt: 1, dash: "solid", head: "none", tail: "none" }; }

async function insertObj(o, label) {
  await commit([{ op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj: o }], label);
  S.sel = [o.id];
  setFocus("canvas");
  renderOverlay();
  renderSide();
}

async function finishDraw(d) {
  const tool = d.tool;
  const r = rectOf(d.p0, d.p);
  const tiny = r.w < (4 / S.zoom) * EMU && r.h < (4 / S.zoom) * EMU;
  setTool("select");
  if (/^(line|arrow|conn-)/.test(tool)) {
    if (tiny) { renderOverlay(); return; }
    const arrow = S.style?.arrows?.default;
    const line = { color: (arrow?.color ?? inkColor()).toUpperCase(), width_pt: arrow?.width_pt ?? 1.5, dash: "solid", head: "none", tail: tool === "line" ? "none" : arrow?.tail ?? "triangle" };
    const geom = { "conn-elbow": "bentConnector3", "conn-curved": "curvedConnector3" }[tool] ?? "straightConnector1";
    const o = { ...baseObj("connector", connFrame(d.p0, d.p), tool === "line" ? "直線" : "箭頭"), geom, line, start: (d.startR ?? d.start) ? { id: (d.startR ?? d.start).id, site: (d.startR ?? d.start).site } : null, end: d.end ? { id: d.end.id, site: d.end.site } : null };
    if (!o.start) delete o.start;
    if (!o.end) delete o.end;
    await insertObj(o, "插入線條");
    return;
  }
  let f = { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h) };
  if (tool === "text") {
    if (tiny) f = { x: f.x, y: f.y, w: 3 * IN, h: 0.4 * IN };
    const tb = { insets: [91440, 45720, 91440, 45720], anchor: "t", wrap: true, autofit: "shape", paras: [newPara([])] };
    const o = { ...baseObj("text", f, "文字方塊"), geom: { prst: "rect" }, fill: { kind: "none" }, text: tb };
    await insertObj(o, "插入文字方塊");
    enterEdit(o.id);
    return;
  }
  if (tiny) f = { x: f.x, y: f.y, w: 1.5 * IN, h: 1 * IN };
  const names = { rect: "矩形", roundRect: "圓角矩形", ellipse: "橢圓", triangle: "三角形", trapezoid: "梯形" };
  const o = { ...baseObj("shape", f, names[tool] ?? tool), geom: { prst: tool }, fill: defaultFill(), line: defaultLine(),
    text: { insets: [91440, 45720, 91440, 45720], anchor: "ctr", wrap: true, autofit: "none", paras: [{ ...newPara([]), align: "ctr" }] } };
  await insertObj(o, `插入${names[tool] ?? "圖形"}`);
}

async function quickBranch(o, dir) {
  if (!S.deck || !o) return;
  const f = o.frame;
  const gap = Math.round(0.65 * IN);
  const sz = S.deck.size;
  const pad = Math.round(0.2 * IN);
  let x = f.x, y = f.y;
  if (dir === "e") x = f.x + f.w + gap;
  else if (dir === "w") x = f.x - f.w - gap;
  else if (dir === "s") y = f.y + f.h + gap;
  else if (dir === "n") y = f.y - f.h - gap;
  x = Math.max(pad, Math.min(sz.w - f.w - pad, Math.round(x)));
  y = Math.max(pad, Math.min(sz.h - f.h - pad, Math.round(y)));

  const boxId = maxId() + 1;
  const connId = boxId + 1;
  const refRun = o.text?.paras?.flatMap((p) => p.runs).find((r) => r.kind === "text");
  const tag = refRun?.tag || defaultTag();
  const align = o.text?.paras?.[0]?.align || "ctr";
  const nextBox = {
    id: boxId,
    name: o.name || "節點",
    type: o.type === "text" ? "text" : "shape",
    frame: { x, y, w: f.w, h: f.h, rot: 0 },
    geom: o.geom ? clone(o.geom) : { prst: "roundRect" },
    fill: o.fill ? clone(o.fill) : defaultFill(),
    line: o.line ? clone(o.line) : defaultLine(),
    text: {
      insets: o.text?.insets ? [...o.text.insets] : [91440, 45720, 91440, 45720],
      anchor: o.text?.anchor || "ctr",
      wrap: true,
      autofit: "none",
      paras: [{ ...newPara([], tag), align }],
    },
  };

  const cFrom = [f.x + f.w / 2, f.y + f.h / 2];
  const cTo = [x + f.w / 2, y + f.h / 2];
  const sA = closestSite(o, cTo);
  const sB = closestSite(nextBox, cFrom);
  const arrow = S.style?.arrows?.default;
  const conn = {
    id: connId,
    name: "連接線",
    type: "connector",
    frame: connFrame(sA.p, sB.p),
    geom: "straightConnector1",
    line: {
      color: (arrow?.color ?? inkColor()).toUpperCase(),
      width_pt: arrow?.width_pt ?? 1.5,
      dash: arrow?.dash ?? "solid",
      head: "none",
      tail: arrow?.tail ?? "triangle",
    },
    start: { id: o.id, site: sA.site },
    end: { id: boxId, site: sB.site },
  };

  await commit([
    { op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj: nextBox },
    { op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj: conn },
  ], "延伸節點");
  S.sel = [boxId];
  setFocus("canvas");
  renderOverlay();
  renderSide();
  enterEdit(boxId);
}

let poly = null, polyT = 0;
function updateToolHint() {
  let bar = $("#toolHint");
  const isConn = S.tool === "line" || S.tool === "arrow" || S.tool.startsWith("conn-");
  if (S.tool !== "polygon" && !isConn) { bar?.remove(); return; }
  if (!bar) {
    bar = document.createElement("div");
    bar.id = "toolHint";
    bar.className = "tool-hint";
    $("#viewport")?.append(bar);
  }
  bar.textContent = "";
  const msg = document.createElement("span");
  if (isConn) {
    msg.textContent = "拖曳繪製線條，端點靠近圖形邊緣會自動黏著 · Esc 取消";
    bar.append(msg);
  } else {
    const n = poly?.length ?? 0;
    if (n === 0) msg.textContent = "多邊形：點擊畫布加入頂點 · Esc 取消";
    else if (n < 3) msg.textContent = `多邊形：已加 ${n} 點（至少 3 點）· 繼續點擊 · Esc 取消`;
    else msg.textContent = `多邊形：已加 ${n} 點 · 點起點、雙擊或按 Enter 完成`;
    bar.append(msg);
    if (n >= 3) {
      const done = document.createElement("button");
      done.type = "button";
      done.className = "btn small primary";
      done.textContent = "完成";
      done.onclick = () => finishPolygon();
      bar.append(done);
    }
  }
  const cancel = document.createElement("button");
  cancel.type = "button";
  cancel.className = "btn small";
  cancel.textContent = "取消";
  cancel.onclick = () => { poly = null; setTool("select"); renderOverlay(); };
  bar.append(cancel);
}

function drawPolyDraft(cursor = null) {
  renderOverlay();
  if (!poly?.length) return;
  const tol = (10 / S.zoom) * EMU;
  const nearStart = cursor && poly.length >= 3 && Math.hypot(cursor[0] - poly[0][0], cursor[1] - poly[0][1]) < tol;
  const ptsStr = poly.map(([x, y]) => `${sx(x)},${sx(y)}`).join(" ");
  const last = poly[poly.length - 1];
  const prevLine = cursor
    ? `<line x1="${sx(last[0])}" y1="${sx(last[1])}" x2="${sx(nearStart ? poly[0][0] : cursor[0])}" y2="${sx(nearStart ? poly[0][1] : cursor[1])}" stroke="#3b82f6" stroke-width="1.5" stroke-dasharray="5 4"/>`
    : "";
  const dots = poly.map(([x, y], i) => {
    const hot = i === 0 && nearStart;
    return `<circle cx="${sx(x)}" cy="${sx(y)}" r="${hot ? 6 : 4}" fill="${i === 0 ? "#22c55e" : "#fff"}" stroke="#3b82f6" stroke-width="2"/>`;
  }).join("");
  const d = document.createElement("div");
  d.className = "draft";
  d.style.border = "0";
  d.innerHTML = `<svg style="position:absolute;overflow:visible;left:0;top:0"><polyline points="${ptsStr}" fill="none" stroke="#3b82f6" stroke-width="2"/>${prevLine}${dots}</svg>`;
  $("#overlay").append(d);
}

function polygonClick(p, ev) {
  if (!poly) poly = [];
  // clicking near the first vertex when >=3 points closes the polygon immediately
  const tol = (10 / S.zoom) * EMU;
  if (poly.length >= 3 && Math.hypot(p[0] - poly[0][0], p[1] - poly[0][1]) < tol) {
    finishPolygon();
    return;
  }
  // the second click of a double-click (same spot, quickly) ends the shape: it is not a new point
  const last = poly[poly.length - 1], now = performance.now();
  const again = last && now - polyT < 500 && Math.hypot(p[0] - last[0], p[1] - last[1]) < (5 / S.zoom) * EMU;
  polyT = now;
  if (again) { if (poly.length >= 3) finishPolygon(); return; }
  poly.push(p);
  drawPolyDraft();
  updateToolHint();
}
async function finishPolygon() {
  const pts = poly;
  poly = null;
  setTool("select");
  if (!pts || pts.length < 3) return;
  const b = bbox(pts.map(([x, y]) => ({ x, y, w: 0, h: 0 })));
  const path = pts.map(([x, y], i) => `${i ? "L" : "M"}${((x - b.x) / (b.w || 1)).toFixed(4)} ${((y - b.y) / (b.h || 1)).toFixed(4)}`).join(" ") + " Z";
  const o = { ...baseObj("shape", { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.w), h: Math.round(b.h) }, "多邊形"), geom: { prst: "custom", path }, fill: defaultFill(), line: defaultLine() };
  await insertObj(o, "插入多邊形");
}

const SHAPE_TOOLS = [
  { id: "rect", icon: "square", label: "矩形", kbd: "R" },
  { id: "roundRect", icon: "rounded", label: "圓角矩形" },
  { id: "ellipse", icon: "circle", label: "橢圓", kbd: "O" },
  { id: "triangle", icon: "triangle", label: "三角形" },
  { id: "trapezoid", icon: "trapezoid", label: "梯形" },
  { id: "polygon", icon: "polygon", label: "多邊形" },
];
const LINE_TOOLS = [
  { id: "arrow", icon: "arrow", label: "箭頭", kbd: "L" },
  { id: "line", icon: "line", label: "直線" },
  { id: "conn-straight", icon: "conn", label: "連接線" },
  { id: "conn-elbow", icon: "elbow", label: "肘形連接線" },
  { id: "conn-curved", icon: "curve", label: "曲線連接線" },
];
const LAST_GROUP_TOOL = { shape: "rect", line: "arrow" };

function syncToolGroupButton(btn, items, activeTool, groupKey) {
  if (!btn) return;
  const hit = items.find((x) => x.id === activeTool);
  if (hit) LAST_GROUP_TOOL[groupKey] = hit.id;
  const shown = hit ?? items.find((x) => x.id === LAST_GROUP_TOOL[groupKey]) ?? items[0];
  btn.setAttribute("aria-pressed", hit ? "true" : "false");
  btn.dataset.icon = shown.icon;
  btn.innerHTML = "";
  btn.append(icon(shown.icon));
  btn.setAttribute("aria-label", `${shown.label}${shown.kbd ? ` ${shown.kbd}` : ""}（點擊選擇）`);
}

function openToolGroupMenu(groupKey, anchor) {
  const items = groupKey === "shape" ? SHAPE_TOOLS : LINE_TOOLS;
  LoreShell.menu(anchor, items.map((it) => ({
    icon: it.icon,
    label: it.label,
    kbd: it.kbd,
    current: S.tool === it.id,
    run: () => setTool(it.id),
  })));
}

function setTool(t) {
  S.tool = t;
  if (t !== "polygon") poly = null;
  $$(".site").forEach((s) => s.remove());
  $$("[data-tool]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.tool === t ? "true" : "false"));
  syncToolGroupButton($("#toolShape"), SHAPE_TOOLS, t, "shape");
  syncToolGroupButton($("#toolLine"), LINE_TOOLS, t, "line");
  $("#paperWrap").style.cursor = t === "select" ? "" : "crosshair";
  updateToolHint();
}

// ── Text editing (contenteditable; IME only while editing) ─────────────────
function textOf(o) {
  return o?.text ?? null;
}
function enterEdit(id) {
  const o = findObj(id);
  if (!o || !o.text) return;
  S.editing = id;
  S.crop = null;
  S.sel = [slide().objects.find((x) => x.id === id) ? id : S.sel[0]].filter(Boolean);
  S.editOrig = clone(o.text);
  S.editBase = clone(o.text);
  renderCanvas();
  renderSide();
}
function editRoot() {
  const e = objEl(S.editing);
  return e ? $(":scope > .tx > .tb", e) : null;
}
function mountEditor() {
  const e = objEl(S.editing);
  const tb = e && $(":scope > .tx > .tb", e);
  if (!tb) { S.editing = null; return; }
  e.classList.add("editing");
  tb.contentEditable = "true";
  tb.spellcheck = false;
  tb.addEventListener("compositionstart", () => (S.composing = true));
  tb.addEventListener("compositionend", () => (S.composing = false));
  tb.addEventListener("keydown", editKey);
  tb.addEventListener("contextmenu", editMenu);
  tb.addEventListener("paste", (ev) => {
    ev.preventDefault();
    const t = ev.clipboardData.getData("text/plain");
    document.execCommand("insertText", false, t);
  });
  requestAnimationFrame(() => {
    tb.focus();
    if (S.textSel) { restoreSel(tb, S.textSel); S.textSel = null; }
    else if (S.caretAt) {
      const r = document.caretRangeFromPoint?.(S.caretAt[0], S.caretAt[1]);
      S.caretAt = null;
      if (r && caretOk(tb, r.startContainer)) { const s = getSelection(); s.removeAllRanges(); s.addRange(r); }
      else caretToEnd(tb);
    } else caretToEnd(tb);
  });
}

/** A caret position the IME can compose in: inside a text node of a paragraph
 *  (not in a bullet or equation), or in an empty paragraph. */
function caretOk(root, node) {
  const p = (node.nodeType === 3 ? node.parentElement : node)?.closest?.(".p");
  if (!p || !root.contains(p) || node.parentElement?.closest(".bu, .math")) return false;
  return node.nodeType === 3 || !p.textContent.replace(/\u200b/g, "").length;
}
/** Caret at the end of the last text node of the last paragraph (never directly
 *  in the editing root: an IME composition there leaves a stray character). */
function caretToEnd(root) {
  const ps = paraEls(root);
  const p = ps[ps.length - 1];
  const r = document.createRange();
  if (!p) { r.selectNodeContents(root); r.collapse(false); }
  else {
    const w = document.createTreeWalker(p, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.parentElement.closest(".bu, .math") ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT) });
    let last = null;
    for (let n = w.nextNode(); n; n = w.nextNode()) last = n;
    if (last) r.setStart(last, last.data.length);
    else {
      // empty paragraph: before its placeholder <br>
      const kids = [...p.childNodes];
      const br = kids.findIndex((c) => c.nodeName === "BR");
      r.setStart(p, br >= 0 ? br : kids.length);
    }
    r.collapse(true);
  }
  const s = getSelection();
  s.removeAllRanges();
  s.addRange(r);
}

/** Offsets in a paragraph element: text chars, math/br = 1, bullets = 0. */
function walkPara(pEl, fn) {
  let off = 0;
  const visit = (n) => {
    if (n.nodeType === 3) { if (fn(n, off, n.data.length) === false) return false; off += n.data.length; return; }
    if (n.nodeType !== 1) return;
    if (n.classList.contains("bu")) return;
    if (n.classList.contains("math") || n.tagName === "BR") {
      const isPlaceholder = n.tagName === "BR" && n === pEl.lastChild && !pEl.textContent.length && !$(".math", pEl);
      if (isPlaceholder) return;
      if (fn(n, off, 1) === false) return false;
      off += 1;
      return;
    }
    for (const c of [...n.childNodes]) if (visit(c) === false) return false;
  };
  for (const c of [...pEl.childNodes]) if (visit(c) === false) break;
  return off;
}
function paraEls(root) { return [...root.children].filter((c) => c.nodeType === 1); }
function posOf(root, node, offset) {
  const ps = paraEls(root);
  let pi = ps.findIndex((p) => p === node || p.contains(node));
  if (pi < 0) {
    if (node === root) { pi = Math.min(offset, ps.length - 1); return { p: Math.max(0, pi), o: offset >= ps.length ? walkPara(ps[ps.length - 1], () => {}) : 0 }; }
    return { p: 0, o: 0 };
  }
  const pEl = ps[pi];
  let res = null;
  if (node === pEl) {
    // offset counts child nodes
    let o = 0;
    walkPara(pEl, (n, off, len) => { const top = [...pEl.childNodes].indexOf(n.parentElement === pEl ? n : n); if (top >= 0 && top < offset) o = off + len; });
    return { p: pi, o };
  }
  walkPara(pEl, (n, off, len) => {
    if (n === node) { res = off + (n.nodeType === 3 ? Math.min(offset, len) : 0); return false; }
    if (n.nodeType === 1 && n.contains(node)) { res = off; return false; }
  });
  return { p: pi, o: res ?? walkPara(pEl, () => {}) };
}
function getTextSel(root) {
  const s = getSelection();
  if (!s.rangeCount || !root.contains(s.anchorNode)) return null;
  const r = s.getRangeAt(0);
  const a = posOf(root, r.startContainer, r.startOffset), b = posOf(root, r.endContainer, r.endOffset);
  return { a, b };
}
function restoreSel(root, sel) {
  const ps = paraEls(root);
  const point = ({ p, o }) => {
    const pEl = ps[Math.min(p, ps.length - 1)];
    if (!pEl) return [root, 0];
    let res = null;
    walkPara(pEl, (n, off, len) => {
      if (o <= off + len && n.nodeType === 3) { res = [n, o - off]; return false; }
      if (o <= off && n.nodeType === 1) { res = [n.parentNode, [...n.parentNode.childNodes].indexOf(n)]; return false; }
    });
    return res ?? [pEl, pEl.childNodes.length];
  };
  try {
    const r = document.createRange();
    r.setStart(...point(sel.a));
    r.setEnd(...point(sel.b));
    const s = getSelection(); s.removeAllRanges(); s.addRange(r);
  } catch {}
}

/** Read the edited DOM back into a TextBody (keeps run/paragraph provenance). */
function domToText(root, orig) {
  const tb = clone(orig);
  tb.paras = [];
  for (const pEl of paraEls(root)) {
    const pi = pEl.dataset.pi !== undefined ? +pEl.dataset.pi : orig.paras.length - 1;
    const base = clone(orig.paras[pi] ?? orig.paras[orig.paras.length - 1] ?? newPara([]));
    const para = { ...base, runs: [] };
    if (pEl.dataset.override) Object.assign(para, JSON.parse(pEl.dataset.override));
    let last = base.runs.find((r) => r.kind === "text") ?? null;
    const push = (r) => {
      const prev = para.runs[para.runs.length - 1];
      if (prev && prev.kind === "text" && r.kind === "text" && prev.tag === r.tag && prev.em === r.em && JSON.stringify(prev.look) === JSON.stringify(r.look) && JSON.stringify(prev.src) === JSON.stringify(r.src)) prev.text += r.text;
      else para.runs.push(r);
    };
    const visit = (n, inherit) => {
      if (n.nodeType === 3) {
        const t = n.data.replace(/​/g, "");
        if (!t) return;
        const r = inherit ? clone(inherit) : last ? clone(last) : newRun("", tagForLook(para.end));
        r.kind = "text"; r.text = t;
        delete r.field;
        push(r);
        return;
      }
      if (n.nodeType !== 1 || n.classList.contains("bu")) return;
      if (n.tagName === "BR") {
        const isPlaceholder = n === pEl.lastChild && !pEl.textContent.replace(/​/g, "").length && !$(".math", pEl);
        if (isPlaceholder) return;
        const src = n.dataset.pi !== undefined ? orig.paras[+n.dataset.pi]?.runs[+n.dataset.ri] : null;
        push(src?.kind === "br" ? clone(src) : { kind: "br", text: "", tag: last?.tag ?? defaultTag(), look: clone(last?.look ?? para.end) });
        return;
      }
      if (n.classList.contains("math")) {
        const src = orig.paras[+n.dataset.pi]?.runs[+n.dataset.ri];
        if (src) push(clone(src));
        return;
      }
      if (n.dataset?.pi !== undefined && n.dataset.ri !== undefined) {
        const src = orig.paras[+n.dataset.pi]?.runs[+n.dataset.ri];
        if (src) {
          const r = clone(src);
          if (n.dataset.tag !== undefined || n.dataset.em !== undefined) {
            r.tag = n.dataset.tag ?? r.tag;
            r.em = n.dataset.em === "" ? null : n.dataset.em ?? r.em;
            r.look = tagLook(r.tag, r.em, r.look.size) ?? r.look;
          }
          if (r.kind === "field") { r.text = n.textContent; push(r); return; }
          last = r;
          for (const c of [...n.childNodes]) visit(c, r);
          return;
        }
      }
      for (const c of [...n.childNodes]) visit(c, inherit);
    };
    for (const c of [...pEl.childNodes]) visit(c, null);
    if (!para.end) para.end = clone(last?.look ?? newPara([]).end);
    tb.paras.push(para);
  }
  if (!tb.paras.length) tb.paras.push(newPara([]));
  return tb;
}

async function exitEdit() {
  if (S.editingCell) return exitCellEdit();
  if (!S.editing) return;
  const id = S.editing;
  const root = editRoot();
  const o = findObj(id);
  let next = null;
  if (root && o) next = domToText(root, S.editOrig);
  S.editing = null;
  if (next && JSON.stringify(next) !== JSON.stringify(S.editBase)) {
    o.text = next;
    await commit([setObj(id, "/text", next)], "編輯文字");
  } else {
    renderCanvas();
  }
  renderSide();
}

/** While editing: sync the DOM to the model, change it, re-mount, keep the selection. */
function editTransform(fn) {
  const root = editRoot();
  if (!root) return false;
  const sel = getTextSel(root) ?? { a: { p: 0, o: 0 }, b: { p: 0, o: 0 } };
  const o = findObj(S.editing);
  const tb = domToText(root, S.editOrig);
  fn(tb, sel);
  // the transformed body becomes the new editing base (so spans map 1:1 to runs)
  o.text = tb;
  S.editOrig = clone(tb);
  S.textSel = sel;
  renderCanvas();
  return true;
}

/** Split runs so [a, b) is covered exactly by whole runs; returns those runs. */
function runsInRange(tb, a, b) {
  const out = [];
  for (let p = a.p; p <= b.p; p++) {
    const para = tb.paras[p];
    if (!para) continue;
    const from = p === a.p ? a.o : 0, to = p === b.p ? b.o : Infinity;
    const runs = [];
    let off = 0;
    for (const r of para.runs) {
      const len = r.kind === "text" || r.kind === "field" ? r.text.length : 1;
      const s = Math.max(from, off), e = Math.min(to, off + len);
      if (r.kind === "text" && e > s && (s > off || e < off + len)) {
        const pre = { ...clone(r), text: r.text.slice(0, s - off) };
        const mid = { ...clone(r), text: r.text.slice(s - off, e - off) };
        const post = { ...clone(r), text: r.text.slice(e - off) };
        if (pre.text) runs.push(pre);
        runs.push(mid); out.push(mid);
        if (post.text) runs.push(post);
      } else {
        runs.push(r);
        if (e > s || (from === to && false)) out.push(r);
      }
      off += len;
    }
    para.runs = runs;
  }
  return out;
}

function selectedParas(tb, sel) {
  const out = [];
  for (let p = sel.a.p; p <= sel.b.p; p++) if (tb.paras[p]) out.push(tb.paras[p]);
  return out;
}

// ── 潤飾 (commons/ui/polish.js): the selected text of one paragraph, its equations as $latex$
// and its line breaks as \n (both kept locked by the server); 套用 = one transaction ──
/** A paragraph as the text the model sees: { str, at: unit offset → str offset, keep }. */
function polishText(para) {
  let str = "";
  const keep = [], at = [0];
  para.runs.forEach((r, k) => {
    let piece;
    if (r.kind === "text") piece = r.text;
    else if (r.kind === "br") piece = "\n";
    else if (r.kind === "math" && r.latex) piece = `$${r.latex}$`;
    else { piece = `⟪${k + 1}⟫`; keep.push(piece); } // a field, an equation with no LaTeX: kept as it is
    // the editor's units: text and field characters, 1 for an equation or a break
    const units = r.kind === "text" || r.kind === "field" ? r.text.length : 1;
    for (let u = 0; u < units; u++) at.push(str.length + (r.kind === "text" ? u + 1 : u === units - 1 ? piece.length : 0));
    str += piece;
  });
  return { str, at, keep: [...keep, "\n"] };
}

/** The runs for `after`: text in the first selected text run's look; each equation, line
 *  break or kept piece back as its original run. */
function polishRuns(after, sel, para) {
  const base = sel.find((r) => r.kind === "text") ?? para.runs.find((r) => r.kind === "text") ?? newRun("");
  const kept = sel.filter((r) => r.kind !== "text").map((r) => {
    const k = para.runs.indexOf(r);
    return { r, s: r.kind === "br" ? "\n" : r.kind === "math" && r.latex ? `$${r.latex}$` : `⟪${k + 1}⟫` };
  });
  const out = [];
  const text = (t) => { if (t) { const r = clone(base); r.kind = "text"; r.text = t; delete r.field; out.push(r); } };
  let rest = after;
  for (;;) {
    let best = null;
    for (const k of kept) { if (k.used) continue; const i = rest.indexOf(k.s); if (i >= 0 && (!best || i < best.i)) best = { i, k }; }
    if (!best && rest.includes("\n")) best = { i: rest.indexOf("\n"), k: { r: { kind: "br", text: "", tag: base.tag, look: clone(base.look) }, s: "\n" } };
    if (!best) break;
    text(rest.slice(0, best.i));
    best.k.used = true;
    out.push(clone(best.k.r));
    rest = rest.slice(best.i + best.k.s.length);
  }
  text(rest);
  return out;
}

/** The text selected in the box being edited (one paragraph), as a rewrite needs it:
 *  { uid, id, pi, a, b, text, prefix, suffix, keep, context, scope }, or null. Read from the
 *  editor as it is now, without ending the edit. */
function selectionAnchor() {
  const root = S.editing && editRoot();
  const sel = root && getTextSel(root);
  if (!sel || sel.a.p !== sel.b.p || sel.a.o === sel.b.o) return null;
  const id = S.editing, uid = S.cur, pi = sel.a.p, a = sel.a.o, b = sel.b.o;
  const sl = S.deck?.slides.find((x) => x.uid === uid);
  const o = sl && findObj(id, sl.objects);
  if (!o?.text) return null;
  const tb = domToText(root, S.editOrig);
  const para = tb.paras[pi];
  if (!para) return null;
  const t = polishText(para);
  const n = S.deck.slides.indexOf(sl) + 1;
  // the box as typed so far: its other paragraphs are context too
  const { scope, context } = selectionContext({ ...sl, objects: sl.objects.map((x) => (x.id === id ? { ...x, text: tb } : x)) }, n, id, pi, (p) => polishText(p).str);
  return { uid, id, pi, a, b, text: t.str.slice(t.at[a], t.at[b]), prefix: t.str.slice(0, t.at[a]), suffix: t.str.slice(t.at[b]), keep: t.keep, context, scope };
}

/** Put `after` in place of the anchored selection: one 「潤飾」 step. true, or why not. */
async function applyRewrite(anc, after) {
  if (S.editing) await exitEdit(); // typing so far is its own step
  const { uid, id, pi, a, b } = anc;
  const s = S.deck?.slides.find((x) => x.uid === uid);
  const now = s && findObj(id, s.objects);
  const tb = now?.text && clone(now.text);
  const p = tb?.paras[pi];
  if (!p) return "文字框已經不在了";
  const t2 = polishText(p);
  if (t2.str.slice(t2.at[a], t2.at[b]) !== anc.text) return "這段文字已經改過，請重新選取";
  const runs = runsInRange(tb, { p: pi, o: a }, { p: pi, o: b });
  p.runs.splice(p.runs.indexOf(runs[0]), runs.length, ...polishRuns(after, runs, p));
  now.text = tb;
  await commit([{ op: "set_obj", slide: uid, id, path: "/text", value: tb }], "潤飾");
  renderSide();
  return true;
}

/** 潤飾 the selection of the text box being edited. */
async function polishSelection(anchor) {
  const root = editRoot();
  const sel = root && getTextSel(root);
  if (!sel || (sel.a.p === sel.b.p && sel.a.o === sel.b.o)) return toast("先在文字框裡選取要潤飾的文字");
  if (sel.a.p !== sel.b.p) return toast("一次潤飾一個段落裡的文字");
  const rect = getSelection().rangeCount ? getSelection().getRangeAt(0).getBoundingClientRect() : null;
  const anc = selectionAnchor();
  await exitEdit(); // typing so far is its own step
  if (!anc) return;
  LorePolish.open({
    anchor: rect ?? anchor, text: anc.text, prefix: anc.prefix, suffix: anc.suffix, keep: anc.keep, context: anc.context, scope: anc.scope,
    apply: (after) => applyRewrite(anc, after),
  });
}

/** The selection handed to L-Echo; its rewrites go to the anchor captured when it was sent. */
let sentAnchor = null;
function selectionPayload() {
  const anc = selectionAnchor();
  if (!anc?.text.trim()) return null;
  sentAnchor = anc; // the newest selection with text is the one that is (or was just) sent
  const { text, prefix, suffix, keep, context, scope } = anc;
  return { doc: S.name ?? "", source: S.deck?.title || S.name || "", text, prefix, suffix, context, scope, keep };
}

/** Right-click in a text box being edited, with a selection: 潤飾, 加入知識庫. */
function editMenu(ev) {
  const s = getSelection();
  if (ev.altKey || ev.shiftKey || !s || s.isCollapsed) return;
  ev.preventDefault();
  const pin = document.createElement("div");
  Object.assign(pin.style, { position: "fixed", left: `${ev.clientX}px`, top: `${ev.clientY}px`, width: "1px", height: "1px" });
  document.body.append(pin);
  const words = String(s);
  LoreShell.menu(pin, [
    { icon: "polish", label: "潤飾", run: () => polishSelection(pin) },
    ...(window.LoreSelection ? [{ icon: "send", label: "交給 L-Echo", run: () => LoreSelection.send() }] : []),
    ...(window.LoreAddCard ? [{ icon: "plus", label: "加入知識庫", run: () => LoreAddCard.add({ title: words, source: S.name ?? "" }) }] : []),
  ]);
  setTimeout(() => pin.parentNode?.removeChild(pin), 0);
}

// ── 改頁: one or two slides through L-Echo (lore_shell::pageedit); what it sends back is one step ──
let paged = null; // the open request: { deck, request, handled, since, timer }
const handItem = (uids) => ({ icon: "send", label: "交給 L-Echo", disabled: uids.length < 1 || uids.length > 2, run: () => handPages(uids) });

/** Hand the slides to L-Echo (bringing it up) and wait for what it sends back; a new hand-off replaces the old. */
async function handPages(uids) {
  if (S.editing || S.editingCell) await exitEdit(); // the server reads the deck as saved
  if (paged) clearTimeout(paged.timer);
  const c = (paged = { deck: S.name, handled: new Set(), since: Date.now(), timer: null });
  try {
    const slides = pageSlides(S.deck.slides, uids, (p) => polishText(p).str);
    c.request = (await api("/api/lore/page", { body: { deck: S.name, source: S.deck.title || S.name, slides, launch: true } })).request;
  } catch (e) {
    if (paged === c) paged = null;
    toast(e.message, true);
    return;
  }
  pagePoll(c);
}

async function pagePoll(c) {
  if (paged !== c) return;
  let wait = 1000;
  const url = `/api/lore/page/${encodeURIComponent(c.request)}`;
  try {
    const r = await fetch(url, { cache: "no-store" });
    if (!r.ok) { if (paged === c) paged = null; return; }
    const v = await r.json();
    for (const item of v.pending || []) {
      if (paged !== c) return; // replaced: its other items are not applied
      if (c.handled.has(item.seq)) continue;
      c.handled.add(item.seq);
      let res;
      try { res = await pageApply(c, item.ops); } catch (e) { res = String(e?.message || e); }
      const body = res === true ? { ok: true } : { ok: false, error: typeof res === "string" && res ? res : "沒有套用" };
      await fetch(`${url}/done`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ seq: item.seq, ...body }) }).catch(() => {}); // L-Echo hears a timeout
      wait = 300; // more may follow soon
    }
    if (!v.open) { if (paged === c) paged = null; return; }
  } catch { /* the server restarts: try again */ }
  if (paged !== c) return;
  if (Date.now() - c.since > 30 * 60 * 1000) { paged = null; return; }
  c.timer = setTimeout(() => pagePoll(c), wait);
}

/** L-Echo's ops as one 「L-Echo 改頁」 step, then the changed slide in view. true, or why not. */
async function pageApply(c, ops) {
  if (c.deck !== S.name) return "這份簡報已經關閉";
  // L-Echo's 復原: this page's own undo, so what it shows follows (only while that edit is the next undo)
  if (ops && !Array.isArray(ops) && ops.undo) {
    if (S.status?.undo !== "L-Echo 改頁") return "之後又改過，復原請在 L-Slide";
    await undo();
    return S.status?.undo === "L-Echo 改頁" ? "沒有復原" : true;
  }
  if (!Array.isArray(ops) || !ops.length) return "沒有要套用的修改";
  return quietly(async () => {
    if (S.editing || S.editingCell) await exitEdit(); // typing so far is its own step
    const res = await commit(ops, "L-Echo 改頁");
    if (res !== true) return res;
    const uid = pagedSlide(ops, S.deck.slides);
    if (uid && uid !== S.cur) gotoSlide(uid);
    return true;
  });
}

function editKey(ev) {
  if (S.composing) return;
  if (ev.key === "Escape") { ev.preventDefault(); exitEdit(); return; }
  if (ev.key === "Tab") {
    ev.preventDefault();
    editTransform((tb, sel) => selectedParas(tb, sel).forEach((p) => setLevel(p, Math.max(0, Math.min(1, (p.level ?? 0) + (ev.shiftKey ? -1 : 1))))));
  }
  if ((ev.metaKey || ev.ctrlKey) && ["b", "i", "u"].includes(ev.key.toLowerCase())) { ev.preventDefault(); formatKey(ev.key.toLowerCase()); }
}
/** ⌘B toggles the strong emphasis tag; ⌘I / ⌘U have no free formatting. */
function formatKey(k) {
  if (k === "b" && S.style?.emphasis?.strong) {
    const t = textInfo();
    applyEm("strong", !(t.ems.length === 1 && t.ems[0] === "strong"));
  } else toast(k === "b" ? "這個風格包沒有粗體強調標籤。" : "格式只能用標籤與強調設定（⌘B＝粗體強調）。");
}

/** Bullet characters per level (level 2 uses the style's dash). */
const BULLET_CH = ["•", "–"];
function setLevel(p, lvl) {
  p.level = lvl;
  if (p.bullet?.kind === "char" && BULLET_CH.includes(p.bullet.ch ?? "•")) p.bullet = { ...p.bullet, ch: BULLET_CH[lvl ? 1 : 0] };
  if (p.bullet?.kind !== "none") { p.mar_l = lvl ? 685800 : 228600; p.indent = -228600; }
  else { p.mar_l = lvl ? 457200 : 0; p.indent = 0; }
}

// Table cells
function mountCellEditor() {
  const { id, r, c } = S.editingCell;
  const td = $(`td[data-r="${r}"][data-c="${c}"]`, objEl(id) ?? document.createElement("div"));
  if (!td) { S.editingCell = null; return; }
  td.dataset.editing = "1";
  const tb = $(".tb", td);
  tb.contentEditable = "true";
  tb.addEventListener("compositionstart", () => (S.composing = true));
  tb.addEventListener("compositionend", () => (S.composing = false));
  tb.addEventListener("keydown", (ev) => {
    if (S.composing) return;
    if (ev.key === "Escape") { ev.preventDefault(); exitCellEdit(); }
    if (ev.key === "Tab") { ev.preventDefault(); exitCellEdit(ev.shiftKey ? -1 : 1); }
  });
  objEl(id).classList.add("editing");
  requestAnimationFrame(() => { tb.focus(); caretToEnd(tb); });
}
async function exitCellEdit(move = 0) {
  const ec = S.editingCell;
  if (!ec) return;
  const o = findObj(ec.id);
  const td = objEl(ec.id)?.querySelector(`td[data-r="${ec.r}"][data-c="${ec.c}"]`);
  const orig = o.rows[ec.r].cells[ec.c].text;
  const next = td ? domToText($(".tb", td), orig) : orig;
  S.editingCell = null;
  if (JSON.stringify(next) !== JSON.stringify(orig)) {
    o.rows[ec.r].cells[ec.c].text = next;
    await commit([setObj(ec.id, `/rows/${ec.r}/cells/${ec.c}/text`, next)], "編輯儲存格");
  } else renderCanvas();
  if (move) {
    const cells = [];
    o.rows.forEach((row, r) => row.cells.forEach((c, ci) => { if (!c.hmerge && !c.vmerge) cells.push([r, ci]); }));
    const i = cells.findIndex(([r, c]) => r === ec.r && c === ec.c) + move;
    if (cells[i]) { S.editingCell = { id: ec.id, r: cells[i][0], c: cells[i][1] }; renderCanvas(); }
  }
}

function onDblClick(ev) {
  if (S.tool === "polygon") { finishPolygon(); return; }
  // pointer capture retargets the event to the viewport: hit-test again
  const target = document.elementFromPoint(ev.clientX, ev.clientY) ?? ev.target;
  if (S.editing || S.editingCell || !$("#paperWrap").contains(target)) return;
  // an empty image slot: pick a picture for it
  const slotEl = topObjEl(target);
  if (slotEl?.classList.contains("slot-empty") && slotEl.dataset.slot === "image") {
    const o = findObj(+slotEl.dataset.id);
    const pick = $("#imgFile");
    pick.dataset.slot = o.id;
    pick.click();
    return;
  }
  // Flow diagrams and plot charts open their own editors directly on double-click
  // (before diving into inner group text or image crop mode).
  const topObj = slotEl ? findObj(+slotEl.dataset.id) : null;
  if (topObj?.type === "group" && topObj.data?.lore_flow) {
    window.SCFlow?.reedit(topObj);
    return;
  }
  if (topObj?.type === "picture" && window.SCPlot?.isPlot?.(topObj)) {
    window.SCPlot.reedit(topObj);
    return;
  }
  const td = target.closest(".obj.t-table td");
  if (td && !S.editing) {
    const id = +td.closest(".obj.t-table").dataset.id;
    S.sel = [id];
    setFocus("canvas");
    S.editingCell = { id, r: +td.dataset.r, c: +td.dataset.c };
    renderCanvas();
    return;
  }
  // innermost object with text (group children included)
  let e = target.closest(".obj");
  while (e && !findObj(+e.dataset.id)?.text) e = e.parentElement?.closest(".obj");
  if (e) {
    const o = findObj(+e.dataset.id);
    if (o.equation) { openEquation(o); return; }
    S.caretAt = [ev.clientX, ev.clientY];
    enterEdit(o.id);
    return;
  }
  // crop: top-level pictures only (group children cannot be resized on their own yet)
  const pe = target.closest(".obj.t-picture");
  if (pe && slide().objects.some((o) => o.id === +pe.dataset.id)) { S.crop = +pe.dataset.id; S.sel = [S.crop]; setFocus("canvas"); renderOverlay(); renderSide(); }
}

// ── Clipboard, keyboard ───────────────────────────────────────────────────
let dupChain = null; // DeckCraft step-and-repeat: { uid, ids, basePos, lastPos, dx, dy }
function freshIdsWithMap(objs, start) {
  let n = start;
  const idMap = new Map();
  const map = (o) => {
    const oldId = o.id;
    o.id = ++n;
    idMap.set(oldId, o.id);
    if (o.type === "group") o.children.forEach(map);
  };
  objs.forEach(map);
  return { objs, idMap };
}
function freshIds(objs, start) {
  return freshIdsWithMap(objs, start).objs;
}
/** Clone objects with fresh IDs, offset frames by (dx, dy), and remap internal connector gluing. */
function cloneWithRemap(srcObjs, startId, dx = 0, dy = 0) {
  const { objs, idMap } = freshIdsWithMap(clone(srcObjs), startId);
  for (const o of objs) {
    o.frame.x = Math.round(o.frame.x + dx);
    o.frame.y = Math.round(o.frame.y + dy);
    if (o.type === "connector") {
      if (o.start) {
        if (idMap.has(o.start.id)) o.start = { ...o.start, id: idMap.get(o.start.id) };
        else delete o.start;
      }
      if (o.end) {
        if (idMap.has(o.end.id)) o.end = { ...o.end, id: idMap.get(o.end.id) };
        else delete o.end;
      }
    }
  }
  return objs;
}
function reverseConnector(o) {
  if (!o || o.type !== "connector") return;
  const [a, b] = connPoints(o.frame);
  const ops = [
    setObj(o.id, "/frame", { ...connFrame(b, a), rot: 0 }),
    setObj(o.id, "/start", o.end ?? null),
    setObj(o.id, "/end", o.start ?? null),
  ];
  if (o.adj?.adj1 != null) ops.push(setObj(o.id, "/adj", { ...o.adj, adj1: 100000 - o.adj.adj1 }));
  return commit(ops, "反轉箭頭方向");
}
function copySel() {
  const objs = selObjs();
  if (!objs.length) return;
  S.clip = { objs: clone(objs), from: S.cur };
  try { navigator.clipboard?.writeText(JSON.stringify({ slidecomposer: S.clip.objs })); } catch {}
  toast(`已複製 ${objs.length} 個物件`);
}
async function paste(offset = true) {
  if (!S.clip?.objs?.length) return;
  const d = offset && S.clip.from === S.cur ? Math.round(IN / 10) : 0;
  const objs = cloneWithRemap(S.clip.objs, maxId(), d, d);
  const ok = await commit(objs.map((o) => ({ op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj: o })), "貼上");
  if (ok === true) {
    S.sel = objs.map((o) => o.id);
    setFocus("canvas");
    dupChain = null;
    renderOverlay(); renderSide();
  }
}
async function duplicate() {
  await flushNudge();
  const objs = selObjs();
  if (!objs.length) return;
  const curBox = bbox(objs.map((o) => o.frame));
  const def = Math.round(IN / 10);
  let dx = def, dy = def;
  const sameIds = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);
  if (dupChain && dupChain.uid === S.cur && sameIds(dupChain.ids, S.sel)) {
    const movedSince = curBox.x !== dupChain.lastPos[0] || curBox.y !== dupChain.lastPos[1];
    dx = movedSince ? Math.round(curBox.x - dupChain.basePos[0]) : dupChain.dx;
    dy = movedSince ? Math.round(curBox.y - dupChain.basePos[1]) : dupChain.dy;
  }
  const copies = cloneWithRemap(objs, maxId(), dx, dy);
  const ok = await commit(copies.map((o) => ({ op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj: o })), "再製");
  if (ok === true) {
    const newIds = copies.map((o) => o.id);
    S.sel = newIds;
    setFocus("canvas");
    dupChain = { uid: S.cur, ids: [...newIds], basePos: [curBox.x, curBox.y], lastPos: [curBox.x + dx, curBox.y + dy], dx, dy };
    renderOverlay(); renderSide();
  }
}
async function deleteSel() {
  if (!S.sel.length) return;
  const ids = S.sel;
  S.sel = [];
  await commit(ids.map((id) => ({ op: "delete_obj", slide: S.cur, id })), "刪除");
}
async function zorder(how) {
  const sl = slide();
  const ids = S.sel.filter((id) => sl.objects.some((o) => o.id === id));
  if (!ids.length) return;
  const idx = (id) => sl.objects.findIndex((o) => o.id === id);
  const n = sl.objects.length;
  const ops = [];
  const sorted = [...ids].sort((a, b) => idx(a) - idx(b));
  if (how === "front") sorted.forEach((id) => ops.push({ op: "move_obj", slide: S.cur, id, index: n - 1 }));
  if (how === "back") [...sorted].reverse().forEach((id) => ops.push({ op: "move_obj", slide: S.cur, id, index: 0 }));
  if (how === "forward") [...sorted].reverse().forEach((id) => ops.push({ op: "move_obj", slide: S.cur, id, index: Math.min(n - 1, idx(id) + 1) }));
  if (how === "backward") sorted.forEach((id) => ops.push({ op: "move_obj", slide: S.cur, id, index: Math.max(0, idx(id) - 1) }));
  await commit(ops, "圖層順序");
}
// Arrow-key nudges move the objects locally at once; a burst of presses (gaps
// under NUDGE_MS) is sent as one transaction = one undo step.
const NUDGE_MS = 450;
const nudgeBuf = { uid: null, ids: new Set(), timer: 0 };
function nudge(dx, dy) {
  const sl = slide();
  const objs = selObjs().filter((o) => sl.objects.includes(o));
  if (!objs.length) return;
  if (nudgeBuf.uid && nudgeBuf.uid !== S.cur) flushNudge();
  nudgeBuf.uid = S.cur;
  const d = { o: objs[0], starts: objs.map((o) => ({ o })) };
  for (const o of objs) {
    o.frame = { ...o.frame, x: Math.round(o.frame.x + dx), y: Math.round(o.frame.y + dy) };
    nudgeBuf.ids.add(o.id);
    const e = objEl(o.id);
    if (e) { e.style.left = `${SC.px(o.frame.x)}px`; e.style.top = `${SC.px(o.frame.y)}px`; }
  }
  liveConnectors(d);
  renderOverlay();
  clearTimeout(nudgeBuf.timer);
  nudgeBuf.timer = setTimeout(flushNudge, NUDGE_MS);
}
function flushNudge() {
  clearTimeout(nudgeBuf.timer);
  if (!nudgeBuf.ids.size) return;
  const uid = nudgeBuf.uid, ids = [...nudgeBuf.ids];
  nudgeBuf.ids = new Set();
  nudgeBuf.uid = null;
  const objs = S.deck.slides.find((x) => x.uid === uid)?.objects ?? [];
  const ops = ids.map((id) => findObj(id, objs)).filter(Boolean).map((o) => ({ op: "set_obj", slide: uid, id: o.id, path: "/frame", value: o.frame }));
  return commit(ops, "微調位置");
}
async function group() {
  if (S.sel.length < 2) return;
  const id = maxId() + 1;
  await commit([{ op: "group", slide: S.cur, ids: S.sel, id }], "群組");
  S.sel = [id];
  renderOverlay(); renderSide();
}
/** 組成一張圖: the selection as one group that keeps its aspect ratio (text and lines scale with it);
 *  on a group alone, turn that on or off. */
async function groupAsPicture() {
  const o = selObjs()[0];
  if (S.sel.length === 1 && o?.type === "group") {
    await commit([setObj(o.id, "/lock_aspect", !o.lock_aspect)], o.lock_aspect ? "取消一張圖" : "組成一張圖");
    renderOverlay(); renderSide();
    return;
  }
  if (S.sel.length < 2) return;
  const id = maxId() + 1;
  await commit([{ op: "group", slide: S.cur, ids: S.sel, id, lock_aspect: true }], "組成一張圖");
  S.sel = [id];
  renderOverlay(); renderSide();
}
/** 另存圖片: one object or group as PNG / SVG / PDF in the deck's exports. */
async function saveObjectImage(format) {
  const o = selObjs()[0];
  if (!o) return;
  toast("輸出圖片…");
  try {
    const r = await api(deckApi("/image"), { body: { slide: S.cur, id: o.id, format } });
    exportCard(r.path, r.warning, format.toUpperCase());
  } catch (e) { toast(e.message, true); }
}
/** 存進 L-Brain: the selection as a reusable drawing (模塊 or 元件) in the flow library (`know.rs`). */
async function saveToBrain() {
  const objs = selObjs();
  if (!objs.length) return;
  let name = "", level = "";
  const save = (lv) => ({ id: lv, label: lv === "module" ? "存成模塊" : "存成元件", primary: lv === "module", run: (_d, body) => { name = body.querySelector("input").value.trim(); level = lv; if (!name) return false; } });
  const pick = await LoreShell.form({
    title: "存進 L-Brain",
    build: (body) => body.append(h("label", {}, "名稱", h("input", { type: "text", placeholder: "例如 編碼器" }))),
    actions: [save("component"), save("module")],
  });
  if (!pick) return;
  try {
    const r = await api(deckApi("/know/drawing"), { body: { slide: S.cur, ids: objs.map((o) => o.id), title: name, level } });
    toast(r.via === "kb" ? "已存進 L-Brain" : "已存進 L-Brain（尚未開啟，已寫入流程圖資料夾）");
  } catch (e) { toast(e.message, true); }
}
async function ungroup() {
  const o = selObjs()[0];
  if (!o || o.type !== "group") return;
  const kids = o.children.map((c) => c.id);
  await commit([{ op: "ungroup", slide: S.cur, id: o.id }], "取消群組");
  S.sel = kids;
  renderOverlay(); renderSide();
}

function onKey(ev) {
  if (drag && ev.key === "Escape") {
    ev.preventDefault();
    const pointerId = drag.pointer;
    onPointerUp({ type: "pointercancel", pointerId });
    try { $("#viewport").releasePointerCapture(pointerId); } catch {}
    return;
  }
  const t = ev.target;
  if (S.editing || S.editingCell) return;
  if (t.closest?.("input, textarea, select, [contenteditable='true'], dialog")) return;
  const mod = ev.metaKey || ev.ctrlKey;
  const k = ev.key;
  if (mod && k === "Enter") { ev.preventDefault(); startShow(!ev.shiftKey); return; }
  if (S.focus === "slides" && !S.sel.length && slideKey(ev, mod, k)) return;
  if (k === "Tab" && !mod && !ev.altKey && S.deck && !document.body.classList.contains("at-home")) {
    const onCanvas = S.focus !== "slides" && (t === document.body || $("#viewport").contains(t) || S.sel.length > 0);
    if (onCanvas) {
      const all = slide()?.objects ?? [];
      const list = all.filter((o) => !o.hidden);
      const pool = list.length ? list : all;
      if (pool.length) {
        ev.preventDefault();
        if (t && t !== document.body && typeof t.blur === "function") t.blur();
        const dir = ev.shiftKey ? -1 : 1;
        const curIdx = S.sel.length === 1 ? pool.findIndex((o) => o.id === S.sel[0]) : -1;
        const nextIdx = curIdx < 0 ? (dir > 0 ? 0 : pool.length - 1) : (curIdx + dir + pool.length) % pool.length;
        S.sel = [pool[nextIdx].id];
        S.crop = null;
        setFocus("canvas");
        renderOverlay();
        renderSide();
        return;
      }
    }
  }
  if (mod && k.toLowerCase() === "z") { ev.preventDefault(); ev.shiftKey ? redo() : undo(); return; }
  if (mod && k.toLowerCase() === "y") { ev.preventDefault(); redo(); return; }
  if (mod && ev.altKey && (ev.code === "KeyC" || k.toLowerCase() === "c")) { ev.preventDefault(); copyStyle(); return; }
  if (mod && ev.altKey && (ev.code === "KeyV" || k.toLowerCase() === "v")) { ev.preventDefault(); applyCopiedStyle(); return; }
  if (mod && k === "c") { ev.preventDefault(); copySel(); return; }
  if (mod && k === "x") { ev.preventDefault(); copySel(); deleteSel(); return; }
  if (mod && k === "v") { ev.preventDefault(); paste(); return; }
  if (mod && k === "d") { ev.preventDefault(); duplicate(); return; }
  if (mod && k === "a") { ev.preventDefault(); S.sel = slide().objects.map((o) => o.id); setFocus("canvas"); renderOverlay(); renderSide(); return; }
  if (mod && ["b", "i", "u"].includes(k.toLowerCase())) { ev.preventDefault(); if (textTargets().length) formatKey(k.toLowerCase()); return; }
  if (mod && k.toLowerCase() === "g") { ev.preventDefault(); ev.shiftKey ? ungroup() : group(); return; }
  if (mod && (k === "]" || k === "}")) { ev.preventDefault(); zorder(ev.shiftKey ? "front" : "forward"); return; }
  if (mod && (k === "[" || k === "{")) { ev.preventDefault(); zorder(ev.shiftKey ? "back" : "backward"); return; }
  if (mod && k.toLowerCase() === "s" && ev.shiftKey) { ev.preventDefault(); saveAs(); return; }
  if (mod && k.toLowerCase() === "o") { ev.preventDefault(); openFile(); return; }
  if (k === "Delete" || k === "Backspace") { if (S.sel.length) { ev.preventDefault(); deleteSel(); } return; }
  if (k === "Escape") { if (poly) { poly = null; setTool("select"); renderOverlay(); return; } S.crop = null; S.sel = []; if (S.picks.length) { S.picks = []; renderThumbs(); } setTool("select"); renderOverlay(); renderSide(); return; }
  if (k === "Enter" && S.crop) { S.crop = null; renderOverlay(); return; }
  if (k === "Enter" && poly) { finishPolygon(); return; }
  if (k === "Enter" && S.sel.length === 1) { const o = selObjs()[0]; if (o.text) { ev.preventDefault(); enterEdit(o.id); } return; }
  const step = ev.shiftKey ? IN / 10 : IN / 100;
  const arrows = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] };
  if (arrows[k] && S.sel.length) { ev.preventDefault(); nudge(...arrows[k]); return; }
  if (!S.sel.length && (k === "ArrowDown" || k === "PageDown" || k === "ArrowUp" || k === "PageUp")) {
    const i = S.deck.slides.findIndex((s) => s.uid === S.cur) + (k === "ArrowDown" || k === "PageDown" ? 1 : -1);
    if (S.deck.slides[i]) gotoSlide(S.deck.slides[i].uid);
    ev.preventDefault();
    return;
  }
  if (!mod && k === "v") setTool("select");
  if (!mod && k === "t") setTool("text");
  if (!mod && k === "r") setTool("rect");
  if (!mod && k === "o") setTool("ellipse");
  if (!mod && k === "l") setTool("arrow");
}

// ── Slides ────────────────────────────────────────────────────────────────
/** Keys go to the slide list after a click there, to objects after a click on the canvas. */
function setFocus(where) {
  S.focus = where;
  $("#thumbs").classList.toggle("focus", where === "slides");
}
/** Slide-list keys: copy / cut / paste / duplicate / delete slides, Enter = new slide. */
function slideKey(ev, mod, k) {
  const key = k.toLowerCase();
  if (mod && key === "c") { ev.preventDefault(); copySlide(); return true; }
  if (mod && key === "x") { ev.preventDefault(); copySlide(); delSlide(); return true; }
  if (mod && key === "v" && S.clip?.slides) { ev.preventDefault(); pasteSlides(); return true; }
  if (mod && key === "d") { ev.preventDefault(); dupSlide(); return true; }
  if (!mod && k === "Enter") { ev.preventDefault(); addSlide(); return true; }
  if (!mod && (k === "Delete" || k === "Backspace")) { ev.preventDefault(); delSlide(); return true; }
  if (!mod && (k === "ArrowDown" || k === "ArrowUp" || k === "PageDown" || k === "PageUp")) {
    const i = S.deck.slides.findIndex((x) => x.uid === S.cur) + (k === "ArrowDown" || k === "PageDown" ? 1 : -1);
    if (S.deck.slides[i]) gotoSlide(S.deck.slides[i].uid);
    ev.preventDefault();
    return true;
  }
  return false;
}
function copySlide() {
  const sl = slide();
  if (!sl) return;
  S.clip = { slides: [clone(sl)] };
  toast("已複製投影片");
}
async function pasteSlides() {
  const i = S.deck.slides.findIndex((x) => x.uid === S.cur);
  const copies = S.clip.slides.map((sl) => ({ ...clone(sl), uid: nextUid() }));
  await commit(copies.map((c, n) => ({ op: "insert_slide", index: i + 1 + n, slide: c })), "貼上投影片");
  gotoSlide(copies.at(-1).uid);
}
function gotoSlide(uid) {
  if (document.activeElement === $("#notes")) $("#notes").blur(); // commits the notes of the slide they belong to
  flushNudge();
  if (S.editing || S.editingCell) exitEdit();
  S.cur = uid;
  S.sel = [];
  S.picks = [];
  S.crop = null;
  dupChain = null;
  const u = new URL(location.href);
  u.searchParams.set("s", uid);
  history.replaceState(null, "", u);
  renderAll();
  window.LoreShell?.focus?.now?.(); // L-Echo: the current slide changed
  $(`.thumb[data-uid="${uid}"]`)?.scrollIntoView({ block: "nearest" });
}
async function addSlide() {
  // the deck's default arrangement for content pages, laid out right away (00 版型)
  await addArrangedSlide("content");
}
function nextUid() {
  let n = S.deck.next_uid ?? 1;
  for (const s of S.deck.slides) { const m = /^s(\d+)$/.exec(s.uid); if (m) n = Math.max(n, +m[1] + 1); }
  S.deck.next_uid = n + 1;
  return `s${n}`;
}
async function dupSlide(uid) {
  const id = typeof uid === "string" ? uid : S.cur;
  const sl = S.deck.slides.find((s) => s.uid === id);
  if (!sl) return;
  const copy = clone(sl);
  copy.uid = nextUid();
  const i = S.deck.slides.indexOf(sl);
  await commit([{ op: "insert_slide", index: i + 1, slide: copy }], "複製投影片");
  gotoSlide(copy.uid);
}
async function delSlide(uid) {
  if (S.deck.slides.length <= 1) return toast("至少要留一頁", true);
  const id = typeof uid === "string" ? uid : S.cur;
  const i = S.deck.slides.findIndex((s) => s.uid === id);
  if (i < 0) return;
  if (id === S.cur) S.cur = S.deck.slides[i + 1]?.uid ?? S.deck.slides[i - 1].uid;
  await commit([{ op: "delete_slide", slide: id }], "刪除投影片");
}
async function hideSlide(uid) {
  const id = typeof uid === "string" ? uid : S.cur;
  const sl = S.deck.slides.find((s) => s.uid === id);
  if (!sl) return;
  await commit([{ op: "set_slide", slide: sl.uid, path: "/hidden", value: !sl.hidden }], sl.hidden ? "顯示投影片" : "隱藏投影片");
}

function wireSorter() {
  const box = $("#thumbs");
  box.addEventListener("click", (e) => {
    const t = e.target.closest(".thumb");
    setFocus("slides");
    if (!t) return;
    // ⌘ / Shift click: also selected for a hand-off; the open slide stays (the buttons, keys and drag act on it alone)
    if (e.metaKey || e.ctrlKey || e.shiftKey) { S.picks = pickSlides(S.deck.slides.map((s) => s.uid), S.cur, S.picks, t.dataset.uid, e.shiftKey); renderThumbs(); }
    else gotoSlide(t.dataset.uid);
  });
  box.addEventListener("contextmenu", (e) => {
    const t = e.target.closest(".thumb");
    if (!t) return;
    e.preventDefault();
    const uid = t.dataset.uid;
    const sl = S.deck.slides.find((s) => s.uid === uid);
    if (!sl) return;
    setFocus("slides");
    const set = [S.cur, ...S.picks].filter((u) => S.deck.slides.some((s) => s.uid === u));
    LoreShell.menu({ x: e.clientX, y: e.clientY }, [
      { icon: "dup", label: "再製投影片", kbd: "⌘D", run: () => dupSlide(uid) },
      { icon: sl.hidden ? "eye" : "eyeOff", label: sl.hidden ? "顯示投影片" : "隱藏投影片", run: () => hideSlide(uid) },
      { icon: "trash", label: "刪除投影片", kbd: "⌫", disabled: S.deck.slides.length <= 1, run: () => delSlide(uid) },
      "-",
      handItem(set.includes(uid) ? set : [uid]),
    ]);
  });
  let dragUid = null;
  box.addEventListener("dragstart", (e) => { dragUid = e.target.closest(".thumb")?.dataset.uid; e.dataTransfer.effectAllowed = "move"; });
  box.addEventListener("dragover", (e) => {
    e.preventDefault();
    $$(".thumb", box).forEach((t) => t.classList.remove("drop-before"));
    e.target.closest(".thumb")?.classList.add("drop-before");
  });
  box.addEventListener("drop", async (e) => {
    e.preventDefault();
    const t = e.target.closest(".thumb");
    $$(".thumb", box).forEach((x) => x.classList.remove("drop-before"));
    if (!t || !dragUid || t.dataset.uid === dragUid) return;
    const from = S.deck.slides.findIndex((s) => s.uid === dragUid);
    let to = S.deck.slides.findIndex((s) => s.uid === t.dataset.uid);
    if (from < to) to -= 1;
    await commit([{ op: "move_slide", slide: dragUid, index: to }], "移動投影片");
  });
}

// ── Images ────────────────────────────────────────────────────────────────
async function insertImageFile(file) {
  const ext = (file.name.split(".").pop() || "png").toLowerCase();
  try {
    const r = await api(`${deckApi("/assets")}?ext=${encodeURIComponent(ext)}`, { body: await file.arrayBuffer(), raw: true });
    const img = new Image();
    img.src = ctxFor(slide()).assetUrl(r.asset);
    await img.decode();
    const maxW = S.deck.size.w * 0.6, maxH = S.deck.size.h * 0.6;
    let w = img.naturalWidth * EMU, h = img.naturalHeight * EMU;
    const k = Math.min(1, maxW / w, maxH / h);
    w *= k; h *= k;
    const [x, y] = freeSpot(Math.round((S.deck.size.w - w) / 2), Math.round((S.deck.size.h - h) / 2), w, h);
    const f = { x, y, w: Math.round(w), h: Math.round(h) };
    await insertObj({ ...baseObj("picture", f, file.name), asset: r.asset, crop: { l: 0, t: 0, r: 0, b: 0 }, alpha: 1, clip: "rect" }, "插入圖片");
  } catch (e) { toast(e.message, true); }
}

// ── Boot ──────────────────────────────────────────────────────────────────
// Fonts the deck names that this machine lacks: a chip in the top bar, a list
// on click (what each one becomes), closed by Esc or a click elsewhere.
function showFonts(list) {
  const chip = fontChip, pop = $("#fontPop");
  const off = (list ?? []).filter((f) => f.how === "substitute" || f.how === "missing");
  pop.hidden = true;
  chip.setAttribute("aria-expanded", "false");
  if (!off.length) { chip.remove(); return; }
  shell.slots.lead.append(chip);
  const missing = off.filter((f) => f.how === "missing").length;
  chip.textContent = `字型代替 ${off.length}`;
  chip.title = "這份簡報用到的字型，這台電腦有些沒有；點開看用什麼代替";
  chip.classList.toggle("warn", missing > 0); // substitutes alone are no warning, only a missing font is
  chip.classList.toggle("err", missing > 0);
  pop.textContent = "";
  const head = document.createElement("p");
  head.className = "muted";
  head.textContent = "這台電腦沒有下列字型，畫面與 PDF 用右邊的字代替；字寬不同時換行可能和 PowerPoint 不一樣。規則可以寫在 private/shared/fonts.toml 的 [fallback]，字型檔可以放在 private/shared/fonts/。";
  pop.append(head);
  const ul = document.createElement("ul");
  for (const f of off) {
    const li = document.createElement("li");
    const a = document.createElement("span"); a.className = "fname"; a.textContent = f.name; a.title = f.name;
    const arrow = document.createElement("span"); arrow.className = "muted"; arrow.textContent = "→";
    const b = document.createElement("span"); b.className = "fname" + (f.used ? "" : " err"); b.textContent = f.used ?? "找不到，用系統預設字"; b.title = (f.chain ?? []).join("、");
    li.append(a, arrow, b);
    ul.append(li);
  }
  pop.append(ul);
}

async function openDeck(name, { polish = false } = {}) {
  if (S.name && S.name !== name) { clearTimeout(FILE.timer); flushFileOnLeave(); }
  const r = await api(`/api/decks/${encodeURIComponent(name)}`);
  SC.addFontStacks(r.font_stacks);
  showFonts(r.fonts);
  S.name = r.name;
  S.deck = r.deck;
  S.style = r.style;
  S.backdrops = r.backdrops;
  S.status = r.status;
  const want = new URL(location.href).searchParams.get("s");
  S.cur = S.deck.slides.some((s) => s.uid === want) ? want : S.deck.slides[0]?.uid;
  S.arr = null;
  loadArrangements().then(() => { renderSide(); renderGuides(); }).catch(() => {});
  S.sel = [];
  dupChain = null;
  shell.setName(name);
  shell.home(false);
  shell.editing(true);
  document.title = `${name} · L-Slide`;
  $("#home").hidden = true;
  document.body.classList.remove("at-home");
  undoButtons();
  FILE.asked = false;
  setFile(r.file);
  renderAll();
  // 排版用字: open right after a 論文報告 job (?polish=1 or { polish: true }), else kept for the AI menu
  const u = new URL(location.href);
  POLISH.open = false;
  loadPolish(name, polish || u.searchParams.get("polish") === "1");
  if (u.searchParams.has("polish")) { u.searchParams.delete("polish"); try { history.replaceState(null, "", u); } catch {} }
  window.LoreShell?.focus?.now?.(); // L-Echo: a deck is open
}
window.openDeck = openDeck;

/** Status bar: position, layout, save state (zoom is set by renderCanvas). */
function statusLine() {
  const sl = slide();
  if (!sl) return;
  $("#stPos").textContent = `${String(slideNo(sl.uid)).padStart(2, "0")} / ${String(S.deck.slides.length).padStart(2, "0")}`;
  $("#stLayout").textContent = sl.layout ?? "";
}

// ── Home: 01 開始 (tiles) and 02 最近 (first-slide thumbnails) ─────────────
function goHome() {
  // an edit still inside the autosave delay goes to the file now
  clearTimeout(FILE.timer);
  flushFileOnLeave();
  const u = new URL(location.href);
  u.search = "";
  history.pushState(null, "", u);
  showHome();
}
function openByName(name) {
  location.search = `?deck=${encodeURIComponent(name)}`;
}

async function showHome() {
  $("#home").hidden = false;
  document.body.classList.add("at-home");
  shell.setName("");
  shell.home(true);
  setFile(null);
  document.title = "L-Slide";
  S.reveal = null;
  S.deck = null;
  window.LoreShell?.focus?.now?.(); // L-Echo: no deck open
  learnToggle(); // 不熟
  renderSide();
  const info = await api("/api/info");
  S.info = info;
  const list = $("#deckList");
  list.textContent = "";
  $("#recentBlock").hidden = !info.decks.length;
  const recent = [...info.decks].sort((a, b) => b.modified - a.modified).slice(0, 8);
  for (const d of recent) {
    const card = document.createElement("button");
    card.className = "deck-card";
    card.innerHTML = `<div class="frame"></div><span class="name"></span><span class="when"></span>`;
    card.querySelector(".name").textContent = d.name;
    card.title = d.name;
    card.querySelector(".when").textContent = shortDate(d.modified);
    card.onclick = () => openByName(d.name);
    list.append(card);
    coverWhenVisible(card.querySelector(".frame"), d.name);
  }
}
function shortDate(sec) {
  const d = new Date(sec * 1000), now = new Date();
  const p = (n) => String(n).padStart(2, "0");
  return d.toDateString() === now.toDateString() ? `${p(d.getHours())}:${p(d.getMinutes())}` : `${d.getFullYear() === now.getFullYear() ? "" : d.getFullYear() + "/"}${p(d.getMonth() + 1)}/${p(d.getDate())}`;
}

/** Render a deck's first slide into `frame` once it scrolls into view. */
const coverSeen = new IntersectionObserver((es) => es.forEach((e) => { if (e.isIntersecting) { coverSeen.unobserve(e.target); drawCover(e.target).catch(() => {}); } }));
function coverWhenVisible(frame, name) { frame.dataset.deck = name; coverSeen.observe(frame); }
async function drawCover(frame) {
  const name = frame.dataset.deck;
  const r = await api(`/api/decks/${encodeURIComponent(name)}`);
  SC.addFontStacks(r.font_stacks);
  const sl = r.deck.slides.find((s) => !s.hidden) ?? r.deck.slides[0];
  if (!sl) return;
  const latex = new Map();
  const node = SC.renderSlide(sl, {
    size: r.deck.size, backdrops: r.backdrops, slideNo: 1,
    assetUrl: (a) => `/api/decks/${encodeURIComponent(name)}/asset?id=${encodeURIComponent(a)}`,
    latex: (omml) => latex.get(omml), needLatex: () => {},
  });
  const W = SC.px(r.deck.size.w);
  node.style.transform = `scale(${frame.clientWidth / W})`;
  frame.append(node);
}

function wireHome() {
  $("#tileNew").onclick = openNewDeck;
  const tile = $("#tileImport");
  tile.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); e.currentTarget.click(); } });
  // desktop: the native dialog gives the real path, so the file is edited where it lives
  tile.addEventListener("click", (e) => { if (S.info?.shell === "desktop" && e.target !== $("#impFile")) { e.preventDefault(); openFile(); } });
  $("#impFile").onchange = (e) => { const f = e.target.files[0]; e.target.value = ""; if (f) importPptx(f); };
  let depth = 0;
  tile.addEventListener("dragenter", (e) => { e.preventDefault(); depth++; tile.classList.add("over"); });
  tile.addEventListener("dragleave", () => { if (--depth <= 0) { depth = 0; tile.classList.remove("over"); } });
  tile.addEventListener("dragover", (e) => e.preventDefault());
  tile.addEventListener("drop", (e) => { e.preventDefault(); depth = 0; tile.classList.remove("over"); const f = e.dataTransfer.files[0]; if (f) importPptx(f); });
  $("#newForm").onsubmit = async (e) => {
    e.preventDefault();
    const style = $("#baseList input:checked")?.value;
    const go = $("#newBtn");
    if (!style || go.disabled) return;
    go.disabled = true;                          // a second click made a second deck
    const name = $("#newName").value.trim() || `簡報 ${shortDate(Date.now() / 1000).replace(":", "")}`;
    try { const r = await api("/api/decks", { body: { name, style } }); openByName(r.name); } catch (x) { toast(x.message, true); } finally { go.disabled = false; }
  };
  $$("dialog .close").forEach((b) => (b.onclick = () => b.closest("dialog").close()));
}
async function importPptx(f) {
  if (!/\.pptx$/i.test(f.name)) { toast("只能匯入 .pptx", true); return; }
  toast(`匯入 ${f.name}…`);
  try {
    const r = await api(`/api/decks/import?name=${encodeURIComponent(f.name.replace(/\.pptx$/i, ""))}`, { body: await f.arrayBuffer(), raw: true });
    openByName(r.name);
  } catch (x) { toast(x.message, true); }
}

/** 新簡報: pick a base (底版) by its preview, name optional. */
function openNewDeck() {
  const box = $("#baseList");
  box.textContent = "";
  const styles = S.info?.style_list ?? (S.info?.styles ?? []).map((id) => ({ id, name: id, previews: 0 }));
  const frames = [];
  styles.forEach((st, i) => {
    const l = document.createElement("label");
    l.className = "base-opt";
    l.title = st.name;
    l.innerHTML = `<input type="radio" name="base"><div class="thumb16"></div><span></span>`;
    const r = l.querySelector("input");
    r.value = st.id;
    r.checked = i === 0;
    l.querySelector("span").textContent = st.name;
    box.append(l);
    frames.push([l.querySelector(".thumb16"), st.id]);
  });
  $("#newBtn").disabled = !styles.length;
  $("#newName").value = "";
  $("#dlgNew").showModal();
  const scrollRoot = box.closest(".np-body");
  for (const [frame, id] of frames) observeStyleCover(frame, id, scrollRoot);
  $("#newName").focus();
}

/** Style sample cache (`styleId -> Promise<sample>`) shared across 新簡報, 論文報告 and 微調. */
const styleSampleCache = new Map();
function getStyleSample(id) {
  let p = styleSampleCache.get(id);
  if (!p) {
    p = api(`/api/styles/${encodeURIComponent(id)}/sample`).catch((e) => {
      styleSampleCache.delete(id);
      throw e;
    });
    styleSampleCache.set(id, p);
  }
  return p;
}

/** Lazy-load style cover thumbnails per scroll container via IntersectionObserver. */
const styleCoverObservers = new WeakMap();
function styleCoverObserver(root) {
  const key = root ?? document;
  let io = styleCoverObservers.get(key);
  if (!io && typeof IntersectionObserver === "function") {
    io = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        io.unobserve(e.target);
        const id = e.target.dataset.styleId;
        if (id) drawStyleCover(e.target, id).catch(() => e.target.classList.add("blank"));
      }
    }, { root: root ?? null, rootMargin: "120px" });
    styleCoverObservers.set(key, io);
  }
  return io;
}
function observeStyleCover(frame, id, root = null) {
  frame.dataset.styleId = id;
  const io = styleCoverObserver(root);
  if (io) io.observe(frame);
  else drawStyleCover(frame, id).catch(() => frame.classList.add("blank"));
}
window.observeStyleCover = observeStyleCover;

/** A style's cover page, rendered like a slide (layout background, starter objects). */
async function drawStyleCover(frame, id) {
  const r = await getStyleSample(id);
  const sl = r.slides?.[0];
  if (!sl) return;
  const node = SC.renderSlide(sl, {
    size: r.size, backdrops: r.backdrops, slideNo: 1,
    assetUrl: (a) => `/api/styles/${encodeURIComponent(id)}/asset?id=${encodeURIComponent(a)}`,
    latex: () => undefined, needLatex: () => {},
  });
  const w = frame.clientWidth || 96;
  node.style.transform = `scale(${w / SC.px(r.size.w)})`;
  frame.textContent = "";
  frame.append(node);
}

/** 文件選單: the recent decks (the shell adds the actions and 首頁). */
async function deckRecent() {
  const info = await api("/api/info");
  S.info = info;
  return [...info.decks].sort((a, b) => b.modified - a.modified).slice(0, 10)
    .map((d) => ({ label: d.name, current: d.name === S.name, run: () => { if (d.name !== S.name) openByName(d.name); } }));
}
const exportItems = () => [
  { icon: "download", label: "PPTX", run: async () => { toast("匯出 PPTX…"); try { const r = await api(deckApi("/export"), { body: {} }); exportCard(r.path, r.warning); } catch (e) { toast(e.message, true); } } },
  { icon: "pdf", label: "PDF", run: async () => { toast("產生 PDF…"); try { const r = await api(deckApi("/pdf"), { body: {} }); exportCard(r.path); } catch (e) { toast(e.message, true); } } },
  { icon: "library", label: "歸檔至 Lore 庫", run: fileToVault },
  "-",
  { icon: "printer", label: "列印", run: printDeck },
];
async function fileToVault() {
  if (!S.name) return;
  toast("歸檔至 Lore 庫…");
  try {
    const r = await api(deckApi("/vault/file"), { body: {} });
    document.querySelectorAll('.toast[data-kind="plain"]').forEach((x) => x.close?.());
    const loc = [r.l1, r.l2, r.l3].filter(Boolean).join(" › ");
    const msg = loc ? `已歸檔至 ${loc}` : `已歸檔至 ${r.rel_path || r.path}`;
    const opt = r.move_id ? {
      action: {
        label: "復原",
        run: async () => {
          try {
            await api("/api/vault/undo", { body: { move_id: r.move_id } });
            toast("已復原歸檔");
          } catch (e) {
            toast(e.message, true);
          }
        },
      },
      ms: 10000,
    } : {};
    LoreShell.toast(msg, opt);
  } catch (e) {
    toast(e.message, true);
  }
}
/** 列印: print.html (every visible slide on its own page) in a hidden frame, then the system print dialog. */
function printDeck() {
  $(".print-frame")?.remove();
  toast("準備列印…");
  const f = h("iframe", { class: "print-frame", src: `print.html?deck=${encodeURIComponent(S.name)}&print=1`, "aria-hidden": "true", tabindex: "-1" });
  const end = () => { removeEventListener("message", onMsg); clearTimeout(timer); f.remove(); };
  const onMsg = (e) => {
    if (e.source !== f.contentWindow) return;
    if (e.data?.sc === "print-ready") { $(".toast")?.remove(); f.contentWindow.print(); }
    else if (e.data?.sc === "print-done") end();
  };
  const timer = setTimeout(end, 10 * 60 * 1000);
  addEventListener("message", onMsg);
  document.body.append(f);
}
/** After an export: file name, page count, 在 Finder 顯示 and 開啟. */
function exportCard(path, warning, note) {
  $(".toast")?.remove();
  $(".export-card")?.remove();
  const name = String(path).split(/[\\/]/).pop();
  const pages = S.deck?.slides.filter((s) => !s.hidden).length ?? 0;
  const act = (reveal) => () => api("/api/export/open", { body: { path, reveal } }).catch((e) => toast(e.message, true));
  const card = h("div", { class: "export-card", role: "status" },
    h("div", { class: "ec-main" }, h("b", { class: "ec-name", title: path }, name), h("span", { class: "muted" }, note ?? `${pages} 頁`)),
    warning ? h("div", { class: "ec-warn" }, warning) : null,
    h("div", { class: "ec-actions" },
      h("button", { class: "btn small", onclick: act(true) }, h("span", { "data-icon": "folder" }), "在 Finder 顯示"),
      h("button", { class: "btn small primary", onclick: act(false) }, h("span", { "data-icon": "external" }), "開啟"),
      h("button", { class: "ico small", "data-icon": "x", "aria-label": "關閉", onclick: () => card.remove() })));
  document.body.append(card);
  paintIcons(card);
  setTimeout(() => card.remove(), warning ? 20000 : 12000);
}

// ── 對照表: the deck's notation registry (shared <notation-panel>) ──────
const NT = { lines: {}, timer: 0 };
async function openNotation() {
  const r = await api(deckApi("/notation"));
  showNotation(r);
  $("#dlgNotation").showModal();
}
function showNotation(r) {
  const p = $("#ntPanel");
  NT.lines = r.lines ?? {};
  p.notation = r.notation;
  p.report = r.report;
}
function wireNotation() {
  const p = $("#ntPanel");
  const save = () => {
    clearTimeout(NT.timer);
    $("#ntState").hidden = false;
    $("#ntState").textContent = "未儲存";
    NT.timer = setTimeout(async () => {
      try {
        const r = await api(deckApi("/notation"), { method: "PUT", body: p.notation });
        NT.lines = r.lines ?? {};
        p.report = r.report;
        $("#ntState").textContent = "已儲存";
      } catch (e) { toast(e.message, true); }
    }, 500);
  };
  // an edited global row becomes the deck's own (the global file is never written here)
  p.addEventListener("notation-change", (e) => { if (e.detail.entry?.origin === "global") e.detail.entry.origin = "document"; });
  for (const ev of ["notation-change", "notation-add", "notation-delete"]) p.addEventListener(ev, save);
  p.addEventListener("notation-jump", (e) => {
    const at = NT.lines[e.detail.file]?.[(e.detail.line ?? 1) - 1];
    if (!at) return;
    $("#dlgNotation").close();
    gotoSlide(at[0]);
    S.sel = [at[1]];
    setFocus("canvas");
    renderOverlay();
    renderSide();
  });
  $("#ntExtract").onclick = async () => {
    try {
      const r = await api(deckApi("/notation/extract"), { body: {} });
      showNotation(r);
      toast(r.added ? `新增 ${r.added} 筆` : "沒有新的");
    } catch (e) { toast(e.message, true); }
  };
}

// ── Gear → 一般: where the files are and what the machine has (外觀 is the shell's) ──
async function buildGeneral(el) {
  if (!S.info) { try { S.info = await api("/api/info"); } catch {} }
  const i = S.info;
  if (!i) { el.append(h("div", { class: "set-empty" }, "—")); return; }
  const row = (k, v, ok = true) => h("div", { class: "set-row" }, h("span", { class: "k" }, k), h("span", { class: "v mono" + (ok ? "" : " no"), title: v }, v));
  el.append(h("div", { class: "set-sec" }, h("div", { class: "set-label" }, "路徑"), row("資料夾", i.workspace), row("簡報", i.decks_dir)),
    h("div", { class: "set-sec" }, h("div", { class: "set-label" }, "工具"),
      row("pandoc", i.pandoc ? "✓" : "✗  brew install pandoc", !!i.pandoc), row("Chrome", i.chrome ? "✓" : "✗  Google Chrome", !!i.chrome)));
}

/** ⌘S: the bound file now (not after the pause), else the server copy. */
async function saveNow() {
  if (S.editing || S.editingCell) await exitEdit();
  flushNudge();
  if (S.file) { await writeFile(); toast("已儲存"); return; }
  api(deckApi("/save"), { body: {} }).then(() => { toast("已儲存"); window.SCResearch?.reportProgress?.(); }).catch((e) => toast(e.message, true));
}

/** Reverse-invoke independent L-Echo with current deck/slide context (`LoreShell.focus.invoke`). */
async function invokeEcho(fn, prompt) {
  const invoke = window.LoreShell?.focus?.invoke ?? window.LoreFocus?.invoke;
  if (typeof invoke !== "function") { toast("L-Echo 介面尚未就緒", true); return null; }
  const r = await invoke({
    ...(fn ? { function: fn } : {}),
    ...(prompt ? { prompt } : {}),
    launch: true,
  });
  if (r?.ok) toast("已交給 L-Echo");
  return r;
}

/** 從資料夾匯入／建立…: open/import a .pptx folder, run todeck on a LaTeX paper or media/GIF folder, or create a blank deck via POST /api/decks/from-folder. */
function openFromFolder() {
  LoreShell.form({
    title: "從資料夾匯入／建立",
    build(body) {
      const pathIn = h("input", {
        class: "set-input",
        id: "scFolderPath",
        placeholder: "~/Downloads/talk 或含 .pptx／論文／圖片素材的資料夾",
        spellcheck: "false",
        autocomplete: "off",
      });
      const modeSel = h("select", { class: "set-input", id: "scFolderMode" },
        h("option", { value: "" }, "自動判斷（.pptx／論文／素材資料夾）"),
        h("option", { value: "review" }, "先微調大綱與版型"),
        h("option", { value: "direct" }, "直接生成"),
        h("option", { value: "import" }, "匯入 .pptx 副本至工作區"),
        h("option", { value: "create" }, "建立空白簡報"),
      );
      const briefIn = h("textarea", {
        class: "set-input",
        id: "scFolderBrief",
        rows: "2",
        placeholder: "主題、對象或想強調的重點（選填）",
        style: "resize:vertical;min-height:48px",
      });
      const countIn = h("input", {
        class: "set-input",
        id: "scFolderCount",
        type: "number",
        min: "1",
        max: "100",
        step: "1",
        placeholder: "自動",
      });
      const nameIn = h("input", {
        class: "set-input",
        id: "scFolderName",
        placeholder: "留空自動使用檔案或資料夾名稱",
        autocomplete: "off",
      });
      const genFields = h("div", { id: "scFolderGenFields", style: "display:grid;gap:10px" },
        h("label", { class: "field" }, h("span", {}, "簡報說明 / 主題（選填）"), briefIn),
        h("label", { class: "field" }, h("span", {}, "頁數（選填）"), countIn),
      );
      const syncGenFields = () => {
        genFields.hidden = modeSel.value === "import" || modeSel.value === "create";
      };
      modeSel.addEventListener("change", syncGenFields);
      syncGenFields();
      const err = h("p", { class: "set-err", id: "scFolderErr", role: "alert" });
      body.append(
        h("label", { class: "field" }, h("span", {}, "資料夾或 .pptx 路徑"), pathIn),
        h("label", { class: "field" }, h("span", {}, "方式"), modeSel),
        genFields,
        h("label", { class: "field" }, h("span", {}, "簡報名稱（選填）"), nameIn),
        err,
      );
    },
    actions: [
      { label: "取消" },
      {
        label: "執行",
        primary: true,
        run: async (_dlg, body) => {
          const folderPath = $("#scFolderPath", body).value.trim();
          const modeVal = $("#scFolderMode", body).value;
          const brief = $("#scFolderBrief", body).value.trim();
          const countRaw = $("#scFolderCount", body).value.trim();
          const name = $("#scFolderName", body).value.trim();
          const err = $("#scFolderErr", body);
          err.textContent = "";
          if (!folderPath) {
            err.textContent = "請輸入資料夾或檔案路徑";
            $("#scFolderPath", body).focus();
            return false;
          }
          try {
            const payload = { folder_path: folderPath };
            if (modeVal === "import" || modeVal === "create") {
              payload.mode = modeVal;
            } else if (modeVal === "review" || modeVal === "direct") {
              payload.todeck_mode = modeVal;
            }
            if (modeVal !== "import" && modeVal !== "create") {
              if (brief) payload.brief = brief;
              if (countRaw) {
                const n = Number.parseInt(countRaw, 10);
                if (!Number.isFinite(n) || n < 1 || n > 100) {
                  err.textContent = "頁數請輸入 1 到 100 之間的整數";
                  $("#scFolderCount", body).focus();
                  return false;
                }
                payload.slide_count = n;
              }
            }
            if (name) payload.name = name;
            const r = await api("/api/decks/from-folder", { body: payload });
            if (r?.action === "todeck_job") {
              const jid = r.job || r.id;
              if (jid && typeof TDJ !== "undefined" && TDJ.open) TDJ.open(jid);
              toast("已開始從資料夾建立簡報");
            } else if (r?.name) {
              openByName(r.name);
              toast(r.action === "imported_pptx" ? `已匯入「${r.name}」` : r.action === "created_deck" ? `已建立「${r.name}」` : `已開啟「${r.name}」`);
            }
          } catch (e) {
            err.textContent = e.message || "無法開啟資料夾";
            return false;
          }
        },
      },
    ],
  });
}

let shell, fontChip;
/** The top bar, gear, drawers, ⌘F / ⌘S / ⌘, — the shared Lore shell (commons/ui/shell.js). */
function mountShell() {
  shell = LoreShell.mount({
    app: "sc", resize: { left: "#sorter", right: "#side", defaults: { left: 248, right: 300 } }, brand: "L/SLIDE", home: goHome, host: $("header.top"),
    picker: { icon: "cards", name: "", recent: deckRecent, actions: [
      { icon: "folder", label: "開啟…", kbd: "⌘O", run: openFile },
      { icon: "layers", label: "從資料夾匯入／建立…", run: openFromFolder },
      { icon: "link", label: "連結 L-Chron 專案…", run: () => window.SCResearch?.openBindings?.(), get disabled() { return !S.name; } },
      { icon: "save", label: "另存新檔…", kbd: "⇧⌘S", run: saveAs },
      { icon: "plus", label: "新簡報", run: openNewDeck },
    ] },
    primary: [
      { id: "actShow", icon: "play", label: "放映 ⌘↵", menu: [
        { icon: "play", label: "從這頁放映", run: () => startShow(true) },
        { icon: "refresh", label: "從頭放映", run: () => startShow(false) },
        { icon: "panel", label: "簡報者檢視（延伸螢幕）", run: () => startShow(true, "presenter") },
      ] },
      { id: "insPaper", icon: "news", label: "論文", pressed: false, run: () => rdToggle() },
    ],
    // 流程圖: the shared lore-flow editor (figflow.js), the same as the toolbar button
    ai: { icon: "spark", label: "AI", menu: [
      { icon: "check", label: "排版用字", run: () => openPolish() },
      { icon: "graph", label: "流程圖", run: () => window.SCFlow?.create() },
      "-",
      { icon: "spark", label: "喚起 L-Echo", run: () => invokeEcho() },
      { icon: "file", label: "Echo 寫講者備註", run: () => invokeEcho("notes"), get disabled() { return !S.deck || !S.cur; } },
      { icon: "layers", label: "Echo 拆成重點", run: () => invokeEcho("cards"), get disabled() { return !S.deck || !S.cur; } },
    ] },
    notation: openNotation,
    export: exportItems(),
    undo: { undo, redo },
    drawers: { left: "#sorter", leftLabel: "投影片", leftIcon: "cards", right: "#side", rightLabel: "面板" },
    search: () => openFind(), // find.js loads after this file
    save: saveNow,
    general: buildGeneral,
    keys: [
      { label: "放映（從這頁）", keys: "⌘↵" }, { label: "從頭放映", keys: "⇧⌘↵" },
      { label: "開啟", keys: "⌘O" }, { label: "另存新檔", keys: "⇧⌘S" },
      { label: "複製", keys: "⌘C" }, { label: "剪下", keys: "⌘X" }, { label: "貼上", keys: "⌘V" }, { label: "複製物件", keys: "⌘D" }, { label: "全選", keys: "⌘A" },
      { label: "粗體", keys: "⌘B" }, { label: "斜體", keys: "⌘I" }, { label: "底線", keys: "⌘U" },
      { label: "群組", keys: "⌘G" }, { label: "取消群組", keys: "⇧⌘G" },
      { label: "上移一層", keys: "⌘]" }, { label: "下移一層", keys: "⌘[" }, { label: "移到最上層", keys: "⇧⌘]" }, { label: "移到最下層", keys: "⇧⌘[" },
      { label: "微移", keys: "← ↑ ↓ →" }, { label: "刪除", keys: "⌫" }, { label: "取消選取", keys: "Esc" },
      { label: "上一張／下一張", keys: "↑ ↓" }, { label: "編輯文字", keys: "↵" },
      { label: "切換物件", keys: "Tab" }, { label: "拖曳再製", keys: "⌥拖曳" },
    ],
  });
  // fonts this machine lacks: a chip beside the name (shown by showFonts), the list in a popover
  const chip = fontChip = h("button", { type: "button", class: "chip", id: "fontChip", "aria-haspopup": "true", "aria-expanded": "false" });
  chip.onclick = (e) => {
    e.stopPropagation();
    const pop = $("#fontPop"), open = pop.hidden;
    pop.hidden = !open;
    chip.setAttribute("aria-expanded", String(open));
    if (open) { const r = chip.getBoundingClientRect(); pop.style.top = `${r.bottom + 6}px`; pop.style.left = `${Math.max(8, Math.min(r.left, innerWidth - pop.offsetWidth - 8))}px`; }
  };
  const shut = () => { $("#fontPop").hidden = true; chip.setAttribute("aria-expanded", "false"); };
  document.addEventListener("click", (e) => { if (!e.target.closest("#fontPop")) shut(); });
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("#fontPop").hidden) shut(); });
}

function wire() {
  paintIcons();
  const vp = $("#viewport");
  vp.addEventListener("pointerdown", () => setFocus("canvas"), true);
  vp.addEventListener("pointerdown", onPointerDown);
  vp.addEventListener("pointermove", onPointerMove);
  vp.addEventListener("pointerup", onPointerUp);
  vp.addEventListener("pointercancel", onPointerUp);
  vp.addEventListener("lostpointercapture", e => {
    if (e.target === vp && drag) onPointerUp(e);
  });
  vp.addEventListener("dblclick", onDblClick);
  // Full canvas right-click menu (DeckCraft context_click semantics)
  vp.addEventListener("contextmenu", (e) => {
    if (S.editing || S.editingCell || !slide() || e.altKey || e.shiftKey) return;
    e.preventDefault();
    setFocus("canvas");
    const oel = topObjEl(e.target);
    if (oel) {
      const id = +oel.dataset.id;
      if (!S.sel.includes(id)) {
        S.sel = [id];
        if (S.crop && S.crop !== id) S.crop = null;
        renderOverlay();
        renderSide();
      }
      const objs = selObjs();
      const one = objs.length === 1 ? objs[0] : null;
      const top = [];
      if (one?.type === "group" && one.data?.lore_flow) {
        top.push({ icon: "graph", label: "編輯流程圖", run: () => window.SCFlow?.reedit(one) });
      } else if (one?.type === "picture" && window.SCPlot?.isPlot?.(one)) {
        top.push({ icon: "chart", label: "編輯圖表", run: () => window.SCPlot.reedit(one) });
      }
      if (one?.equation) {
        top.push({ icon: "sigma", label: "編輯方程式", run: () => openEquation(one) });
      } else if (one && one.text) {
        top.push({ icon: "pen", label: "編輯文字", kbd: "↵", run: () => enterEdit(one.id) });
      }
      if (one?.type === "picture") {
        top.push({ icon: "crop", label: S.crop === one.id ? "完成裁切" : "裁切圖片", run: () => { S.crop = S.crop === one.id ? null : one.id; renderOverlay(); renderSide(); } });
      }
      if (one?.type === "connector") {
        top.push({ icon: "replace", label: "反轉箭頭方向", run: () => reverseConnector(one) });
        if (one.start || one.end) {
          top.push({ icon: "link", label: "解除端點黏著", run: () => commit([setObj(one.id, "/start", null), setObj(one.id, "/end", null)], "解除黏著") });
        }
      }
      const items = [
        ...top,
        ...(top.length ? ["-"] : []),
        { icon: "copy", label: "複製", kbd: "⌘C", run: copySel },
        { icon: "x", label: "剪下", kbd: "⌘X", run: () => { copySel(); deleteSel(); } },
        { icon: "dup", label: "再製", kbd: "⌘D", run: duplicate },
        { icon: "trash", label: "刪除", kbd: "⌫", run: deleteSel },
        "-",
        { icon: "up", label: "上移一層", kbd: "⌘]", run: () => zorder("forward") },
        { icon: "chevron", label: "下移一層", kbd: "⌘[", run: () => zorder("backward") },
        ...(objs.length >= 2 ? [{ icon: "group", label: "群組", kbd: "⌘G", run: group }] : []),
        ...(one?.type === "group" ? [{ icon: "ungroup", label: "取消群組", kbd: "⇧⌘G", run: ungroup }] : []),
      ];
      LoreShell.menu({ x: e.clientX, y: e.clientY }, items);
      return;
    }
    if (S.sel.length || S.crop) {
      S.sel = [];
      S.crop = null;
      renderOverlay();
      renderSide();
    }
    LoreShell.menu({ x: e.clientX, y: e.clientY }, [
      { icon: "copy", label: "貼上", kbd: "⌘V", disabled: !S.clip?.objs?.length, run: () => paste() },
      { icon: "layers", label: "全選", kbd: "⌘A", disabled: !slide().objects.length, run: () => { S.sel = slide().objects.map((o) => o.id); setFocus("canvas"); renderOverlay(); renderSide(); } },
      "-",
      handItem([S.cur]),
    ]);
  });
  addEventListener("blur", () => document.body.classList.remove("dragging"));
  document.addEventListener("keydown", onKey);
  addEventListener("resize", () => { if (S.deck) { renderCanvas(); } });
  $$("[data-tool]").forEach((b) => (b.onclick = () => setTool(b.dataset.tool)));
  $("#toolShape")?.addEventListener("click", (e) => openToolGroupMenu("shape", e.currentTarget));
  $("#toolLine")?.addEventListener("click", (e) => openToolGroupMenu("line", e.currentTarget));
  mountShell();
  $("#actZoomIn").onclick = () => zoomAt(S.zoom * 1.25);
  $("#actZoomOut").onclick = () => zoomAt(S.zoom / 1.25);
  $("#actFit").onclick = () => { S.fit = true; renderCanvas(); };
  wireZoomGestures();
  let rfit; document.addEventListener("lore-resize", () => { clearTimeout(rfit); rfit = setTimeout(() => { if (S.deck && S.fit) renderCanvas(); }, 100); });
  $("#actGrid").onclick = (e) => { S.grid = !S.grid; e.currentTarget.setAttribute("aria-pressed", S.grid); renderCanvas(); };
  $("#actSnap").onclick = (e) => { S.snap = !S.snap; e.currentTarget.setAttribute("aria-pressed", S.snap); };
  $("#zoomChip").onclick = () => { S.fit = true; renderCanvas(); };
  addEventListener("pagehide", flushFileOnLeave);
  watchFile();
  wireNotation();
  wireHome();
  $("#slideAdd").onclick = (e) => openAddSlideMenu(e.currentTarget);
  $("#slideDup").onclick = dupSlide;
  $("#slideDel").onclick = delSlide;
  $("#slideHide").onclick = hideSlide;
  $("#insImage").onclick = () => $("#imgFile").click();
  $("#imgFile").onchange = (e) => {
    const f = e.target.files[0], into = e.target.dataset.slot;
    e.target.value = "";
    delete e.target.dataset.slot;
    if (!f) return;
    const o = into ? findObj(+into) : null;
    if (o) fillImageSlot(o, f); else insertImageFile(f);
  };
  $("#insImage").addEventListener("click", () => delete $("#imgFile").dataset.slot, true);
  $("#insTable").onclick = () => openTableDialog();
  $("#insEq").onclick = () => openEquation(null);
  // 潤飾: the text selection stays while the button is pressed
  $("#insPolish").addEventListener("mousedown", (e) => e.preventDefault());
  $("#insPolish").onclick = (e) => (S.editing ? polishSelection(e.currentTarget) : toast("先在文字框裡選取要潤飾的文字"));
  LorePolish.mount({ doc: () => S.name });
  // L-Echo offers 改這頁 (Mode) / 寫講者備註 (Talk+draft) / 拆成重點 (Talk) while this app is in front
  window.LoreShell?.focus?.({
    doc: () => ({ doc: S.deck ? S.name ?? "" : "", title: S.deck ? S.name ?? "" : "", state: { slide: S.deck ? S.cur ?? "" : "", n: S.deck && S.cur ? slideNo(S.cur) : 0 } }),
    area: () => ({ clear: $("#viewport"), room: $("#side") }),
    acts: {
      page: () => { if (S.deck && S.cur) handPages([S.cur]); },
    },
    onTurn: () => { if (S.deck && S.name) openDeck(S.name, S.cur).catch(() => {}); },
  });
  window.LoreSelection?.watch({ gather: selectionPayload, apply: (after) => (sentAnchor ? applyRewrite(sentAnchor, after) : "沒有選取的文字") });
  $("#insComp").onclick = (e) => openComponentMenu(e.currentTarget);
  $("#actReveal").onclick = () => openReveal();
  // notes belong to the slide that was current when the field got focus
  let notesUid = null, notesTimer = null;
  $("#notes").addEventListener("focus", () => (notesUid = S.cur));
  const notesOps = () => {
    clearTimeout(notesTimer);
    const uid = notesUid ?? S.cur, value = $("#notes").value, sl = S.deck?.slides.find((x) => x.uid === uid);
    return sl && value !== (sl.notes ?? "") ? [{ op: "set_slide", slide: uid, path: "/notes", value }] : [];
  };
  const saveNotes = () => commit(notesOps(), "講者備註");
  $("#notes").addEventListener("change", saveNotes);
  // saved while he types: waiting for the field to be left lost the whole note on a reload
  $("#notes").addEventListener("input", () => { clearTimeout(notesTimer); notesTimer = setTimeout(saveNotes, 700); });
  addEventListener("pagehide", () => {
    if (!notesUid || !S.name) return;
    const ops = notesOps();
    if (ops.length) navigator.sendBeacon?.(deckApi("/ops"), new Blob([JSON.stringify({ ops, label: "講者備註" })], { type: "application/json" }));
  });
  $("#notes").addEventListener("blur", () => setTimeout(() => (notesUid = null), 0));
  wireSorter();
  addEventListener("popstate", boot);
  const pane = $("#viewport");
  pane.addEventListener("dragover", (e) => e.preventDefault());
  pane.addEventListener("drop", (e) => {
    e.preventDefault();
    const f = [...e.dataTransfer.files].find((x) => x.type.startsWith("image/"));
    if (!f || !S.deck) return;
    // dropped on an empty image slot: it fills that slot
    const at = topObjEl(document.elementFromPoint(e.clientX, e.clientY));
    const o = at?.classList.contains("slot-empty") && at.dataset.slot === "image" ? findObj(+at.dataset.id) : null;
    if (o) fillImageSlot(o, f); else insertImageFile(f);
  });
}

async function boot() {
  const name = new URL(location.href).searchParams.get("deck");
  try {
    if (!name) { await showHome(); return; }
    await openDeck(name);
    if (new URL(location.href).searchParams.get("audience")) startAudience();
  } catch (e) { toast(e.message, true); await showHome(); }
}

wire();
boot();
