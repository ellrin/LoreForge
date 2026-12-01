// 純文字模式 (TXT / MD): native plain-text editor inside L-Paper.
// The page area holds a Lore capsule toolbar (#txtBar), an inline find/replace bar (#txtFind),
// and a centred readable paper sheet (#txtStage > #txtEditor). The right panel (#txtSide) hosts
// the Lore Vault panel (PCVault) and live file statistics; the left panel shows a heading outline
// when headings exist and hides otherwise.
//
//   PCTxtView.open(id) · close(discard) · isOpen() · current() · save({ organize })
//   PCTxtView.status(shell) · renderStatus() · reveal() · openFind(replace)
//   PCTxtView.gather() / apply(after) — LoreSelection / L-Echo integration
//   PCTxtView._stats(text) · _findAll(text, query, caseSensitive)
"use strict";

(function (root) {
  const AUTOSAVE_MS = 1800;
  const CONTEXT_CAP = 4000;
  const MIN_FONT_SIZE = 12;
  const MAX_FONT_SIZE = 28;
  const DEFAULT_FONT_SIZE = 16;
  const FONTS = [
    ["sans", "黑體"],
    ["serif", "明體"],
    ["mono", "等寬"],
  ];

  // CJK Unified Ideographs (Basic + Ext A + Compat) + Hiragana/Katakana + Hangul Syllables
  const CJK_RE = /[\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF\u3040-\u309F\u30A0-\u30FF\uAC00-\uD7AF]/g;
  const LATIN_WORD_RE = /[A-Za-z0-9]+(?:['’-][A-Za-z0-9]+)*/g;
  const HEADING_RE = /^(#{1,3})\s+(.+?)\s*#*$/;

  let cur = null;      // active TXT session state
  let opening = null;  // in-flight open() promise
  const enc = encodeURIComponent;

  // ── environment helpers ───────────────────────────
  const $ = (s) => document.querySelector(s);
  const app = () => $(".app");

  function mk(tag, cls, text) {
    if (typeof el === "function") return el(tag, cls, text);
    const n = document.createElement(tag);
    if (cls) n.className = cls;
    if (text != null) n.textContent = text;
    return n;
  }

  function makeIconBtn(name, label, onclick) {
    if (typeof iconButton === "function") return iconButton(name, label, onclick);
    const b = mk("button", "ico", name);
    b.type = "button";
    b.setAttribute("aria-label", label);
    b.title = label;
    if (onclick) b.onclick = onclick;
    return b;
  }

  function storeGet(key, fallback) {
    try {
      if (typeof store !== "undefined" && store?.get) return store.get(key, fallback);
      const raw = root.localStorage?.getItem(key);
      return raw != null ? JSON.parse(raw) : fallback;
    } catch {
      return fallback;
    }
  }

  function storeSet(key, val) {
    try {
      if (typeof store !== "undefined" && store?.set) return store.set(key, val);
      if (val === null || val === undefined) root.localStorage?.removeItem(key);
      else root.localStorage?.setItem(key, JSON.stringify(val));
    } catch {}
  }

  function fetchImpl(url, opts) {
    if (typeof root.fetch === "function") return root.fetch(url, opts);
    if (typeof fetch === "function") return fetch(url, opts);
    throw new Error("fetch unavailable");
  }

  function toast(msg, opts) {
    root.LoreShell?.toast?.(msg, opts);
  }

  async function ask(anchor, lines, choices) {
    if (root.LoreShell?.ask) return root.LoreShell.ask(anchor, lines, choices);
    return null;
  }

  function quiet(fn) {
    if (root.LoreSelection?.quiet) return root.LoreSelection.quiet(fn);
    return fn();
  }

  async function readJsonSafe(resp) {
    try {
      const txt = await resp.text();
      return txt ? JSON.parse(txt) : {};
    } catch {
      return {};
    }
  }

  // ── pure helpers (exported for testing) ───────────
  /**
   * Compute character, CJK character, mixed word, and line counts.
   * For Traditional Chinese + English mixed text, each CJK character counts as 1 word
   * and each contiguous Latin/alphanumeric token counts as 1 word.
   */
  function _stats(text) {
    const raw = typeof text === "string" ? text : "";
    const norm = raw.replace(/\r\n?/g, "\n");
    const chars = norm.length;
    if (chars === 0) return { chars: 0, cjk: 0, words: 0, lines: 0 };
    const cjk = (norm.match(CJK_RE) || []).length;
    const latin = (norm.match(LATIN_WORD_RE) || []).length;
    const words = cjk + latin;
    const lines = norm.split("\n").length;
    return { chars, cjk, words, lines };
  }

  /**
   * Find all non-overlapping match start indices of `query` in `text`.
   */
  function _findAll(text, query, caseSensitive = false) {
    if (typeof text !== "string" || typeof query !== "string" || query.length === 0) return [];
    const hay = caseSensitive ? text : text.toLowerCase();
    const needle = caseSensitive ? query : query.toLowerCase();
    const hits = [];
    let pos = 0;
    while (pos <= hay.length - needle.length) {
      const idx = hay.indexOf(needle, pos);
      if (idx === -1) break;
      hits.push(idx);
      pos = idx + needle.length;
    }
    return hits;
  }

  /** Compute 1-based line and column for a character offset. */
  function caretPosition(text, offset) {
    const up = (text || "").slice(0, Math.max(0, offset || 0));
    const parts = up.split("\n");
    return { line: parts.length, col: parts[parts.length - 1].length + 1 };
  }

  /** Extract Markdown-style headings for the optional left outline. */
  function extractHeadings(text) {
    if (!text) return [];
    const lines = text.split("\n");
    const out = [];
    let offset = 0;
    for (let i = 0; i < lines.length; i++) {
      const m = HEADING_RE.exec(lines[i]);
      if (m) out.push({ level: m[1].length, text: m[2].trim(), line: i + 1, offset });
      offset += lines[i].length + 1;
    }
    return out;
  }

  // ── public queries ────────────────────────────────
  const isOpen = () => !!cur;
  const current = () => (cur ? {
    id: cur.id,
    name: cur.name,
    path: cur.path,
    inDrafts: cur.inDrafts,
    vault: cur.vault,
  } : null);

  // ── open / close ──────────────────────────────────
  async function open(id) {
    if (cur?.id === id) {
      root.PCHome?.close?.();
      cur.editor?.focus?.();
      root.LoreFocus?.now?.();
      return true;
    }
    if (opening) await opening.catch(() => {});
    opening = doOpen(id);
    try { return await opening; } finally { opening = null; }
  }

  async function doOpen(id) {
    let meta;
    try {
      const r = await fetchImpl(`/api/texts/${enc(id)}`, { method: "GET" });
      if (!r.ok) {
        const errBody = await readJsonSafe(r);
        throw new Error(errBody?.error || `無法開啟檔案 (${r.status})`);
      }
      meta = await r.json();
    } catch (e) {
      toast(e.message || String(e), { err: true, ms: 6000 });
      return false;
    }

    // Close any open TXT, Word, or LaTeX paper cleanly before switching
    if (cur && !(await close())) return false;
    if (root.PCDocxView?.isOpen?.()) {
      const closed = await root.PCDocxView.close();
      if (!closed) return false;
    }
    if (typeof state !== "undefined" && state?.paper) {
      if (root.PCFrame?.settle) await root.PCFrame.settle();
      state.paper = null;
      state.reports = [];
      state.cur = { s: 0, p: 0 };
      storeSet("pc.paper", null);
      if (typeof render === "function") render(true);
    }

    root.PCFind?.close?.();
    root.PCVault?.closePopover?.();
    app()?.classList.remove("reviewing");
    root.PCHome?.close?.();
    app()?.classList.add("txt-mode");

    const content = typeof meta.content === "string" ? meta.content : "";
    cur = {
      id: meta.id ?? id,
      name: meta.name ?? "",
      path: meta.path ?? "",
      title: meta.title ?? meta.name ?? "",
      stamp: meta.stamp ?? "",
      inDrafts: Boolean(meta.in_drafts),
      vault: meta.vault ?? null,
      savedContent: content,
      state: "saved",
      errorMessage: null,
      conflictStamp: null,
      composing: false,
      autosaveTimer: null,
      savingPromise: null,
      pendingSave: null,
      lastGather: null,
      findState: { open: false, replace: false, query: "", caseSensitive: false, hits: [], index: -1 },
      editor: null,
      stage: null,
      bar: null,
      findEl: null,
      side: null,
      vaultBody: null,
      infoStatsEl: null,
      infoPathEl: null,
      vaultChipHost: null,
      offs: [],
    };

    storeSet("pc.txt", cur.id);
    root.PCFrame?.setName?.(cur.name, cur.path);

    buildStage(content);
    buildSide();
    renderVaultChip();
    renderOutline();
    wireGlobalKeys();
    renderStatus();
    root.PCFrame?.status?.();
    root.LoreFocus?.now?.();

    cur.editor?.focus?.();
    return true;
  }

  async function close(discard = false) {
    if (!cur) return true;
    const c = cur;
    clearTimeout(c.autosaveTimer);
    c.autosaveTimer = null;

    if (c.savingPromise) {
      await c.savingPromise.catch(() => {});
    }

    if (!discard) {
      const hasEdits = c.editor ? c.editor.value !== c.savedContent : false;
      if (hasEdits && c.state !== "conflict") {
        await save({ organize: false });
      }
      const stillUnsaved = cur === c && (
        (c.editor && c.editor.value !== c.savedContent) ||
        c.state === "dirty" ||
        c.state === "conflict" ||
        c.state === "error"
      );
      if (stillUnsaved) {
        const pick = await ask($("#actFile") ?? document.body, ["這份文字檔還有還沒存回去的修改。"], [
          { label: "放棄修改", value: "drop", danger: true },
          { label: "留在這裡", value: null },
        ]);
        if (pick !== "drop") return false;
      }
    }

    c.offs.forEach((off) => { try { off(); } catch {} });
    c.offs = [];
    clearTimeout(c.autosaveTimer);
    c.autosaveTimer = null;

    root.PCVault?.closePopover?.();
    $("#txtStage")?.remove();
    $("#txtBar")?.remove();
    $("#txtFind")?.remove();
    $("#txtSide")?.remove();
    $("#txtNav")?.remove();

    app()?.classList.remove("txt-mode", "txt-has-outline");
    cur = null;
    storeSet("pc.txt", null);

    const paper = typeof state !== "undefined" ? state?.paper : null;
    root.PCFrame?.setName?.(paper?.name ?? "—", paper ? (paper.path ?? paper.name ?? "") : "");
    root.PCFrame?.status?.();
    root.LoreFocus?.now?.();
    return true;
  }

  // ── stage: capsule bar, find/replace, paper sheet ─
  function tool(ic, label, run) {
    const b = makeIconBtn(ic, label);
    b.onmousedown = (e) => e.preventDefault();
    b.onclick = () => run(b);
    return b;
  }

  function applyTypography() {
    if (!cur?.stage) return;
    const font = storeGet("pc.txtFont", "sans");
    const size = Math.max(MIN_FONT_SIZE, Math.min(MAX_FONT_SIZE, Number(storeGet("pc.txtSize", DEFAULT_FONT_SIZE)) || DEFAULT_FONT_SIZE));
    cur.stage.dataset.font = FONTS.some(([k]) => k === font) ? font : "sans";
    cur.stage.style.setProperty("--txt-font-size", `${size}px`);
    cur.bar?.querySelectorAll(".txt-font-seg button").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.font === cur.stage.dataset.font));
    });
    const szLbl = cur.bar?.querySelector(".txt-size-val");
    if (szLbl) szLbl.textContent = `${size}`;
  }

  function setFont(font) {
    storeSet("pc.txtFont", font);
    applyTypography();
    renderStatus();
  }

  function stepFontSize(delta) {
    const now = Number(storeGet("pc.txtSize", DEFAULT_FONT_SIZE)) || DEFAULT_FONT_SIZE;
    const next = Math.max(MIN_FONT_SIZE, Math.min(MAX_FONT_SIZE, now + delta));
    storeSet("pc.txtSize", next);
    applyTypography();
    renderStatus();
  }

  function buildStage(initialContent) {
    // Clean any stale elements defensively
    $("#txtBar")?.remove();
    $("#txtFind")?.remove();
    root.PCVault?.closePopover?.();
    $("#txtStage")?.remove();

    // 1. Lore capsule toolbar (#txtBar)
    const bar = mk("div", "writebar capsule txt-bar");
    bar.id = "txtBar";
    bar.setAttribute("role", "toolbar");
    bar.setAttribute("aria-label", "純文字工具");

    const grp = (...items) => {
      const g = mk("div", "grp");
      g.append(...items);
      bar.append(g);
      return g;
    };

    grp(
      tool("undo", "復原 ⌘Z", () => quiet(() => { cur?.editor?.focus?.(); try { document.execCommand?.("undo"); } catch {} })),
      tool("redo", "重做 ⇧⌘Z", () => quiet(() => { cur?.editor?.focus?.(); try { document.execCommand?.("redo"); } catch {} }))
    );

    // Font family segmented control (sans / serif / mono)
    const fontSeg = mk("div", "seg txt-font-seg");
    fontSeg.setAttribute("role", "group");
    fontSeg.setAttribute("aria-label", "字體");
    FONTS.forEach(([key, label]) => {
      const b = mk("button", "", label);
      b.type = "button";
      b.dataset.font = key;
      b.onmousedown = (e) => e.preventDefault();
      b.onclick = () => setFont(key);
      fontSeg.append(b);
    });

    // Font size controls
    const sizeCtl = mk("div", "txt-size-ctl");
    const dec = mk("button", "ico small txt-size-btn", "A−");
    dec.type = "button";
    dec.title = "縮小字級";
    dec.setAttribute("aria-label", "縮小字級");
    dec.onmousedown = (e) => e.preventDefault();
    dec.onclick = () => stepFontSize(-1);
    const val = mk("span", "txt-size-val", String(DEFAULT_FONT_SIZE));
    const inc = mk("button", "ico small txt-size-btn", "A+");
    inc.type = "button";
    inc.title = "放大字級";
    inc.setAttribute("aria-label", "放大字級");
    inc.onmousedown = (e) => e.preventDefault();
    inc.onclick = () => stepFontSize(1);
    sizeCtl.append(dec, val, inc);
    grp(fontSeg, sizeCtl);

    grp(
      tool("search", "尋找與取代 ⌘F", () => openFind(false)),
      tool("save", "儲存 ⌘S", () => save({ organize: true })),
      tool("folder", "在資料夾中顯示", () => reveal())
    );
    grp(
      tool("send", "反白文字交給 L-Echo", () => {
        if (!cur?.editor) return;
        const a = cur.editor.selectionStart ?? 0;
        const b = cur.editor.selectionEnd ?? 0;
        if (b <= a || !cur.editor.value.slice(a, b).trim()) {
          toast("先反白要交給 L-Echo 的文字");
          return;
        }
        root.LoreSelection?.send?.();
      })
    );

    const chipHost = mk("div", "txt-vault-chip");
    bar.append(chipHost);
    cur.bar = bar;
    cur.vaultChipHost = chipHost;

    // 2. Inline find/replace bar (#txtFind)
    const findEl = buildFindBar();
    cur.findEl = findEl;

    // 3. Crisp readable paper sheet (#txtStage > #txtEditor)
    const stage = mk("div", "txt-stage");
    stage.id = "txtStage";
    const editor = mk("textarea", "txt-editor");
    editor.id = "txtEditor";
    editor.value = initialContent;
    editor.placeholder = "開始書寫…";
    editor.setAttribute("aria-label", "純文字內容");
    editor.spellcheck = false;

    editor.addEventListener("compositionstart", () => {
      if (!cur) return;
      cur.composing = true;
      clearTimeout(cur.autosaveTimer);
      cur.autosaveTimer = null;
    });
    editor.addEventListener("compositionend", () => {
      if (!cur) return;
      cur.composing = false;
      onEditorInput();
    });
    editor.addEventListener("input", (e) => {
      if (!cur) return;
      if (e?.isComposing || cur.composing) {
        renderStatus();
        return;
      }
      onEditorInput();
    });
    const onCaret = () => {
      if (!cur) return;
      renderStatus();
    };
    editor.addEventListener("keyup", onCaret);
    editor.addEventListener("mouseup", onCaret);
    editor.addEventListener("click", onCaret);
    editor.addEventListener("select", onCaret);
    editor.addEventListener("contextmenu", (e) => {
      if (!cur || e.altKey || e.shiftKey || !root.LoreShell?.menu) return;
      e.preventDefault();
      const a = editor.selectionStart ?? 0;
      const b = editor.selectionEnd ?? 0;
      const selected = b > a ? editor.value.slice(a, b) : "";
      const items = [];
      if (selected.trim()) {
        const source = cur.name;
        items.push(
          { icon: "send", label: "交給 L-Echo", run: () => root.LoreSelection?.send?.() },
          { icon: "plus", label: "加入知識庫", run: () => root.LoreAddCard?.add?.({ title: selected, source }) },
          "-"
        );
      }
      items.push(
        { icon: "search", label: "尋找與取代 ⌘F", run: () => openFind(false) },
        { icon: "save", label: "儲存並歸檔 ⌘S", run: () => save({ organize: true }) }
      );
      root.LoreShell.menu({ x: e.clientX, y: e.clientY }, items);
    });

    stage.append(editor);
    cur.stage = stage;
    cur.editor = editor;

    const area = $("#pageArea");
    const statusbar = $("#statusbar");
    if (area) {
      if (statusbar && statusbar.parentNode === area) {
        area.insertBefore(bar, statusbar);
        area.insertBefore(findEl, statusbar);
        area.insertBefore(stage, statusbar);
      } else {
        area.append(bar, findEl, stage);
      }
    }

    applyTypography();
  }

  function onEditorInput() {
    if (!cur || !cur.editor) return;
    const same = cur.editor.value === cur.savedContent;
    if (same) {
      clearTimeout(cur.autosaveTimer);
      cur.autosaveTimer = null;
      if (cur.state !== "saving" && cur.state !== "conflict") {
        cur.state = "saved";
        cur.errorMessage = null;
      }
    } else {
      if (cur.state !== "saving" && cur.state !== "conflict") {
        cur.state = "dirty";
        cur.errorMessage = null;
      }
      scheduleAutosave();
    }
    if (cur.findState.open && cur.findState.query) runFind(false);
    renderOutline();
    renderInfoStats();
    renderStatus();
    root.PCFrame?.status?.();
  }

  function scheduleAutosave() {
    if (!cur) return;
    clearTimeout(cur.autosaveTimer);
    cur.autosaveTimer = setTimeout(() => {
      if (!cur) return;
      cur.autosaveTimer = null;
      if (cur.composing) {
        // Never interrupt IME composition; wait until compositionend re-triggers
        return;
      }
      if (cur.state === "dirty" && cur.editor && cur.editor.value !== cur.savedContent) {
        // Silent autosave: does NOT trigger auto-organize move while typing
        save({ organize: false });
      }
    }, AUTOSAVE_MS);
  }

  // ── find & replace (#txtFind) ─────────────────────
  function buildFindBar() {
    const b = mk("div", "txt-find");
    b.id = "txtFind";
    b.hidden = true;

    const row1 = mk("div", "txt-find-row");
    const q = mk("input", "field txt-find-q");
    q.type = "search";
    q.placeholder = "尋找";
    q.setAttribute("aria-label", "尋找文字");

    const count = mk("span", "txt-find-n", "");

    const caseBtn = mk("button", "ico small txt-find-case", "Aa");
    caseBtn.type = "button";
    caseBtn.title = "區分大小寫";
    caseBtn.setAttribute("aria-label", "區分大小寫");
    caseBtn.setAttribute("aria-pressed", "false");
    caseBtn.onclick = () => {
      if (!cur) return;
      cur.findState.caseSensitive = !cur.findState.caseSensitive;
      caseBtn.setAttribute("aria-pressed", String(cur.findState.caseSensitive));
      runFind(false);
    };

    const prevBtn = tool("up", "上一個 ⇧↵", () => stepMatch(-1));
    const nextBtn = tool("chevron", "下一個 ↵", () => stepMatch(1));

    const repToggle = mk("button", "ghost small txt-find-reptog", "取代");
    repToggle.type = "button";
    repToggle.onclick = () => {
      if (!cur) return;
      setReplaceVisible(!cur.findState.replace);
    };

    const closeBtn = tool("x", "關閉 Esc", () => closeFind());
    row1.append(q, count, caseBtn, prevBtn, nextBtn, repToggle, closeBtn);

    const row2 = mk("div", "txt-find-row txt-find-rep");
    row2.hidden = true;
    const r = mk("input", "field txt-find-r");
    r.type = "text";
    r.placeholder = "取代為";
    r.setAttribute("aria-label", "取代文字");
    const oneBtn = mk("button", "ghost small", "取代");
    oneBtn.type = "button";
    oneBtn.onclick = () => replaceOne();
    const allBtn = mk("button", "ghost small", "全部取代");
    allBtn.type = "button";
    allBtn.onclick = () => replaceAll();
    row2.append(r, oneBtn, allBtn);

    q.oninput = () => {
      if (!cur) return;
      cur.findState.query = q.value;
      runFind(false);
    };
    q.onkeydown = (e) => {
      if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        stepMatch(e.shiftKey ? -1 : 1);
      } else if (e.key === "Escape") {
        e.preventDefault();
        closeFind();
      }
    };
    r.onkeydown = (e) => {
      if (e.key === "Enter" && !e.isComposing) {
        e.preventDefault();
        replaceOne();
      } else if (e.key === "Escape") {
        e.preventDefault();
        closeFind();
      }
    };

    b.append(row1, row2);
    return b;
  }

  function setReplaceVisible(on) {
    if (!cur?.findEl) return;
    cur.findState.replace = !!on;
    const repRow = cur.findEl.querySelector(".txt-find-rep");
    if (repRow) repRow.hidden = !on;
    const tog = cur.findEl.querySelector(".txt-find-reptog");
    if (tog) tog.setAttribute("aria-pressed", String(!!on));
  }

  function openFind(replace = false) {
    if (!cur?.findEl) return;
    cur.findState.open = true;
    cur.findEl.hidden = false;
    setReplaceVisible(replace);

    const q = cur.findEl.querySelector(".txt-find-q");
    if (q && cur.editor) {
      const a = cur.editor.selectionStart ?? 0;
      const b = cur.editor.selectionEnd ?? 0;
      if (b > a) {
        const sel = cur.editor.value.slice(a, b);
        if (!sel.includes("\n") && sel.length <= 120) {
          q.value = sel;
          cur.findState.query = sel;
        }
      }
    }
    runFind(false);
    if (q) { q.focus?.(); q.select?.(); }
  }

  function closeFind() {
    if (!cur?.findEl) return;
    cur.findState.open = false;
    cur.findEl.hidden = true;
    cur.editor?.focus?.();
  }

  function updateFindCounter() {
    if (!cur?.findEl) return;
    const n = cur.findEl.querySelector(".txt-find-n");
    if (!n) return;
    const { query, hits, index } = cur.findState;
    if (!query) n.textContent = "";
    else if (!hits.length) n.textContent = "0 / 0";
    else n.textContent = `${Math.max(0, index) + 1} / ${hits.length}`;
  }

  function highlightMatch(idx) {
    if (!cur?.editor) return;
    const { hits, query } = cur.findState;
    if (!hits.length || idx < 0 || idx >= hits.length) return;
    cur.findState.index = idx;
    const start = hits[idx];
    const end = start + query.length;
    cur.editor.setSelectionRange?.(start, end);
    updateFindCounter();
    renderStatus();
  }

  function runFind(selectFirst = false) {
    if (!cur?.editor) return;
    const fs = cur.findState;
    fs.hits = _findAll(cur.editor.value, fs.query, fs.caseSensitive);
    if (!fs.hits.length) {
      fs.index = -1;
    } else {
      const caret = cur.editor.selectionStart ?? 0;
      let idx = fs.hits.findIndex((p) => p >= caret);
      if (idx === -1) idx = 0;
      fs.index = idx;
      if (selectFirst) highlightMatch(idx);
    }
    updateFindCounter();
  }

  function stepMatch(dir) {
    if (!cur?.editor) return;
    const fs = cur.findState;
    if (!fs.query) return;
    fs.hits = _findAll(cur.editor.value, fs.query, fs.caseSensitive);
    if (!fs.hits.length) {
      fs.index = -1;
      updateFindCounter();
      return;
    }
    let next;
    if (fs.index < 0) next = dir > 0 ? 0 : fs.hits.length - 1;
    else next = (fs.index + dir + fs.hits.length) % fs.hits.length;
    highlightMatch(next);
  }

  function replaceOne() {
    if (!cur?.editor || !cur.findEl) return;
    const fs = cur.findState;
    if (!fs.query) return;
    const rInput = cur.findEl.querySelector(".txt-find-r");
    const replacement = rInput ? rInput.value : "";
    fs.hits = _findAll(cur.editor.value, fs.query, fs.caseSensitive);
    if (!fs.hits.length) {
      fs.index = -1;
      updateFindCounter();
      return;
    }
    const idx = fs.index >= 0 && fs.index < fs.hits.length ? fs.index : 0;
    const start = fs.hits[idx];
    const end = start + fs.query.length;
    quiet(() => {
      cur.editor.setRangeText(replacement, start, end, "end");
      cur.editor.setSelectionRange?.(start, start + replacement.length);
      cur.editor.dispatchEvent(new Event("input", { bubbles: true }));
    });
    fs.hits = _findAll(cur.editor.value, fs.query, fs.caseSensitive);
    if (fs.hits.length) {
      let nextIdx = fs.hits.findIndex((p) => p >= start + replacement.length);
      if (nextIdx === -1) nextIdx = 0;
      highlightMatch(nextIdx);
    } else {
      fs.index = -1;
      updateFindCounter();
    }
  }

  function replaceAll() {
    if (!cur?.editor || !cur.findEl) return;
    const fs = cur.findState;
    if (!fs.query) return;
    const rInput = cur.findEl.querySelector(".txt-find-r");
    const replacement = rInput ? rInput.value : "";
    const hits = _findAll(cur.editor.value, fs.query, fs.caseSensitive);
    if (!hits.length) {
      toast("找不到符合的文字");
      return;
    }
    const val = cur.editor.value;
    let out = "";
    let prev = 0;
    for (const start of hits) {
      out += val.slice(prev, start) + replacement;
      prev = start + fs.query.length;
    }
    out += val.slice(prev);
    quiet(() => {
      cur.editor.setRangeText(out, 0, val.length, "end");
      cur.editor.dispatchEvent(new Event("input", { bubbles: true }));
    });
    fs.hits = [];
    fs.index = -1;
    updateFindCounter();
    toast(`已取代 ${hits.length} 處`);
  }

  // ── left outline (optional when headings exist) ───
  function renderOutline() {
    if (!cur?.editor) return;
    const left = $("aside.left");
    if (!left) return;
    const headings = extractHeadings(cur.editor.value);
    if (!headings.length) {
      $("#txtNav")?.remove();
      app()?.classList.remove("txt-has-outline");
      return;
    }
    app()?.classList.add("txt-has-outline");
    let box = $("#txtNav");
    if (!box) {
      box = mk("div", "txt-nav");
      box.id = "txtNav";
      left.append(box);
    }
    const head = mk("div", "nav-head");
    head.append(mk("h2", "panel-title", cur.name || "大綱"));
    const ol = mk("ol", "nav outline");
    headings.forEach((h) => {
      const li = mk("li");
      const b = mk("button", `lv${Math.min(h.level, 3)}`, h.text);
      b.type = "button";
      b.title = `第 ${h.line} 行`;
      b.onclick = () => {
        if (!cur?.editor) return;
        cur.editor.focus?.();
        cur.editor.setSelectionRange?.(h.offset, h.offset);
        renderStatus();
      };
      li.append(b);
      ol.append(li);
    });
    box.replaceChildren(head, ol);
  }

  // ── right sidebar: Vault + File Info (#txtSide) ───
  function buildSide() {
    $("#txtSide")?.remove();
    const right = $("aside.right");
    if (!right || !cur) return;

    const side = mk("div", "txt-side");
    side.id = "txtSide";

    // Block 01: Lore Vault panel
    const vSec = mk("section", "block txt-vault-block");
    vSec.dataset.open = "true";
    const vHead = mk("div", "block-head");
    vHead.append(mk("span", "n", "01"), mk("h3", "", "歸檔與標籤"));
    const vBody = mk("div", "block-body");
    vBody.id = "txtVaultBody";
    vSec.append(vHead, vBody);

    // Block 02: File stats & location
    const iSec = mk("section", "block txt-info-block");
    iSec.dataset.open = "true";
    const iHead = mk("div", "block-head");
    iHead.append(mk("span", "n", "02"), mk("h3", "", "檔案資訊"));
    const iBody = mk("div", "block-body");
    const statsGrid = mk("dl", "txt-stats");
    const pathRow = mk("div", "txt-path-row");
    const pathText = mk("div", "txt-path", cur.path || "—");
    pathText.title = cur.path || "";
    const revealBtn = mk("button", "ghost small txt-reveal-btn", "在資料夾中顯示");
    revealBtn.type = "button";
    revealBtn.onclick = () => reveal();
    pathRow.append(pathText, revealBtn);
    iBody.append(statsGrid, pathRow);
    iSec.append(iHead, iBody);

    side.append(vSec, iSec);
    right.prepend(side);

    cur.side = side;
    cur.vaultBody = vBody;
    cur.infoStatsEl = statsGrid;
    cur.infoPathEl = pathText;

    renderVaultPanel();
    renderInfoStats();
  }

  function renderVaultPanel() {
    if (!cur?.vaultBody) return;
    if (root.PCVault?.renderPanel) {
      cur.vaultBody.replaceChildren();
      root.PCVault.renderPanel(cur.vaultBody, {
        format: "txt",
        id: cur.id,
        path: cur.path,
        inDrafts: cur.inDrafts,
        vault: cur.vault,
        onUpdated: applyVaultUpdate,
      });
    } else {
      const note = mk("p", "txt-note", cur.inDrafts ? "草稿狀態（儲存後可自動歸檔）" : (cur.vault?.rel_path || cur.path || "尚未歸入 Lore 庫"));
      cur.vaultBody.replaceChildren(note);
    }
  }

  function renderVaultChip() {
    if (!cur?.vaultChipHost) return;
    cur.vaultChipHost.replaceChildren();
    if (root.PCVault?.renderChip) {
      root.PCVault.renderChip(cur.vaultChipHost, {
        format: "txt",
        id: cur.id,
        path: cur.path,
        inDrafts: cur.inDrafts,
        vault: cur.vault,
        onUpdated: applyVaultUpdate,
      });
    }
    cur.vaultChipHost.hidden = cur.vaultChipHost.childNodes.length === 0;
  }

  function renderInfoStats() {
    if (!cur?.infoStatsEl || !cur.editor) return;
    const st = _stats(cur.editor.value);
    const items = [
      ["總字數", `${st.words}`],
      ["中文字", `${st.cjk}`],
      ["字元數", `${st.chars}`],
      ["行數", `${st.lines}`],
    ];
    const nodes = [];
    for (const [k, v] of items) {
      nodes.push(mk("dt", "", k), mk("dd", "", v));
    }
    cur.infoStatsEl.replaceChildren(...nodes);
    if (cur.infoPathEl) {
      cur.infoPathEl.textContent = cur.path || "—";
      cur.infoPathEl.title = cur.path || "";
    }
  }

  /**
   * Seamlessly update path/name/inDrafts/vault metadata after auto-organize or manual vault edit,
   * NEVER reloading or disrupting #txtEditor's value, selection, or scroll position.
   */
  function applyVaultUpdate(patch) {
    if (!cur || !patch) return;
    if (patch.id != null && patch.id !== "") cur.id = patch.id;
    if (patch.path != null && patch.path !== cur.path) {
      cur.path = patch.path;
      if (patch.name == null) {
        const base = String(patch.path).split(/[\\/]/).pop();
        if (base) cur.name = base;
      }
    }
    if (patch.name != null) cur.name = patch.name;
    if (patch.inDrafts != null) cur.inDrafts = Boolean(patch.inDrafts);
    else if (patch.in_drafts != null) cur.inDrafts = Boolean(patch.in_drafts);
    else if (patch.moved === true) cur.inDrafts = false;
    else if (patch.ok === true && patch.path && /[\\/]_drafts[\\/]/.test(String(patch.path))) cur.inDrafts = true;
    if ("entry" in patch) cur.vault = patch.entry ?? null;
    else if ("vault" in patch) cur.vault = patch.vault ?? null;

    root.PCFrame?.setName?.(cur.name, cur.path);
    renderVaultChip();
    renderVaultPanel();
    renderOutline();
    renderInfoStats();
    renderStatus();
    root.PCFrame?.status?.();
    root.LoreFocus?.now?.();
    root.PCHome?.refresh?.();
  }

  // ── save & conflict handling ──────────────────────
  async function save({ organize = true } = {}) {
    if (!cur) return { ok: false };
    clearTimeout(cur.autosaveTimer);
    cur.autosaveTimer = null;

    if (cur.savingPromise) {
      cur.pendingSave = { organize: Boolean(cur.pendingSave?.organize || organize) };
      return cur.savingPromise;
    }

    const p = doSave({ organize, forceStamp: null });
    cur.savingPromise = p;
    try {
      return await p;
    } finally {
      if (cur && cur.savingPromise === p) cur.savingPromise = null;
      if (cur && cur.pendingSave) {
        const next = cur.pendingSave;
        cur.pendingSave = null;
        if (cur.editor && (cur.editor.value !== cur.savedContent || next.organize)) {
          save(next);
        }
      }
    }
  }

  async function doSave({ organize, forceStamp }) {
    const c = cur;
    if (!c || !c.editor) return { ok: false };
    const targetId = c.id;
    const content = c.editor.value;

    // If content is unchanged and already saved on disk, skip PUT;
    // still run onAfterSave if explicit organize was requested on a draft.
    if (forceStamp == null && content === c.savedContent && c.state === "saved") {
      if (organize && c.inDrafts && root.PCVault?.onAfterSave) {
        await runAfterSaveOrganize(targetId, content, _stats(content).chars);
      }
      return { ok: true, skipped: true };
    }

    c.state = "saving";
    c.errorMessage = null;
    root.PCFrame?.status?.();

    const headers = { "Content-Type": "text/plain; charset=utf-8" };
    const stampToSend = forceStamp !== null ? forceStamp : c.stamp;
    if (stampToSend) headers["If-Match"] = stampToSend;

    let resp;
    try {
      resp = await fetchImpl(`/api/texts/${enc(targetId)}/file`, {
        method: "PUT",
        headers,
        body: content,
      });
    } catch (e) {
      if (!cur || cur.id !== targetId) return { ok: false };
      cur.state = "error";
      cur.errorMessage = e.message || "網路錯誤，未能儲存";
      toast(cur.errorMessage, { err: true, ms: 6000 });
      root.PCFrame?.status?.();
      return { ok: false, error: cur.errorMessage };
    }

    if (!cur || cur.id !== targetId) return { ok: false };

    if (resp.status === 409) {
      const body = await readJsonSafe(resp);
      cur.state = "conflict";
      cur.conflictStamp = body?.stamp ?? null;
      cur.errorMessage = body?.error || "檔案在外面被改過了";
      root.PCFrame?.status?.();
      return resolveConflict(cur.conflictStamp, { organize });
    }

    if (!resp.ok) {
      const body = await readJsonSafe(resp);
      cur.state = "error";
      cur.errorMessage = body?.error || `儲存失敗 (${resp.status})`;
      toast(cur.errorMessage, { err: true, ms: 6000 });
      root.PCFrame?.status?.();
      return { ok: false, error: cur.errorMessage };
    }

    const data = await readJsonSafe(resp);
    if (!cur || cur.id !== targetId) return { ok: false };

    if (data?.stamp != null) cur.stamp = data.stamp;
    if (data?.title != null) cur.title = data.title;
    cur.savedContent = content;
    cur.conflictStamp = null;
    cur.errorMessage = null;
    cur.state = cur.editor.value !== cur.savedContent ? "dirty" : "saved";

    root.PCFrame?.status?.();
    renderStatus();

    if (organize && root.PCVault?.onAfterSave) {
      await runAfterSaveOrganize(targetId, content, data?.chars ?? _stats(content).chars);
    }

    return { ok: true, stamp: cur.stamp, chars: data?.chars ?? _stats(content).chars };
  }

  async function runAfterSaveOrganize(targetId, content, contentChars) {
    if (!cur || cur.id !== targetId || !root.PCVault?.onAfterSave) return null;
    const inVault = Boolean(cur.vault || cur.inDrafts);
    try {
      const res = await root.PCVault.onAfterSave({
        format: "txt",
        id: cur.id,
        path: cur.path,
        inDrafts: cur.inDrafts,
        inVault,
        contentChars,
        onRelocated: applyVaultUpdate,
      });
      if (res && cur && (cur.id === targetId || (res.id && cur.id === res.id))) {
        applyVaultUpdate(res);
      }
      return res ?? null;
    } catch (e) {
      toast(e.message || "自動歸檔失敗", { err: true, ms: 5000 });
      return null;
    }
  }

  async function resolveConflict(serverStamp, { organize = true } = {}) {
    if (!cur) return { ok: false, conflict: true };
    const targetId = cur.id;
    const pick = await ask($("#actFile") ?? document.body, [
      "這份文字檔在外面被改過了。",
      "要重新載入最新內容，或用目前的編輯覆蓋原檔？",
    ], [
      { label: "重新載入", value: "reload", primary: true },
      { label: "覆蓋原檔", value: "overwrite", danger: true },
      { label: "取消", value: null },
    ]);

    if (!cur || cur.id !== targetId) return { ok: false };

    if (pick === "reload") {
      try {
        const r = await fetchImpl(`/api/texts/${enc(targetId)}`, { method: "GET" });
        if (!r.ok) {
          const body = await readJsonSafe(r);
          throw new Error(body?.error || `重新載入失敗 (${r.status})`);
        }
        const fresh = await r.json();
        if (!cur || cur.id !== targetId) return { ok: false };
        const text = typeof fresh.content === "string" ? fresh.content : "";
        cur.stamp = fresh.stamp ?? "";
        cur.savedContent = text;
        cur.conflictStamp = null;
        cur.errorMessage = null;
        cur.state = "saved";
        quiet(() => { cur.editor.value = text; });
        applyVaultUpdate({
          name: fresh.name ?? cur.name,
          path: fresh.path ?? cur.path,
          in_drafts: fresh.in_drafts,
          vault: fresh.vault ?? null,
        });
        renderOutline();
        toast("已重新載入最新內容");
        return { ok: true, reloaded: true };
      } catch (e) {
        toast(e.message || "重新載入失敗", { err: true, ms: 6000 });
        return { ok: false, error: e.message };
      }
    }

    if (pick === "overwrite") {
      const nextStamp = serverStamp ?? "";
      cur.stamp = nextStamp;
      cur.conflictStamp = null;
      return doSave({ organize, forceStamp: nextStamp });
    }

    // Cancelled: remain in conflict state so the user can retry from the status chip
    root.PCFrame?.status?.();
    return { ok: false, conflict: true };
  }

  // ── status chip & bottom statusbar ────────────────
  function status(shell) {
    if (!shell || !cur) return;
    if (cur.state === "saving") return shell.setStatus("saving");
    if (cur.state === "dirty") return shell.setStatus("dirty", { title: "⌘S", action: () => save({ organize: true }) });
    if (cur.state === "conflict") {
      return shell.setStatus("error", {
        title: cur.errorMessage || "檔案在外面被改過了",
        action: () => resolveConflict(cur.conflictStamp),
      });
    }
    if (cur.state === "error") {
      return shell.setStatus("error", {
        title: cur.errorMessage || "未能儲存",
        action: () => save({ organize: true }),
      });
    }
    return shell.setStatus("saved", { title: cur.path ?? "" });
  }

  function renderStatus() {
    const bar = $("#statusbar");
    if (!bar || !cur || !cur.editor) return;
    const text = cur.editor.value;
    const st = _stats(text);
    const pos = caretPosition(text, cur.editor.selectionStart ?? 0);
    const fontKey = storeGet("pc.txtFont", "sans");
    const fontLabel = FONTS.find(([k]) => k === fontKey)?.[1] ?? "黑體";
    const size = Number(storeGet("pc.txtSize", DEFAULT_FONT_SIZE)) || DEFAULT_FONT_SIZE;

    bar.replaceChildren(
      mk("span", "accent", `Ln ${pos.line}, Col ${pos.col}`),
      mk("span", "", `${st.words} 字`),
      mk("span", "", `${st.chars} 字元`),
      mk("span", "", `${st.lines} 行`),
      mk("span", "grow"),
      mk("span", "txt-status-meta", `${fontLabel} · ${size}px`)
    );
  }

  // ── reveal in Finder / file manager ───────────────
  async function reveal() {
    if (!cur) return false;
    try {
      const r = await fetchImpl(`/api/texts/${enc(cur.id)}/reveal`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: "{}",
      });
      if (!r.ok) {
        const body = await readJsonSafe(r);
        throw new Error(body?.error || `無法開啟資料夾 (${r.status})`);
      }
      return true;
    } catch (e) {
      toast(e.message || "無法顯示檔案位置", { err: true, ms: 5000 });
      return false;
    }
  }

  // ── LoreSelection / L-Echo integration ────────────
  function gather() {
    if (!cur?.editor) return null;
    const ta = cur.editor;
    const a = ta.selectionStart ?? 0;
    const b = ta.selectionEnd ?? 0;
    if (b <= a) return null;
    const val = ta.value;
    const selected = val.slice(a, b);
    if (!selected.trim()) return null;

    // Paragraph-aware context around the selection
    const paraStart = Math.max(0, val.lastIndexOf("\n\n", a - 1));
    const paraEndRaw = val.indexOf("\n\n", b);
    const paraEnd = paraEndRaw === -1 ? val.length : paraEndRaw;
    const before = val.slice(Math.max(0, a - 400), a);
    const after = val.slice(b, Math.min(val.length, b + 400));
    const context = val.slice(paraStart, paraEnd).trim().slice(0, CONTEXT_CAP);

    cur.lastGather = { start: a, end: b, selected };
    return {
      // Prompt contract
      selected,
      context,
      before,
      after,
      // LoreSelection / L-Echo contract
      doc: cur.id,
      source: cur.name,
      text: selected,
      prefix: before,
      suffix: after,
      scope: "text",
      keep: [],
    };
  }

  function apply(afterText) {
    if (!cur?.editor) return "沒有打開的文字檔";
    const ta = cur.editor;
    const val = ta.value;
    let start;
    let end;

    if (cur.lastGather) {
      const g = cur.lastGather;
      if (val.slice(g.start, g.end) === g.selected) {
        start = g.start;
        end = g.end;
      } else if ((ta.selectionEnd ?? 0) > (ta.selectionStart ?? 0) && val.slice(ta.selectionStart, ta.selectionEnd) === g.selected) {
        start = ta.selectionStart;
        end = ta.selectionEnd;
      } else {
        return "選取的文字已經變了，沒有套用";
      }
    } else {
      const a = ta.selectionStart ?? 0;
      const b = ta.selectionEnd ?? 0;
      if (b <= a) return "沒有選取的文字";
      start = a;
      end = b;
    }

    const replacement = String(afterText ?? "");
    quiet(() => {
      ta.setRangeText(replacement, start, end, "end");
      ta.setSelectionRange?.(start, start + replacement.length);
      ta.dispatchEvent(new Event("input", { bubbles: true }));
    });
    cur.lastGather = { start, end: start + replacement.length, selected: replacement };
    return true;
  }

  // ── global keyboard shortcuts in TXT mode ─────────
  function wireGlobalKeys() {
    if (!cur) return;
    const onKey = (e) => {
      if (!cur || e.defaultPrevented) return;
      if (document.querySelector("dialog[open]")) return;
      const mod = e.metaKey || e.ctrlKey;
      const k = (e.key || "").toLowerCase();
      const code = e.code || "";
      if (mod && (k === "s" || code === "KeyS")) {
        e.preventDefault();
        save({ organize: true });
      } else if (mod && (k === "f" || code === "KeyF")) {
        e.preventDefault();
        openFind(Boolean(e.altKey));
      } else if (e.ctrlKey && !e.metaKey && (k === "h" || code === "KeyH")) {
        e.preventDefault();
        openFind(true);
      } else if (k === "escape" && cur.findState.open) {
        e.preventDefault();
        closeFind();
      }
    };
    document.addEventListener("keydown", onKey);
    cur.offs.push(() => document.removeEventListener("keydown", onKey));
  }

  const PCTxtView = {
    open,
    close,
    isOpen,
    current,
    save,
    status,
    renderStatus,
    reveal,
    openFind,
    gather,
    apply,
    _stats,
    _findAll,
  };

  root.PCTxtView = PCTxtView;
})(typeof window !== "undefined" ? window : globalThis);
