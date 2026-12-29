// The frame: L-Paper in the shared Lore shell (commons/ui/shell.js, docs/shell.md).
// Top bar: [導覽] brand · 文件 ▾ (最近 · 開啟 LaTeX… · 開啟 Word… · 新論文 · 另存新檔… · 首頁)
// · one status chip (存檔 and git sync) · 寫作｜審閱 · 本篇文獻 資料庫 模板 · 討論草稿 (AI, last)
// … 對照表 · 匯出 ▾ (PDF Word LaTeX 列印) · 齒輪. ⌘S saves (the paragraph being edited,
// the database) and syncs in the background; ⌘F searches; ⌘, opens the gear.
// ≤1100px the navigator and the right panel are the shell's drawers.

const PCFrame = (() => {
  let shell = null;
  const picker = () => shell?.el.querySelector(".picker");
  const word = () => !!window.PCDocxView?.isOpen();
  const txt = () => !!window.PCTxtView?.isOpen();

  /** The workspace's papers and the folders opened where they are, newest first. */
  async function recent() {
    let papers = [];
    try { papers = await api("/api/home/papers"); } catch {}
    if (!papers.length) return [];
    return [{ head: "最近" }, ...papers.slice(0, 6).map((p) => (p.kind === "docx" ? {
      icon: "openWord", label: p.path?.split(/[\\/]/).pop() ?? p.name, title: p.path ?? p.name,
      current: p.name === window.PCDocxView?.current()?.id, run: () => PCDocxView.open(p.name),
    } : p.kind === "txt" ? {
      icon: "openTxt", label: p.title || p.path?.split(/[\\/]/).pop() || p.name, title: p.path ?? p.name,
      current: p.name === window.PCTxtView?.current()?.id, run: () => PCTxtView.open(p.name),
    } : {
      icon: p.kind === "book" ? "modeBook" : p.path ? "openLatex" : "modePaper", label: p.name, title: p.path ?? p.name,
      current: p.name === state.paper?.name && !word() && !txt(), run: () => openPaper(p.name),
    }))];
  }

  /** 從資料夾開啟／建立…: open a LaTeX paper folder in-place or ingest records from a local folder (POST /api/papers/from-folder). */
  function openFromFolder() {
    LoreShell.form({
      title: "從資料夾開啟／建立",
      build(body) {
        const pathIn = el("input", "set-input");
        pathIn.id = "pcFolderPath";
        pathIn.placeholder = "~/Papers/my-paper 或實驗資料夾路徑";
        pathIn.spellcheck = false;
        pathIn.autocomplete = "off";

        const nameIn = el("input", "set-input");
        nameIn.id = "pcFolderPaperName";
        nameIn.placeholder = "留空自動依資料夾判斷或命名";
        nameIn.autocomplete = "off";

        const f1 = el("label", "field");
        f1.append(el("span", "", "資料夾路徑"), pathIn);
        const f2 = el("label", "field");
        f2.append(el("span", "", "論文名稱（選填）"), nameIn);

        const err = el("p", "set-err");
        err.id = "pcFolderErr";
        err.setAttribute("role", "alert");

        body.append(f1, f2, err);
      },
      actions: [
        { label: "取消" },
        {
          label: "開啟／建立",
          primary: true,
          run: async (_dlg, body) => {
            const folderPath = body.querySelector("#pcFolderPath").value.trim();
            const paperName = body.querySelector("#pcFolderPaperName").value.trim();
            const err = body.querySelector("#pcFolderErr");
            err.textContent = "";
            if (!folderPath) {
              err.textContent = "請輸入資料夾路徑";
              body.querySelector("#pcFolderPath").focus();
              return false;
            }
            try {
              const payload = { folder_path: folderPath };
              if (paperName) payload.paper_name = paperName;
              const r = await api("/api/papers/from-folder", payload);
              state.workspace = await api("/api/workspace").catch(() => state.workspace);
              if (r?.paper) await openPaper(r.paper);
              if (window.PCHome?.refresh) PCHome.refresh();
              const added = Array.isArray(r?.records_added) ? r.records_added.length : 0;
              if (r?.action === "opened_latex") {
                LoreShell.toast(`已開啟論文「${r.paper}」`);
              } else {
                LoreShell.toast(added ? `已匯入 ${added} 份紀錄至「${r.paper}」` : `已建立論文「${r.paper}」`);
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

  /** 另存新檔…: a copy beside the original (shell.rs), then the copy is open. */
  function saveAs() {
    if (!state.paper) return;
    const m = menuForm("另存新檔", null, picker());
    const name = el("input", "field");
    name.value = `${state.paper.name} copy`;
    const go = el("button", "primary small", "儲存");
    const run = async () => {
      const n = name.value.trim();
      if (!n) return name.focus();
      go.disabled = true;
      await settle();
      try {
        const r = await api(`/api/papers/${encodeURIComponent(state.paper.name)}/save-as`, { name: n });
        m.hidden = true;
        state.workspace = await api("/api/workspace").catch(() => state.workspace);
        await openPaper(r.id);
        refreshGit();
        LoreShell.toast(`已另存為 ${r.id}`);
      } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); go.disabled = false; }
    };
    go.onclick = run;
    name.onkeydown = (e) => { if (e.key === "Enter" && !e.isComposing) run(); };
    m.append(name, go);
    keepOnScreen(m);
    name.select();
  }

  /** A paragraph being edited saves on blur: let it land. */
  async function settle() {
    const ta = document.querySelector("#paper .para > textarea, #paper .field-edit");
    if (!ta) return;
    // its onblur saves; a window without focus fires no blur, so run it directly
    if (document.activeElement === ta && document.hasFocus()) ta.blur(); else ta.onblur?.();
    for (let t = 0; t < 80 && document.querySelector("#paper .para > textarea, #paper .field-edit"); t++) await new Promise((ok) => setTimeout(ok, 50));
    while (state.saving) await new Promise((ok) => setTimeout(ok, 50));
  }

  /** ⌘S: the paragraph being edited and the database are saved; draft papers auto-organize in Lore vault; git syncs in background. */
  async function save() {
    if (word()) { await PCDocxView.save(); return status(); }
    if (txt()) { await PCTxtView.save({ organize: true }); return status(); }
    await settle();
    if (state.db.dirty.size) await saveDb();
    if (state.paper && window.PCVault?.onAfterSave) {
      const text = [state.paper.meta?.key_value ?? "", ...sections().flatMap((s) => s.paragraphs)].join(" ").replace(/\s+/g, "");
      const inVault = Boolean(state.paper.vault || state.paper.inDrafts);
      await PCVault.onAfterSave({
        format: "latex",
        id: state.paper.name,
        path: state.paper.path,
        inDrafts: !!state.paper.inDrafts,
        inVault,
        contentChars: text.length,
        onRelocated: (res) => {
          if (!state.paper || !res) return;
          if (res.id) {
            state.paper.name = res.id;
            store.set("pc.paper", res.id);
            PCTex.setFigureBase(`/api/papers/${encodeURIComponent(res.id)}/figure`);
          }
          if (res.path) state.paper.path = res.path;
          if ("entry" in res) state.paper.vault = res.entry ?? null;
          if (res.moved) state.paper.inDrafts = false;
          else if (res.ok && res.path && /[\\/]_drafts[\\/]/.test(String(res.path))) state.paper.inDrafts = true;
          setName(state.paper.name, state.paper.path ?? state.paper.name);
          window.refreshPaperVaultChip?.();
          PCHome.refresh();
        },
      }).catch(() => {});
    }
    if (state.git?.repo) syncNow();
    else status();
  }

  /** The one chip: 儲存中 / 未儲存 / 未能儲存 / 同步中 / 未同步 / 已儲存. */
  function status() {
    if (!shell) return;
    if (word()) return PCDocxView.status(shell);
    if (txt()) return PCTxtView.status(shell);
    const g = state.git;
    const ta = document.querySelector("#paper .para > textarea");
    const editing = ta && ta.value.trim() !== (ta._was ?? "").trim();
    if (state.saveError) return shell.setStatus("error", { title: state.saveError, action: save });
    if (state.saving) return shell.setStatus("saving");
    if (editing || state.db.dirty.size) return shell.setStatus("dirty", { title: "⌘S", action: save });
    if (state.syncing) return shell.setStatus("syncing");
    if (g?.repo && (g.changed.length || g.ahead)) {
      const n = g.changed.length ? `${g.changed.length} 項` : `${g.ahead} 個 commit`;
      return shell.setStatus("unsynced", { title: `${n}未同步 ⌘S`, action: syncNow });
    }
    const title = !g?.repo ? "只存在這台電腦" : !g.remote ? "沒有遠端" : state.lastSync ? `已同步 ${state.lastSync}` : "已同步";
    shell.setStatus("saved", { title });
  }

  /** 列印: the compiled PDF in the system's print dialog (compiled first when needed). */
  async function print() {
    if (!state.paper) return;
    const url = () => `/api/papers/${encodeURIComponent(state.paper.name)}/export/file?kind=pdf&t=${Date.now()}`;
    let r = await fetch(url(), { method: "HEAD" }).catch(() => null);
    if (!r?.ok) {
      const ok = await PCExport.run("pdf");
      if (!ok) return;
    }
    PCExport.close();
    document.querySelector("#printFrame")?.remove();
    const f = el("iframe");
    f.id = "printFrame";
    f.title = "列印";
    f.style.cssText = "position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden";
    f.src = url();
    f.onload = () => {
      try { f.contentWindow.focus(); f.contentWindow.print(); }
      catch { window.open(f.src, "_blank", "noopener"); }
    };
    document.body.append(f);
  }

  const DB_TABLES = () => [
    ...TABLES.map(([name, label]) => ({ label, current: dbOpen() && state.db.name === name, run: () => openDbTab(name) })),
    { label: "文獻庫", current: dbOpen() && state.db.name === "@refs", run: () => openDbTab("@refs") },
    "-",
    { label: "拆解好句子…", run: () => { openDbTab(state.db.name === "@refs" ? TABLES[0][0] : state.db.name); setTimeout(() => $("#dcText").focus(), 50); } },
  ];

  function mount() {
    shell = LoreShell.mount({
      app: "pc",
      resize: { left: "aside.left", right: "aside.right", defaults: { left: 248, right: 300 } },
      brand: "L/PAPER",
      host: "header.top",
      home: () => PCHome.show(1),
      picker: {
        icon: "file",
        name: "",
        recent,
        actions: [
          { icon: "openLatex", label: "開啟 LaTeX…", run: () => PCOpen.latex(picker()) },
          { icon: "openWord", label: "開啟 Word…", run: () => PCOpen.word(picker()) },
          { icon: "openTxt", label: "開啟 TXT…", run: () => PCOpen.txt(picker()) },
          { icon: "folder", label: "從資料夾開啟／建立…", run: () => openFromFolder() },
          { icon: "plus", label: "新論文", run: () => PCNew.open() },
          { icon: "link", label: "連結 L-Chron 專案…", run: () => window.PCResearch?.openBindings?.(), get disabled() { return !state.paper || word() || txt(); } },
          { icon: "save", label: "另存新檔…", run: saveAs, get disabled() { return !state.paper || word() || txt(); } },
          { icon: "trash", get label() { return state.paper?.path ? "從清單移除" : "刪除論文…"; }, run: () => PCHome.removePaper(state.paper.name, picker()), get disabled() { return !state.paper || word() || txt(); } },
        ],
      },
      primary: [
        { id: "actRefs", icon: "quote", label: "本篇文獻", run: () => openWindow("dlgPaperRefs") },
        { id: "actDb", icon: "database", label: "資料庫", menu: DB_TABLES },
        { id: "actTpl", icon: "layout", label: "模板", run: () => openWindow("dlgTpl") },
        { id: "actNotes", icon: "notebook", label: "筆記", run: () => PCNotes.open() },
      ],
      ai: {
        id: "actDraft",
        icon: "spark",
        label: "AI",
        menu: [
          { icon: "pen", label: "討論草稿", run: () => PCDraft.open() },
          "-",
          { icon: "spark", label: "喚起 L-Echo", run: () => invokeEcho() },
        ],
      },
      notation: () => PCNotation.open(),
      // Word mode (docx/view.js): PDF beside the file, the LaTeX version, the file in Finder
      export: [
        { icon: "pdf", label: "PDF", kbd: "⌘P", run: () => (word() ? PCDocxView.exportPdf() : PCExport.run("pdf")), get disabled() { return txt(); } },
        { icon: "pdf", label: "PDF（含行號）", run: () => PCExport.run("pdf", false, true), get disabled() { return word() || txt(); } },
        { icon: "pdf", label: "PDF（投稿版）", run: () => PCExport.run("pdf", true), get disabled() { return word() || txt(); } },
        { icon: "file", get label() { return word() ? "LaTeX 版本" : "Word"; }, run: () => (word() ? PCDocxSwitch.go("paper") : PCExport.run("docx")), get disabled() { return txt(); } },
        { icon: "code", label: "LaTeX（zip）", run: () => PCExport.run("latex"), get disabled() { return word() || txt(); } },
        "-",
        { icon: "printer", label: "列印", run: print, get disabled() { return word() || txt(); } },
        { icon: "folder", label: "在資料夾中顯示", run: () => (txt() ? PCTxtView.reveal() : word() ? PCDocxView.reveal() : PCExport.reveal()) },
      ],
      drawers: { left: "aside.left", leftLabel: "導覽", leftIcon: "panelLeft", right: "aside.right", rightLabel: "面板" },
      search: () => { if (!document.querySelector("dialog[open]")) { if (txt()) PCTxtView.openFind(false); else if (word()) PCDocxView.toggleFind(true); else PCFind.open(false); } },
      save,
      keys: [
        { label: "取代", keys: navigator.platform.startsWith("Mac") ? "⌘⌥F" : "Ctrl+H" },
        { label: "匯出 PDF", keys: "⌘P" },
        { label: "生成", keys: "⌘↵" },
      ],
      ...Setup.shellParts(),
    });
    shell.slots.lead.append($("#modeSwitch"));
    // the paper menu's forms (開啟 LaTeX…, 另存新檔…) hang under the picker
    picker().id = "actFile";
    (window.LoreShell?.focus ?? window.LoreFocus?.set)?.({
      doc: () => {
        if (window.PCNotes?.isOpen?.()) {
          const n = window.PCNotes.current?.();
          return { doc: "note:" + (n?.id ?? ""), title: n?.title ? "筆記：" + n.title : "筆記" };
        }
        if (txt()) {
          const t = window.PCTxtView?.current?.();
          return { doc: "txt:" + (t?.id ?? ""), title: t?.name || "純文字" };
        }
        if (word()) {
          const w = window.PCDocxView?.current?.();
          return { doc: "docx:" + (w?.id ?? ""), title: w?.name || "Word 文件" };
        }
        if (typeof state !== "undefined" && state?.paper) {
          const secs = typeof sections === "function" ? sections() : (state.paper.sections ?? []);
          const si = Number.isInteger(state.cur?.s) ? state.cur.s : null;
          const pi = Number.isInteger(state.cur?.p) ? state.cur.p : null;
          const sec = si != null ? secs[si] : null;
          const rawPara = sec && pi != null ? (sec.paragraphs?.[pi] ?? "") : "";
          const activeTa = document.querySelector("#paper .para textarea");
          const paraText = (activeTa ? activeTa.value : rawPara).trim().slice(0, 2400);
          return {
            doc: "paper:" + state.paper.name,
            title: state.paper.title || state.paper.name,
            state: {
              title: state.paper.title || state.paper.name,
              section: sec?.title || "",
              si,
              pi,
              paragraph: paraText,
            },
          };
        }
        return { doc: "", title: "" };
      },
      area: () => ({ clear: document.querySelector("#pageArea"), room: document.querySelector("aside.right") }),
      acts: {
        polish: () => PCWrite.sendSelection(),
        todeck: () => {
          if (window.LoreMakeDeck?.open) LoreMakeDeck.open();
          else LoreShell.toast("先開啟一篇論文");
        },
      },
      onTurn: () => {
        if (window.PCNotes?.isOpen?.()) return;
        if (word() || txt() || document.querySelector("dialog[open]")) return;
        if (document.querySelector("#paper .para textarea")) return;
        if (typeof state !== "undefined" && state?.paper?.name && typeof openPaper === "function") {
          const prevCur = state.cur ? { ...state.cur } : null;
          openPaper(state.paper.name, { keepHome: false }).then(() => {
            if (prevCur && state.paper?.sections?.[prevCur.s]?.paragraphs?.[prevCur.p] != null) {
              state.cur = prevCur;
            }
          }).catch(() => {});
        }
      },
    });
    // 做成簡報 (commons/ui/makedeck.js): L-Slide reads the paper's folder
    LoreMakeDeck.mount({
      before: "header.top .slot-primary #actDraft",
      key: "pc.todeck",
      documentId: () => typeof state === "undefined" ? null : (state.paper?.path ?? state.paper?.name),
      source: async ({ check }) => {
        if (typeof state === "undefined" || !state.paper) return null;
        if (check) return true;
        const src = await (await fetch(`/api/papers/${encodeURIComponent(state.paper.name)}/todeck`)).json();
        if (!src.path) throw new Error(src.error ?? "找不到論文資料夾");
        return { kind: "pc", path: src.path };
      },
    });
    // 潤飾 (commons/ui/polish.js): the paper by name; 👍 opens 收藏句型 on the rewrite
    LorePolish.mount({
      doc: () => (typeof state === "undefined" ? null : state.paper?.name),
      engine: () => (typeof polishEngineArg === "function" ? polishEngineArg() : chosenEngine()) ?? undefined,
      engineLabel: () => {
        if (typeof state === "undefined") return "";
        if (typeof activeWriteInfo === "function") {
          const info = activeWriteInfo();
          if (info?.activeRef && info.label) return info.label;
        }
        const ref = typeof composeModelArg === "function" ? composeModelArg() : "";
        if (ref && window.LoreShell?.refShort) {
          const lbl = LoreShell.refShort(ref, LoreShell.engines?.data);
          if (lbl) return lbl;
        }
        if (typeof chosenEngine !== "function") return "";
        const e = state.engines, pick = chosenEngine();
        if (!e || !pick) return "";
        if (pick === "local") {
          const run = e.local?.models?.find((x) => x.id === e.local?.running);
          return e.local?.status?.name || run?.name || "本機";
        }
        return typeof modelName === "function" ? `Claude ${VIA[pick]} · ${modelName(e.model)}` : (e.model || "Claude");
      },
      bounds: () => document.querySelector("#pageArea")?.getBoundingClientRect(),
      onEcho: () => PCWrite.sendSelection(),
      onLike: (after, anchor) => PCWrite.collect(anchor, after),
    });
    decorateTopBar(shell.el);
    wireDrawers();
    return shell;
  }

  /** P0-2: AI menu trigger as compact icon + label, clear tooltips on icon-only buttons, and visual group separators. */
  function decorateTopBar(top) {
    if (!top) return;
    const draftBtn = top.querySelector("#actDraft");
    if (draftBtn && !draftBtn.querySelector(".lbl")) {
      draftBtn.classList.remove("ico");
      draftBtn.classList.add("btn", "pc-draft-btn");
      draftBtn.title = "AI";
      const caret = icon("chevron");
      caret.classList.add("caret");
      draftBtn.append(el("span", "lbl", "AI"), caret);
    }
    const primary = top.querySelector(".slot-primary");
    const aiAnchor = primary?.querySelector("#actDeck") ?? draftBtn;
    if (primary && aiAnchor && !primary.querySelector(".pc-top-sep")) {
      const sep = el("span", "vsep pc-top-sep");
      sep.setAttribute("aria-hidden", "true");
      aiAnchor.before(sep);
    }
    const right = top.querySelector(".slot-right");
    const settingsBtn = right?.querySelector("#actSettings");
    if (right && settingsBtn && !right.querySelector(".pc-right-sep")) {
      const sep = el("span", "vsep pc-right-sep");
      sep.setAttribute("aria-hidden", "true");
      settingsBtn.before(sep);
    }
    const tips = {
      actRefs: "本篇文獻",
      actDb: "資料庫",
      actTpl: "模板",
      actNotes: "筆記",
      actDeck: "做成簡報",
      actNotation: "符號對照表",
      actExport: "匯出",
      actSettings: "設定 ⌘,",
    };
    const applyTips = () => {
      top.querySelectorAll("button.ico").forEach((b) => {
        const tip = tips[b.id] || b.getAttribute("aria-label");
        if (tip && !b.title) b.title = tip;
      });
    };
    applyTips();
    // LoreMakeDeck mounts asynchronously when checking availability: keep tooltips synced
    new MutationObserver(applyTips).observe(top, { childList: true, subtree: true });
  }

  // drawers: Esc or a click on the page closes them, picking a heading closes the navigator
  function wireDrawers() {
    const narrow = matchMedia("(max-width: 1100px)");
    const open = (w) => document.querySelector(`.drawer-${w}`)?.classList.contains("open");
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || !narrow.matches || document.querySelector("dialog[open]")) return;
      if (open("left") || open("right")) { shell.drawer("left", false); shell.drawer("right", false); }
    });
    $("#pageArea").addEventListener("pointerdown", () => { if (narrow.matches) { shell.drawer("left", false); shell.drawer("right", false); } });
    document.querySelector("aside.left").addEventListener("click", (e) => {
      if (narrow.matches && e.target.closest(".outline button[data-s][data-p]")) shell.drawer("left", false);
    });
    // a folded block: a click anywhere on its head (not its ? help) opens it;
    // expanding one right-panel .block collapses any other open .block (excluding .rv-panel)
    const right = document.querySelector("aside.right");
    if (right) right.addEventListener("click", (e) => {
      const head = e.target.closest(".block[data-open='false'] > .block-head");
      if (head && !e.target.closest(".help, .toggle")) {
        head.querySelector(".toggle")?.click();
        return;
      }
      const opened = e.target.closest("aside.right > .block:not(.rv-panel)");
      if (!opened || opened.dataset.open !== "true") return;
      if (!e.target.closest(".block-head") || e.target.closest(".help")) return;
      for (const other of right.querySelectorAll(":scope > .block:not(.rv-panel)")) {
        if (other === opened || other.dataset.open !== "true") continue;
        if (typeof other.setOpen === "function") other.setOpen(false);
        else {
          other.dataset.open = "false";
          const tog = other.querySelector(":scope > .block-head > .toggle");
          if (tog) tog.textContent = "+";
        }
      }
    });
  }

  /** Reverse-invoke independent L-Echo with current paper/section/paragraph context. */
  async function invokeEcho(fn, prompt) {
    const invoke = window.LoreShell?.focus?.invoke ?? window.LoreFocus?.invoke;
    if (typeof invoke !== "function") {
      LoreShell.toast("L-Echo 介面尚未就緒", { err: true });
      return null;
    }
    const r = await invoke({
      ...(fn ? { function: fn } : {}),
      ...(prompt ? { prompt } : {}),
      launch: true,
    });
    if (r?.ok) LoreShell.toast("已交給 L-Echo");
    return r;
  }

  /** The start screen: brand and gear only. */
  function home(on) {
    if (!shell) return;
    shell.home(on);
    if (on) { shell.drawer("left", false); shell.drawer("right", false); }
  }

  return {
    mount, status, home, save, print, settle, invokeEcho,
    setName: (n, title) => { shell?.setName(n); if (title != null && picker()) picker().title = title; window.LoreFocus?.now?.(); },
    get shell() { return shell; },
  };
})();
window.PCFrame = PCFrame;
