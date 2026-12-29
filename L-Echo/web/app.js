// L-Echo page: the bubble, the open window (configurable character figure + unified conversation),
// memory only. Needs theme.js, icons.js and shell.js (LoreShell) first. No build step.
//
// Server: GET/PUT /api/window, GET/PUT /api/settings, GET /api/characters,
// /api/characters/<id>/avatar/<state> (portrait: the bubble, name tag), /api/characters/<id>/full/<state>
// (full body: the open window; both follow the state's fallback chain), the 人物 tab's PUT/DELETE of
// those, POST /api/characters (+ /import, /<id>/export), POST /api/chat (server-sent events).
// In the desktop app, PUT /api/window { expanded } also resizes the window, and the page
// drags the window itself through Tauri (window.__TAURI__, withGlobalTauri).

"use strict";

const $ = (id) => document.getElementById(id);
const S = {
  desktop: false,
  chars: [],
  states: [],          // the ten states, from the server
  chains: {},          // state → [state, …, "idle"]: what a state without a picture shows
  rev: 0,              // bumped when a picture changes (cache-buster)
  state: "idle",
  timers: { wait: 0, mood: 0 },
  char: null,          // { id, name, avatars, full, figure: { scale, offset_y } }
  msgs: [],            // [{ role, text, app?, app_name?, doc_title? }] — never saved to disk
  curMsgRow: null,     // <li class="msg assistant"> of the active / latest reply
  curMsgEl: null,      // <div class="msg-body"> inside curMsgRow
  lastTurnCtx: null,   // { app, name, title } of the last turn shown in #hist (for switch divider)
  busy: null,          // AbortController of the running reply
  turnSel: null,       // the selection the running turn is about (selected.js), kept for 「改用另一個」
  turnApp: null,       // the function of the app in front the running turn belongs to (infront.js): { function, blank }
  expanded: false,
  figurePos: "top",    // "top" | "left" | "right" | "hidden"
  shell: null,
  models: { chat: "", polish: "", page: "", unrestricted: false, seen: [] },   // the model menu's choices
};

function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  for (const c of kids.flat()) if (c != null) el.append(c);
  return el;
}

async function api(method, path, body) {
  const r = await fetch(path, { method, headers: body ? { "content-type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined, cache: "no-store" });
  const data = await r.json().catch(() => ({}));
  if (!r.ok) { const e = new Error(data.error || `${r.status}`); e.body = data; throw e; }
  return data;
}

const tauriWindow = () => window.__TAURI__?.window?.getCurrentWindow?.() ?? null;

// ── boot (invoked at the end of this file after all top-level consts are initialized) ──
async function boot() {
  mountShell();
  paintIcons();
  wire();
  renderEmptyState();
  try {
    const [health, win] = await Promise.all([api("GET", "/api/health"), api("GET", "/api/window")]);
    S.desktop = !!health.desktop;
    api("GET", "/api/settings").then((s) => {
      S.models = modelsOf(s);
      applyFigurePos(s.figure_position || "top");
      S.chip.paint();
    }).catch(() => {});
    setWinSize(win.w, win.h);
    wireResize();
    await loadCharacters();
    show(!!win.expanded, false);
  } catch (e) {
    show(true, false);
    LoreShell.toast(`無法連到 L-Echo 伺服器：${e.message}`, { err: true });
  }
  window.LoreEchoFind?.start();                  // 搜尋檔案 requests (find.js), after the first show
  window.LoreEchoSel?.start();                   // selected text from another app (selected.js)
  window.LoreEchoPage?.start();                  // a deck's page(s) from another app (page.js)
  window.LoreEchoFocus?.start();                 // the Lore app in front and its functions (infront.js)
  window.LoreEchoTasks?.start?.();               // unfinished multi-step tasks (tasks.js)
}

function applyFigurePos(pos) {
  const valid = ["top", "left", "right", "hidden"].includes(pos) ? pos : "top";
  S.figurePos = valid;
  $("win").dataset.figure = valid;
}

function mountShell() {
  S.shell = LoreShell.mount({
    app: "le", brand: "L/ECHO", host: "#win header.top",
    primary: [
      { id: "actChoices", icon: "listUl", label: "功能列表", run: () => toggleChoices() },
      { id: "actNew", icon: "plus", label: "新對話", run: newChat },
    ],
    general: buildGeneral,
    settingsTabs: [{ id: "character", label: "人物", build: buildCharacters }],
    keys: [{ label: "換行", keys: "⇧↵" }, { label: "功能列表：上一個／下一個", keys: "↑ ↓" }],
  });
  const collapse = h("button", { type: "button", class: "ico", id: "actCollapse", "aria-label": "收起 Esc", title: "收起成泡泡" }, h("span", { "data-icon": "chevron" }));
  collapse.addEventListener("click", () => show(false));
  S.shell.el.prepend(collapse);
  window.LoreEchoBell?.mount(S.shell.el);
  const rewriting = () => !!window.LoreEchoSel?.rewriting();
  const paging = () => !!window.LoreEchoPage?.active();
  const slot = () => (paging() ? "page" : rewriting() ? "polish" : "chat");
  S.chip = LoreShell.modelMenu({
    task: () => (slot() === "chat" ? "le-chat" : null), label: "回答用的模型",
    value: () => S.models[slot()],
    onChange: (ref) => saveModels({ [slot()]: ref }),
    google: () => true, kinds: () => (paging() ? ["claude"] : null),
    unrestricted: () => S.models.unrestricted, onUnrestricted: (on) => saveModels({ unrestricted: on }),
    seen: () => S.models.seen, onSeen: (seen) => saveModels({ seen }),
  });
  S.chip.id = "engine";
  window.LorePolish?.mount({ engine: () => S.models.polish || undefined });
  S.shell.slots.lead.append(S.chip);
}

/** The model menu's choices (settings.toml [models]): { chat, polish, page, unrestricted, seen }. */
const modelsOf = (settings) => ({ chat: "", polish: "", page: "", unrestricted: false, seen: [], ...(settings?.models ?? {}) });
async function saveModels(patch) {
  const before = { ...S.models };
  Object.assign(S.models, patch);                // at once in the page, then what the server kept
  try { S.models = modelsOf(await api("PUT", "/api/settings", { models: patch })); }
  catch (e) { S.models = before; throw e; }
}

// ── characters ──────────────────────────────────────────────────
async function loadCharacters() {
  const c = await api("GET", "/api/characters");
  S.chars = c.characters;
  S.states = c.states ?? [];
  S.chains = c.chains ?? {};
  S.char = S.chars.find((x) => x.id === c.current) ?? S.chars[0] ?? null;
  const name = S.char?.name ?? "LoreEcho";
  $("who").textContent = name;
  S.rev++;
  $("nametag").setAttribute("aria-label", `${name}（換人物）`);
  $("bubble").setAttribute("aria-label", `打開 L-Echo（${name}）`);
  const f = S.char?.figure ?? {};
  $("win").style.setProperty("--fig-scale", f.scale ?? 1);
  $("win").style.setProperty("--fig-dy", f.offset_y ?? 0);
  $("figure").classList.toggle("portrait", !(S.char?.full?.length > 0));
  setState("idle");
  window.LoreVoice?.characterChanged(S.char);
  setImg($("bubbleImg"), $("bubbleIcon"), "avatar", "idle");
  for (const st of S.states) for (const kind of ["full", "avatar"]) { const u = picUrl(kind, st); if (u) new Image().src = u; }
}

function picUrl(kind, state) {
  const c = S.char;
  if (!c || !(c.avatars?.length || c.full?.length)) return null;
  return `/api/characters/${encodeURIComponent(c.id)}/${kind}/${state}?v=${S.rev}`;
}

function setImg(img, icon, kind, state) {
  const url = picUrl(kind, state);
  img.hidden = !url; icon.hidden = !!url;
  if (url && img.dataset.src !== url) {
    img.dataset.src = url; img.src = url;
    img.onload = () => { img.style.maxHeight = img.naturalHeight ? `${img.naturalHeight}px` : ""; };
  }
}

function setState(state) {
  S.state = state;
  $("figure").dataset.state = state;
  setImg($("full"), $("fullIcon"), "full", state);
  const url = picUrl("avatar", state);
  $("whoImg").hidden = !url;
  if (url && $("whoImg").dataset.src !== url) { $("whoImg").dataset.src = url; $("whoImg").src = url; }
}

async function whileState(state, work) {
  const before = S.state;
  setState(state);
  try { return await work(); }
  finally { if (S.state === state) setState(S.busy ? "thinking" : before === "listening" ? "idle" : before); }
}

window.LoreEcho = {
  setState,
  whileState,
  messages: () => S.msgs.slice(),
  state: () => S.state,
  busy: () => !!S.busy,
  send: () => send(),
  character: () => S.char,
  reloadCharacters: () => refreshChars(),
  /** Clear stale app-scoped actions/retries when focus switches to another app or document. */
  onFocusSwitch: (prev, next) => {
    const appChanged = (prev?.app ?? "") !== (next?.app ?? "");
    if (!S.busy) { S.turnApp = null; S.turnSel = null; }
    for (const b of document.querySelectorAll("#hist .again")) b.remove();
    if (appChanged) {
      if (!$("choices").hidden) toggleChoices(false);
      window.LoreEchoActions?.escape?.();
      window.LoreEchoOpen?.fresh?.();
    }
  },
  /** The latest assistant <li class="msg assistant"> in #hist (for citations & open offers). */
  activeMsgRow: () => (S.curMsgRow?.isConnected ? S.curMsgRow : null),
  /** A line of Echo's own (a confirmation): in the stream, not a model turn. */
  say: (text) => {
    clearStatusLine();
    addHist("assistant", text);
  },
  /** What he said to a function (not a chat turn): shown in the stream. */
  echoUser: (text) => { addHist("user", text); },
  show: () => { if (!S.expanded) show(true); },
};

function moodOf(text) {
  if (/不確定|不太確定|不太清楚|不一定|我猜|也許|說不準|不知道/.test(text)) return "unsure";
  if (/^(咦|哇|欸|啊)|沒想到|竟然|居然|真的嗎|嚇/.test(text)) return "surprised";
  if (/太好了|恭喜|很棒|答對|沒錯|說得對|成功了|做得好/.test(text)) return "happy";
  return null;
}

function settle(mood) {
  clearTimeout(S.timers.mood);
  setState(mood ?? "idle");
  if (mood) S.timers.mood = setTimeout(() => { if (!S.busy && S.state === mood) setState("idle"); }, 4000);
}

async function switchCharacter(id) {
  if (id === S.char?.id) return;
  try {
    await api("PUT", "/api/settings", { character: id });
    await loadCharacters();
    newChat();
    LoreShell.toast(`換成「${S.char?.name}」`);
  } catch (e) { LoreShell.toast(e.message, { err: true }); }
}

function characterMenu() {
  const items = S.chars.map((c) => ({ label: c.name === c.id ? c.id : `${c.name}（${c.id}）`, current: c.id === S.char?.id, run: () => switchCharacter(c.id) }));
  items.push("-", { icon: "gear", label: "人物設定…", run: () => LoreShell.settings("character") });
  LoreShell.menu($("nametag"), items);
}

// ── 功能列表: choice rows inside #stage ─────────────────────────
function choiceRows() { return [...document.querySelectorAll("#choices .choice")]; }

function toggleChoices(on = $("choices").hidden) {
  $("choices").hidden = !on;
  $("hist").hidden = on || !!document.querySelector("#stage > :is(.act, .find, .pg)");
  $("actChoices")?.setAttribute("aria-pressed", String(on));
  if (on) choiceRows()[0]?.focus();
}

function wireChoices() {
  for (const b of choiceRows()) {
    b.addEventListener("click", () => { toggleChoices(false); if (b.dataset.tool === "collect") window.LoreEchoCollect?.toggle(); else window.LoreEchoActions?.run(b.dataset.tool); });
    b.addEventListener("mouseenter", () => b.focus({ preventScroll: true }));
  }
  $("choices").addEventListener("keydown", (e) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const rows = choiceRows();
    const i = rows.indexOf(document.activeElement);
    rows[(i + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length].focus();
  });
}

// ── the open window's size (300–1000 px, remembered with the bubble's place) ──
const WIN_MIN = 300, WIN_MAX = 1000;
const clampWin = (v) => Math.min(WIN_MAX, Math.max(WIN_MIN, Math.round(v)));
function setWinSize(w, h) {
  const root = document.documentElement.style;
  if (w) root.setProperty("--win-w", `${clampWin(w)}px`);
  if (h) root.setProperty("--win-h", `${clampWin(h)}px`);
}
function wireResize() {
  const win = $("win");
  for (const edge of ["l", "t", "tl"]) win.append(h("div", { class: `grip grip-${edge}`, "data-edge": edge, "aria-hidden": "true" }));
  let drag = null, queued = false;
  const push = () => {
    queued = false;
    if (drag) api("PUT", "/api/window", { w: drag.w, h: drag.h }).catch(() => {});
  };
  win.addEventListener("pointerdown", (e) => {
    const g = e.target.closest?.(".grip");
    if (!g || e.button !== 0) return;
    e.preventDefault();
    g.setPointerCapture(e.pointerId);
    drag = { edge: g.dataset.edge, x: e.screenX, y: e.screenY, w0: win.offsetWidth, h0: win.offsetHeight, w: win.offsetWidth, h: win.offsetHeight };
  });
  win.addEventListener("pointermove", (e) => {
    if (!drag) return;
    if (drag.edge.includes("l")) drag.w = clampWin(drag.w0 - (e.screenX - drag.x));
    if (drag.edge.includes("t")) drag.h = clampWin(drag.h0 - (e.screenY - drag.y));
    setWinSize(drag.w, drag.h);
    if (!queued) { queued = true; requestAnimationFrame(push); }
  });
  const end = () => { if (drag) { push(); drag = null; } };
  win.addEventListener("pointerup", end);
  win.addEventListener("pointercancel", end);
  if (S.desktop) addEventListener("resize", () => { if (S.expanded && !drag) setWinSize(innerWidth, innerHeight); });
}

// ── bubble ⇄ open window (collapsing keeps the continuous conversation) ──
async function show(expanded, save = true) {
  if (!expanded && S.expanded) {
    window.LoreVoice?.reset(true);               // quiet: no voice, the song fades out
    window.LoreEchoFind?.closed();               // closing ends 搜尋檔案
    if (!$("choices").hidden) toggleChoices(false);
    const p = $("win");
    p.classList.remove("opening"); p.classList.add("closing");
    await new Promise((r) => setTimeout(r, matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 120));
    p.classList.remove("closing");
  }
  S.expanded = expanded;
  if (save) {
    try { await api("PUT", "/api/window", { expanded }); }
    catch (e) { if (expanded) LoreShell.toast(e.message, { err: true }); }
  }
  $("win").hidden = !expanded;
  $("bubble").hidden = expanded;
  if (expanded) {
    S.chip?.refresh();
    const p = $("win");
    p.classList.remove("closing"); p.classList.add("opening");
    setTimeout(() => p.classList.remove("opening"), 200);
    $("text").focus();
    scrollDown();
    window.LoreVoice?.opened?.();
  }
}

function wire() {
  const b = $("bubble");
  let down = null;
  b.addEventListener("pointerdown", (e) => { if (e.button === 0) down = { x: e.screenX, y: e.screenY, dragged: false }; });
  b.addEventListener("pointermove", (e) => {
    if (!down || down.dragged || Math.hypot(e.screenX - down.x, e.screenY - down.y) < 4) return;
    const w = tauriWindow();
    if (w) { down.dragged = true; w.startDragging().catch(() => {}); }
  });
  b.addEventListener("pointerup", () => { if (down && !down.dragged) show(true); down = null; });
  b.addEventListener("click", (e) => { if (e.detail === 0) show(true); });

  $("nametag").addEventListener("click", characterMenu);
  wireChoices();
  $("form").addEventListener("submit", (e) => { e.preventDefault(); send(); });
  $("send").addEventListener("click", (e) => {
    if (!S.busy) return;
    e.preventDefault();
    S.busy.stopped = true; S.busy.abort();
  });
  const t = $("text");
  t.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); send(); }
  });
  t.addEventListener("input", grow);
  t.addEventListener("input", () => { if (!S.busy) setState(t.value.trim() ? "listening" : "idle"); });
  t.addEventListener("blur", () => { if (!S.busy && S.state === "listening") setState("idle"); });
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape" || !S.expanded || document.querySelector("dialog[open]") || document.querySelector(".menu, .ask")) return;
    e.preventDefault();
    if (window.LoreVoice?.escape()) return;
    if (window.LoreEchoPage?.escape()) return;
    if (window.LoreEchoFind?.escape()) return;
    if (window.LoreEchoFocus?.escape()) return;
    if (window.LoreEchoSel?.escape()) return;
    if (window.LoreEchoActions?.escape()) return;
    if (!$("choices").hidden) { toggleChoices(false); $("text").focus(); }
    else show(false);
  });
}

/** While an answer is on its way the send button stops it: there was no way out of a slow answer. */
function sendButton() {
  const b = $("send"), on = !!S.busy;
  b.disabled = false;
  b.setAttribute("aria-label", on ? "停止" : "送出 ↵");
  b.replaceChildren(h("span", { "data-icon": on ? "square" : "send" }));
  paintIcons(b);
  window.LoreEchoFocus?.refresh?.();
}

function grow() {
  const t = $("text");
  t.style.height = "auto";
  t.style.height = `${Math.min(t.scrollHeight + t.offsetHeight - t.clientHeight, 120)}px`;   // with its border, or a scrollbar stands in one line
}

// ── unified single-stream conversation ──────────────────────────
// What to say when nothing was said yet: sentences L-Echo really answers, by the app in front. One that ends in a space waits for the rest.
const OPENERS = {
  "": ["考我今天到期的卡", "今天有什麼快到期", "幫我找檔案 "],
  kb: ["考我今天到期的卡", "抽三張卡複習", "有哪些卡關於 "],
  ch: ["今天有什麼快到期", "下一步要做什麼"],
  ls: ["幫我找檔案 "],
};

function renderEmptyState() {
  const hist = $("hist");
  if (hist.children.length && !$("histEmpty")) return;
  $("histEmpty")?.remove();
  const cur = window.LoreEchoFocus?.current?.() ?? null;
  const say = cur?.functions?.length ? [] : OPENERS[cur?.app ?? ""] ?? OPENERS[""];   // an app with its own functions already shows them below
  hist.append(h("li", { class: "hist-empty", id: "histEmpty" }, say.length
    ? say.map((t) => h("button", { type: "button", class: "btn", onclick: () => { $("text").value = t; grow(); $("text").focus(); if (!t.endsWith(" ")) send(); } }, t.trim() + (t.endsWith(" ") ? "…" : "")))
    : `問我${cur.title ? `「${cur.title}」` : cur.name}的事，或按下面的功能`));
}

function clearEmptyState() {
  $("histEmpty")?.remove();
}

function scrollDown() {
  const m = $("hist");
  if (m) m.scrollTop = m.scrollHeight;
}

function clearStatusLine() {
  const s = $("statusLine");
  if (!s) return;
  s.textContent = "";
  s.className = "status-line";
  s.hidden = true;
}

function setStatusLine(text, look = "") {
  const s = $("statusLine");
  if (!s) return null;
  s.className = `status-line ${look}`.trim();
  s.textContent = text;
  s.hidden = !text;
  return s;
}

/** Add a message bubble to the unified #hist stream. Returns the inner `.msg-body`. */
function addHist(role, text, look = "") {
  clearEmptyState();
  const body = h("div", { class: `msg-body ${look}`.trim() }, text);
  if (role === "assistant") body.setAttribute("aria-live", "polite");
  const li = h("li", { class: `msg ${role}` }, body);
  $("hist").append(li);
  if (role === "assistant") {
    S.curMsgRow = li;
    S.curMsgEl = body;
  }
  scrollDown();
  return body;
}

/** Insert a subtle divider when switching to a different Lore app mid-conversation. */
function maybeAddSwitchDivider(ctx) {
  if (!S.msgs.length) { S.lastTurnCtx = ctx; return; }
  const prev = S.lastTurnCtx;
  const prevKey = prev ? `${prev.app || ""}:${prev.doc || ""}` : "";
  const nextKey = ctx ? `${ctx.app || ""}:${ctx.doc || ""}` : "";
  if (prevKey !== nextKey) {
    const label = ctx?.name
      ? (ctx.title ? `切換至 ${ctx.name} · ${ctx.title}` : `切換至 ${ctx.name}`)
      : "切換至自由對話";
    clearEmptyState();
    $("hist").append(h("li", { class: "msg ctx-switch", "aria-hidden": "true" }, h("span", {}, label)));
    scrollDown();
  }
  S.lastTurnCtx = ctx;
}

/** Update the active assistant bubble (streaming / voice follow), or transient status bar when an
 *  overlay panel (find.js / page.js) currently hides #hist. */
function setLine(text, look = "") {
  if ($("hist").hidden) {
    return setStatusLine(text, look);
  }
  clearStatusLine();
  if (S.curMsgEl && S.curMsgEl.isConnected && S.busy) {
    S.curMsgEl.className = `msg-body ${look}`.trim();
    S.curMsgEl.textContent = text;
    scrollDown();
    return S.curMsgEl;
  }
  if (!text) return S.curMsgEl;
  return addHist(look === "err" ? "err" : "assistant", text, look);
}

function newChat() {
  window.LoreVoice?.reset(false);
  S.busy?.abort();
  S.busy = null;
  clearTimeout(S.timers.wait); clearTimeout(S.timers.mood);
  S.msgs = [];
  S.curMsgRow = null;
  S.curMsgEl = null;
  S.lastTurnCtx = null;
  S.turnApp = null;
  S.turnSel = null;
  $("text").value = "";
  grow();
  window.LoreEchoKb?.clear();
  window.LoreEchoOpen?.fresh();
  window.LoreEchoActions?.close();
  window.LoreEchoSel?.end();
  window.LoreEchoPage?.end();
  window.LoreEchoTasks?.reset?.();
  clearStatusLine();
  $("hist").replaceChildren();
  renderEmptyState();
  S.chip.actual("");
  setState("idle");
  sendButton();
  if (S.expanded) $("text").focus();
}

/** `again`: the same question once more, not a new one. `turn`: a function button's own turn
 *  `{function, text, blank}`, which goes straight to that function. */
async function send(engine, again = false, turn = null) {
  if (S.busy) return;
  window.LoreVoice?.beforeSend();
  const fresh = !engine && !again && !turn;
  if (fresh && window.LoreEchoFind?.take($("text").value.trim())) { $("text").value = ""; grow(); return; }
  if (fresh && $("text").value.trim() && await window.LoreEchoActions?.takeChron($("text").value.trim())) { $("text").value = ""; grow(); return; }
  if (fresh && window.LoreEchoCollect?.take($("text").value.trim())) { $("text").value = ""; grow(); return; }
  if (fresh && window.LoreEchoPage?.take()) return;
  const rawInput = $("text").value.trim();
  if (fresh && rawInput && !window.LoreEchoFocus?.hasTake?.() && !window.LoreEchoSel?.active?.() && await window.LoreEchoTasks?.tryPlan?.(rawInput)) return;
  const speak = !!window.LoreVoice?.wantsSpeech();
  const focusCur = window.LoreEchoFocus?.current?.() ?? null;
  const turnMeta = focusCur
    ? { app: focusCur.app, app_name: focusCur.name, doc_title: focusCur.title || "" }
    : { app: "", app_name: "自由對話", doc_title: "" };
  if (!engine && !again) {
    const text = turn?.text ?? $("text").value.trim();
    if (!text) return;
    $("text").value = ""; grow();
    maybeAddSwitchDivider(focusCur ? { app: focusCur.app, name: focusCur.name, doc: focusCur.doc || "", title: focusCur.title || "" } : null);
    S.msgs.push({ role: "user", text, ...turnMeta });
    addHist("user", text);
    S.turnSel = window.LoreEchoSel?.take() ?? null;
    S.turnApp = turn ?? window.LoreEchoFocus?.take() ?? null;
  }
  const ctrl = new AbortController();
  S.busy = ctrl;
  sendButton();
  clearTimeout(S.timers.mood);
  setState("thinking");
  clearTimeout(S.timers.wait);
  S.timers.wait = setTimeout(() => { if (S.busy === ctrl && !reply) setState("waiting"); }, 8000);
  // create the assistant message bubble for this reply right in the unified stream
  for (const b of document.querySelectorAll("#hist .pending")) b.classList.remove("pending");   // its voice was cut: the text is whole
  for (const b of document.querySelectorAll("#hist .again")) b.remove();   // an older one would ask the newest question
  const replyBody = addHist("assistant", "", "pending");
  S.chip.actual("");
  S.chip.busy(true);
  let reply = "", streamed = "";
  let asked = false;
  let draft = false;
  const paintReply = (text, look = "") => {
    replyBody.className = `msg-body ${look}`.trim();
    replyBody.textContent = text;
    scrollDown();
    return replyBody;
  };
  const follow = window.LoreVoice?.follow?.(speak, paintReply) ?? null;
  try {
    const payloadMsgs = S.turnApp?.blank ? [...S.msgs.slice(0, -1), { role: "user", text: "", ...turnMeta }] : S.msgs;
    const r = await fetch("/api/chat", {
      method: "POST", headers: { "content-type": "application/json" }, signal: ctrl.signal,
      body: JSON.stringify({
        messages: payloadMsgs,
        character: S.char?.id,
        engine: engine || (S.models.chat || undefined),
        kb: window.LoreEchoKb?.ask(),
        open: window.LoreEchoOpen?.pending(),
        asked: window.LoreEchoOpen?.asked(),
        speak,
        selection: S.turnSel ?? undefined,
        app: S.turnApp ? { function: S.turnApp.function } : undefined,
      }),
    });
    if (!r.ok || !(r.headers.get("content-type") || "").startsWith("text/event-stream")) {
      const data = await r.json().catch(() => ({}));
      follow?.all();                             // else the voice's empty text is painted over the error
      failed(data.error || `${r.status}`, data.alternative, replyBody);
      return;
    }
    for await (const [ev, data] of events(r.body)) {
      if (ctrl.signal.aborted) return;
      if (ev === "search" || ev === "cards") window.LoreEchoKb?.event(ev, data);
      else if (ev === "files") window.LoreEchoKb?.files(data);
      else if (ev === "open") { asked = true; window.LoreEchoOpen?.event(data); }
      else if (ev === "opened") window.LoreEchoOpen?.opened(data);
      else if (ev === "start") { S.chip.actual(data.label); }
      else if (ev === "delta") { if (!reply) { clearTimeout(S.timers.wait); setState("speaking"); } reply += data.text; streamed += data.text; if (follow) follow.text(streamed); else paintReply(reply, "pending"); }
      else if (ev === "say") follow?.say(data);
      else if (ev === "done") { if (asked && data.text && data.text !== reply) streamed = data.text; reply = data.text || reply; draft = !!data.draft; }
      else if (ev === "error") { follow?.all(); if (reply) keep(reply, null, streamed, turnMeta, paintReply); failed(data.error, null, reply ? null : replyBody); return; }
    }
    if (reply.trim()) {
      keep(reply, follow, streamed, turnMeta, paintReply);
      if (draft) window.LoreEchoFocus?.draft(reply, S.turnApp?.function);
    } else {
      follow?.all();
      failed("沒有收到回答", null, replyBody);
    }
  } catch (e) {
    if (ctrl.signal.aborted) return;
    follow?.all();
    if (reply) keep(reply, null, streamed, turnMeta, paintReply);
    failed(e.message, null, reply ? null : replyBody);
  } finally {
    clearTimeout(S.timers.wait);
    S.chip.busy(false);
    if (S.busy === ctrl) {
      S.busy = null; sendButton();
      if (ctrl.stopped) { follow?.all(); if (reply) keep(reply, null, streamed, turnMeta, paintReply); else failed("已停止", null, replyBody); }
      const mood = reply.trim() ? moodOf(reply) : null;
      if (window.LoreVoice) window.LoreVoice.afterReply(speak && !!reply.trim(), () => { follow?.all(); if (!S.busy) settle(mood); });
      else settle(mood);
    }
  }
}

function keep(reply, follow, streamed, turnMeta, paintReply) {
  S.msgs.push({ role: "assistant", text: reply, ...(turnMeta || {}) });
  if (follow) follow.final(streamed || reply);
  else paintReply(reply, "");
}

function failed(msg, alt, targetBody) {
  const none = String(msg).startsWith("沒有可用的模型");   // the list of refused models helps nobody who only wants an answer
  const why = msg;
  if (none) msg = "還沒有可以用的模型。";
  let el;
  if (targetBody && targetBody.isConnected) {
    targetBody.className = "msg-body err";
    targetBody.textContent = msg;
    el = targetBody;
  } else {
    el = addHist("err", msg, "err");
  }
  el.title = why;
  if (none) el.append(h("button", { type: "button", class: "btn", onclick: () => LoreShell.settings("model") }, "選模型"));
  else if (!alt?.engine) el.append(h("button", { type: "button", class: "btn again", onclick: (e) => { e.currentTarget.closest("li")?.remove(); send(S.models.chat || "", true); } }, "再試一次"));
  if (alt?.engine) {
    el.append(h("button", { type: "button", class: "btn", onclick: (e) => { e.currentTarget.remove(); send(alt.engine); } }, alt.label || "改用另一個"));
  }
  scrollDown();
}

async function* events(body) {
  const reader = body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    buf += dec.decode(value, { stream: true }).replace(/\r\n/g, "\n");
    let i;
    while ((i = buf.indexOf("\n\n")) >= 0) {
      const block = buf.slice(0, i); buf = buf.slice(i + 2);
      let ev = "message", data = "";
      for (const line of block.split("\n")) {
        if (line.startsWith("event:")) ev = line.slice(6).trim();
        else if (line.startsWith("data:")) data += line.slice(5).replace(/^ /, "");
      }
      if (!data) continue;
      try { yield [ev, JSON.parse(data)]; } catch { /* not ours */ }
    }
  }
}

// ── settings: 一般 ───────────────────────────────────────────────
async function buildGeneral(el) {
  el.append($("tplGeneral").content.cloneNode(true));
  window.LoreVoice?.buildGeneral(el);
  const posGroup = el.querySelector("#setFigurePos");
  const paintPos = () => {
    posGroup?.querySelectorAll("[data-pos]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.pos === S.figurePos)));
  };
  paintPos();
  posGroup?.querySelectorAll("[data-pos]").forEach((b) => b.addEventListener("click", async () => {
    const next = b.dataset.pos;
    if (next === S.figurePos) return;
    applyFigurePos(next);
    paintPos();
    try {
      const s = await api("PUT", "/api/settings", { figure_position: next });
      applyFigurePos(s.figure_position || next);
      paintPos();
    } catch (e) { LoreShell.toast(e.message, { err: true }); }
  }));

  const key = el.querySelector("#setShortcut");
  try {
    const st = await api("GET", "/api/settings");
    key.value = st.shortcut ?? "";
    applyFigurePos(st.figure_position || "top");
    paintPos();
  } catch {}
  key.addEventListener("change", async () => {
    try {
      const s = await api("PUT", "/api/settings", { shortcut: key.value });
      key.value = s.shortcut;
      LoreShell.toast(s.shortcut ? `快捷鍵：${s.shortcut}` : "不用快捷鍵");
    } catch (e) { LoreShell.toast(e.message, { err: true }); }
  });
}

// ── settings: 人物 (design §6) ───────────────────────────────────
const STATE_LABEL = { idle: "待機", listening: "聽", thinking: "想", speaking: "說", happy: "開心", unsure: "不確定", surprised: "驚訝", waiting: "等待", searching: "查知識庫", noting: "記筆記" };
const ROWS = [["avatar", "縮圖"], ["full", "對話人物"]];
const label = (c) => (c.name === c.id ? c.id : `${c.name}（${c.id}）`);

async function buildCharacters(el) {
  el.replaceChildren();
  const c = S.char;
  const sec = (title, ...kids) => h("div", { class: "set-sec" }, h("div", { class: "set-label" }, title), ...kids);
  const row = (k, ...kids) => h("div", { class: "set-row" }, h("span", { class: "k" }, k), ...kids);
  const rebuild = () => buildCharacters(el);
  const pickFile = (accept, onFile) => {
    const f = h("input", { type: "file", accept, hidden: true });
    f.addEventListener("change", () => { if (f.files[0]) onFile(f.files[0]); f.remove(); });
    document.body.append(f); f.click();
  };

  const sel = h("select", { class: "set-input", "aria-label": "人物" }, S.chars.map((x) => h("option", { value: x.id }, label(x))));
  sel.value = c?.id ?? "";
  sel.addEventListener("change", async () => { await switchCharacter(sel.value); rebuild(); });
  const btn = (icon, text, run, attrs = {}) => h("button", { type: "button", class: "btn", onclick: run, ...attrs }, h("span", { "data-icon": icon }), text);
  const bar = h("div", { class: "set-row" }, sel,
    btn("plus", "新增人物", (e) => newCharacter(e.currentTarget, rebuild)),
    btn("download", "匯出", () => exportCharacter(c), { disabled: !c || c.id === "default" }),
    btn("upload", "匯入", () => pickFile(".zip,application/zip", (f) => importCharacter(f, rebuild))));
  el.append(sec("切換人物", bar));
  if (!c || c.id === "default") { el.append(h("div", { class: "set-empty" }, "沒有人物。")); paintIcons(el); return; }

  const d = await api("GET", `/api/characters/${encodeURIComponent(c.id)}`).catch(() => null);
  const save = async (patch) => {
    try { await api("PUT", `/api/characters/${encodeURIComponent(c.id)}`, patch); if (patch.name != null) await loadCharacters(); }
    catch (e) { LoreShell.toast(e.message, { err: true }); }
  };
  const name = h("input", { class: "set-input", value: d?.name ?? c.name, "aria-label": "名稱", style: "flex:1" });
  name.addEventListener("change", () => save({ name: name.value }));
  const persona = h("textarea", { class: "set-input", rows: 4, "aria-label": "個性", style: "flex:1;resize:vertical" }, d?.persona ?? "");
  persona.addEventListener("change", () => save({ persona: persona.value }));
  const voiceRows = window.LoreVoice?.characterRows(c, d, save, row) ?? [];
  el.append(sec("角色", row("名稱", name), row("個性", persona), ...voiceRows));
  if (window.LoreProfile) el.append(window.LoreProfile.section(d, save));

  for (const [kind, title] of ROWS) {
    const grid = h("div", { class: "pic-grid" + (kind === "full" ? " tall" : ""), role: "group", "aria-label": title });
    el.append(sec(title, grid));
    const paint = () => {
      grid.replaceChildren(...S.states.map((st) => cell(kind, st, c, paint, rebuildPics)));
      paintIcons(grid);
    };
    el._paints = [...(el._paints ?? []), paint];
    paint();
  }
  function rebuildPics() { for (const p of el._paints) p(); }
  paintIcons(el);
}

function cell(kind, st, c, paint, paintAll) {
  const own = (kind === "avatar" ? c.avatars : c.full)?.includes(st);
  const via = own ? null : S.chains[st]?.find((x) => x !== st && (kind === "avatar" ? c.avatars : c.full)?.includes(x));
  const url = (own || via) ? `/api/characters/${encodeURIComponent(c.id)}/${kind}/${own ? st : via}?v=${S.rev}` : null;
  const zone = h("div", { class: "pic-zone" + (own ? " own" : ""), tabindex: 0, role: "button", "aria-label": `${STATE_LABEL[st]}：選擇圖片`, title: via ? `沒有圖，用「${STATE_LABEL[via]}」` : own ? "" : "沒有圖" },
    url ? h("img", { src: url, alt: "", draggable: "false" }) : h("span", { class: "none", "data-icon": "image" }));
  const upload = async (file) => {
    if (!file) return;
    try {
      const r = await fetch(`/api/characters/${encodeURIComponent(c.id)}/${kind}/${st}`, { method: "PUT", body: file });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || `${r.status}`);
      await refreshChars(); paintAll();
    } catch (e) { LoreShell.toast(e.message, { err: true }); }
  };
  const choose = () => {
    const f = h("input", { type: "file", accept: ".png,.jpg,.jpeg,.webp,.svg,image/png,image/jpeg,image/webp,image/svg+xml", hidden: true });
    f.addEventListener("change", () => { upload(f.files[0]); f.remove(); });
    document.body.append(f); f.click();
  };
  zone.addEventListener("click", choose);
  zone.addEventListener("keydown", (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); choose(); } });
  zone.addEventListener("dragover", (e) => { e.preventDefault(); zone.classList.add("over"); });
  zone.addEventListener("dragleave", () => zone.classList.remove("over"));
  zone.addEventListener("drop", (e) => { e.preventDefault(); zone.classList.remove("over"); upload(e.dataTransfer.files[0]); });
  const rm = h("button", { type: "button", class: "ico small", "aria-label": `移除${STATE_LABEL[st]}的圖`, title: "移除", disabled: !own }, h("span", { "data-icon": "trash" }));
  rm.addEventListener("click", async () => {
    if (!(await LoreShell.ask(rm, [`移除「${STATE_LABEL[st]}」的圖？`], [{ label: "取消", value: null }, { label: "移除", value: true, danger: true }]))) return;
    try { await api("DELETE", `/api/characters/${encodeURIComponent(c.id)}/${kind}/${st}`); await refreshChars(); paintAll(); }
    catch (e) { LoreShell.toast(e.message, { err: true }); }
  });
  return h("div", { class: "pic-cell" }, zone,
    h("div", { class: "pic-foot" }, h("span", { class: "pic-name" }, STATE_LABEL[st], via ? h("small", {}, `→ ${STATE_LABEL[via]}`) : null), rm));
}

async function refreshChars() {
  const id = S.char?.id;
  await loadCharacters();
  if (id && S.char?.id !== id) S.char = S.chars.find((x) => x.id === id) ?? S.char;
}

function newCharacter(anchor, done) {
  let input;
  LoreShell.form({
    title: "新增人物",
    build: (body) => { input = h("input", { class: "set-input", "aria-label": "名稱", placeholder: "名稱", style: "width:100%" }); body.append(input); setTimeout(() => input.focus(), 0); },
    actions: [{ label: "取消" }, {
      label: "新增", primary: true,
      run: async () => {
        try {
          const d = await api("POST", "/api/characters", { name: input.value });
          await switchCharacter(d.id); done();
        } catch (e) { LoreShell.toast(e.message, { err: true }); return false; }
      },
    }],
  });
}

async function exportCharacter(c) {
  try {
    const r = await fetch(`/api/characters/${encodeURIComponent(c.id)}/export`, { cache: "no-store" });
    if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || `${r.status}`);
    const a = h("a", { href: URL.createObjectURL(await r.blob()), download: `${c.id}.zip` });
    document.body.append(a); a.click(); a.remove();
    LoreShell.toast(`已匯出 ${c.id}.zip`);
  } catch (e) { LoreShell.toast(e.message, { err: true }); }
}

async function importCharacter(file, done) {
  try {
    const r = await fetch("/api/characters/import", { method: "POST", body: file });
    const d = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(d.error || `${r.status}`);
    await switchCharacter(d.id); done();
    LoreShell.toast(`已匯入「${d.name}」`);
  } catch (e) { LoreShell.toast(e.message, { err: true }); }
}

boot();
