// Word 模式: the screen of a .docx edited where it is (docs/word-mode.md).
// The page area holds a Lore toolbar (the same capsule as the LaTeX writebar) and the editor in a
// same-origin iframe (docx/editor.html, strict CSP). The navigator shows the outline (outline.js),
// the right panel tracked changes and comments (review.js), the status bar where the caret is and
// the word count. Saving, conflicts and the baseline are session.js; a selection goes to L-Echo
// through selection.js; the LaTeX｜Word switch is twin.js. LaTeX-only tools hide in Word mode.
//
//   PCDocxView.open(id) · close() · isOpen() · save() · current()
//   PCDocxView.status(shell) — the top bar's save chip; renderStatus() — the status bar
//   PCDocxView.gather() / apply(after) — what write.js hands LoreSelection while a Word file is open
"use strict";

const PCDocxView = (() => {
  let cur = null;          // { id, name, path, meta, frame, engine, session, outline, sel, find, review, mode, offs }
  let opening = null;      // the open() in flight
  let reviewer = null;     // the name tracked changes carry
  const enc = encodeURIComponent;
  const STYLES = [["Normal", "內文"], ["Title", "標題"], ["Heading 1", "標題 1"], ["Heading 2", "標題 2"], ["Heading 3", "標題 3"]];
  const SIZES = [9, 10, 10.5, 11, 12, 14, 16, 18, 24];
  const MARGIN_PRESETS = [
    { id: "normal", label: "一般", note: "2.54 cm", m: { top: 2.54, right: 2.54, bottom: 2.54, left: 2.54 } },
    { id: "narrow", label: "窄", note: "1.27 cm", m: { top: 1.27, right: 1.27, bottom: 1.27, left: 1.27 } },
    { id: "wide", label: "寬", note: "左右 5.08", m: { top: 2.54, right: 5.08, bottom: 2.54, left: 5.08 } },
  ];

  const isOpen = () => !!cur;
  const current = () => (cur ? { id: cur.id, name: cur.name, path: cur.path } : null);
  const app = () => document.querySelector(".app");

  // ── open / close ──────────────────────────────────
  async function open(id) {
    if (cur?.id === id) { PCHome.close(); window.LoreFocus?.now?.(); return true; }
    if (opening) await opening.catch(() => {});
    opening = doOpen(id);
    try { return await opening; } finally { opening = null; }
  }

  async function doOpen(id) {
    let meta;
    try { meta = await api(`/api/docs/${enc(id)}`); }
    catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); return false; }
    // leave whatever is open: a paper's paragraph lands first, another Word or TXT file saves first
    const prevPaper = state.paper?.name ?? null;
    if (cur && !(await close())) return false;
    if (window.PCTxtView?.isOpen() && !(await PCTxtView.close())) return false;
    if (state.paper) {
      await PCFrame.settle();
      state.paper = null;
      state.reports = [];
      state.cur = { s: 0, p: 0 };
      store.set("pc.paper", null);
      if (typeof render === "function") render(true);
    }
    window.PCFind?.close?.();
    window.PCVault?.closePopover?.();
    app().classList.remove("reviewing");
    PCHome.close();
    app().classList.add("word-mode");
    cur = { id, name: meta.name, path: meta.path, meta, inDrafts: !!meta.in_drafts, vault: meta.vault ?? null, mode: "write", offs: [] };
    store.set("pc.doc", id);
    PCFrame.setName(meta.name, meta.path);
    buildStage();
    buildSide();
    PCDocxSwitch.render();
    renderStatus();
    try {
      const engine = await frameEngine(cur.frame);
      if (!cur || cur.id !== id) return false;
      cur.engine = engine;
      // tracked changes and comments carry the author's name: the git author set in 一般, else the app's
      if (reviewer == null) reviewer = (await api("/api/setup/status").catch(() => null))?.git_tool?.name || "L-Paper";
      const session = PCDocxSession.create({ engine, id, fetch: window.fetch.bind(window), user: { name: reviewer } });
      cur.session = session;
      let prepTimer = null;
      session.on("state", () => {
        PCFrame.status();
        renderStatus();
        // a long file: the pages are already there, editing waits a few seconds for the baseline
        clearTimeout(prepTimer);
        if (session.state === "preparing") prepTimer = setTimeout(() => { if (session.state === "preparing") LoreShell.toast("正在準備編輯…（長的檔案要幾秒）", { ms: 4000 }); }, 1200);
        if (session.state === "needsChoice") askChoice();
        if (session.state === "conflict") conflict();
      });
      session.on("error", (m) => LoreShell.toast(m, { err: true, ms: 6000 }));
      const opened = await session.open();
      if (!opened) throw new Error(session.message || "無法開啟 Word 檔");
      if (!cur || cur.id !== id) return false;
      cur.outline = PCDocxOutline.bind(engine, renderOutline);
      cur.sel = PCDocxSelection.watch({ engine, docId: id, sel: selectionBridge() });
      cur.find = PCDocxFind.bind(engine, renderFind);
      cur.review = PCDocxReview.bind(engine, { marks: meta.marks, render: renderReview });
      cur.offs.push(engine.on("selection", () => { refreshBar(); renderStatus(); }));
      cur.offs.push(engine.on("change", () => { refreshBar(); }));
      forwardKeys(cur.frame);
      refreshBar();
      renderStatus();
      PCFrame.status();
      window.LoreFocus?.now?.();
      return true;
    } catch (e) {
      LoreShell.toast(`打不開這份 Word 檔：${e.message ?? e}`, { err: true, ms: 8000 });
      await close(true);
      if (prevPaper && typeof openPaper === "function") await openPaper(prevPaper).catch(() => {});
      return false;
    }
  }

  /** The engine inside the editor frame, once its page has loaded. */
  function frameEngine(frame) {
    return new Promise((ok, bad) => {
      const t = setTimeout(() => bad(new Error("編輯器沒有載入")), 20000);
      const ready = () => {
        const w = frame.contentWindow;
        if (!w) return;
        if (w.__docxEngineMissing || w.PCDocxEngine?.available?.() === false) {
          clearTimeout(t);
          bad(new Error("Word 編輯器尚未安裝，請先執行 L-Paper/scripts/fetch-docx-engine.sh"));
          return;
        }
        if (!w.PCDocxEngine) return;
        clearTimeout(t);
        try { ok(w.PCDocxEngine.create()); } catch (e) { bad(e); }
      };
      frame.addEventListener("load", ready, { once: true });
      if (frame.contentDocument?.readyState === "complete") ready();
    });
  }

  /**
   * Leave Word mode; unsaved edits are saved first (unless `discard`). When the save is held
   * (a choice, a conflict) the author decides: a copy beside it, drop the edits, or stay (→ false).
   */
  async function close(discard = false) {
    if (!cur) return true;
    const c = cur;
    if (!discard && c.session?.beforeClose()) {
      const st = c.session.state;
      if (st === "dirty" || st === "saving") await c.session.save().catch(() => {});
      if (c.session.beforeClose()) {
        const pick = await LoreShell.ask($("#actFile") ?? document.body, ["這份 Word 檔還有沒存回去的修改。"], [
          { label: "另存一份", value: "copy", primary: true },
          { label: "放棄修改", value: "drop", danger: true },
          { label: "留在這裡", value: null },
        ]);
        if (!pick) return false;
        if (pick === "copy") {
          const r = await c.session.choose("copy");
          if (!r?.id) return false;
          LoreShell.toast(`已另存為 ${r.path?.split(/[\\/]/).pop() ?? r.id}`);
        }
      }
    }
    c.offs.forEach((off) => { try { off(); } catch {} });
    [c.outline, c.sel, c.find, c.review].forEach((m) => { try { m?.stop(); } catch {} });
    try { c.engine?.destroy(); } catch {}
    cur = null;
    store.set("pc.doc", null);
    window.PCVault?.closePopover?.();
    document.querySelector("#docxStage")?.remove();
    document.querySelector("#docxSide")?.remove();
    document.querySelector("#docxNav")?.remove();
    app().classList.remove("word-mode", "docx-review");
    PCFrame.setName(state.paper?.name ?? "—", state.paper?.path ?? state.paper?.name ?? "");
    PCDocxSwitch.render();
    PCFrame.status();
    window.LoreFocus?.now?.();
    return true;
  }

  function refreshVaultChip() {
    const slot = document.querySelector("#docxVaultChip");
    if (!slot || !cur || !window.PCVault?.renderChip) return;
    PCVault.renderChip(slot, {
      format: "word",
      id: cur.id,
      path: cur.path,
      inDrafts: !!cur.inDrafts,
      inVault: Boolean(cur.vault || cur.inDrafts),
      vault: cur.vault,
      onUpdated: applyVaultUpdate,
    });
  }

  function applyVaultUpdate(res) {
    if (!cur || !res) return;
    if (res.path) cur.path = res.path;
    if (res.name) cur.name = res.name;
    if ("entry" in res) cur.vault = res.entry ?? null;
    if (res.moved) cur.inDrafts = false;
    else if (res.ok && res.path && /[\\/]_drafts[\\/]/.test(String(res.path))) cur.inDrafts = true;
    PCFrame.setName(cur.name, cur.path);
    refreshVaultChip();
    window.LoreFocus?.now?.();
    window.PCHome?.refresh?.();
  }

  async function save() {
    if (!cur?.session) return;
    const saved = await cur.session.save();
    if (saved?.ok && window.PCVault?.onAfterSave && cur) {
      const words = Number(cur.engine?.wordCount?.() ?? 0);
      const chars = Math.max(words * 2, cur.engine?.text?.()?.replace(/\s+/g, "").length ?? 0);
      const inVault = Boolean(cur.vault || cur.inDrafts);
      await PCVault.onAfterSave({
        format: "word",
        id: cur.id,
        path: cur.path,
        inDrafts: !!cur.inDrafts,
        inVault,
        contentChars: chars || 25,
        onRelocated: applyVaultUpdate,
      }).catch(() => {});
    }
  }

  // ── stage: toolbar + editor frame ─────────────────
  function tool(ic, label, run, extra) {
    const b = iconButton(ic, label);
    b.onmousedown = (e) => e.preventDefault();
    b.onclick = () => run(b);
    if (extra) Object.assign(b.dataset, extra);
    return b;
  }

  function textTool(text, label, run, cls) {
    const b = el("button", `ico txt ${cls ?? ""}`, text);
    b.type = "button";
    b.title = label;
    b.setAttribute("aria-label", label);
    b.onmousedown = (e) => e.preventDefault();
    b.onclick = () => run(b);
    return b;
  }

  function buildStage() {
    const stage = el("div", "docx-stage");
    stage.id = "docxStage";
    const bar = el("div", "writebar capsule docx-bar");
    bar.id = "docxBar";
    bar.setAttribute("role", "toolbar");
    bar.setAttribute("aria-label", "Word 工具");
    const fmt = (cmd, v) => { if (cur?.engine?.format(cmd, v)) refreshBar(); };
    const grp = (...items) => { const g = el("div", "grp"); g.append(...items); bar.append(g); return g; };
    grp(tool("undo", "復原 ⌘Z", () => cur?.sel?.undo()), tool("redo", "重做 ⇧⌘Z", () => cur?.sel?.redo()));
    const style = el("select", "docx-style");
    style.title = "段落樣式";
    STYLES.forEach(([v, label]) => style.append(new Option(label, v)));
    style.onchange = () => fmt("style", style.value);
    const size = el("select", "docx-size");
    size.title = "字級";
    SIZES.forEach((s) => size.append(new Option(String(s), String(s))));
    size.onchange = () => fmt("size", Number(size.value));
    grp(style, size);
    grp(tool("bold", "粗體 ⌘B", () => fmt("bold"), { st: "bold" }), tool("italic", "斜體 ⌘I", () => fmt("italic"), { st: "italic" }), textTool("U", "底線 ⌘U", () => fmt("underline"), "under"));
    grp(tool("listUl", "項目符號", () => fmt("list", cur?.engine?.state().list === "bullet" ? "" : "bullet"), { st: "bullet" }),
      tool("listOl", "編號", () => fmt("list", cur?.engine?.state().list === "number" ? "" : "number"), { st: "number" }));
    grp(...[["tL", "靠左", "left"], ["tC", "置中", "center"], ["tR", "靠右", "right"], ["tJ", "左右對齊", "justify"]].map(([ic, label, v]) => tool(ic, label, () => fmt("align", v), { al: v })));
    grp(tool("layout", "版型與邊界", (b) => marginForm(b)), tool("table", "插入表格", (b) => tableForm(b)), tool("image", "插入圖片", () => pickImage()));
    grp(tool("search", "尋找與取代 ⌘F", () => toggleFind(true)));
    grp(
      tool("send", "交給 L-Echo", () => {
        if (!cur?.engine?.selection?.()?.text?.trim()) return LoreShell.toast("先反白要交給 L-Echo 的文字");
        window.LoreSelection?.send?.();
      }),
      tool("cards", "加入知識庫", () => {
        const t = cur?.engine?.selection?.()?.text?.trim();
        if (!t) return LoreShell.toast("先反白要加入知識庫的詞");
        window.LoreAddCard?.add?.({ title: t, source: cur.name });
      })
    );
    const vSlot = el("div", "grp docx-vault-slot");
    vSlot.id = "docxVaultChip";
    bar.append(vSlot);
    const frame = el("iframe", "docx-frame");
    frame.id = "docxFrame";
    frame.title = "Word 文件";
    frame.src = "docx/editor.html";
    stage.append(bar, findBar(), frame);
    cur.frame = frame;
    $("#pageArea").insertBefore(stage, $("#statusbar"));
    refreshVaultChip();
  }

  /** The toolbar shows the format at the caret. */
  function refreshBar() {
    const bar = document.querySelector("#docxBar");
    if (!bar || !cur?.engine) return;
    let s;
    try { s = cur.engine.state(); } catch { return; }
    bar.querySelectorAll("[data-st]").forEach((b) => {
      const on = b.dataset.st === "bold" ? s.bold : b.dataset.st === "italic" ? s.italic : s.list === b.dataset.st;
      b.setAttribute("aria-pressed", String(!!on));
    });
    bar.querySelector(".under")?.setAttribute("aria-pressed", String(!!s.underline));
    bar.querySelectorAll("[data-al]").forEach((b) => b.setAttribute("aria-pressed", String(s.align === b.dataset.al)));
    const st = bar.querySelector(".docx-style");
    if (st) {
      if (s.style && ![...st.options].some((o) => o.value === s.style)) st.append(new Option(s.style, s.style));
      st.value = s.style || "Normal";
    }
    const sz = bar.querySelector(".docx-size");
    if (sz && s.size) {
      const v = String(s.size);
      if (![...sz.options].some((o) => o.value === v)) sz.append(new Option(v, v));
      sz.value = v;
    }
  }

  function marginForm(anchor) {
    const m = menuForm("版型與邊界", null, anchor);
    m.classList.add("docx-margins-pop");
    const init = (() => {
      try { return cur?.engine?.margins?.() ?? { top: 2.54, right: 2.54, bottom: 2.54, left: 2.54 }; }
      catch { return { top: 2.54, right: 2.54, bottom: 2.54, left: 2.54 }; }
    })();
    const eq = (a, b) => ["top", "right", "bottom", "left"].every((k) => Math.abs((a[k] ?? 0) - (b[k] ?? 0)) <= 0.05);
    const fmtNum = (n) => String(Math.round(Number(n) * 100) / 100);
    const presetsEl = el("div", "docx-margin-presets");
    const pBtns = [];
    const inputs = {};

    const syncActive = (vals) => {
      pBtns.forEach(({ p, btn }) => btn.setAttribute("aria-pressed", String(eq(vals, p.m))));
    };
    const readInputs = () => {
      const out = {};
      for (const k of ["top", "right", "bottom", "left"]) {
        const v = parseFloat(inputs[k].value);
        out[k] = Number.isFinite(v) ? Math.max(0, Math.min(10, Math.round(v * 100) / 100)) : init[k];
      }
      return out;
    };
    const writeInputs = (vals) => {
      for (const k of ["top", "right", "bottom", "left"]) inputs[k].value = fmtNum(vals[k]);
      syncActive(vals);
    };
    const apply = (vals) => {
      writeInputs(vals);
      cur?.engine?.format?.("margins", vals);
    };

    MARGIN_PRESETS.forEach((p) => {
      const btn = el("button", "docx-margin-preset");
      btn.type = "button";
      btn.append(el("span", "mp-name", p.label), el("span", "mp-note", p.note));
      btn.onclick = () => apply(p.m);
      presetsEl.append(btn);
      pBtns.push({ p, btn });
    });

    const grid = el("div", "docx-margin-grid");
    [["top", "上"], ["bottom", "下"], ["left", "左"], ["right", "右"]].forEach(([k, label]) => {
      const cell = el("label", "docx-margin-cell");
      const inp = el("input", "field");
      inp.type = "number";
      inp.min = "0";
      inp.max = "10";
      inp.step = "0.1";
      inp.value = fmtNum(init[k]);
      inp.onchange = () => apply(readInputs());
      inp.onkeydown = (e) => {
        if (e.key === "Enter") { e.preventDefault(); apply(readInputs()); m.hidden = true; }
      };
      inputs[k] = inp;
      cell.append(el("span", "mp-lbl", `${label} (cm)`), inp);
      grid.append(cell);
    });

    const foot = el("div", "form-foot");
    const done = el("button", "primary small", "完成");
    done.type = "button";
    done.onclick = () => { apply(readInputs()); m.hidden = true; };
    foot.append(done);

    syncActive(init);
    m.append(presetsEl, grid, foot);
    keepOnScreen(m);
  }

  function tableForm(anchor) {
    const m = menuForm("插入表格", null, anchor);
    const rows = el("input", "field");
    rows.type = "number"; rows.min = "1"; rows.max = "50"; rows.value = "3";
    const cols = el("input", "field");
    cols.type = "number"; cols.min = "1"; cols.max = "20"; cols.value = "3";
    const go = el("button", "primary small", "插入");
    go.onclick = () => {
      m.hidden = true;
      cur?.engine?.format("table", { rows: Math.max(1, +rows.value || 1), cols: Math.max(1, +cols.value || 1) });
    };
    const row = el("div", "nc-row");
    row.append(el("span", "nc-label", "列 × 欄"), rows, el("span", "", "×"), cols);
    m.append(row, go);
    keepOnScreen(m);
    rows.select();
  }

  function pickImage() {
    const f = el("input");
    f.type = "file";
    f.accept = "image/png,image/jpeg,image/gif";
    f.onchange = async () => {
      const file = f.files[0];
      if (!file || !cur?.engine) return;
      const bytes = new Uint8Array(await file.arrayBuffer());
      if (!cur.engine.format("image", { bytes, type: file.type })) LoreShell.toast("圖片插入失敗", { err: true });
    };
    f.click();
  }

  // ── find bar ───────────────────────────────────────
  function findBar() {
    const b = el("div", "docx-find");
    b.id = "docxFind";
    b.hidden = true;
    const q = el("input", "field");
    q.placeholder = "尋找";
    const r = el("input", "field");
    r.placeholder = "取代為";
    const n = el("span", "docx-find-n", "");
    const run = () => cur?.find?.search(q.value, {});
    q.oninput = run;
    q.onkeydown = (e) => {
      if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); e.shiftKey ? cur?.find?.prev() : cur?.find?.next(); }
      if (e.key === "Escape") toggleFind(false);
    };
    r.onkeydown = (e) => { if (e.key === "Escape") toggleFind(false); };
    const one = el("button", "ghost small", "取代");
    one.onclick = () => cur?.find?.replace(r.value);
    const all = el("button", "ghost small", "全部取代");
    all.onclick = async () => {
      const k = await cur?.find?.replaceAll(r.value);
      if (k != null) LoreShell.toast(`已取代 ${k} 處`);
    };
    const x = iconButton("x", "關閉", () => toggleFind(false));
    b.append(q, n, tool("up", "上一個 ⇧↵", () => cur?.find?.prev()), tool("chevron", "下一個 ↵", () => cur?.find?.next()), r, one, all, x);
    return b;
  }

  function toggleFind(on) {
    const b = document.querySelector("#docxFind");
    if (!b) return;
    if (on && !cur?.find?.enabled) { LoreShell.toast("這個編輯器不支援尋找"); return; }
    b.hidden = !on;
    if (on) b.querySelector("input").select();
    else cur?.find?.search("", {});
  }

  function renderFind({ hits, index }) {
    const n = document.querySelector("#docxFind .docx-find-n");
    if (n) n.textContent = hits ? `${index + 1} / ${hits}` : document.querySelector("#docxFind input")?.value ? "0" : "";
  }

  // ── navigator: the outline ────────────────────────
  function renderOutline(items, currentId) {
    let box = document.querySelector("#docxNav");
    if (!box) {
      box = el("div", "docx-nav");
      box.id = "docxNav";
      document.querySelector("aside.left").append(box);
    }
    const head = el("div", "nav-head");
    head.append(el("h2", "panel-title", cur?.name ?? ""));
    const ol = el("ol", "nav outline");
    if (!items.length) ol.append(el("li", "docx-empty", "沒有標題"));
    // an empty heading paragraph (a blank line in a heading style) is not a heading he wrote
    items.filter((h) => h.text && h.text.trim()).forEach((h) => {
      const li = el("li");
      const b = el("button", `lv${Math.min(h.level, 3)}`, h.text || "（無標題）");
      b.type = "button";
      b.title = h.text || "";
      b.setAttribute("aria-current", String(h.id === currentId));
      b.onclick = () => cur?.outline?.click(h.id);
      li.append(b);
      ol.append(li);
    });
    box.replaceChildren(head, ol);
  }

  // ── right panel: tracked changes and comments ─────
  function buildSide() {
    const side = el("section", "block docx-side");
    side.id = "docxSide";
    side.dataset.open = "true";   // a block of the right panel, always unfolded
    side.hidden = true;
    document.querySelector("aside.right").prepend(side);
  }

  function renderReview({ tracking, changes, comments } = {}) {
    const side = document.querySelector("#docxSide");
    if (!side || !cur) return;
    const head = el("div", "block-head");
    head.append(el("span", "n", "01"), el("h3", "", "審閱"));
    const body = el("div", "block-body");
    if (!cur.review?.enabled) {
      body.append(el("p", "docx-note", cur.review?.note() || "這份檔案沒有修訂或註解。"));
      side.replaceChildren(head, body);
      return;
    }
    const tr = el("label", "docx-track");
    const box = el("input");
    box.type = "checkbox";
    box.checked = !!tracking;
    box.onchange = () => cur?.review?.setTracking(box.checked);
    tr.append(box, " 追蹤修訂");
    body.append(tr);
    const list = el("ul", "docx-marks");
    (changes ?? []).forEach((c) => {
      const li = el("li", `mk ${c.kind}`);
      li.append(el("span", "who", `${c.author || "—"} · ${c.kind === "insert" ? "新增" : c.kind === "delete" ? "刪除" : "格式"}`), el("span", "what", c.text));
      const acts = el("span", "acts");
      acts.append(iconButton("check", "接受", () => cur?.review?.accept(c.id)), iconButton("x", "拒絕", () => cur?.review?.reject(c.id)));
      li.append(acts);
      list.append(li);
    });
    (comments ?? []).forEach((c) => {
      const li = el("li", "mk comment");
      li.append(el("span", "who", `${c.author || "—"} · 註解`), el("span", "what", c.text));
      if (c.quote) li.append(el("span", "quote", c.quote));
      list.append(li);
    });
    if (!list.children.length) body.append(el("p", "docx-note", "沒有修訂或註解。"));
    else body.append(list);
    side.replaceChildren(head, body);
  }

  /** 寫作｜審閱 in Word mode: the right panel. */
  function setMode(m) {
    if (!cur) return;
    cur.mode = m;
    const side = document.querySelector("#docxSide");
    if (side) side.hidden = m !== "review";
    app().classList.toggle("docx-review", m === "review");
    if (m === "review") { try { cur.review?.refresh(); } catch {} if (!cur.review?.enabled) renderReview(); }
    PCDocxSwitch.render();
    renderStatus();
  }

  // ── status ─────────────────────────────────────────
  function status(shell) {
    const s = cur?.session?.state;
    if (s === "saving") return shell.setStatus("saving");
    if (s === "loading" || s === "preparing") return shell.setStatus("saving", { title: "準備編輯中" });
    if (s === "dirty") return shell.setStatus("dirty", { title: "⌘S", action: save });
    if (s === "conflict") return shell.setStatus("error", { title: "檔案在外面被改過了", action: conflict });
    if (s === "needsChoice") return shell.setStatus("error", { title: "存檔要你選擇", action: askChoice });
    if (s === "error") return shell.setStatus("error", { title: cur.session.message || "未能儲存", action: save });
    shell.setStatus("saved", { title: cur?.path ?? "" });
  }

  function renderStatus() {
    const bar = $("#statusbar");
    if (!bar || !cur) return;
    bar.innerHTML = "";
    let where = "—";
    try {
      const id = cur.engine?.currentHeading();
      where = (cur.engine?.outline() ?? []).find((h) => h.id === id)?.text || "—";
    } catch {}
    bar.append(el("span", "accent", where));
    let words = 0;
    try { words = cur.outline?.count() ?? 0; } catch {}
    bar.append(el("span", "", `${words} 字`));
    const marks = cur.meta?.marks ?? {};
    if ((marks.revisions || marks.comments) && cur.mode !== "review") {
      const b = el("button", "sync rv-status", `審閱 ${(marks.revisions || 0) + (marks.comments || 0)}`);
      b.onclick = () => setMode("review");
      bar.append(b);
    }
    bar.append(el("span", "grow"));
    const z = el("span", "docx-zoom");
    const lvl = store.get("pc.docxZoom", 100);
    const set = (v) => { store.set("pc.docxZoom", v); try { cur?.engine?.zoom(v / 100); } catch {} renderStatus(); };
    const minus = el("button", "sync", "−");
    minus.onclick = () => set(Math.max(50, lvl - 10));
    const plus = el("button", "sync", "+");
    plus.onclick = () => set(Math.min(200, lvl + 10));
    z.append(minus, el("span", "", `${lvl}%`), plus);
    bar.append(z);
  }

  // ── saving choices ─────────────────────────────────
  let asking = false;
  async function askChoice() {
    if (!cur?.session || asking) return;
    asking = true;
    try {
      const reasons = cur.session.reasons ?? [];
      const lines = ["這次的修改沒辦法只換改過的段落：", ...reasons.map((r) => `· ${r}`), "直接存回可能會改到原檔的版面。"];
      const pick = await LoreShell.ask($("#actFile") ?? document.body, lines, [
        { label: "另存一份", value: "copy", primary: true },
        { label: "直接存回", value: "whole", danger: true },
        { label: "先不存", value: null },
      ]);
      if (pick === "copy") {
        const r = await cur.session.choose("copy");
        if (r?.id) { LoreShell.toast(`已另存為 ${r.path?.split(/[\\/]/).pop() ?? r.id}`); await open(r.id); }
      } else if (pick === "whole") {
        await cur.session.choose("whole");
      }
    } finally { asking = false; }
  }

  async function conflict() {
    if (!cur?.session) return;
    const pick = await LoreShell.ask($("#actFile") ?? document.body, ["這份檔案在 L-Paper 外被改過了。", "重新開啟會讀進外面的版本，這裡還沒存的修改會留在另存的一份。"], [
      { label: "另存我的版本", value: "copy", primary: true },
      { label: "重新開啟", value: "reload" },
      { label: "取消", value: null },
    ]);
    if (pick === "copy") {
      const r = await cur.session.choose("copy");
      if (r?.id) await open(r.id);
    } else if (pick === "reload") {
      // a fresh editor on the file as it is now (the editor loads a document once)
      const id = cur.id;
      await close(true);
      await open(id);
    }
  }

  // ── PDF, folder ────────────────────────────────────
  async function exportPdf(overwrite = false) {
    if (!cur) return;
    await save();
    LoreShell.toast("輸出 PDF…", { ms: 30000 });
    try {
      const r = await api(`/api/docs/${enc(cur.id)}/pdf`, { overwrite });
      LoreShell.toast(`已輸出 ${r.path.split(/[\\/]/).pop()}`, { action: { label: "顯示", run: () => reveal(r.path) } });
    } catch (e) {
      if (e.status === 409 && !overwrite) {
        const ok = await LoreShell.ask($("#actExport") ?? document.body, ["旁邊已經有同名的 PDF。"], [{ label: "取代", value: true, primary: true }, { label: "取消", value: null }]);
        if (ok) return exportPdf(true);
        return;
      }
      LoreShell.toast(e.message, { err: true, ms: 8000 });
    }
  }

  async function reveal(path) {
    try { await api(`/api/docs/${enc(cur?.id ?? "")}/reveal`, path ? { path } : {}); } catch (e) { LoreShell.toast(e.message, { err: true }); }
  }

  // ── keys and selection across the frame ────────────
  /** Shortcuts the editor does not own reach the app (⌘S ⌘F ⌘P ⌘,); selection gestures reach LoreSelection. */
  function forwardKeys(frame) {
    const d = frame.contentDocument;
    if (!d) return;
    const pass = (e) => {
      if (!(e.metaKey || e.ctrlKey)) return;
      const k = e.key.toLowerCase();
      if (k === "f") { e.preventDefault(); toggleFind(true); return; }
      if (["s", "p", ","].includes(k)) {
        e.preventDefault();
        document.dispatchEvent(new KeyboardEvent("keydown", { key: e.key, code: e.code, metaKey: e.metaKey, ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, bubbles: true }));
      }
    };
    d.addEventListener("keydown", pass, true);
    for (const t of ["mousedown", "mouseup", "keydown", "keyup", "selectionchange"]) {
      // Selection observers need a notification only. Do not send the shortcut
      // twice or pass a generic Event without key/code to the keyboard handlers.
      d.addEventListener(t, () => document.dispatchEvent(t.startsWith("key") ? new KeyboardEvent(t) : new Event(t)));
    }
    cur.offs.push(() => { try { d.removeEventListener("keydown", pass, true); } catch {} });
  }

  /** selection.js registers its handlers here; write.js's own watcher asks us while a Word file is open. */
  let handlers = null;
  function selectionBridge() {
    return {
      watch: (h) => { handlers = h; },
      quiet: (fn) => (window.LoreSelection ? LoreSelection.quiet(fn) : fn()),
      send: () => window.LoreSelection?.send(),
    };
  }
  const gather = () => (cur && handlers ? handlers.gather() : null);
  const apply = (after, item) => (cur && handlers ? handlers.apply(after, item) : "沒有打開的 Word 檔");

  /** Open the LaTeX twin (from the export menu). */
  const toLatex = () => PCDocxSwitch.go("paper");

  return { _engine: () => cur?.engine, _session: () => cur?.session, open, close, isOpen, current, save, status, renderStatus, setMode, exportPdf, reveal, gather, apply, toLatex, mode: () => cur?.mode ?? "write", toggleFind };
})();
window.PCDocxView = PCDocxView;

// The LaTeX｜Word switch and, in Word mode, 寫作｜審閱 (top bar, before review.js's switch).
const PCDocxSwitch = (() => {
  const twin = () => PCDocxTwin.create({ fetch: window.fetch.bind(window), settle: async () => {
    if (!PCDocxView.isOpen()) return PCFrame.settle();
    await PCDocxView.save();
    if (PCDocxView._session()?.beforeClose()) throw new Error("這份 Word 檔還有沒存回去的修改，先處理存檔再切換");
  } });
  let busy = false;

  function host() {
    let sw = document.querySelector("#formatSwitch");
    if (!sw) {
      sw = el("div", "seg modes format-switch");
      sw.id = "formatSwitch";
      sw.setAttribute("role", "group");
      sw.setAttribute("aria-label", "格式");
      const ms = document.querySelector("#modeSwitch");
      ms?.parentNode?.insertBefore(sw, ms);
    }
    return sw;
  }

  function render() {
    const sw = host();
    const word = PCDocxView.isOpen();
    sw.hidden = !word && !state.paper;
    sw.replaceChildren();
    [["paper", "LaTeX"], ["docx", "Word"]].forEach(([k, label]) => {
      const b = el("button", "", label);
      b.type = "button";
      b.setAttribute("aria-pressed", String((k === "docx") === word));
      b.title = k === "docx" ? "Word 版本（第一次會在旁邊建立一份 .docx）" : "LaTeX 版本（第一次會在旁邊建立一個資料夾）";
      b.onclick = () => { if ((k === "docx") !== word) go(k, b); };
      sw.append(b);
    });
    // Word mode has its own 寫作｜審閱 (review.js's hides without a paper)
    let wm = document.querySelector("#docxModeSwitch");
    if (word) {
      if (!wm) {
        wm = el("div", "seg modes");
        wm.id = "docxModeSwitch";
        sw.after(wm);
      }
      wm.replaceChildren();
      [["write", "寫作"], ["review", "審閱"]].forEach(([m, label]) => {
        const b = el("button", "", label);
        b.type = "button";
        b.setAttribute("aria-pressed", String(PCDocxView.mode() === m));
        b.onclick = () => PCDocxView.setMode(m);
        wm.append(b);
      });
    } else wm?.remove();
  }

  /** Switch to `to` ("paper" | "docx"): make the twin the first time, ask when the file changed since. */
  async function go(to, anchor = document.querySelector("#formatSwitch")) {
    if (busy) return;
    const now = PCDocxView.isOpen() ? { kind: "docx", id: PCDocxView.current().id } : state.paper ? { kind: "paper", id: state.paper.name } : null;
    if (!now || now.kind === to) return;
    busy = true;
    try {
      const t = twin();
      let r = await t.switchTo(now);
      if (r.ask === "stale") {
        const pick = await LoreShell.ask(anchor, [now.kind === "docx" ? "這份 Word 檔在建立 LaTeX 版本之後改過了。" : "這篇論文在建立 Word 版本之後改過了。", "要依現在的內容重新建立一份嗎？舊的那份會留著。"], [
          { label: "重新建立", value: "new", primary: true },
          { label: "打開舊的", value: "old" },
          { label: "取消", value: null },
        ]);
        if (!pick) return;
        r = pick === "new" ? await t.switchTo(now, { recreate: true }) : { open: { kind: to, id: r.twin.id } };
      }
      if (r.error) { LoreShell.toast(r.error, { err: true, ms: 8000 }); return; }
      if (!r.open?.id) return;
      if (r.open.kind === "docx") await PCDocxView.open(r.open.id);
      else { await PCDocxView.close(); await openPaper(r.open.id); }
      if (r.made) LoreShell.toast(to === "docx" ? "已在論文旁邊建立 Word 版本" : `已在旁邊建立 LaTeX 版本${r.notation?.length ? `，${r.notation.length} 處編號沒對上` : ""}`, { ms: 6000 });
      if (typeof PCHome !== "undefined") PCHome.refresh();
    } finally { busy = false; render(); }
  }

  return { render, go };
})();
window.PCDocxSwitch = PCDocxSwitch;
