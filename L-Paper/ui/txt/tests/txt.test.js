"use strict";
const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

// ── Minimal Fake DOM & Harness (zero external deps) ───────────────────────────
class FakeEvent {
  constructor(type, init = {}) {
    this.type = type;
    this.bubbles = !!init.bubbles;
    this.isComposing = !!init.isComposing;
    this.key = init.key ?? "";
    this.metaKey = !!init.metaKey;
    this.ctrlKey = !!init.ctrlKey;
    this.altKey = !!init.altKey;
    this.shiftKey = !!init.shiftKey;
    this.defaultPrevented = false;
  }
  preventDefault() { this.defaultPrevented = true; }
}

class FakeClassList {
  constructor(el) { this._el = el; this._set = new Set(); }
  add(...cs) { cs.forEach((c) => c && this._set.add(c)); this._sync(); }
  remove(...cs) { cs.forEach((c) => this._set.delete(c)); this._sync(); }
  toggle(c, force) {
    if (force === undefined) this._set.has(c) ? this._set.delete(c) : this._set.add(c);
    else if (force) this._set.add(c);
    else this._set.delete(c);
    this._sync();
  }
  contains(c) { return this._set.has(c); }
  _fromString(s) { this._set = new Set(String(s || "").split(/\s+/).filter(Boolean)); }
  _sync() { this._el._className = [...this._set].join(" "); }
}

class FakeElement {
  constructor(tag, doc) {
    this.tagName = tag.toUpperCase();
    this.ownerDocument = doc;
    this.id = "";
    this._className = "";
    this.classList = new FakeClassList(this);
    this.dataset = {};
    this.attributes = new Map();
    this.style = {
      _props: new Map(),
      setProperty(k, v) { this._props.set(k, String(v)); },
      getPropertyValue(k) { return this._props.get(k) ?? ""; },
    };
    this.hidden = false;
    this.parentNode = null;
    this.childNodes = [];
    this._textContent = "";
    this.value = "";
    this.selectionStart = 0;
    this.selectionEnd = 0;
    this.scrollTop = 0;
    this.title = "";
    this.placeholder = "";
    this.spellcheck = true;
    this.type = "";
    this._listeners = new Map();
    this.onclick = null;
    this.oninput = null;
    this.onkeydown = null;
    this.onmousedown = null;
    this.focused = false;
    this.rangeTextCalls = [];
  }
  get className() { return this._className; }
  set className(v) { this._className = String(v || ""); this.classList._fromString(this._className); }
  get children() { return this.childNodes.filter((n) => n instanceof FakeElement); }
  get textContent() {
    if (this.childNodes.length === 0) return this._textContent;
    return this.childNodes.map((n) => (typeof n === "string" ? n : n.textContent)).join("");
  }
  set textContent(v) {
    this.childNodes = [];
    this._textContent = v == null ? "" : String(v);
  }
  setAttribute(k, v) {
    this.attributes.set(k, String(v));
    if (k === "id") this.id = String(v);
    if (k === "class") this.className = String(v);
  }
  getAttribute(k) { return this.attributes.has(k) ? this.attributes.get(k) : null; }
  _detach(node) {
    if (node instanceof FakeElement && node.parentNode) {
      const idx = node.parentNode.childNodes.indexOf(node);
      if (idx >= 0) node.parentNode.childNodes.splice(idx, 1);
      node.parentNode = null;
    }
  }
  append(...nodes) {
    for (const n of nodes) {
      if (n == null) continue;
      if (n instanceof FakeElement) { this._detach(n); n.parentNode = this; }
      this.childNodes.push(n);
    }
  }
  prepend(...nodes) {
    for (let i = nodes.length - 1; i >= 0; i--) {
      const n = nodes[i];
      if (n == null) continue;
      if (n instanceof FakeElement) { this._detach(n); n.parentNode = this; }
      this.childNodes.unshift(n);
    }
  }
  insertBefore(node, ref) {
    this._detach(node);
    if (node instanceof FakeElement) node.parentNode = this;
    const idx = ref ? this.childNodes.indexOf(ref) : -1;
    if (idx >= 0) this.childNodes.splice(idx, 0, node);
    else this.childNodes.push(node);
    return node;
  }
  replaceChildren(...nodes) {
    this.childNodes.forEach((n) => { if (n instanceof FakeElement) n.parentNode = null; });
    this.childNodes = [];
    this._textContent = "";
    this.append(...nodes);
  }
  remove() { this._detach(this); }
  focus() { this.focused = true; if (this.ownerDocument) this.ownerDocument.activeElement = this; }
  select() { this.selectionStart = 0; this.selectionEnd = this.value.length; }
  setSelectionRange(a, b) {
    const len = this.value.length;
    this.selectionStart = Math.max(0, Math.min(len, a));
    this.selectionEnd = Math.max(this.selectionStart, Math.min(len, b));
  }
  setRangeText(replacement, start = this.selectionStart, end = this.selectionEnd, mode = "preserve") {
    const rep = String(replacement);
    this.rangeTextCalls.push({ replacement: rep, start, end, mode });
    this.value = this.value.slice(0, start) + rep + this.value.slice(end);
    if (mode === "select") {
      this.selectionStart = start;
      this.selectionEnd = start + rep.length;
    } else if (mode === "end") {
      this.selectionStart = start + rep.length;
      this.selectionEnd = start + rep.length;
    } else if (mode === "start") {
      this.selectionStart = start;
      this.selectionEnd = start;
    }
  }
  addEventListener(type, fn) {
    if (!this._listeners.has(type)) this._listeners.set(type, new Set());
    this._listeners.get(type).add(fn);
  }
  removeEventListener(type, fn) {
    this._listeners.get(type)?.delete(fn);
  }
  dispatchEvent(ev) {
    if (ev.type === "click" && typeof this.onclick === "function") this.onclick(ev);
    if (ev.type === "input" && typeof this.oninput === "function") this.oninput(ev);
    if (ev.type === "keydown" && typeof this.onkeydown === "function") this.onkeydown(ev);
    for (const fn of [...(this._listeners.get(ev.type) ?? [])]) fn(ev);
    if (ev.bubbles && this.parentNode) this.parentNode.dispatchEvent(ev);
    return !ev.defaultPrevented;
  }
  matchesSimple(sel) {
    const s = sel.trim();
    if (!s) return false;
    // Handle attribute selector like dialog[open]
    const attrMatch = /^([a-zA-Z0-9_-]*)\[([a-zA-Z0-9_-]+)\]$/.exec(s);
    if (attrMatch) {
      const [, tag, attr] = attrMatch;
      if (tag && this.tagName !== tag.toUpperCase()) return false;
      return this.attributes.has(attr);
    }
    // Parse tag, #id, .class parts
    let rem = s;
    const tagMatch = /^[a-zA-Z][a-zA-Z0-9-]*/.exec(rem);
    if (tagMatch) {
      if (this.tagName !== tagMatch[0].toUpperCase()) return false;
      rem = rem.slice(tagMatch[0].length);
    }
    while (rem.length > 0) {
      if (rem[0] === "#") {
        const m = /^#([a-zA-Z0-9_-]+)/.exec(rem);
        if (!m || this.id !== m[1]) return false;
        rem = rem.slice(m[0].length);
      } else if (rem[0] === ".") {
        const m = /^\.([a-zA-Z0-9_-]+)/.exec(rem);
        if (!m || !this.classList.contains(m[1])) return false;
        rem = rem.slice(m[0].length);
      } else {
        return false;
      }
    }
    return true;
  }
  querySelectorAll(selector) {
    const parts = selector.trim().split(/\s+/);
    const results = [];
    const walk = (node, ancestors) => {
      for (const ch of node.children) {
        if (matchesDescendant(ch, ancestors, parts)) results.push(ch);
        walk(ch, [...ancestors, ch]);
      }
    };
    walk(this, [this]);
    return results;
  }
  querySelector(selector) { return this.querySelectorAll(selector)[0] ?? null; }
}

function matchesDescendant(el, ancestors, parts) {
  if (!el.matchesSimple(parts[parts.length - 1])) return false;
  let pi = parts.length - 2;
  let ai = ancestors.length - 1;
  while (pi >= 0 && ai >= 0) {
    if (ancestors[ai].matchesSimple(parts[pi])) pi--;
    ai--;
  }
  return pi < 0;
}

class FakeDocument {
  constructor() {
    this.body = new FakeElement("body", this);
    this.activeElement = null;
    this._listeners = new Map();
    // Standard L-Paper DOM skeleton
    const app = this.createElement("div");
    app.className = "app";
    const left = this.createElement("aside");
    left.className = "left";
    const pageArea = this.createElement("main");
    pageArea.className = "page-area";
    pageArea.id = "pageArea";
    const statusbar = this.createElement("div");
    statusbar.className = "statusbar";
    statusbar.id = "statusbar";
    pageArea.append(statusbar);
    const right = this.createElement("aside");
    right.className = "right";
    const legacyBlock = this.createElement("section");
    legacyBlock.className = "block";
    right.append(legacyBlock);
    const actFile = this.createElement("button");
    actFile.id = "actFile";
    app.append(actFile, left, pageArea, right);
    this.body.append(app);
  }
  createElement(tag) { return new FakeElement(tag, this); }
  querySelector(sel) { return this.body.querySelector(sel); }
  querySelectorAll(sel) { return this.body.querySelectorAll(sel); }
  addEventListener(type, fn) {
    if (!this._listeners.has(type)) this._listeners.set(type, new Set());
    this._listeners.get(type).add(fn);
  }
  removeEventListener(type, fn) { this._listeners.get(type)?.delete(fn); }
  dispatchEvent(ev) {
    for (const fn of [...(this._listeners.get(ev.type) ?? [])]) fn(ev);
    return !ev.defaultPrevented;
  }
}

function fakeFetch(routes = {}) {
  const calls = [];
  const fn = async (url, opts = {}) => {
    const method = (opts.method ?? "GET").toUpperCase();
    const headers = Object.fromEntries(Object.entries(opts.headers ?? {}).map(([k, v]) => [k.toLowerCase(), v]));
    calls.push({ method, url, headers, body: opts.body });
    const key = Object.keys(routes).find((k) => {
      const [m, p] = k.split(" ");
      if (m !== method) return false;
      const re = new RegExp("^" + p.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\\\{[^}]+\\\}/g, "[^/?]+") + "(\\?.*)?$");
      return re.test(url);
    });
    if (!key) {
      return {
        ok: false, status: 404,
        json: async () => ({ error: `no route ${method} ${url}` }),
        text: async () => JSON.stringify({ error: `no route ${method} ${url}` }),
      };
    }
    const r = (await routes[key]({ method, url, headers, body: opts.body })) ?? {};
    const status = r.status ?? 200;
    const rawText = r.text ?? JSON.stringify(r.json ?? {});
    return {
      ok: status >= 200 && status < 300,
      status,
      json: async () => r.json ?? JSON.parse(rawText),
      text: async () => rawText,
    };
  };
  fn.calls = calls;
  return fn;
}

function createEnv(routes = {}, extra = {}) {
  const document = new FakeDocument();
  const storageMap = new Map();
  const localStorage = {
    getItem: (k) => (storageMap.has(k) ? storageMap.get(k) : null),
    setItem: (k, v) => storageMap.set(k, String(v)),
    removeItem: (k) => storageMap.delete(k),
  };
  const fetch = fakeFetch(routes);
  const toasts = [];
  const asks = [];
  const frameCalls = { names: [], statusCount: 0, settled: 0 };
  const homeCalls = { closed: 0 };
  const vaultCalls = { onAfterSave: [], renderPanel: [], renderChip: [] };

  let askHandler = async () => null;
  const LoreShell = {
    toast: (msg, opts) => toasts.push({ msg, opts }),
    ask: async (anchor, lines, choices) => {
      asks.push({ anchor, lines, choices });
      return askHandler(lines, choices);
    },
  };
  const PCFrame = {
    setName: (name, p) => frameCalls.names.push({ name, path: p }),
    status: () => { frameCalls.statusCount++; },
    settle: async () => { frameCalls.settled++; },
  };
  const PCHome = {
    close: () => { homeCalls.closed++; },
  };
  const LoreSelection = {
    quiet: (fn) => fn(),
    send: () => {},
  };

  let afterSaveHandler = async () => null;
  const PCVault = {
    onAfterSave: async (args) => {
      vaultCalls.onAfterSave.push(args);
      return afterSaveHandler(args);
    },
    renderPanel: (container, opts) => {
      vaultCalls.renderPanel.push(opts);
      const marker = document.createElement("div");
      marker.className = "vault-panel-mock";
      marker.textContent = opts.vault?.rel_path || opts.path || "";
      container.append(marker);
    },
    renderChip: (container, opts) => {
      vaultCalls.renderChip.push(opts);
      const chip = document.createElement("span");
      chip.className = "vault-chip-mock";
      chip.textContent = opts.inDrafts ? "草稿" : (opts.vault?.l1 || "已歸檔");
      container.append(chip);
    },
  };

  const state = extra.state ?? { paper: null, reports: [], cur: { s: 0, p: 0 } };
  const windowObj = {
    fetch,
    localStorage,
    LoreShell,
    PCFrame,
    PCHome,
    PCVault,
    LoreSelection,
    PCDocxView: extra.PCDocxView ?? { isOpen: () => false, close: async () => true },
    ...extra.window,
  };

  const ctx = vm.createContext({
    window: windowObj,
    globalThis: undefined,
    document,
    Event: FakeEvent,
    fetch,
    localStorage,
    state,
    LoreShell,
    PCFrame,
    PCHome,
    PCVault,
    LoreSelection,
    console,
    setTimeout,
    clearTimeout,
    Promise,
    Date,
    Math,
    JSON,
    Map,
    Set,
    Error,
    encodeURIComponent,
    decodeURIComponent,
    ...extra.globals,
  });
  ctx.globalThis = ctx;

  const src = fs.readFileSync(path.join(__dirname, "..", "view.js"), "utf8");
  vm.runInContext(src, ctx, { filename: "txt/view.js" });

  return {
    PCTxtView: ctx.window.PCTxtView,
    document,
    fetch,
    toasts,
    asks,
    frameCalls,
    homeCalls,
    vaultCalls,
    state,
    setAsk: (fn) => { askHandler = fn; },
    setAfterSave: (fn) => { afterSaveHandler = fn; },
  };
}

// ── Tests ─────────────────────────────────────────────────────────────────────
const tests = {
  async stats_chinese_english_multiline() {
    const { PCTxtView } = createEnv();

    assert.deepEqual(PCTxtView._stats(""), { chars: 0, cjk: 0, words: 0, lines: 0 });
    assert.deepEqual(PCTxtView._stats("你好，世界！"), { chars: 6, cjk: 4, words: 4, lines: 1 });
    assert.deepEqual(PCTxtView._stats("Hello, world!"), { chars: 13, cjk: 0, words: 2, lines: 1 });
    assert.deepEqual(PCTxtView._stats("台灣研究 AI model 2026"), { chars: 18, cjk: 4, words: 7, lines: 1 });
    assert.deepEqual(
      PCTxtView._stats("第一行\r\n第二行\nThird line"),
      { chars: 18, cjk: 6, words: 8, lines: 3 }
    );
    assert.deepEqual(PCTxtView._stats("state-of-the-art don't"), { chars: 22, cjk: 0, words: 2, lines: 1 });
  },

  async findAll_case_sensitive_and_insensitive() {
    const { PCTxtView } = createEnv();

    assert.deepEqual(PCTxtView._findAll("Hello hello HELLO", "hello", false), [0, 6, 12]);
    assert.deepEqual(PCTxtView._findAll("Hello hello HELLO", "hello", true), [6]);
    assert.deepEqual(PCTxtView._findAll("aaaa", "aa", false), [0, 2]);
    assert.deepEqual(PCTxtView._findAll("台灣研究與台灣文學", "台灣", false), [0, 5]);
    assert.deepEqual(PCTxtView._findAll("anything", "", false), []);
    assert.deepEqual(PCTxtView._findAll("abc", "xyz", false), []);
  },

  async open_edit_save_with_if_match_and_vault_seamless_update() {
    const env = createEnv({
      "GET /api/texts/t1": () => ({
        json: {
          id: "t1",
          name: "draft-01.txt",
          path: "/vault/drafts/draft-01.txt",
          title: "未命名草稿",
          stamp: "st-1",
          content: "初始草稿內容",
          in_drafts: true,
          vault: null,
        },
      }),
      "PUT /api/texts/t1/file": () => ({
        json: { stamp: "st-2", title: "台灣 AI 筆記", chars: 28 },
      }),
    });

    env.setAfterSave(async () => ({
      moved: true,
      path: "/vault/研究/AI/台灣-AI-筆記.txt",
      name: "台灣-AI-筆記.txt",
      vault: { id: "v1", rel_path: "研究/AI/台灣-AI-筆記.txt", l1: "研究", l2: "AI", l3: null, tags: ["AI", "筆記"], pinned: false },
    }));

    const ok = await env.PCTxtView.open("t1");
    assert.equal(ok, true);
    assert.equal(env.PCTxtView.isOpen(), true);
    assert.equal(env.homeCalls.closed, 1);
    assert.equal(env.document.querySelector(".app").classList.contains("txt-mode"), true);
    assert.ok(env.document.querySelector("#txtBar"));
    assert.ok(env.document.querySelector("#txtStage"));
    assert.ok(env.document.querySelector("#txtFind"));
    assert.ok(env.document.querySelector("#txtSide"));

    const editor = env.document.querySelector("#txtEditor");
    assert.equal(editor.value, "初始草稿內容");

    // Edit content, set selection and scroll position
    const newText = "這是一篇超過二十個字的台灣 AI 研究筆記內容測試。";
    editor.value = newText;
    editor.setSelectionRange(4, 10);
    editor.scrollTop = 120;
    editor.dispatchEvent(new FakeEvent("input", { bubbles: true }));

    // Verify status chip shows dirty
    const statusCalls = [];
    const shell = { setStatus: (st, opts) => statusCalls.push({ st, opts }) };
    env.PCTxtView.status(shell);
    assert.equal(statusCalls[statusCalls.length - 1].st, "dirty");

    // Explicit save triggers PUT with If-Match and PCVault.onAfterSave
    const res = await env.PCTxtView.save({ organize: true });
    assert.equal(res.ok, true);

    const put = env.fetch.calls.find((c) => c.method === "PUT");
    assert.ok(put);
    assert.equal(put.url, "/api/texts/t1/file");
    assert.equal(put.headers["if-match"], "st-1");
    assert.equal(put.headers["content-type"], "text/plain; charset=utf-8");
    assert.equal(put.body, newText);

    assert.equal(env.vaultCalls.onAfterSave.length, 1);
    const call = env.vaultCalls.onAfterSave[0];
    assert.equal(typeof call.onRelocated, "function");
    assert.deepEqual({
      format: call.format,
      id: call.id,
      path: call.path,
      inDrafts: call.inDrafts,
      inVault: call.inVault,
      contentChars: call.contentChars,
    }, {
      format: "txt",
      id: "t1",
      path: "/vault/drafts/draft-01.txt",
      inDrafts: true,
      inVault: true,
      contentChars: 28,
    });

    // Seamless path/name/vault update WITHOUT losing editor value, selection, or scroll!
    assert.deepEqual(env.PCTxtView.current(), {
      id: "t1",
      name: "台灣-AI-筆記.txt",
      path: "/vault/研究/AI/台灣-AI-筆記.txt",
      inDrafts: false,
      vault: { id: "v1", rel_path: "研究/AI/台灣-AI-筆記.txt", l1: "研究", l2: "AI", l3: null, tags: ["AI", "筆記"], pinned: false },
    });
    assert.equal(editor.value, newText);
    assert.equal(editor.selectionStart, 4);
    assert.equal(editor.selectionEnd, 10);
    assert.equal(editor.scrollTop, 120);
    assert.equal(env.frameCalls.names[env.frameCalls.names.length - 1].name, "台灣-AI-筆記.txt");
    assert.equal(env.frameCalls.names[env.frameCalls.names.length - 1].path, "/vault/研究/AI/台灣-AI-筆記.txt");

    env.PCTxtView.status(shell);
    assert.equal(statusCalls[statusCalls.length - 1].st, "saved");
    await env.PCTxtView.close(true);
  },

  async conflict_409_reload_and_overwrite() {
    let putCount = 0;
    const env = createEnv({
      "GET /api/texts/c1": () => ({
        json: {
          id: "c1",
          name: "notes.txt",
          path: "/vault/notes.txt",
          title: "notes",
          stamp: putCount === 0 ? "st-1" : "st-ext",
          content: putCount === 0 ? "本地原始" : "外部更新的內容",
          in_drafts: false,
          vault: null,
        },
      }),
      "PUT /api/texts/c1/file": (req) => {
        putCount++;
        if (req.headers["if-match"] === "st-1") {
          return { status: 409, json: { error: "externally modified", stamp: "st-ext" } };
        }
        assert.equal(req.headers["if-match"], "st-ext");
        return { json: { stamp: "st-3", title: "notes", chars: req.body.length } };
      },
    });

    await env.PCTxtView.open("c1");
    const editor = env.document.querySelector("#txtEditor");

    // Case 1: 409 → user picks "取消", remains in conflict error status
    env.setAsk(async () => null);
    editor.value = "本地修改 A";
    editor.dispatchEvent(new FakeEvent("input", { bubbles: true }));
    const cancelRes = await env.PCTxtView.save({ organize: false });
    assert.equal(cancelRes.ok, false);
    assert.equal(cancelRes.conflict, true);
    const statuses = [];
    env.PCTxtView.status({ setStatus: (st, o) => statuses.push({ st, o }) });
    assert.equal(statuses[0].st, "error");

    // Case 2: 409 → user picks "覆蓋原檔", retries PUT with server's st-ext
    env.setAsk(async () => "overwrite");
    const overwriteRes = await env.PCTxtView.save({ organize: false });
    assert.equal(overwriteRes.ok, true);
    assert.equal(overwriteRes.stamp, "st-3");
    assert.equal(editor.value, "本地修改 A");

    // Case 3: 409 → user picks "重新載入", fetches fresh content from GET
    // Simulate next PUT hitting 409 again by opening a fresh env
    await env.PCTxtView.close(true);

    let getCount = 0;
    const env2 = createEnv({
      "GET /api/texts/c2": () => {
        getCount++;
        return {
          json: {
            id: "c2",
            name: "n2.txt",
            path: "/vault/n2.txt",
            title: "n2",
            stamp: getCount === 1 ? "s1" : "s2",
            content: getCount === 1 ? "v1" : "v2 from disk",
            in_drafts: false,
            vault: null,
          },
        };
      },
      "PUT /api/texts/c2/file": () => ({ status: 409, json: { error: "conflict", stamp: "s2" } }),
    });
    await env2.PCTxtView.open("c2");
    const ed2 = env2.document.querySelector("#txtEditor");
    ed2.value = "unsaved local";
    ed2.dispatchEvent(new FakeEvent("input", { bubbles: true }));
    env2.setAsk(async () => "reload");
    const reloadRes = await env2.PCTxtView.save({ organize: false });
    assert.equal(reloadRes.ok, true);
    assert.equal(reloadRes.reloaded, true);
    assert.equal(ed2.value, "v2 from disk");
    await env2.PCTxtView.close(true);
  },

  async gather_and_apply_selection_replacement() {
    const env = createEnv({
      "GET /api/texts/g1": () => ({
        json: {
          id: "g1",
          name: "essay.txt",
          path: "/vault/essay.txt",
          title: "essay",
          stamp: "s1",
          content: "第一段：這是原始句子。\n\n第二段：這裡是需要潤飾的文字，請幫忙調整。",
          in_drafts: false,
          vault: null,
        },
      }),
    });

    await env.PCTxtView.open("g1");
    const editor = env.document.querySelector("#txtEditor");

    // Empty selection → gather returns null
    editor.setSelectionRange(3, 3);
    assert.equal(env.PCTxtView.gather(), null);

    // Select "需要潤飾的文字"
    const target = "需要潤飾的文字";
    const start = editor.value.indexOf(target);
    const end = start + target.length;
    editor.setSelectionRange(start, end);

    const payload = env.PCTxtView.gather();
    assert.ok(payload);
    assert.equal(payload.selected, target);
    assert.equal(payload.text, target);
    assert.ok(payload.before.endsWith("第二段：這裡是"));
    assert.ok(payload.after.startsWith("，請幫忙調整。"));
    assert.ok(payload.context.includes("第二段：這裡是需要潤飾的文字"));

    // Track input event fired by apply()
    let inputEvents = 0;
    editor.addEventListener("input", () => { inputEvents++; });

    const applied = env.PCTxtView.apply("更精煉流暢的表達");
    assert.equal(applied, true);
    assert.equal(editor.rangeTextCalls.length, 1);
    assert.equal(inputEvents, 1);
    assert.ok(editor.value.includes("第二段：這裡是更精煉流暢的表達，請幫忙調整。"));

    // Verify dirty state became active after apply()
    const st = [];
    env.PCTxtView.status({ setStatus: (s) => st.push(s) });
    assert.equal(st[0], "dirty");

    // If text is mutated externally after gather, apply rejects cleanly
    editor.value = "完全不同的內容";
    const rejected = env.PCTxtView.apply("another");
    assert.equal(typeof rejected, "string");
    assert.notEqual(rejected, true);

    await env.PCTxtView.close(true);
  },

  async close_flushes_dirty_edits_and_cleans_dom() {
    const env = createEnv({
      "GET /api/texts/cl1": () => ({
        json: {
          id: "cl1",
          name: "close.txt",
          path: "/vault/close.txt",
          title: "close",
          stamp: "st-a",
          content: "before close",
          in_drafts: false,
          vault: null,
        },
      }),
      "PUT /api/texts/cl1/file": (req) => ({
        json: { stamp: "st-b", title: "close", chars: req.body.length },
      }),
    });

    await env.PCTxtView.open("cl1");
    const editor = env.document.querySelector("#txtEditor");
    editor.value = "edited right before closing";
    editor.dispatchEvent(new FakeEvent("input", { bubbles: true }));

    const closed = await env.PCTxtView.close();
    assert.equal(closed, true);

    // Dirty edits were flushed via PUT
    const put = env.fetch.calls.find((c) => c.method === "PUT");
    assert.ok(put);
    assert.equal(put.body, "edited right before closing");
    assert.equal(put.headers["if-match"], "st-a");

    // DOM and state completely cleaned up
    assert.equal(env.PCTxtView.isOpen(), false);
    assert.equal(env.PCTxtView.current(), null);
    assert.equal(env.document.querySelector(".app").classList.contains("txt-mode"), false);
    assert.equal(env.document.querySelector("#txtStage"), null);
    assert.equal(env.document.querySelector("#txtBar"), null);
    assert.equal(env.document.querySelector("#txtFind"), null);
    assert.equal(env.document.querySelector("#txtSide"), null);
  },

  async ime_composition_blocks_autosave_until_compositionend() {
    const env = createEnv({
      "GET /api/texts/ime1": () => ({
        json: {
          id: "ime1",
          name: "zh.txt",
          path: "/vault/zh.txt",
          title: "zh",
          stamp: "s1",
          content: "",
          in_drafts: true,
          vault: null,
        },
      }),
      "PUT /api/texts/ime1/file": () => ({
        json: { stamp: "s2", title: "zh", chars: 4 },
      }),
    });

    await env.PCTxtView.open("ime1");
    const editor = env.document.querySelector("#txtEditor");

    // Start Chinese IME composition
    editor.dispatchEvent(new FakeEvent("compositionstart"));
    editor.value = "ㄊㄞˊㄨㄢ";
    editor.dispatchEvent(new FakeEvent("input", { bubbles: true, isComposing: true }));

    // Status should NOT have scheduled a save or triggered PUT while composing
    assert.equal(env.fetch.calls.filter((c) => c.method === "PUT").length, 0);

    // Commit IME text
    editor.value = "台灣";
    editor.dispatchEvent(new FakeEvent("compositionend"));

    // Now dirty state is active and autosave is scheduled (still no immediate PUT before 1.8s)
    const st = [];
    env.PCTxtView.status({ setStatus: (s) => st.push(s) });
    assert.equal(st[0], "dirty");
    assert.equal(env.fetch.calls.filter((c) => c.method === "PUT").length, 0);

    await env.PCTxtView.close(true);
  },

  async open_closes_existing_word_and_paper_and_reveal_works() {
    let docxClosed = 0;
    const env = createEnv({
      "GET /api/texts/x1": () => ({
        json: {
          id: "x1",
          name: "readme.md",
          path: "/vault/readme.md",
          title: "readme",
          stamp: "s1",
          content: "# 標題一\n內文\n## 標題二\n更多內容",
          in_drafts: false,
          vault: null,
        },
      }),
      "POST /api/texts/x1/reveal": () => ({ json: { ok: true } }),
    }, {
      state: { paper: { name: "old-paper" }, reports: [1], cur: { s: 1, p: 2 } },
      PCDocxView: {
        isOpen: () => docxClosed === 0,
        close: async () => { docxClosed++; return true; },
      },
    });

    const ok = await env.PCTxtView.open("x1");
    assert.equal(ok, true);
    assert.equal(docxClosed, 1);
    assert.equal(env.frameCalls.settled, 1);
    assert.equal(env.state.paper, null);

    // Markdown headings build optional left outline
    assert.equal(env.document.querySelector(".app").classList.contains("txt-has-outline"), true);
    assert.ok(env.document.querySelector("#txtNav"));

    // reveal() posts to /api/texts/x1/reveal
    const rev = await env.PCTxtView.reveal();
    assert.equal(rev, true);
    const revCall = env.fetch.calls.find((c) => c.url === "/api/texts/x1/reveal");
    assert.ok(revCall);
    assert.equal(revCall.method, "POST");

    // openFind(true) shows find bar with replace row and replaces all cleanly
    env.PCTxtView.openFind(true);
    const findEl = env.document.querySelector("#txtFind");
    assert.equal(findEl.hidden, false);
    const q = findEl.querySelector(".txt-find-q");
    const r = findEl.querySelector(".txt-find-r");
    q.value = "標題";
    q.dispatchEvent(new FakeEvent("input"));
    assert.equal(findEl.querySelector(".txt-find-n").textContent, "1 / 2");
    r.value = "章節";
    const allBtn = findEl.querySelectorAll("button").find((b) => b.textContent === "全部取代");
    allBtn.dispatchEvent(new FakeEvent("click"));
    assert.equal(env.document.querySelector("#txtEditor").value, "# 章節一\n內文\n## 章節二\n更多內容");

    await env.PCTxtView.close(true);
  },
};

(async () => {
  let passed = 0;
  for (const [name, fn] of Object.entries(tests)) {
    await fn();
    passed++;
    console.log(`PASS ${name}`);
  }
  console.log(`\nAll ${passed} TXT mode UI tests passed.`);
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
