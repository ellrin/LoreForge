// LoreForge shell: the parts every app has in the same place (docs/shell.md).
// Needs icons.js (ICONS, icon, paintIcons) and theme.js (LoreTheme) first,
// base.css for the look. No build step, no framework.
//
//   const shell = LoreShell.mount({
//     app: "sc",                                  // pc | sc | lr | kb
//     brand: "L/SLIDE",                           // the slash is drawn in the accent
//     home: () => goHome(),                       // brand click, 首頁 in the picker
//     picker: { icon: "cards", name: "", recent: async () => [{ label, current, run }],
//               actions: [{ icon: "folder", label: "開啟…", run }, …] },
//     status: { onClick: (state) => … },          // the chip's action (LR: 另存新檔)
//     primary: [{ id, icon, label: "放映", run | menu: [items] | () => items }],   // 1–4
//     ai: { icon: "spark", label: "AI", run | menu },          // last of the primary group
//     notation: () => openNotation(),             // 對照表
//     export: [{ icon: "download", label: "PPTX", run }, …, { icon: "printer", label: "列印", run }],
//     undo: { undo: () => …, redo: () => … },     // shown only while editing (shell.editing(true))
//     drawers: { left: "#sorter", leftLabel: "投影片", leftIcon: "cards", right: "#side", rightLabel: "面板" },
//     search: () => openFind(),                   // ⌘F
//     save: () => saveNow(),                      // ⌘S
//     settingsTabs: [{ id: "paths", label: "路徑", build: (el) => … }],   // after the shared tabs
//     general: (el) => …, look: (el) => …, sync: (el) => …,   // app content of 一般 / 外觀 extra / 同步
//     modelSetup: (kind) => …,                    // 下載／登入… in 模型 (keys stay in the app)
//     keys: [{ label: "下一張", keys: "→" }],      // shortcuts that have no button
//     host: document.querySelector("header.top"), // fill this header (default: a new one first in <body>)
//   });
//   shell.slots.lead / .primary / .right           elements for app extras (font chip, member chip)
//   shell.setName(name) · shell.setStatus(state, { label, title, action }) · shell.editing(on)
//   shell.setUndo({ undo: "移動" | null, redo: null }) · shell.drawer("left" | "right", on?)
//   shell.home(on)   the home screen: brand and gear only
//
//   LoreShell.toast(msg, { err, action: { label, run }, ms })
//   LoreShell.ask(anchor, lines, buttons) → Promise<value | null>     (never a native confirm)
//   LoreShell.menu(anchor, items)                    items: { icon, label, run, kbd, current, disabled } | "-"
//   LoreShell.settings(tab?)                         the gear dialog: 一般 外觀 模型 同步 快捷鍵 + the app's tabs
//       一般 ends with 權限 when the server declares permissions (GET /api/permissions, lore-shell)
//   LoreShell.permissions.get() / .request(what?) / .open(what)   what: microphone | speech | personal_voice
//   LoreShell.modelMenu({ task, value, onChange, google, kinds, unrestricted, onUnrestricted, seen, onSeen })
//                                                        a header's model choice: 自動 or a named model (L-Echo)
//   LoreShell.engineChip({ task, value, used, onChange })   a feature's own engine choice;
//       live: true → shows what the next request will use (自動 · 本機 Gemma 4 12B); chip.actual(name) after it
//       chip.busy(true|false) around its request shows the shared model's status (載入模型中 · N 秒 / 等待 X 用完模型)
//   LoreShell.block({ n: "01", title, count, help, open, key }) → element with .body
//   LoreShell.shortcuts(root) → [{ group, label, keys }]  (from aria-labels that end in keys)
//   LoreLinks.open(app, params) · LoreLinks.url(app, params)

(() => {
  const $ = (s, r = document) => (typeof s === "string" ? r.querySelector(s) : s);
  function h(tag, attrs = {}, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (v == null || v === false) continue;
      if (k === "class") e.className = v;
      else if (k.startsWith("on") && typeof v === "function") e.addEventListener(k.slice(2), v);
      else if (k === "dataset") Object.assign(e.dataset, v);
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) e.append(c);
    return e;
  }
  const ico = (name, label, onclick, extra = {}) => {
    const b = h("button", { type: "button", class: "ico", "aria-label": label, ...extra });
    b.append(icon(name));
    if (onclick) b.addEventListener("click", onclick);
    return b;
  };
  /** Fixed-position layers go into the open modal dialog, else they sit under its top layer. */
  const layer = (near) => near?.closest?.("dialog[open]") ?? [...document.querySelectorAll("dialog[open]")].pop() ?? document.body;
  /** An anchor is an element, or a point { x, y } (right-click). A hidden element (the picker on the home screen) falls back to the brand. */
  const rectOf = (el, anchor) => {
    if (anchor && typeof anchor.x === "number" && typeof anchor.y === "number" && !anchor.getBoundingClientRect) return { left: anchor.x, right: anchor.x, top: anchor.y, bottom: anchor.y };
    let r = anchor?.getBoundingClientRect?.();
    if (r && !r.width && !r.height && anchor instanceof Element) r = document.querySelector(".top .brand")?.getBoundingClientRect() ?? r;
    return r ?? { left: innerWidth / 2 - el.offsetWidth / 2, right: 0, top: 56, bottom: 56 };
  };
  const isEl = (a) => a instanceof Element;
  const place = (el, anchor, gap = 4) => {
    const r = rectOf(el, anchor);
    const w = el.offsetWidth, hh = el.offsetHeight;
    const spaceBelow = innerHeight - r.bottom - gap - 8;
    const spaceAbove = r.top - gap - 8;
    // Open below when it fits or has at least as much room as above; otherwise flip upwards and clamp maxHeight so the menu stays inside the viewport and scrolls cleanly.
    const below = spaceBelow >= hh || spaceBelow >= spaceAbove;
    const avail = Math.max(96, Math.floor(below ? spaceBelow : spaceAbove));
    el.style.maxHeight = `${avail}px`;
    const actualH = Math.min(el.offsetHeight, avail);
    el.style.top = `${below ? Math.min(r.bottom + gap, innerHeight - actualH - 8) : Math.max(8, r.top - gap - actualH)}px`;
    el.style.left = `${Math.max(8, Math.min(r.left, innerWidth - w - 8))}px`;
  };

  // ── menu ───────────────────────────────────────────────────────────
  let openMenu = null;
  function closeMenu() {
    if (!openMenu) return;
    if (isEl(openMenu.anchor)) openMenu.anchor.setAttribute("aria-expanded", "false");
    openMenu.el.remove();
    document.removeEventListener("pointerdown", openMenu.away, true);
    document.removeEventListener("keydown", openMenu.key, true);
    openMenu = null;
  }
  function menu(anchor, items) {
    const same = isEl(anchor) && openMenu?.anchor === anchor;
    closeMenu();
    if (same) return null;
    const m = h("div", { class: "menu", role: "menu" });
    for (const it of items) {
      if (it === "-") { m.append(h("div", { class: "menu-sep", role: "separator" })); continue; }
      if (it.head) { m.append(h("div", { class: "menu-head" }, it.head)); continue; }
      const b = h("button", { type: "button", role: "menuitem", disabled: it.disabled, "aria-current": it.current ? "true" : null, title: it.title });
      if (it.icon) b.append(icon(it.icon));
      b.append(h("span", { class: "lbl" }, it.label));
      if (it.kbd) b.append(h("kbd", {}, it.kbd));
      b.onclick = () => { closeMenu(); it.run?.(); };
      m.append(b);
    }
    layer(anchor).append(m);
    place(m, anchor);
    if (isEl(anchor)) anchor.setAttribute("aria-expanded", "true");
    const away = (e) => { if (!m.contains(e.target) && !(isEl(anchor) && anchor.contains(e.target))) closeMenu(); };
    const key = (e) => {
      const list = [...m.querySelectorAll("button:not(:disabled)")];
      const i = list.indexOf(document.activeElement);
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMenu(); if (isEl(anchor)) anchor.focus(); }
      else if (e.key === "ArrowDown") { e.preventDefault(); list[(i + 1) % list.length]?.focus(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); list[(i - 1 + list.length) % list.length]?.focus(); }
    };
    setTimeout(() => document.addEventListener("pointerdown", away, true), 0);
    document.addEventListener("keydown", key, true);
    openMenu = { el: m, anchor, away, key };
    return m;
  }
  const runOrMenu = (spec) => async (e) => {
    const btn = e.currentTarget;
    if (spec.menu) menu(btn, typeof spec.menu === "function" ? await spec.menu() : spec.menu);
    else spec.run?.(e);
  };

  // ── toast ──────────────────────────────────────────────────────────
  // An action toast stays for its time; plain toasts stack below it (each kind replaces its own predecessor).
  function toast(msg, opt = {}) {
    if (typeof opt === "boolean") opt = { err: opt };
    const host = layer();
    let stack = host.querySelector(":scope > .toast-stack");
    if (!stack) { stack = h("div", { class: "toast-stack" }); host.append(stack); }
    const kind = opt.action ? "act" : "plain";
    stack.querySelectorAll(`.toast[data-kind="${kind}"]`).forEach((x) => x.close?.());
    if (!stack.isConnected) host.append(stack);   // closing the only toast took the stack away
    const t = h("div", { class: "toast" + (opt.err ? " err" : ""), role: opt.err ? "alert" : "status", "data-kind": kind }, h("span", {}, msg));
    let timer = 0;
    t.close = () => { clearTimeout(timer); t.remove(); if (!stack.children.length) stack.remove(); };
    if (opt.action) t.append(h("button", { type: "button", class: "toast-act", onclick: () => { t.close(); opt.action.run(); } }, opt.action.label));
    if (opt.action) stack.prepend(t); else stack.append(t);
    timer = setTimeout(t.close, opt.ms ?? (opt.action ? 8000 : opt.err ? 5000 : 2600));
    return t;
  }

  // ── ask: inline, next to what it is about ──────────────────────────
  let asking = null;
  function ask(anchor, lines, buttons) {
    asking?.(null);
    if (typeof lines === "string") lines = [lines];
    buttons ??= [{ label: "取消", value: null }, { label: "確定", value: true, primary: true }];
    return new Promise((resolve) => {
      const box = h("div", { class: "ask", role: "alertdialog", "aria-label": lines[0] }, ...lines.map((l) => h("p", {}, l)));
      const acts = h("div", { class: "ask-acts" });
      let primary = null;
      for (const b of buttons) {
        const el = h("button", { type: "button", class: "btn small" + (b.primary ? " primary" : "") + (b.danger ? " danger" : "") }, b.icon ? icon(b.icon) : null, b.label);
        el.onclick = () => done(b.value === undefined ? b.label : b.value);
        if (b.primary) primary = el;
        acts.append(el);
      }
      box.append(acts);
      layer(anchor).append(box);
      place(box, anchor, 6);
      const away = (e) => { if (!box.contains(e.target)) done(null); };
      const key = (e) => {
        if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); done(null); }
        else if (e.key === "Enter" && primary && !isImeEvent(e) && document.activeElement?.tagName !== "BUTTON") { e.preventDefault(); primary.click(); }
      };
      function done(v) {
        box.remove();
        document.removeEventListener("pointerdown", away, true);
        document.removeEventListener("keydown", key, true);
        asking = null;
        resolve(v);
      }
      setTimeout(() => document.addEventListener("pointerdown", away, true), 0);
      document.addEventListener("keydown", key, true);
      asking = done;
      (primary ?? acts.lastElementChild)?.focus();
    });
  }

  // ── ? help tips (any .help[data-tip]) ──────────────────────────────
  let tipFor = null;
  function hideTip() { document.querySelectorAll(".tip.lore-tip").forEach((t) => t.remove()); tipFor?.setAttribute("aria-expanded", "false"); tipFor = null; }
  function wireTips() {
    document.addEventListener("click", (e) => {
      const b = e.target.closest?.(".help[data-tip]");
      if (!b) { if (!e.target.closest?.(".tip")) hideTip(); return; }
      e.preventDefault();
      const again = tipFor === b;
      hideTip();
      if (again) return;
      const t = h("div", { class: "tip lore-tip", role: "tooltip" }, b.dataset.tip);
      layer(b).append(t);
      place(t, b, 6);
      b.setAttribute("aria-expanded", "true");
      tipFor = b;
    });
    document.addEventListener("keydown", (e) => { if (e.key === "Escape" && tipFor) hideTip(); });
  }

  // ── numbered block: 01 名稱 (count) ? ± ────────────────────────────
  function block({ n, title, count, help, open = true, key } = {}) {
    const stored = (() => { try { return key ? localStorage.getItem(`lore.block.${key}`) : null; } catch { return null; } })();
    const isOpen = stored == null ? open : stored === "1";
    const toggle = h("button", { type: "button", class: "toggle", "aria-label": isOpen ? "收起" : "展開", "aria-expanded": String(isOpen) }, isOpen ? "−" : "+");
    const c = h("span", { class: "c" }, count ?? "");
    const el = h("section", { class: "block", "data-open": String(isOpen) },
      h("div", { class: "block-head" }, n ? h("span", { class: "n" }, n) : null, h("h3", {}, title), c, help ? h("button", { type: "button", class: "help", "data-tip": help, "aria-label": "說明" }, "?") : null, toggle));
    const body = h("div", { class: "block-body" });
    el.append(body);
    el.body = body;
    el.setCount = (v) => { c.textContent = v ?? ""; };
    el.setOpen = (on) => {
      el.dataset.open = String(on);
      toggle.textContent = on ? "−" : "+";
      toggle.setAttribute("aria-expanded", String(on));
      toggle.setAttribute("aria-label", on ? "收起" : "展開");
      try { if (key) localStorage.setItem(`lore.block.${key}`, on ? "1" : "0"); } catch {}
    };
    toggle.onclick = () => el.setOpen(el.dataset.open !== "true");
    el.querySelector("h3").onclick = () => el.setOpen(el.dataset.open !== "true");
    return el;
  }

  // ── shortcuts: from aria-labels that end in keys ───────────────────
  // "復原 ⌘Z", "復原「移動」(⌘Z)", "選取 V", "吸附 ⌥", "粗體　Ctrl+B", "關閉 Esc"
  const KEY = /^(?:[⌘⇧⌥⌃]+\S{0,8}|(?:Ctrl|Alt|Shift|Cmd|Option)\+\S+|Esc|Enter|↵|Tab|Space|Del|⌫|F\d{1,2}|[A-Z0-9]|[[\]/\\,.;'=+\-←→↑↓])$/;
  function parseKeys(label) {
    const s = String(label ?? "").replace(/「[^」]*」/g, " ").replace(/\s+$/, "");
    let m = /^(.*?)\s*[(（]\s*([^()（）]+?)\s*[)）]$/.exec(s);
    // in parentheses only real key patterns count; a bare letter or digit there is explanation
    if (m && m[2].split(/\s*[/／]\s*/).every((k) => KEY.test(k) && !/^[A-Z0-9]$/.test(k))) return { label: m[1].trim(), keys: m[2] };
    m = /^(.*?)[\s　]+(\S+)$/.exec(s);
    if (m && m[1].trim() && KEY.test(m[2])) return { label: m[1].trim(), keys: m[2] };
    return null;
  }
  const GROUPS = [[".top", "上方列"], [".capsule, .writebar, [role=toolbar]", "工具"], [".drawer-left, aside.left", "左側"], [".drawer-right, aside.side, .side", "右側"], [".statusbar", "狀態列"]];
  function shortcuts(root = document) {
    const out = [], seen = new Set();
    const add = (group, label, keys) => {
      const k = `${label}\u0000${keys}`;
      if (seen.has(k)) return;
      seen.add(k);
      out.push({ group, label, keys });
    };
    for (const el of root.querySelectorAll("[aria-label], [data-keys]")) {
      if (el.closest(".lore-settings")) continue;
      const p = el.dataset.keys ? { label: el.getAttribute("aria-label") ?? el.textContent.trim(), keys: el.dataset.keys } : parseKeys(el.getAttribute("aria-label"));
      if (!p) continue;
      const g = el.closest("[data-keys-group]")?.dataset.keysGroup ?? GROUPS.find(([sel]) => el.closest(sel))?.[1] ?? "其他";
      add(g, p.label, p.keys);
    }
    for (const k of S.opts?.keys ?? []) add(k.group ?? "其他", k.label, k.keys);
    if (S.opts?.save) add("一般", "儲存", "⌘S");
    if (S.opts?.search) add("一般", "搜尋", "⌘F");
    add("一般", "設定", "⌘,");
    add("一般", "關閉", "Esc");
    const order = ["一般", "上方列", "工具", "左側", "右側", "狀態列", "其他"];
    return out.sort((a, b) => (order.indexOf(a.group) + 99) % 99 - (order.indexOf(b.group) + 99) % 99);
  }

  // ── engines (模型 tab, engine chip): GET/PUT /api/engines ───────────
  const ROUTE_LABEL = { auto: "自動", cloud: "雲", local: "地" };
  const ENGINE_LABEL = { local: "地", claude: "雲" };
  const engines = {
    data: null,
    asking: null,
    /** One request at a time: opening 設定 → 模型 used to send the same question 16 times. */
    async get(force) {
      if (this.data && !force) return this.data;
      return (this.asking ??= this.read().finally(() => { this.asking = null; }));
    },
    async read() {
      try {
        const r = await fetch("/api/engines", { cache: "no-store" });
        this.data = r.ok ? await r.json() : null;
      } catch { this.data = null; }
      document.dispatchEvent(new CustomEvent("lore-engines", { detail: this.data }));
      return this.data;
    },
    /** Back in this window: a model changed in another app shows here too, not the old name (never under an open dialog). */
    async again() {
      if (!this.data || document.querySelector("dialog[open]")) return;
      const before = JSON.stringify(this.data), r = await fetch("/api/engines", { cache: "no-store" }).catch(() => null);
      const now = r?.ok ? await r.json().catch(() => null) : null;
      if (!now || JSON.stringify(now) === before) return;
      this.data = now;
      document.dispatchEvent(new CustomEvent("lore-engines", { detail: now }));
    },
    async put(patch) {
      const r = await fetch("/api/engines", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(patch) });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `${r.status}`);
      this.data = await r.json();
      document.dispatchEvent(new CustomEvent("lore-engines", { detail: this.data }));
      return this.data;
    },
    /** POST /api/engines/<path>: `key` answers the GET body, `login` the command to type. */
    async post(path, body) {
      const r = await fetch(`/api/engines/${path}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
      const v = await r.json().catch(() => ({}));
      if (!r.ok) throw Object.assign(new Error(v.error ?? `${r.status}`), { install: v.install });
      if (v.claude) { this.data = v; document.dispatchEvent(new CustomEvent("lore-engines", { detail: v })); }
      return v;
    },
    /** 更新模型清單: lists the models again now (POST /api/engines/refresh → the GET body); a list
     *  that could not be read throws its one line, the other lists are kept as they came. */
    async refresh(only) {
      const r = await fetch("/api/engines/refresh", { method: "POST" });
      const v = await r.json().catch(() => null);
      if (!r.ok || !v) throw new Error(v?.error ?? `${r.status}`);
      this.data = v;
      document.dispatchEvent(new CustomEvent("lore-engines", { detail: v }));
      const errs = only === "google" ? [v.google?.error]
        : only === "claude" ? [v.claude?.error]
        : only === "key" ? [v.key?.error]
        : [v.google?.error, v.claude?.via === "api" ? v.claude?.error : null, v.key?.url ? v.key?.error : null];
      const err = errs.filter(Boolean).join("；");
      if (err) throw new Error(err);
      return v;
    },
  };
  const DISMISS_KEY = "lore.updates.dismissed";
  function readDismissed() {
    try { return JSON.parse(localStorage.getItem(DISMISS_KEY) || "{}") || {}; } catch { return {}; }
  }
  function dismissUpdates(entries) {
    const cur = readDismissed();
    for (const [k, u] of entries) cur[k] = u?.latest || "seen";
    try { localStorage.setItem(DISMISS_KEY, JSON.stringify(cur)); } catch {}
    updateNews();
  }
  function pendingUpdates(U = engines.data?.updates ?? {}) {
    const d = readDismissed();
    return Object.entries(U).filter(([k, u]) => u?.newer && !u.auto && d[k] !== (u.latest || "seen"));
  }
  /** 有新版: a dot on the gear while a CLI that does not update itself has a newer version; an automatic
   *  update is told once, by the first app that sees it. */
  function updateNews() {
    const U = engines.data?.updates ?? {}, late = pendingUpdates(U);
    S.gear?.classList.toggle("has-news", late.length > 0);
    if (S.gear) S.gear.title = late.length ? `設定 ⌘,（${late.map(([k]) => ENGINE_NAME[k]).join("、")} 有新版）` : "設定 ⌘,";
    dlg?.querySelector('button[data-tab="model"]')?.classList.toggle("has-news", late.length > 0);
    for (const [k, u] of Object.entries(U)) {
      if (!u.tell) continue;
      const { after, error } = u.tell; u.tell = null;
      engines.post("update", { told: k }).catch(() => {});
      toast(error ? `${ENGINE_NAME[k]} 沒有自動更新：${error}` : `${ENGINE_NAME[k]} 已更新到 ${after}`, { err: !!error });
    }
  }
  /** The 更新模型清單 icon button (the model menu, 設定 → 模型): turns while the lists are read,
   *  a failure is the toast; `then(data)` after either. */
  function refreshButton(then, cls = "ico tiny", only = null) {
    const label = only === "google" ? "重新整理 Antigravity 模型清單" : "更新模型清單";
    const b = ico("refresh", label, async () => {
      if (b.classList.contains("busy")) return;
      b.classList.add("busy"); b.setAttribute("aria-busy", "true");
      try { await engines.refresh(only); } catch (e) { toast(e.message, { err: true }); }
      b.classList.remove("busy"); b.removeAttribute("aria-busy");
      then?.(engines.data);
    }, { class: `${cls} lore-refresh`, title: label });
    return b;
  }
  function seg(options, value, onPick, label) {
    const s = h("div", { class: "seg", role: "group", "aria-label": label });
    for (const [v, text] of options) {
      const b = h("button", { type: "button", "aria-pressed": String(v === value) }, text);
      b.onclick = async () => {
        if (b.getAttribute("aria-pressed") === "true") return;
        const prev = [...s.children].map((x) => x.getAttribute("aria-pressed"));
        s.querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
        try { await onPick(v); } catch (e) {
          [...s.children].forEach((x, i) => x.setAttribute("aria-pressed", prev[i]));
          toast(e.message, { err: true });
        }
      };
      s.append(b);
    }
    return s;
  }
  const APP_NAMES = {
    pc: "L-Paper",
    sc: "L-Slide",
    lr: "L-Reader",
    kb: "L-Brain",
    le: "L-Echo",
    ls: "L-Shelf",
    lc: "L-Council",
    ch: "L-Chron",
    crs: "L-Course",
    lb: "L-Lab",
    ct: "L-Control",
  };
  /** Display name for an internal app shortcode (never alters underlying protocol keys). */
  function appName(code) {
    const s = String(code ?? "").trim();
    if (!s) return "其他 Lore App";
    if (APP_NAMES[s]) return APP_NAMES[s];
    if (/^L-[A-Z]/.test(s) || s === "另一個 App") return s;
    return "其他 Lore App";
  }
  /** Rewrite shortcodes embedded in local-runtime status strings (`ls 正在用`, `等待 ls 用完模型`) for display. */
  function formatLocalStatus(text) {
    if (!text) return "";
    let out = String(text);
    out = out.replace(/(^|·\s*)([^\s·]+)\s+正在用/g, (_, pre, list) =>
      `${pre}${list.split("、").map(appName).join("、")} 正在用`
    );
    out = out.replace(/^等待\s+(.+?)\s+用完模型$/, (_, who) => `等待 ${appName(who)} 用完模型`);
    return out;
  }
  /** The shared model is loading, switching or kept by another app (local.status words). */
  const localBusy = (L) => /^(載入|切換|等待)/.test(L?.status ?? "") || L?.state === "starting";
  const vision = (ok, why) => h("span", { class: ok ? "yes" : "no", title: ok ? "看圖" : why || "看圖" }, `看圖 ${ok ? "✓" : "✗"}`);
  /** 「2 分鐘前」 for a Unix time in seconds. */
  const ago = (t) => {
    const n = Math.max(0, Math.round(Date.now() / 1000 - t));
    return n < 60 ? "剛剛" : n < 3600 ? `${Math.floor(n / 60)} 分鐘前` : n < 86400 ? `${Math.floor(n / 3600)} 小時前` : `${Math.floor(n / 86400)} 天前`;
  };
  /** The most recent run of a class's tasks in this app: 「上次：本機 Gemma 4 12B · 2 分鐘前」 (or ""). */
  function lastOfClass(d, cls) {
    const t = (d.tasks ?? []).filter((x) => x.class === cls && x.last_at && (x.last_label || x.last)).sort((a, b) => b.last_at - a.last_at)[0];
    return t ? `上次：${t.last_label || t.last} · ${ago(t.last_at)}` : "";
  }
  window.addEventListener?.("focus", () => engines.again());

  /** What the next reply of `task` will use: { mode, label } from /api/engines (the override, else the
   *  class route; auto = the class order, the first engine that is available). label "" = none can answer. */
  function nextEngine(task, d = engines.data) {
    if (!d) return null;
    const t = (d.tasks ?? []).find((x) => x.id === task);
    const cls = (d.classes ?? []).find((c) => c.id === t?.class);
    const mode = d.overrides?.[task] && d.overrides[task] !== "auto" ? d.overrides[task] : cls?.route ?? "auto";
    const L = d.local ?? {}, C = d.claude ?? {};
    // everything runs on one other engine (主要用), unless this task has a choice of its own
    if (mode === "auto" && ["codex", "key"].includes(d.main) && d[d.main]?.ready) return { mode, kind: d.main, label: ENGINE_NAME[d.main] };
    // a step on a tier is answered by that tier's model: the Claude pick's name here told him the wrong model
    const by = mode === "auto" && t?.tier ? (d.tiers ?? []).find((x) => x.id === t.tier)?.effective : null;
    const bk = by?.split(/[-:]/)[0];
    if (bk && bk !== "local" && engineReady(d)[bk]) return { mode, kind: bk, label: refShort(by, d) };
    const have = { local: L.state && L.state !== "missing", claude: C.state === "ready" };
    const name = { local: `本機 ${L.label ?? L.model ?? ""}`.trim(), claude: `Claude ${(C.models ?? []).find((m) => m.id === C.model)?.label ?? C.model ?? ""}`.trim() };
    const order = mode === "cloud" ? ["claude"] : mode === "local" ? ["local"] : cls?.auto ?? ["claude", "local"];
    const kind = mode === "auto" ? order.find((k) => have[k]) : order[0];
    return { mode, kind: kind ?? null, label: kind ? name[kind] : "" };
  }
  const ENGINE_NAME = { claude: "Claude", codex: "Codex", agy: "Antigravity", key: "自備金鑰", local: "本機" };
  const engineReady = (d) => ({
    claude: d.claude?.state === "ready", codex: !!d.codex?.ready, agy: !!d.google?.available && !!d.google?.models?.length, key: !!d.key?.ready, local: d.local?.state === "ready" || !!d.local?.models?.length,
  });
  /** A command to copy, in a window: `lines` = [[what, command], …]. */
  const showCommand = (title, lines) => form({
    title, actions: [{ label: "好", primary: true }],
    build: (b) => b.append(...lines.map(([what, cmd]) => h("label", { class: "field" }, h("span", {}, what), h("div", { class: "set-cmd" }, h("code", {}, cmd),
      h("button", { type: "button", class: "btn small", onclick: () => navigator.clipboard.writeText(cmd).then(() => toast("已複製")) }, icon("copy"), "複製"))))),
  });
  /** 登入: the CLI's own sign-in, in a terminal window; the tab follows by itself when it is done. */
  async function signIn(engine, redraw) {
    try {
      const { command } = await engines.post("login", { engine });
      toast(`在打開的終端機完成登入。沒有打開的話，自己輸入 ${command}`, { ms: 12000 });
      for (let i = 0; i < 60; i++) {
        await new Promise((r) => setTimeout(r, 3000));
        const d = await engines.get(true);
        if (d && engineReady(d)[engine]) { toast(`${ENGINE_NAME[engine]} 已連上`); break; }
        if (!document.querySelector("dialog.lore-settings[open]")) return;
      }
      redraw();
    } catch (e) {
      if (e.install) showCommand(e.message, [["在終端機貼上這行，裝好再按一次登入", e.install]]);
      else toast(e.message, { err: true });
    }
  }
  // services that speak the same interface, offered while typing
  const SERVICES = [["https://api.openai.com/v1", "OpenAI"], ["https://openrouter.ai/api/v1", "OpenRouter"], ["https://generativelanguage.googleapis.com/v1beta/openai", "Google AI Studio"], ["http://127.0.0.1:1234/v1", "LM Studio"], ["http://127.0.0.1:11434/v1", "Ollama"]];
  /** 金鑰: typed once, checked, kept in the system's keychain (never shown again). */
  function askKey(engine, d, redraw) {
    const own = engine === "key", id = "lore-services";
    const url = h("input", { class: "set-input", list: id, value: d.key?.url ?? "", placeholder: "https://…/v1", spellcheck: "false", autocomplete: "off" });
    const key = h("input", { class: "set-input", type: "password", autocomplete: "off", placeholder: (own ? d.key?.has_key : d.claude?.vias?.api) ? "已存好，要換再填" : "" });
    const err = h("p", { class: "set-err", role: "alert" });
    return form({
      title: own ? "自備金鑰" : "Claude API 金鑰",
      build: (b) => b.append(...[
        own && h("label", { class: "field" }, h("span", {}, "服務網址"), url, h("datalist", { id }, ...SERVICES.map(([u, n]) => h("option", { value: u }, n)))),
        h("label", { class: "field" }, h("span", {}, "金鑰"), key),
        h("p", { class: "set-note" }, "只存在這台電腦的鑰匙圈"), err].filter(Boolean)),
      actions: [{ label: "取消" }, { label: "連上", primary: true, run: async (dlg) => {
        const go = dlg.querySelector(".btn.primary");
        err.textContent = ""; go.disabled = true;
        try {
          const k = key.value.trim(), u = url.value.trim();
          if (own && !k) await engines.put({ key: { url: u } }).then(() => engines.refresh());
          else if (k) await engines.post("key", { engine, key: k, ...(own && { url: u }) });
          else { err.textContent = "請貼上金鑰"; return false; }
          redraw();
        } catch (e) { err.textContent = e.message; return false; } finally { go.disabled = false; }
      } }],
    });
  }
  async function buildModels(el) {
    el.textContent = "";
    const d = await engines.get(true);
    if (!d) {
      // no /api/engines (404): the app's own setup buttons still work
      if (!S.opts?.modelSetup) { el.append(h("div", { class: "set-empty" }, "—")); return; }
      const sec = h("div", { class: "set-sec" }, h("div", { class: "set-label" }, "連線"));
      const r = (k, label, kind) => h("div", { class: "set-row" }, h("span", { class: "k" }, k), h("button", { type: "button", class: "btn small", onclick: () => S.opts.modelSetup(kind) }, label));
      sec.append(r("本機", "下載…", "local"), r("Claude", "登入…", "claude"));
      el.append(sec);
      return;
    }
    const row = (k, ...v) => h("div", { class: "set-row" }, h("span", { class: "k" }, k), ...v.filter(Boolean));
    const redraw = () => { if (el.isConnected && el.dataset.tab === "model") buildModels(el).then(() => paintIcons(el)); };
    const act = (label, run) => h("button", { type: "button", class: "btn small", onclick: run }, label);
    const chipOf = (ok, text) => h("span", { class: "chip" + (ok ? " ok" : "") }, text);
    // 更新: new models come with a new CLI, so each service that runs through one updates here
    const renew = (engine) => {
      const u = d.updates?.[engine], hasNew = !!u?.newer;
      const b = renewButton(engine, hasNew);
      if (hasNew) {
        b.classList.add("has-update");
        b.title = u.version && u.latest ? `${u.version} → ${u.latest}` : "有新版可更新";
      } else {
        b.classList.add("is-latest");
        b.title = u?.version ? `目前版本 ${u.version}（點此檢查更新）` : "已是最新（點此檢查更新）";
      }
      // 自動更新 is each CLI's own choice, off until switched on: a new CLI can bring a new model in the middle of a paper
      const sw = u && h("button", { type: "button", class: "sw", role: "switch", "aria-checked": String(u.auto), "aria-label": `${ENGINE_NAME[engine]} 自動更新`, onclick: () => engines.put({ updates: { [engine]: !u.auto } }).then(redraw).catch((e) => toast(e.message, { err: true })) }, "自動更新", h("i"));
      return h("div", { class: "set-act set-renew" }, sw || h("span"), b);
    };
    const renewButton = (engine, hasNew) => act(hasNew ? "更新" : "已最新", async (e) => {
      const b = e.currentTarget; const prev = b.textContent;
      b.disabled = true; b.textContent = hasNew ? "更新中…" : "檢查中…";
      try { const r = await engines.post("update", { engine }); toast(r.before === r.after ? `${ENGINE_NAME[engine]} 已是最新${r.after ? `（${r.after}）` : ""}` : `${ENGINE_NAME[engine]} 更新到 ${r.after}`); redraw(); }
      catch (x) { toast(x.message, { err: true }); b.disabled = false; b.textContent = prev; }
    });
    const L = d.local ?? {}, C = d.claude ?? {}, X = d.codex, K = d.key;
    const ready = engineReady(d), usable = Object.keys(ENGINE_NAME).filter((k) => ready[k] && (k !== "agy" || d.google));
    const pending = pendingUpdates(d.updates ?? {});
    if (pending.length && el.dataset.only !== "connections") {
      const desc = pending.map(([k, u]) => `${ENGINE_NAME[k]}${u.version && u.latest ? ` ${u.version} → ${u.latest}` : ""}`).join("、");
      const updateAll = h("button", { type: "button", class: "btn small primary", onclick: async (e) => {
        const btn = e.currentTarget; btn.disabled = true; btn.textContent = "更新中…";
        for (const [k] of pending) {
          try { const r = await engines.post("update", { engine: k }); toast(r.before === r.after ? `${ENGINE_NAME[k]} 已是最新` : `${ENGINE_NAME[k]} 更新到 ${r.after}`); }
          catch (x) { toast(`${ENGINE_NAME[k]}：${x.message}`, { err: true }); }
        }
        redraw();
      } }, "立即更新");
      const skip = h("button", { type: "button", class: "ghost small", onclick: () => { dismissUpdates(pending); redraw(); } }, "略過這版");
      el.append(h("div", { class: "set-update-bar", role: "status" },
        h("span", { class: "set-update-dot", "aria-hidden": "true" }),
        h("span", { class: "set-update-txt" }, `有新版可用：${desc}`),
        h("div", { class: "set-update-acts" }, skip, updateAll)));
    }
    const conn = h("div", { class: "set-sec set-conn" }, h("div", { class: "set-label" }, usable.length ? "連線" : "連上一個就能用"));
    // 主要用: every step on one engine (`main`); 自動 = each step's own order;
    // not in L-Control: one press there would replace the four levels chosen on its next page
    if ("main" in d && usable.length && el.dataset.only !== "connections") conn.append(row("主要用", seg([["auto", "自動"], ...usable.map((k) => [k, ENGINE_NAME[k]])], d.main ?? "auto", (v) => engines.put({ main: v }).then(redraw), "主要用")));
    const line = (k, vals, ...acts) => {
      const flat = acts.filter(Boolean);
      const actCell = flat.length === 1 && flat[0].classList?.contains("set-act") ? flat[0] : h("div", { class: "set-act" }, ...flat);
      conn.append(row(k, h("div", { class: "set-val" }, ...vals.filter(Boolean)), actCell));
    };
    // Claude: the subscription (its CLI) or an API key
    const csel = ready.claude && (C.models?.length ? h("select", { class: "set-input", "aria-label": "Claude 模型" }, ...C.models.map((m) => h("option", { value: m.id, selected: m.id === C.model }, m.label ?? m.id))) : h("span", { class: "v mono" }, C.model ?? "—"));
    if (csel?.tagName === "SELECT") csel.onchange = () => engines.put({ claude: { model: csel.value } }).then(redraw).catch((e) => toast(e.message, { err: true }));
    const vias = Object.entries(C.vias ?? {}).filter(([, ok]) => ok).map(([v]) => [v, v === "subscription" ? "訂閱" : "金鑰"]);
    const claudeInline = S.opts?.modelSetup
      ? [act(ready.claude ? "更換…" : "登入…", () => S.opts.modelSetup("claude"))]
      : [act(C.vias?.api ? "更換金鑰…" : "用金鑰…", () => askKey("claude", d, redraw)), !C.vias?.subscription && act("登入…", () => signIn("claude", redraw))];
    line("Claude", [csel, vias.length > 1 ? seg(vias, C.via, (v) => engines.put({ claude: { via: v } }), "連線方式") : chipOf(ready.claude, ready.claude ? (C.via === "api" ? "金鑰" : "訂閱") : STATE[C.state] ?? "—"), ready.claude && vision(!!C.vision, C.via === "subscription" ? "訂閱不能傳圖" : "需要金鑰"), ...claudeInline],
      C.vias?.subscription ? renew("claude") : null);
    if (X) {
      const xsel = X.ready && X.models?.length ? h("select", { class: "set-input", "aria-label": "Codex 模型", onchange: () => engines.put({ codex: { model: xsel.value } }).catch((e) => toast(e.message, { err: true })) }, h("option", { value: "", selected: !X.model }, "Codex 預設"), ...X.models.map((m) => h("option", { value: m.id, selected: m.id === X.model }, m.label ?? m.id))) : null;
      line("Codex", [xsel, chipOf(X.ready, X.ready ? "訂閱" : X.installed ? "未登入" : "未安裝")], X.ready ? renew("codex") : act("登入…", () => signIn("codex", redraw)));
    }
    // the lists that are read from outside (the Antigravity CLI's models, Claude's with a key): when, and again now
    const G = d.google ?? {};
    if (G.available || G.checked) {
      const n = googleRows(G.models).size;
      line("Antigravity", [h("span", { class: "v" }, n ? `${n} 個模型` : "—"), G.checked && h("span", { class: "chip" }, ago(G.checked)), refreshButton(redraw, "ico small", "google")], n ? renew("agy") : act("登入…", () => signIn("agy", redraw)));
    } else if (K) line("Antigravity", [chipOf(false, G.installed ? "未登入" : "未安裝")], G.installed && act("登入…", () => signIn("agy", redraw)));
    if (K) {
      const host = (() => { try { return new URL(K.url).host; } catch { return ""; } })();
      // hundreds of models at some services: typed, with the list as suggestions
      const pick = h("input", { class: "set-input", list: "lore-key-models", value: K.model ?? "", placeholder: "選模型", "aria-label": "自備金鑰的模型", spellcheck: "false", autocomplete: "off" });
      pick.onchange = () => engines.put({ key: { model: pick.value.trim() } }).then(redraw).catch((e) => toast(e.message, { err: true }));
      line("自備金鑰", [K.url && pick, K.url && h("datalist", { id: "lore-key-models" }, ...(K.models ?? []).map((m) => h("option", { value: m.id }, m.label ?? m.id))),
        chipOf(K.ready, K.url ? host : "未連線"), K.error && h("span", { class: "chip err", title: K.error }, "錯誤")], act(K.url ? "更換…" : "連上…", () => askKey("key", d, redraw)));
    }
    const missing = L.state === "missing" || !L.state;
    const lsel = L.models?.length > 1 ? h("select", { class: "set-input", "aria-label": "本機模型" }, ...L.models.map((m) => h("option", { value: m.id, selected: m.id === L.model }, m.label ?? m.id))) : !missing && h("span", { class: "v mono" }, L.label ?? L.model ?? "—");
    if (lsel?.tagName === "SELECT") lsel.onchange = () => engines.put({ local: { model: lsel.value } }).then(redraw).catch((e) => toast(e.message, { err: true }));
    line("本機", [lsel, h("span", { class: "chip" + (L.state === "ready" ? " ok" : "") + (localBusy(L) ? " busy" : ""), "aria-live": "polite" }, formatLocalStatus(L.status) || (STATE[L.state] ?? "—")), !missing && vision(!!L.vision)],
      S.opts?.modelSetup ? act(L.state === "ready" ? "切換…" : "下載…", () => S.opts.modelSetup("local")) : missing && act("到 L-Paper 下載", () => LoreLinks.open("pc")));
    if (L.idle_minutes != null && !missing) {
      // memory: release after N idle minutes (0 = never); 釋放 only where the model runs
      const idle = h("input", { type: "number", class: "set-input", min: 0, max: 1440, step: 1, value: L.idle_minutes, "aria-label": "閒置釋放（分）", style: "width:5em" });
      idle.onchange = () => {
        const n = Math.max(0, Math.min(1440, Math.round(Number(idle.value) || 0)));
        idle.value = n;
        engines.put({ local: { idle_minutes: n } }).catch((e) => { idle.value = L.idle_minutes; toast(e.message, { err: true }); });
      };
      const rel = L.can_release || L.release_blocked ? h("button", { type: "button", class: "btn small", disabled: !!L.release_blocked || (L.state !== "ready" && L.state !== "starting"), title: L.release_blocked ? formatLocalStatus(L.release_blocked) : null }, "釋放") : null;
      if (rel) rel.onclick = () => engines.put({ local: { release: true } }).then(redraw).catch((e) => toast(e.message, { err: true }));
      line("閒置釋放", [idle, h("span", { class: "v" }, "分")], rel);
    }
    const short = (r) => {
      const m = /^(claude(?:-api|-code)?|local|agy|codex|key):(.+)$/.exec(r ?? "");
      if (!m) return r ?? "";
      const id = m[2];
      const hit = m[1].startsWith("claude") ? (d.claude?.models ?? []).find((x) => x.id === id || x.alias === id)
        : m[1] === "local" ? (d.local?.models ?? []).find((x) => x.id === id)
        : m[1] === "codex" || m[1] === "key" ? { label: refLabel(r, d) }
        : (d.google?.models ?? []).find((x) => x.id === id);
      return hit?.label ?? (id === "selected" ? "Claude" : id === "current" ? "本機" : id);
    };
    // 模型分級: shared semantic tiers (`fast`, `balanced`, `strong`, `deep`) synced across every Lore app
    // via `private/shared/engine.toml [tiers]`. 自動 = bundled model_tiers.toml default.
    const tierSec = h("div", { class: "set-sec set-tiers" }, h("div", { class: "set-label" }, "模型分級（全 App 同步）"));
    for (const tr of d.tiers ?? []) {
      const chip = modelMenu({ label: tr.label, value: () => (engines.data?.tiers ?? []).find((x) => x.id === tr.id)?.model || "", google: () => true, kinds: () => ["claude", "agy", "local"],
        onChange: async (ref) => { await engines.put({ tiers: { [tr.id]: ref || "auto" } }); chip.paint?.(); if (el.isConnected && el.dataset.tab === "model") buildModels(el).then(() => paintIcons(el)); } });
      const defHint = tr.model ? `預設：${short(tr.default)}` : `現在用：${short(tr.effective ?? tr.default)}`;
      tierSec.append(row(tr.label, chip, h("span", { class: "v no", title: "未覆寫時採用的內建預設模型" }, defHint)));
    }
    el.append(conn);
    // L-Control draws the levels and the steps of every app on pages of its own
    if (el.dataset.only === "connections") { paintIcons(el); return; }
    if (!usable.length) return; // nothing to choose from yet
    if (d.tiers?.length) el.append(tierSec);
    // 各步驟: each task of this app with its own optional override. 自動 = follows its tier (or task default).
    const T = (d.tasks ?? []).filter((t) => t.default);
    if (T.length && typeof modelMenu === "function") {
      const steps = h("details", { class: "set-sec set-steps" }, h("summary", { class: "set-label" }, "各步驟單獨覆寫"));
      for (const t of T) {
        const cur = () => { const v = engines.data?.overrides?.[t.id]; return v && /:/.test(v) ? v : ""; };
        const chip = modelMenu({ label: t.label, value: cur, google: () => !!t.agy, kinds: () => (t.agy ? ["claude", "agy", "local"] : ["claude", "local"]),
          onChange: async (ref) => { await engines.put({ overrides: { [t.id]: ref || "auto" } }); chip.paint?.(); } });
        const tr = t.tier ? (d.tiers ?? []).find((x) => x.id === t.tier) : null;
        const follows = tr ? `${tr.label.split("（")[0]}：${short(tr.effective)}` : [t.resolved_default || t.default, t.resolved_fallback || t.fallback].filter(Boolean).map(short).filter(Boolean).join(" → ");
        steps.append(row(t.label, chip, h("span", { class: "v no", title: "自動時用的模型" }, follows)));
      }
      el.append(steps);
    }
    // while the model is loading / switching / waited for: refresh the state every 2 s, only while this tab is open
    if (localBusy(L)) {
      setTimeout(() => {
        if (el.isConnected && el.dataset.tab === "model" && dlg?.open) buildModels(el);
      }, 2000);
    }
  }
  const STATE = { ready: "可用", starting: "啟動中", off: "未連線", missing: "未安裝", error: "錯誤" };
  /** A feature's own engine choice: 自動 · Sonnet. onChange(v) or PUT overrides. */
  function engineChip({ task, value = "auto", used = "", onChange, label = "模型", live = false } = {}) {
    const b = h("button", { type: "button", class: "engine-chip", "aria-haspopup": "menu", "aria-label": label });
    // live: before a request the chip says what the next one will use (自動 · 本機 Gemma 4 12B),
    // after it what answered (b.actual(name)); both follow /api/engines
    let actual = "", next = null;
    const paint = () => {
      b.textContent = "";
      if (live) {
        next = nextEngine(task);
        if (next) { value = next.mode; used = actual || next.label || "無可用模型"; }
      }
      b.classList.toggle("set", value !== "auto");
      b.append(ROUTE_LABEL[value] ?? value);
      const L = engines.data?.local;
      const stText = formatLocalStatus(L?.status);
      const wait = working && value !== "cloud" && (!live || !next || next.kind === "local" || /本機/.test(actual)) && localBusy(L) && stText;
      // while waiting the status replaces the model name (the chip is narrow)
      if (used && !(wait && live)) b.append(h("span", { class: "used" }, `· ${used}`));
      if (wait) b.append(h("span", { class: "wait" }, `· ${stText}`));
      b.title = wait || "";
    };
    // b.busy(true) while the feature's request runs: shows the shared model's status
    // (載入模型中 · N 秒 / 等待 X 用完模型) and refreshes it every 2 s; b.busy(false) when done
    let working = false, timer = 0;
    const onEng = () => paint();
    b.actual = (name) => { actual = name || ""; paint(); };
    b.refresh = () => engines.get(true);
    if (live) {
      const follow = () => { if (b.isConnected) paint(); else if (!working) document.removeEventListener("lore-engines", follow); };
      document.addEventListener("lore-engines", follow);
      engines.get(true);
    }
    b.busy = (on) => {
      working = !!on;
      clearInterval(timer);
      document.removeEventListener("lore-engines", onEng);
      if (working) {
        document.addEventListener("lore-engines", onEng);
        timer = setInterval(() => { if (!b.isConnected) b.busy(false); else engines.get(true); }, 2000);
        engines.get(true);
      }
      paint();
    };
    b.set = (v, u = used) => { value = v ?? value; used = u; paint(); };
    b.onclick = () => menu(b, Object.entries(ROUTE_LABEL).map(([v, text]) => ({ label: text, current: v === value, run: async () => {
      const old = value;
      actual = "";
      b.set(v);
      try { await (onChange ? onChange(v) : engines.put({ overrides: { [task]: v } })); } catch (e) { b.set(old); toast(e.message, { err: true }); }
    } })));
    paint();
    return b;
  }

  // ── the model menu (a header's own model choice) ───────────────────
  /** Local models as family rows with size buttons: 「Gemma 4 12B」 → family 「Gemma 4」, size 「12B」.
   *  One button holds the model's variants: plain ids and abliterated ones (`…-abl-…`). */
  function localFamilies(L) {
    const fams = new Map();
    for (const m of L?.models ?? []) {
      const label = String(m.label ?? m.id), cut = label.lastIndexOf(" ");
      const sized = cut > 0 && /^[A-Za-z]?\d+(\.\d+)?[BbMm]$/.test(label.slice(cut + 1));
      const fam = sized ? label.slice(0, cut) : label, size = sized ? label.slice(cut + 1) : "選用";
      if (!fams.has(fam)) fams.set(fam, new Map());
      const f = fams.get(fam);
      if (!f.has(size)) f.set(size, { label, plain: [], free: [] });
      (/-abl-/.test(m.id) ? f.get(size).free : f.get(size).plain).push(m.id);
    }
    const num = (x) => parseFloat(x.replace(/^[A-Za-z]/, "")) || 0;
    for (const [k, f] of fams) fams.set(k, new Map([...f].sort((a, b) => num(a[0]) - num(b[0]))));
    return fams;
  }
  /** The variant a size button picks: the abliterated one with 無審查 (when there is one), else the
   *  plain one; among several files of it the shared current model, else the last by id. */
  function variantOf(g, free, current) {
    const ids = free ? (g.free.length ? g.free : g.plain) : (g.plain.length ? g.plain : g.free);
    return ids.includes(current) ? current : [...ids].sort().pop();
  }
  /** The Antigravity CLI's models as rows with buttons: 「Gemini 4 Neon (High)」 → row 「Gemini 4 Neon」,
   *  button 「高」; 「Orchestrator (Neon)」 → row 「Orchestrator」, button 「Neon」 (a word that is no
   *  effort level stays as it is, in the list's order). The Claude models the CLI repeats are left
   *  out: they are the Claude row. → Map(row name → [{ ref, id, text, label }]) */
  const LEVELS = { minimal: "最低", low: "低", medium: "中", high: "高", xhigh: "極高", max: "最高" };
  function googleRows(models) {
    const rows = new Map(), order = Object.keys(LEVELS);
    for (const x of models ?? []) {
      if (/^claude/i.test(x.id)) continue;
      const label = String(x.label ?? x.id), mm = /^(.*\S)\s*\(([^()]+)\)$/.exec(label);
      const fam = mm ? mm[1] : label, word = mm ? mm[2] : "", lv = order.indexOf(word.toLowerCase());
      if (!rows.has(fam)) rows.set(fam, []);
      rows.get(fam).push({ ref: `agy:${x.id}`, id: x.id, text: lv >= 0 ? LEVELS[order[lv]] : word || "選用", label, lv });
    }
    for (const items of rows.values()) if (items.every((x) => x.lv >= 0)) items.sort((a, b) => a.lv - b.lv);
    return rows;
  }
  /** 「Sonnet」 / 「Gemma 4 12B」 / 「Gemini 4 Neon (High)」 for a model ref (claude:<alias>, local:<id>, agy:<id>). */
  function refLabel(ref, d = engines.data) {
    const i = ref.indexOf(":"), kind = ref.slice(0, i), id = ref.slice(i + 1);
    if ((kind === "codex" || kind === "key") && id === "selected") return d?.[kind]?.model ? refLabel(`${kind}:${d[kind].model}`, d) : ENGINE_NAME[kind];
    const list = { claude: d?.claude, local: d?.local, agy: d?.google, codex: d?.codex, key: d?.key }[kind]?.models;
    return (list ?? []).find((m) => m.id === id)?.label ?? id;
  }
  /** The chip's words for a model ref: the label, an Antigravity one as its row and button (「Gemini 4 Neon · 高」). */
  function refShort(ref, d = engines.data) {
    if (ref.startsWith("agy:")) for (const [fam, items] of googleRows(d?.google?.models)) { const x = items.find((y) => y.ref === ref); if (x) return `${fam} · ${x.text}`; }
    return refLabel(ref, d);
  }
  /** A header's model choice: the chip names the model that answers, its menu picks one — 自動
   *  first, the Claude models, what the Antigravity CLI offers while `google()` says so (one row per model, its effort levels as buttons; `agy:`, for the
   *  tasks that take it), 本機 as family rows with size buttons and ONE 無審查 switch for the group (it
   *  hides nothing: it switches which variant the size buttons pick). A choice is a model ref:
   *  "" = 自動, `claude:<alias>`, `local:<id>`, `agy:<id>`; the app keeps it:
   *    { task, label, value(), onChange(ref), google(), kinds(), unrestricted(), onUnrestricted(on), seen(), onSeen(refs) }
   *  `kinds()` (optional): the kinds offered right now, e.g. ["claude"] while the job needs a model that
   *  sees a page; the other rows are left out and keep their 新 marks. None = every kind, as before.
   *  `task` (an id, or a function: none = 自動 without a prediction) is whose next engine 自動 names.
   *  新 marks a model the menu did not have the last time it was opened (`seen`), or that the latest
   *  refresh newly brought; a row of only new models has one mark. The first row ends with 更新模型清單.
   *  As engineChip({ live }): chip.actual(name) after a reply, chip.busy(on) while a request runs
   *  (the shared local model's status words), chip.refresh(); chip.paint() when value() changed. */
  function modelMenu(o = {}) {
    const b = h("button", { type: "button", class: "engine-chip model", "aria-haspopup": "menu", "aria-label": o.label ?? "模型" });
    const value = () => o.value?.() || "";
    const task = () => (typeof o.task === "function" ? o.task() : o.task) || null;
    let actual = "", working = false, waited = false, timer = 0, okTimer = 0;
    const matchNameToRef = (name, d) => {
      if (!name || !d) return null;
      const s = String(name).trim();
      if (!s) return null;
      if (/^(claude|local|agy|codex|key):/.test(s)) return s;
      for (const m of d.claude?.models ?? []) {
        const lbl = m.label ?? m.id;
        if (s === m.id || s === lbl || s === `Claude ${lbl}`) return `claude:${m.id}`;
      }
      for (const m of d.google?.models ?? []) {
        const ref = `agy:${m.id}`;
        if (s === m.id || s === m.label || s === refShort(ref, d)) return ref;
      }
      for (const m of d.local?.models ?? []) {
        const lbl = m.label ?? m.id;
        if (s === m.id || s === lbl || s === `本機 ${lbl}`) return `local:${m.id}`;
      }
      if (s === "Claude" && d.claude?.model) return `claude:${d.claude.model}`;
      if (s === "本機" && d.local?.model) return `local:${d.local.model}`;
      return null;
    };
    const autoPickedRef = (d) => {
      if (!d) return null;
      if (actual) {
        const hit = matchNameToRef(actual, d);
        if (hit) return hit;
      }
      const tid = task();
      if (!tid) return null;
      const t = (d.tasks ?? []).find((x) => x.id === tid);
      const eff = t?.resolved_default || t?.default || "";
      if (eff.startsWith("agy:") && t?.agy && o.google?.() && d.google?.available && (d.google.models ?? []).some((m) => `agy:${m.id}` === eff)) {
        return eff;
      }
      const next = nextEngine(tid, d);
      if (next?.kind === "claude") {
        if (eff.startsWith("claude:") && (d.claude?.models ?? []).some((m) => `claude:${m.id}` === eff)) return eff;
        if (d.claude?.model) return `claude:${d.claude.model}`;
      }
      if (next?.kind === "local") {
        if (eff.startsWith("local:") && (d.local?.models ?? []).some((m) => `local:${m.id}` === eff)) return eff;
        if (d.local?.model) return `local:${d.local.model}`;
      }
      return null;
    };
    const paint = () => {
      const d = engines.data, v = value(), L = d?.local;
      const next = v || !task() ? null : nextEngine(task(), d);
      const local = v.startsWith("local:") || (!v && (next?.kind === "local" || /本機/.test(actual)));
      const stText = formatLocalStatus(L?.status);
      const wait = working && local && localBusy(L) && stText;
      const text = h("span", { class: "txt" });
      const bare = (name) => name.replace(/^(本機|Claude)\s+/, "");   // the chip is narrow: the model's own name
      if (wait) { waited = true; text.append(h("span", { class: "wait" }, stText)); }
      else if (waited && L?.state === "ready") text.append(h("span", { class: "ok" }, `已載入 ${v ? refLabel(v, d) : L.label ?? ""}`.trim()));
      else if (v) {
        const name = refLabel(v, d);
        // a model with a level: the name gives way first, the level always shows (「Gemini 4 Hyd… · 極高」)
        const short = refShort(v, d), cut = v.startsWith("agy:") ? short.lastIndexOf(" · ") : -1;
        if (cut > 0) { text.classList.add("split"); text.append(h("span", { class: "nm" }, short.slice(0, cut)), h("span", { class: "lv" }, short.slice(cut))); }
        else text.append(short);
        // another model answered (files that must stay on this machine): say which
        if (actual && !actual.includes(name)) text.append(h("span", { class: "used" }, ` · ${bare(actual)}`));
      } else {
        text.append("自動");
        const used = actual || (d && task() ? next?.label || "無可用模型" : "");
        if (used) text.append(h("span", { class: "used" }, ` · ${bare(used)}`));
      }
      // while the status shows it takes the whole chip (no caret; the menu still opens)
      b.replaceChildren(text, ...(wait ? [] : [h("span", { class: "caret" }, icon("chevron"))]));
      b.title = wait || (v ? refLabel(v, d) : "");
    };
    const onEng = () => { if (b.isConnected) paint(); else if (!working) document.removeEventListener("lore-engines", onEng); };
    document.addEventListener("lore-engines", onEng);
    b.paint = paint;
    b.actual = (name) => { actual = name || ""; paint(); };
    b.refresh = () => engines.get(true);
    b.busy = (on) => {
      working = !!on;
      clearInterval(timer); clearTimeout(okTimer);
      if (working) {
        waited = false;
        timer = setInterval(() => { if (!b.isConnected) b.busy(false); else engines.get(true); }, 2000);
        engines.get(true);
      } else if (waited) okTimer = setTimeout(() => { waited = false; paint(); }, 2500);   // 已載入 stays a moment
      paint();
    };

    const pick = async (ref) => {
      closeMenu();
      if (ref === value()) return;
      actual = "";
      try { await o.onChange?.(ref); } catch (e) { toast(e.message, { err: true }); }
      paint();
    };
    // 新: a model the menu did not have the last time it was opened. Each kind has its own baseline
    // (nothing is new the very first time, nor a whole kind the menu shows for the first time);
    // without one, a model the latest refresh newly brought (`new`) still counts.
    const kind = (k) => { const ks = o.kinds?.(); return !ks || ks.includes(k); };
    const beside = (d) => (kind("claude") && !o.claudeOnly ? [["codex", d.codex?.ready ? (d.codex.models?.length ? d.codex.models : [{ id: "selected", label: "預設" }]) : []], ["key", d.key?.ready ? [{ id: d.key.model, label: refLabel(`key:${d.key.model}`, d) }] : []]] : []).filter(([, x]) => x.length);
    const refsOf = (d) => [...(kind("claude") ? d.claude?.models ?? [] : []).map((x) => `claude:${x.id}`), ...(kind("local") ? d.local?.models ?? [] : []).map((x) => `local:${x.id}`), ...(kind("agy") && o.google?.() && d.google?.available ? d.google.models ?? [] : []).filter((x) => !/^claude/i.test(x.id)).map((x) => `agy:${x.id}`)];
    function freshOf(d, seen) {
      if (!seen.length) return [];
      const brought = new Set([...(d.google?.new ?? []).map((id) => `agy:${id}`), ...(d.claude?.models ?? []).filter((x) => x.new).map((x) => `claude:${x.id}`)]);
      const known = new Set(seen.map((r) => r.slice(0, r.indexOf(":"))));
      return refsOf(d).filter((r) => !seen.includes(r) && (known.has(r.slice(0, r.indexOf(":"))) || brought.has(r)));
    }
    const put = (m) => {
      const r = b.getBoundingClientRect();
      m.style.left = `${Math.max(8, Math.min(r.left, innerWidth - m.offsetWidth - 8))}px`;
      m.style.top = `${Math.max(8, Math.min(r.bottom + 4, innerHeight - m.offsetHeight - 8))}px`;
    };
    function draw(m, d, fresh) {
      const v = value(), free = !!o.unrestricted?.();
      const autoRef = !v ? autoPickedRef(d) : null;
      const mark = () => h("span", { class: "new" }, "新");
      const seg = (label, items, inside = true) => h("div", { class: "seg", role: "group", "aria-label": label },
        items.map(([ref, text, on, title, autoHit]) => {
          const picked = Boolean(on ?? ref === v);
          const isAuto = !v && !picked && (autoHit ?? (autoRef === ref));
          const cls = [fresh.has(ref) ? "fresh" : "", isAuto ? "is-auto-picked" : ""].filter(Boolean).join(" ") || null;
          const tip = isAuto ? "目前自動選用" : (title ?? null);
          return h("button", { type: "button", role: "menuitemradio", class: cls, "aria-checked": String(picked), "aria-pressed": String(picked), title: tip, "aria-label": title ?? null, onclick: () => pick(ref) }, text, inside && fresh.has(ref) ? mark() : null);
        }));
      // a named row carries ONE mark, on its name (never one per button); when only some of its
      // models are new, those buttons are in the mark's colour
      const mrow = (cls, fam, items) => {
        const n = items.filter(([ref]) => fresh.has(ref)).length;
        return h("div", { class: cls + (n && n < items.length ? " some-new" : "") }, h("span", { class: "lbl" }, h("span", { class: "nm", title: fam }, fam), n ? mark() : null), seg(fam, items, false));
      };
      const auto = h("button", { type: "button", class: "it", role: "menuitemradio", "aria-checked": String(!v), "aria-current": v ? null : "true", onclick: () => pick("") }, h("span", { class: "lbl" }, "自動"));
      // 更新模型清單: the lists again now, the menu redrawn where it is; what it brought is 新
      const again = refreshButton((nd) => {
        if (!m.isConnected || !nd) return;
        const seen = o.seen?.() ?? [];
        for (const r of freshOf(nd, seen)) fresh.add(r);
        draw(m, nd, fresh);
        paintIcons(m); put(m);
        m.querySelector(".lore-refresh")?.focus();
        if (refsOf(nd).some((x) => !seen.includes(x))) Promise.resolve(o.onSeen?.([...new Set([...seen, ...refsOf(nd)])])).catch(() => {});
        paint();
      });
      m.replaceChildren(h("div", { class: "mtop" }, auto, again));
      const C = kind("claude") ? d.claude?.models ?? [] : [];
      if (C.length) m.append(h("div", { class: "menu-sep", role: "separator" }), h("div", { class: "menu-head" }, "CLAUDE"), h("div", { class: "mrow full" }, seg("Claude", C.map((x) => [`claude:${x.id}`, x.label ?? x.id]))));
      // Codex and the own key stand beside Claude, once they are connected
      for (const [k, items] of beside(d)) m.append(h("div", { class: "menu-head" }, k === "codex" ? "CODEX" : "自備金鑰"), h("div", { class: "mrow full" }, seg(ENGINE_NAME[k], items.map((x) => [`${k}:${x.id}`, x.label ?? x.id]))));
      // what the Antigravity CLI offers (Google's models and the others it lists): a row per model
      const rows = kind("agy") && o.google?.() && d.google?.available ? googleRows(d.google.models) : new Map();
      if (rows.size) m.append(h("div", { class: "menu-head" }, "ANTIGRAVITY"));
      for (const [fam, items] of rows) m.append(mrow("mrow lv", fam, items.map((x) => [x.ref, x.text, undefined, x.label])));
      const fams = kind("local") ? localFamilies(d.local) : new Map();
      if (fams.size) {
        const groups = [...fams.values()].flatMap((f) => [...f.values()]);
        const sw = groups.some((g) => g.free.length) ? h("button", { type: "button", class: "sw", role: "switch", "aria-checked": String(free), "aria-pressed": String(free) }, "無審查", h("i")) : null;
        if (sw) sw.onclick = async () => {
          const on = !free;
          try {
            await o.onUnrestricted?.(on);
            // the chosen local model follows the switch to its other variant
            const g = groups.find((x) => [...x.plain, ...x.free].some((id) => `local:${id}` === v));
            const to = g ? `local:${variantOf(g, on, d.local?.model)}` : v;
            if (to !== v) { actual = ""; await o.onChange?.(to); paint(); }
          } catch (e) { toast(e.message, { err: true }); }
          draw(m, d, fresh);
          paintIcons(m);
        };
        m.append(h("div", { class: "menu-head" }, "本機", sw));
        for (const [fam, sizes] of fams) m.append(mrow("mrow", fam, [...sizes].map(([size, g]) => {
          const ids = [...g.plain, ...g.free];
          return [`local:${variantOf(g, free, d.local?.model)}`, size, ids.some((id) => `local:${id}` === v), undefined, Boolean(autoRef && ids.some((id) => `local:${id}` === autoRef))];
        })));
      }
    }
    b.onclick = async () => {
      if (openMenu?.anchor === b) { closeMenu(); return; }
      closeMenu();
      const d = (await engines.get(true)) ?? {};
      const m = h("div", { class: "menu model", role: "menu" });
      const refs = refsOf(d), seen = o.seen?.() ?? [];
      const fresh = new Set(freshOf(d, seen));
      draw(m, d, fresh);
      layer(b).append(m);
      paintIcons(m);
      put(m);
      b.setAttribute("aria-expanded", "true");
      const away = (e) => { if (!m.contains(e.target) && !b.contains(e.target)) closeMenu(); };
      const key = (e) => {
        const list = [...m.querySelectorAll("button:not(:disabled)")];
        const i = list.indexOf(document.activeElement);
        if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMenu(); b.focus(); }
        else if (e.key === "ArrowDown" || e.key === "ArrowRight") { e.preventDefault(); list[(i + 1) % list.length]?.focus(); }
        else if (e.key === "ArrowUp" || e.key === "ArrowLeft") { e.preventDefault(); list[(i - 1 + list.length) % list.length]?.focus(); }
      };
      setTimeout(() => document.addEventListener("pointerdown", away, true), 0);
      document.addEventListener("keydown", key, true);
      openMenu = { el: m, anchor: b, away, key };
      if (refs.some((x) => !seen.includes(x))) Promise.resolve(o.onSeen?.([...new Set([...seen, ...refs])])).catch(() => {});
    };
    engines.get(true);
    paint();
    return b;
  }

  // ── settings (the gear) ────────────────────────────────────────────
  let hasPerms = null;
  const SHARED_TABS = [
    { id: "general", label: "一般", build: buildGeneral, when: () => !!S.opts?.general || hasPerms !== false },
    { id: "look", label: "外觀", build: (el) => { const p = h("div"); el.append(p); LoreTheme.picker(p); if (S.opts?.look) { const x = h("div", { class: "set-sec" }); el.append(x); S.opts.look(x); } } },
    { id: "model", label: "模型", build: buildModels },
    { id: "sync", label: "同步", build: (el) => S.opts.sync(el), when: () => !!S.opts?.sync },
    { id: "keys", label: "快捷鍵", build: buildKeys },
  ];
  /** 一般: the app's own rows, then 權限 when the app declared permissions (GET /api/permissions). */
  async function buildGeneral(el) {
    if (S.opts?.general) await S.opts.general(el);
    const box = h("div", { class: "set-sec lore-perms" });
    el.append(box);
    const empty = () => !el.childNodes.length || (el.childNodes.length === 1 && el.firstChild === box);
    // the permissions may take a moment (the helpers start): the tab does not wait for them
    buildPermissions(box).then(() => {
      if (!box.isConnected || el.dataset.tab !== "general") return;
      if (!box.childNodes.length) box.remove(); else paintIcons(box);
      if (empty() && !S.opts?.general) {
        hasPerms = false;
        const tabBtn = dlg?.querySelector('button[data-tab="general"]');
        const nextBtn = dlg?.querySelector('button[role="tab"]:not([data-tab="general"])');
        if (tabBtn) tabBtn.remove();
        if (nextBtn) nextBtn.click();
        return;
      }
      if (empty() && !el.querySelector(".set-empty")) el.append(h("div", { class: "set-empty" }, "—"));
    });
  }
  // ── permissions (設定 → 一般 → 權限): asked all at once at the first launch, changed here after ──
  const PERM_STATUS = { granted: "已允許", denied: "已拒絕", not_determined: "尚未詢問", restricted: "受限制", unsupported: "不支援" };
  const permissions = {
    /** [{ id, label, status }]; [] when the app declared none (or has no such route). */
    async get() {
      try {
        const r = await fetch("/api/permissions", { cache: "no-store" });
        return r.ok ? (await r.json()).permissions ?? [] : [];
      } catch { return []; }
    },
    /** Ask `what` (or every never-asked one); the system's prompt shows only when never asked. */
    async request(what) {
      const r = await fetch("/api/permissions/request", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(what ? { what } : {}) });
      if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `${r.status}`);
      return (await r.json()).permissions ?? [];
    },
    /** System Settings at that permission's page (a denied one is changed there, never asked again). */
    async open(what) {
      try {
        const r = await fetch("/api/permissions/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ what }) });
        const v = await r.json().catch(() => ({}));
        if (!r.ok) throw new Error(v.error ?? `${r.status}`);
        if (!v.opened) toast("無法開啟系統設定", { err: true });
      } catch (e) { toast(e.message, { err: true }); }
    },
  };
  async function buildPermissions(box) {
    const list = await permissions.get();
    hasPerms = list.length > 0;
    box.textContent = "";
    if (!list.length) return;
    box.append(h("div", { class: "set-label" }, "權限"));
    for (const p of list) {
      const chip = h("span", { class: "chip" + (p.status === "granted" ? " ok" : "") }, PERM_STATUS[p.status] ?? p.status);
      const ask = p.status === "not_determined" ? h("button", { type: "button", class: "btn small" }, "詢問") : null;
      if (ask) ask.onclick = async () => {
        ask.disabled = true;
        try { await permissions.request(p.id); } catch (e) { toast(e.message, { err: true }); }
        if (box.isConnected) buildPermissions(box);
      };
      const open = p.status !== "unsupported" ? h("button", { type: "button", class: "btn small", onclick: () => permissions.open(p.id) }, "開啟系統設定") : null;
      box.append(h("div", { class: "set-row", dataset: { perm: p.id } }, h("span", { class: "k" }, p.label ?? p.id), chip, ask, open));
    }
    // back from System Settings: show what changed
    if (!box.dataset.watch) {
      box.dataset.watch = "1";
      const again = () => { if (box.isConnected) buildPermissions(box); else window.removeEventListener("focus", again); };
      window.addEventListener("focus", again);
    }
  }
  function buildKeys(el) {
    const list = shortcuts();
    let g = null, dl = null;
    for (const k of list) {
      if (k.group !== g) { g = k.group; el.append(h("div", { class: "set-label kbd-group" }, g)); dl = h("dl", { class: "kbd-list" }); el.append(dl); }
      dl.append(h("dt", {}, k.label), h("dd", {}, h("kbd", {}, k.keys)));
    }
  }
  let dlg = null;
  function settings(arg) {
    if (Array.isArray(arg)) { S.opts = { ...(S.opts ?? {}), settingsTabs: arg }; arg = undefined; }
    const tabs = [...SHARED_TABS.filter((t) => !t.when || t.when()), ...(S.opts?.settingsTabs ?? [])];
    if (!dlg) {
      dlg = h("dialog", { class: "dialog lore-settings", "aria-label": "設定" });
      dlg.addEventListener("close", () => { S.gear?.setAttribute("aria-expanded", "false"); });
      document.body.append(dlg);
    }
    dlg.textContent = "";
    const tl = h("div", { class: "tabs", role: "tablist" });
    const body = h("div", { class: "dlg-body", role: "tabpanel" });
    const show = (t) => {
      tl.querySelectorAll("button").forEach((b) => b.setAttribute("aria-selected", String(b.dataset.tab === t.id)));
      body.textContent = "";
      body.dataset.tab = t.id;
      Promise.resolve(t.build(body)).then(() => paintIcons(body));
      try { localStorage.setItem("lore.settings.tab", t.id); } catch {}
    };
    for (const t of tabs) tl.append(h("button", { type: "button", role: "tab", dataset: { tab: t.id }, class: t.id === "model" && pendingUpdates().length ? "has-news" : null, onclick: () => show(t) }, t.label));
    dlg.append(h("div", { class: "dlg" }, h("div", { class: "dlg-head" }, h("h2", {}, "設定"), tl, ico("x", "關閉 Esc", () => dlg.close(), { class: "ico close" })), body));
    let last = null;
    try { last = localStorage.getItem("lore.settings.tab"); } catch {}
    // When the gear dot is lit for a CLI update, guide straight to 模型 so the user immediately sees why.
    const guided = !arg && pendingUpdates().length ? tabs.find((t) => t.id === "model") : null;
    show(tabs.find((t) => t.id === arg) ?? guided ?? tabs.find((t) => t.id === last) ?? tabs[0]);
    // focus the panel, not the first tab: a freshly focused tab drew a clipped focus ring
    body.tabIndex = -1;
    if (!dlg.open) { dlg.showModal(); body.focus({ preventScroll: true }); }
    S.gear?.setAttribute("aria-expanded", "true");
    return dlg;
  }

  // ── form: a small dialog the app fills (title, fields, actions) ─────
  // build(body, dlg) puts the fields in; actions: [{ label, icon, primary, danger, run(dlg, body) }]
  // (run returns false to keep the dialog open); resolves with the clicked action's id/label, null on close.
  function form({ title, build, actions }) {
    return new Promise((resolve) => {
      const dlg = h("dialog", { class: "dialog small lore-form", "aria-label": title });
      const body = h("div", { class: "dlg-body" });
      const foot = h("div", { class: "dlg-foot" }, h("span", { class: "grow" }));
      let result = null;
      const finish = (v) => { result = v; dlg.close(); };
      for (const a of actions ?? [{ label: "確定", primary: true }]) {
        const b = h("button", { type: "button", class: "btn" + (a.primary ? " primary" : "") + (a.danger ? " danger" : "") }, a.icon ? icon(a.icon) : null, a.label);
        b.onclick = async () => {
          if (b.disabled) return;
          b.disabled = true;                     // a second click while it ran did the thing twice
          try { if ((await a.run?.(dlg, body)) !== false) finish(a.id ?? a.label); } finally { b.disabled = false; }
        };
        foot.append(b);
      }
      // Enter in a one-line field is the main button, as in every form
      body.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" || e.defaultPrevented || isImeEvent(e) || e.target.tagName !== "INPUT") return;
        e.preventDefault(); foot.querySelector(".btn.primary")?.click();
      });
      dlg.append(h("div", { class: "dlg" }, h("div", { class: "dlg-head" }, h("h2", {}, title), ico("x", "關閉 Esc", () => dlg.close(), { class: "ico close" })), body, foot));
      dlg.addEventListener("close", () => { dlg.remove(); resolve(result); });
      document.body.append(dlg);
      Promise.resolve(build?.(body, dlg)).then(() => { paintIcons(dlg); body.querySelector("input, textarea, select")?.focus(); });
      dlg.showModal();
    });
  }

  // ── the top bar ────────────────────────────────────────────────────
  const S = { opts: null };
  const STATUS = { saved: "已儲存", saving: "儲存中", dirty: "未儲存", syncing: "同步中", unsynced: "未同步", error: "未能儲存" };
  function brandNode(brand) {
    const b = h("button", { type: "button", class: "brand", "aria-label": "首頁" });
    const parts = String(brand ?? "").split("/");
    parts.forEach((p, i) => { if (i) b.append(h("b", {}, "/")); b.append(p); });
    return b;
  }
  /** Resizable side panels. cfg = { left: "#sel", right: "#sel", defaults: { left, right },
   *  min: 180 | { left, right }, max: 480 | { left, right } }. The width lives in the CSS vars
   *  --left-w / --right-w on <html> (apps use them in their grid, with their default as the
   *  fallback), is remembered per app in localStorage (a convenience), and every change fires
   *  `lore-resize` on document. Handle: pointer drag, arrows (Shift = x4), double-click = default. */
  function mountResize(app, cfg) {
    const key = `lore.panels.${app}`;
    let saved = {};
    try { saved = JSON.parse(localStorage.getItem(key)) ?? {}; } catch {}
    const pick = (v, w, d) => (v && typeof v === "object" ? v[w] : v) ?? d;
    const root = document.documentElement;
    const sides = {};
    const narrow = matchMedia("(max-width: 1100px)");
    function apply(w, px, persist) {
      const sd = sides[w];
      px = Math.round(Math.min(sd.max, Math.max(sd.min, px)));
      sd.w = px;
      root.style.setProperty(`--${w}-w`, `${px}px`);
      if (persist) { try { localStorage.setItem(key, JSON.stringify(Object.fromEntries(Object.entries(sides).map(([k, v]) => [k, v.w])))); } catch {} }
      sd.handle.setAttribute("aria-valuenow", String(px));
      place();
      document.dispatchEvent(new CustomEvent("lore-resize", { detail: { side: w, width: px } }));
    }
    function place() {
      for (const [w, sd] of Object.entries(sides)) {
        const el = document.querySelector(cfg[w]);
        const r = el?.getBoundingClientRect();
        const show = !!el && r.width > 0 && r.height > 0 && !narrow.matches && !document.querySelector(".at-home") && getComputedStyle(el).display !== "none";
        if (sd.handle.hidden === show) sd.handle.hidden = !show;
        if (!show) continue;
        const css = `left:${Math.round((w === "left" ? r.right : r.left) - 5)}px;top:${Math.round(r.top)}px;height:${Math.round(r.height)}px`;
        if (sd.css !== css) { sd.css = css; sd.handle.style.cssText = css; }
      }
    }
    for (const w of ["left", "right"]) {
      const el = cfg[w] && document.querySelector(cfg[w]);
      if (!el) continue;
      const handle = h("div", { class: "panel-resize", "data-side": w, role: "separator", "aria-orientation": "vertical", tabindex: "0", "aria-label": w === "left" ? "調整左側寬度" : "調整右側寬度", title: "拖曳調整寬度，連點兩下還原", hidden: true });
      const sd = sides[w] = { handle, w: 0, css: "", def: cfg.defaults?.[w] ?? (Math.round(el.getBoundingClientRect().width) || 260), min: pick(cfg.min, w, 180), max: pick(cfg.max, w, 480) };
      handle.setAttribute("aria-valuemin", String(sd.min));
      handle.setAttribute("aria-valuemax", String(sd.max));
      document.body.append(handle);
      let drag = null;
      handle.addEventListener("pointerdown", (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        handle.setPointerCapture(e.pointerId);
        drag = { x: e.clientX, w: sd.w };
        handle.classList.add("dragging");
        document.body.classList.add("panel-resizing");
      });
      handle.addEventListener("pointermove", (e) => {
        if (drag) apply(w, drag.w + (e.clientX - drag.x) * (w === "left" ? 1 : -1), false);
      });
      const end = () => { if (!drag) return; drag = null; handle.classList.remove("dragging"); document.body.classList.remove("panel-resizing"); apply(w, sd.w, true); };
      handle.addEventListener("pointerup", end);
      handle.addEventListener("pointercancel", end);
      handle.addEventListener("dblclick", () => apply(w, sd.def, true));
      handle.addEventListener("keydown", (e) => {
        if (e.key === "Home") { e.preventDefault(); apply(w, sd.def, true); return; }
        const dir = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
        if (!dir) return;
        e.preventDefault();
        apply(w, sd.w + dir * (w === "left" ? 1 : -1) * (e.shiftKey ? 48 : 12), true);
      });
      new ResizeObserver(place).observe(el);
      const start = Number(saved[w]);
      apply(w, Number.isFinite(start) && start > 0 ? start : sd.def, false);
    }
    narrow.addEventListener("change", place);
    addEventListener("resize", place);
    // the app shows/hides panels (home vs. document): re-place on class/hidden changes (not on our own handles)
    new MutationObserver((rs) => { if (rs.some((r) => !r.target.classList?.contains("panel-resize"))) requestAnimationFrame(place); })
      .observe(document.body, { attributes: true, subtree: true, attributeFilter: ["hidden", "class"] });
    requestAnimationFrame(place);
    return { set: (w, px) => sides[w] && apply(w, px, true), reset: (w) => sides[w] && apply(w, sides[w].def, true), place };
  }

  function mount(opts) {
    S.opts = opts;
    if (opts.app && opts.app !== "le") startFocus(opts.app);
    let top = $(opts.host);
    if (!top || top.tagName !== "HEADER") {
      const into = top ?? document.body;
      top = h("header", { class: "top" });
      into.prepend(top);
    }
    top.classList.add("top", "lore-top");
    top.setAttribute("data-tauri-drag-region", "");
    top.textContent = "";
    const slot = (name) => h("div", { class: `slot slot-${name}` });
    const lead = slot("lead"), primary = slot("primary"), right = slot("right");
    const drawers = opts.drawers ?? {};
    const toggles = {};
    const drawerEl = (w) => $(drawers[w]);
    function drawer(which, force) {
      const el = drawerEl(which);
      if (!el) return;
      const on = force ?? !el.classList.contains("open");
      el.classList.toggle("open", on);
      toggles[which]?.setAttribute("aria-pressed", String(on));
      if (on) { const other = which === "left" ? "right" : "left"; if (drawerEl(other)?.classList.contains("open") && innerWidth <= 760) drawer(other, false); }
    }
    for (const w of ["left", "right"]) {
      const el = drawerEl(w);
      if (!el) continue;
      el.classList.add(`drawer-${w}`);
      toggles[w] = ico(w === "left" ? drawers.leftIcon ?? "panelLeft" : drawers.rightIcon ?? "panel", (w === "left" ? drawers.leftLabel : drawers.rightLabel) ?? (w === "left" ? "導覽" : "面板"), () => drawer(w), { class: "ico narrow-only", "aria-pressed": "false" });
    }
    if (toggles.left) top.append(toggles.left);
    const brand = brandNode(opts.brand);
    brand.onclick = () => opts.home?.();
    top.append(brand);

    // 文件選單 名稱 ▾
    let nameEl = null, pick = null;
    if (opts.picker) {
      nameEl = h("span", { class: "name" }, opts.picker.name ?? "");
      pick = h("button", { type: "button", class: "picker", "aria-haspopup": "menu", "aria-expanded": "false", "aria-label": "文件" },
        h("span", { "data-icon": opts.picker.icon ?? "file" }), nameEl, h("span", { class: "caret", "data-icon": "chevron" }));
      pick.onclick = async () => {
        const recent = (await opts.picker.recent?.()) ?? [];
        const items = [...recent];
        const acts = opts.picker.actions ?? [];
        if (items.length && acts.length) items.push("-");
        items.push(...acts);
        if (opts.home && !acts.some((a) => a.label === "首頁")) items.push("-", { icon: "home", label: "首頁", run: opts.home });
        menu(pick, items);
      };
      top.append(pick);
    }
    // the status chip
    const chip = h("button", { type: "button", class: "fstate", hidden: true });
    let chipAction = null;
    chip.onclick = () => { if (chipAction) chipAction(chip.dataset.state); };
    top.append(chip, lead);

    // primary 1–4, AI last
    for (const p of opts.primary ?? []) primary.append(ico(p.icon, p.label, runOrMenu(p), { id: p.id, "aria-haspopup": p.menu ? "menu" : null, "aria-pressed": p.pressed == null ? null : String(p.pressed) }));
    if (opts.ai) primary.append(ico(opts.ai.icon ?? "spark", opts.ai.label ?? "AI", runOrMenu(opts.ai), { id: opts.ai.id ?? "actAI", "aria-haspopup": opts.ai.menu ? "menu" : null }));
    if (toggles.right) primary.append(toggles.right);
    top.append(primary);

    // right: [undo redo] 對照表 · 匯出▾ · 齒輪
    let undoB = null, redoB = null;
    if (opts.undo) {
      undoB = ico("undo", "復原 ⌘Z", () => opts.undo.undo(), { disabled: true });
      redoB = ico("redo", "重做 ⇧⌘Z", () => opts.undo.redo(), { disabled: true });
      right.append(h("span", { class: "edit-only" }, undoB, redoB, h("span", { class: "vsep" })));
    }
    if (opts.notation) right.append(ico("book", "對照表", typeof opts.notation === "function" ? opts.notation : opts.notation.run, { id: "actNotation" }));
    if (opts.export?.length) right.append(ico("download", "匯出", (e) => menu(e.currentTarget, opts.export), { id: "actExport", "aria-haspopup": "menu" }));
    S.gear = ico("gear", "設定 ⌘,", () => settings(), { id: "actSettings", "aria-haspopup": "dialog" });
    right.append(S.gear);
    document.addEventListener("lore-engines", () => updateNews());
    setTimeout?.(() => engines.get(), 1500); // apps without a model chip ask once, for the dot
    if (!opts.general) permissions.get().then((l) => { hasPerms = l.length > 0; });
    top.append(right);
    paintIcons(top);

    // keys: ⌘S ⌘F ⌘, (⌘Z stays the app's: it knows what is being edited)
    document.addEventListener("keydown", (e) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.isComposing) return;
      const k = e.key.toLowerCase();
      if (k === "f" && !e.shiftKey && opts.search) { e.preventDefault(); opts.search(); }
      else if (k === "s" && !e.shiftKey && opts.save) { e.preventDefault(); opts.save(); }
      else if (k === "," && !e.shiftKey) { e.preventDefault(); settings(); }
    });
    // draggable inner edges of the side panels (≥1100px): --left-w / --right-w on <html>
    const resize = opts.resize ? mountResize(opts.app ?? "app", opts.resize) : null;
    // back to wide: drawers close
    matchMedia("(max-width: 1100px)").addEventListener("change", (m) => { if (!m.matches) { drawer("left", false); drawer("right", false); } });

    const shell = {
      el: top,
      slots: { lead, primary, right },
      drawer,
      resize,
      setName(n) { if (nameEl) { nameEl.textContent = n ?? ""; pick.title = n ?? ""; } },
      /** state: saved saving dirty syncing unsynced error | null (hidden). label/title/action override per call. */
      setStatus(state, o = {}) {
        chip.hidden = !state;
        if (!state) { chip.dataset.state = ""; return; }
        chip.className = `fstate ${state}`;
        chip.dataset.state = state;
        chip.textContent = "";
        const text = o.label ?? STATUS[state] ?? state;
        chip.append(h("i"), text);
        chip.title = o.title ?? "";
        chip.setAttribute("aria-label", text);
        chipAction = o.action ?? (opts.status?.onClick && (opts.status.clickable ?? ["dirty", "unsynced", "error"]).includes(state) ? opts.status.onClick : null);
        chip.classList.toggle("can-act", !!chipAction);
      },
      editing(on) { top.classList.toggle("editing", !!on); },
      /** On the home screen: only brand, drawer toggles and the gear (no document, no status, no tools). */
      home(on) { top.classList.toggle("at-home", !!on); if (on) top.classList.remove("editing"); },
      setUndo({ undo, redo } = {}) {
        if (!undoB) return;
        undoB.disabled = !undo; redoB.disabled = !redo;
        undoB.setAttribute("aria-label", undo ? `復原「${undo}」⌘Z` : "復原 ⌘Z");
        redoB.setAttribute("aria-label", redo ? `重做「${redo}」⇧⌘Z` : "重做 ⇧⌘Z");
      },
      settings,
    };
    S.shell = shell;
    return shell;
  }

  // ── the app in front, told to L-Echo (lore_shell::focus, docs/echo-focus.md) ──
  // LoreShell.focus({
  //   doc: () => ({ doc, title, state }),      // the open document and where he is in it ("" = none); optional
  //   acts: { page: () => {…} },               // a Mode function L-Echo asked the page to start; optional
  //   onTurn: () => {…},                       // the window is in front again: L-Echo may have added turns; optional
  //   area: () => ({ clear: el, room: el }),   // the main area L-Echo must not cover, and where it may sit; optional
  // });
  // LoreShell.focus.now();                     // the document or the place in it changed: tell L-Echo now
  // mount() starts it for every app but L-Echo itself; an app that never calls focus() only says it is in front.
  // (commons/ui/focus.js does it; opts given before it has loaded are kept)
  let focusOpts = null;
  let focusReady = null;
  const focus = (o) => { focusOpts = o; window.LoreFocus?.set(o); };
  focus.get = () => focusOpts;
  focus.now = () => window.LoreFocus?.now();
  focus.invoke = async (o) => {
    if (!window.LoreFocus && focusReady) await focusReady;
    if (!window.LoreFocus?.invoke) throw new Error("LoreFocus 尚未載入");
    return window.LoreFocus.invoke(o);
  };
  function startFocus(app) {
    const go = () => { if (focusOpts) window.LoreFocus.set(focusOpts); window.LoreFocus.start(app); };
    if (window.LoreFocus) { go(); return; }
    if (document.querySelector('script[data-lore-focus]')) return;
    const el = document.createElement("script");
    el.src = "/focus.js";
    el.dataset.loreFocus = "1";
    focusReady = new Promise((resolve) => {
      el.onload = () => { go(); resolve(); };
      el.onerror = () => resolve();
    });
    document.head.appendChild(el);
  }

  // Global IME guard for macOS WKWebView/Safari: compositionend fires just before keydown(Enter)
  // when confirming a candidate, leaving e.isComposing === false. Stop that Enter in capture phase
  // on text inputs so no handler anywhere mistakes candidate selection for submit.
  let imeComposing = false;
  let imeEndAt = 0;
  document.addEventListener("compositionstart", () => { imeComposing = true; }, true);
  document.addEventListener("compositionend", () => { imeComposing = false; imeEndAt = performance.now(); }, true);
  const isImeEvent = (e) => Boolean(imeComposing || e.isComposing || e.keyCode === 229 || (performance.now() - imeEndAt) < 120);
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !isImeEvent(e)) return;
    const t = e.target;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.isContentEditable)) {
      e.stopImmediatePropagation();
    }
  }, true);

  window.LoreShell = { mount, place, focus, toast, ask, form, menu, closeMenu, settings, engineChip, modelMenu, connections: (el) => { el.dataset.tab = "model"; el.dataset.only = "connections"; return buildModels(el); }, engines, permissions, block, shortcuts, parseKeys, composing: isImeEvent, appLabel: appName, formatLocalStatus, refLabel, refShort };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", wireTips); else wireTips();
})();

// ── links between the Lore apps: lore-<app>://… with an http fallback ──
//   lore-pc://open?path=<file>          http://127.0.0.1:7878/?open=<file>
//   lore-pc://bookjob/<id>              http://127.0.0.1:7878/?book-job=<id>   (寫書 job, docs/book.md)
//   lore-pc://booksetup/<id>            http://127.0.0.1:7878/?book-setup=<id> (寫書 start panel, filled in by another app)
//   lore-sc://deck/<name>               http://127.0.0.1:7880/?deck=<name>
//   lore-sc://job/<id>                  http://127.0.0.1:7880/?job=<id>   (論文報告 job)
//   lore-lr://paper/<sha>?page=<n>      http://127.0.0.1:7890/?paper=<sha>&page=<n>
//   lore-crs://district/<id>            http://127.0.0.1:7910/?district=<id>
//   lore-kb://node/<id>                 http://127.0.0.1:7700/#/node/<id>
//   lore-ch://project/<id>              http://127.0.0.1:…/?p=<id>
//   lore-lc://meeting/<id>              http://127.0.0.1:…/?meeting=<id>
//   lore-<app>://research/<id>          its part of a piece of research (docs/research-flow.md): /?research=<id>
//   lore-<app>://                       the app's home
// open(): the desktop shell's hook (window.LoreDesktop.openUrl) when there is
// one, else POST /api/links/open { url } on this app's server (it hands the URL
// to the OS: it starts the app when it is not running), else the http address in a new
// window. open(app, params, { background: true }) starts the app behind the current window
// (`open -g -a`, the link's page is not opened) when only its server is needed. The ports are the dev servers' defaults;
// LoreLinks.ports is overridden by what the running desktop apps recorded (ready / refresh());
// ensure(app) starts it in the background and waits.
(() => {
  const enc = encodeURIComponent;
  const ports = { pc: 7878, sc: 7880, lr: 7890, kb: 7700, ls: 7900, crs: 7910, lb: 7920 }; // L-Chron and L-Council have no fixed one
  const FORMS = {
    pc: (p) => (p.booksetup ? [`booksetup/${enc(p.booksetup)}`, `/?book-setup=${enc(p.booksetup)}`] : p.bookjob ? [`bookjob/${enc(p.bookjob)}`, `/?book-job=${enc(p.bookjob)}`] : p.note ? [`note/${enc(p.note)}`, `/?note=${enc(p.note)}`] : p.path ? [`open?path=${enc(p.path)}`, `/?open=${enc(p.path)}`] : ["", "/"]),
    sc: (p) => (p.deck ? [`deck/${enc(p.deck)}`, `/?deck=${enc(p.deck)}`] : p.job ? [`job/${enc(p.job)}`, `/?job=${enc(p.job)}`] : ["", "/"]),
    lr: (p) => (p.paper ? [`paper/${enc(p.paper)}${p.page ? `?page=${enc(p.page)}` : ""}`, `/?paper=${enc(p.paper)}${p.page ? `&page=${enc(p.page)}` : ""}`] : ["", "/"]),
    crs: (p) => (p.district ? [`district/${enc(p.district)}`, `/?district=${enc(p.district)}`] : ["", "/"]),
    kb: (p) => (p.pending ? [`pending/${enc(p.pending)}`, `/#/pending/${enc(p.pending)}`] : p.node ? [`node/${enc(p.node)}`, `/#/node/${enc(p.node)}`] : ["", "/"]),
    lb: (p) => (p.study ? [`study/${enc(p.study)}${p.exp ? `/exp/${enc(p.exp)}` : ""}`, `/?study=${enc(p.study)}${p.exp ? `&exp=${enc(p.exp)}` : ""}`] : ["", "/"]),
    ch: (p) => (p.project ? [`project/${enc(p.project)}`, `/?p=${enc(p.project)}`] : ["", "/"]),
    lc: (p) => (p.meeting ? [`meeting/${enc(p.meeting)}`, `/?meeting=${enc(p.meeting)}`] : ["", "/"]),
    le: () => ["", "/"],
    ls: (p) => (p.path ? [`open?path=${enc(p.path)}`, `/?path=${enc(p.path)}`] : p.q ? [`search?q=${enc(p.q)}`, `/?q=${enc(p.q)}`] : ["", "/"]),
    ct: () => ["", "/"],
  };
  function url(app, params = {}) {
    const f = FORMS[app];
    if (!f) throw new Error(`unknown app ${app}`);
    const [s, path] = params.research ? [`research/${enc(params.research)}`, app === "kb" ? `/#/research/${enc(params.research)}` : `/?research=${enc(params.research)}`] : f(params);
    return { scheme: `lore-${app}://${s}`, http: ports[app] ? `http://127.0.0.1:${ports[app]}${path}` : "" };
  }
  let last = { s: "", t: 0 };   // a double press opened the next app twice
  // background: start the app behind this window (only its server is needed); no new window either.
  async function open(app, params, { background = false } = {}) {
    const u = url(app, params);
    if (!background) { if (last.s === u.scheme && Date.now() - last.t < 1000) return; last = { s: u.scheme, t: Date.now() }; }
    if (!background && window.LoreDesktop?.openUrl) return window.LoreDesktop.openUrl(u.scheme);
    try {
      const r = await fetch("/api/links/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ url: u.scheme, background }) });
      if (r.ok) return;
    } catch {}
    if (!background && u.http) window.open(u.http, "_blank", "noopener");
  }
  // The desktop apps run on free ports and record them (GET /api/links/ports, from the
  // servers' shared runtime file): fetched once at startup, then on demand.
  const live = {};
  async function refresh() {
    try {
      const r = await fetch("/api/links/ports", { cache: "no-store" });
      if (r.ok) {
        const m = await r.json();
        for (const k of Object.keys(live)) delete live[k];
        for (const [app, port] of Object.entries(m ?? {})) if (Number.isInteger(port) && port > 0 && port < 65536) { live[app] = port; ports[app] = port; }
      }
    } catch {}
    return live;
  }
  // The other app's port: when it is not running, open it (the scheme starts the app) and
  // wait for its port to appear, started behind this window (only its server is needed).
  // onWait() fires once when the wait starts. null = it did not come.
  async function ensure(app, { timeout = 20000, onWait } = {}) {
    await refresh();
    if (live[app]) return live[app];
    onWait?.();
    await open(app, {}, { background: true });
    const end = Date.now() + timeout;
    while (Date.now() < end) {
      await new Promise((ok) => setTimeout(ok, 500));
      await refresh();
      if (live[app]) return live[app];
    }
    return null;
  }
  const ready = refresh();
  window.LoreLinks = { url, open, ports, live, ready, refresh, ensure };
})();
