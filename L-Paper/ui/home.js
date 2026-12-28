// Start screen (封面).
// Level 1: choose document format first — LaTeX, Word, TXT — plus 最近 (recent files across all formats
// with their 3-layer Lore vault path & auto-tags).
// Level 2: format-specific feature hub and documents:
//   - LaTeX: 寫論文, 寫書, 空白 LaTeX, 開啟 LaTeX… (+ arXiv), and LaTeX papers/books
//   - Word:  新增空白 Word (zero-friction draft in Lore vault), 從範本新增…, 開啟 Word…, and .docx list
//   - TXT:   新增純文字 (zero-friction draft), 新增 Markdown, 開啟 TXT…, 筆記 (L-Echo), and .txt/.md list
// The brand and 首頁 in the document menu come back here.

const PCHome = (() => {
  const PHASES = { topic: "主題", record: "實驗記錄", plan: "題組", interview: "對話", claims: "主張", review: "校正", outline: "大綱", draft: "草稿", audit: "審稿", revise: "修訂" };

  const MODES = [
    { id: "latex", icon: "openLatex", label: "LaTeX", desc: "寫論文 · 寫書 · 專案", enabled: true, onOpen: () => show(2, "latex") },
    { id: "word", icon: "openWord", label: "Word", desc: "空白文件 · 範本 · 審閱", enabled: true, onOpen: () => show(2, "word") },
    { id: "txt", icon: "openTxt", label: "TXT", desc: "純文字 · Markdown · 筆記", enabled: true, onOpen: () => show(2, "txt") },
  ];

  let level = 1;
  let mode = "latex"; // "latex" | "word" | "txt"
  let latexFilter = "all"; // "all" | "paper" | "book"
  let papers = null; // last /api/home/papers (contains papers, books, docx, txt)
  let books = null; // last /api/books
  const root = () => $("#home");
  const isOpen = () => !root().hidden;

  function show(n = level, m = n === 2 ? mode : "latex") {
    window.PCVault?.closePopover?.();
    level = n;
    // Keep compatibility with legacy callers passing "paper" or "book"
    if (m === "paper") {
      mode = "latex";
      latexFilter = "paper";
    } else if (m === "book") {
      mode = "latex";
      latexFilter = "book";
    } else {
      mode = m || "latex";
      if (mode === "latex" && n === 2 && m === "latex") latexFilter = "all";
    }
    root().hidden = false;
    document.querySelector(".app").classList.add("at-home");
    PCFrame.home(true);
    $("#fileMenu").hidden = true;
    draw(true);
  }

  function close() {
    if (!isOpen()) return;
    root().hidden = true;
    document.querySelector(".app").classList.remove("at-home");
    PCFrame.home(false);
    $("#fileMenu").hidden = true;
  }

  function card(art, label, onClick, enabled = true, desc = null) {
    const b = el("button", "home-card");
    b.type = "button";
    b.disabled = !enabled;
    b.append(art, el("span", "home-label", label));
    if (desc) b.append(el("span", "home-desc", desc));
    if (enabled && onClick) b.onclick = () => onClick(b);
    return b;
  }

  /** Format-level feature action tile in Level 2. */
  function actionCard(ic, label, sub, onClick, opensMenu = false) {
    const b = el("button", "home-action");
    b.type = "button";
    if (opensMenu) b.dataset.opensMenu = "";
    const top = el("span", "ha-top");
    top.append(icon(ic), el("span", "", label));
    b.append(top);
    if (sub) b.append(el("span", "ha-sub", sub));
    b.onclick = () => onClick(b);
    return b;
  }

  /** A numbered section of the start panel (same as L-Slide's 01 開始 / 02 最近). */
  function block(n, title, body, right = null) {
    const b = el("section", "home-block");
    const h = el("div", "home-bh");
    h.append(el("span", "n", n), el("h3", "", title));
    if (right) h.append(el("span", "grow"), right);
    b.append(h, body);
    return b;
  }

  function iconArt(name) {
    const a = el("div", "home-art");
    a.append(icon(name));
    return a;
  }

  const baseName = (p) => String(p ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "";

  function vaultMetaEl(p, maxTags = 2) {
    if (!p?.vault || !window.PCVault?.renderBadges) return null;
    const node = PCVault.renderBadges(p.vault, maxTags);
    if (node && node.nodeType === 1 && node.classList) {
      node.classList.add("home-card-meta");
      return node;
    }
    return null;
  }

  async function draw(focus) {
    let box = root();
    box.innerHTML = "";
    box.dataset.level = level;
    if (level === 1) {
      const inner = el("div", "home-inner");
      const grid = el("div", "home-grid modes");
      MODES.forEach((m) => {
        const c = card(iconArt(m.icon), m.label, m.onOpen, m.enabled, m.desc);
        c.dataset.mode = m.id;
        grid.append(c);
      });
      inner.append(block("01", "選擇格式", grid));
      box.append(inner);
      if (focus) grid.querySelector(".home-card:not(:disabled)")?.focus();
      await loadPapers();
      if (grid.isConnected && level === 1 && papers.length) {
        inner.append(block("02", "最近", recentList(papers.slice(0, 8))));
      }
      return;
    }

    const inner = el("div", "home-inner wide");
    box.append(inner);
    if (mode === "word") return drawWord(inner, focus);
    if (mode === "txt") return drawTxt(inner, focus);
    return drawLatex(inner, focus);
  }

  // ── Level 2: LaTeX ────────────────────────────────────
  async function drawLatex(box, focus) {
    const head = el("div", "home-head");
    const back = iconButton("back", "返回", () => show(1));
    head.append(back, el("h2", "", "LaTeX"), el("span", "grow"));

    const actions = el("div", "home-actions");
    const paperAct = actionCard("modePaper", "寫論文", "新論文、期刊範本與討論草稿", () => PCNew.open());
    const bookAct = actionCard("modeBook", "寫書", "從多篇文獻或既有論文整合成書", () => PCBookSetup.open());
    const quickAct = actionCard("file", "空白 LaTeX", "免先命名，直接開寫並於存檔自動歸類", () => quickNewLatex());
    const openAct = actionCard("openLatex", "開啟 LaTeX…", "開啟資料夾、.tex 或壓縮檔", (b) => PCOpen.latex(b), true);
    actions.append(paperAct, bookAct, quickAct, openAct);
    if (PCOpen.desktop()) {
      actions.append(actionCard("upload", "從 arXiv 匯入", "輸入編號直接下載原始碼", (b) => importForm(b), true));
    }

    const filterSeg = el("div", "seg");
    [["all", "全部"], ["paper", "論文"], ["book", "寫書"]].forEach(([v, lbl]) => {
      const b = el("button", "", lbl);
      b.type = "button";
      b.dataset.v = v;
      b.setAttribute("aria-pressed", String(latexFilter === v));
      b.onclick = () => {
        latexFilter = v;
        filterSeg.querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x.dataset.v === v)));
        fill();
      };
      filterSeg.append(b);
    });
    const filterWrap = el("div", "home-filter");
    filterWrap.append(filterSeg);

    const jobsBox = el("div", "home-jobs");
    const grid = el("div", "home-grid papers");
    const filesBody = el("div", "");
    filesBody.append(jobsBox, grid);

    box.append(head, block("01", "功能", actions), block("02", "文件", filesBody, filterWrap));
    if (focus) paperAct.focus();

    const fill = () => {
      const had = grid.contains(document.activeElement) && document.activeElement.dataset.paper;
      const cards = [];
      if (latexFilter !== "book") {
        const ps = (papers ?? []).filter((p) => p.kind !== "book" && p.kind !== "docx" && p.kind !== "txt");
        cards.push(...ps.map(paperCard));
      }
      if (latexFilter !== "paper") {
        const bs = books?.books ?? [];
        const fromHome = (papers ?? []).filter((p) => p.kind === "book");
        const seen = new Set();
        bs.forEach((b) => { seen.add(b.id); cards.push(bookCard(b)); });
        fromHome.filter((p) => !seen.has(p.name)).forEach((p) => cards.push(paperCard(p)));
      }
      grid.replaceChildren(...cards);
      if (had) grid.querySelector(`[data-paper="${CSS.escape(had)}"]`)?.focus();
    };

    if (papers) fill();
    PCBookJob.list().then((jobs) => {
      jobsBox.replaceChildren(...jobs.map((j) => {
        const b = el("button", "home-job");
        const stateLabel = j.state === "review" ? "等你微調" : j.state === "running" ? "進行中" : j.state === "failed" ? "沒有完成" : `做到第 ${j.step ?? "?"} 步`;
        b.append(icon("bookWrite"), el("span", "open-name", j.title || "寫書"), el("span", "open-where", stateLabel));
        b.onclick = () => PCBookJob.open(j.id);
        return b;
      }));
    }).catch(() => {});

    try {
      const [pRes, bRes] = await Promise.all([
        api("/api/home/papers"),
        api("/api/books").catch(() => ({ books: [] })),
      ]);
      papers = pRes;
      books = bRes;
    } catch (e) {
      papers = papers ?? [];
      LoreShell.toast(e.message, { err: true, ms: 6000 });
    }
    if (grid.isConnected) fill();
  }

  /** Zero-friction blank LaTeX draft inside Lore vault `_drafts/latex/`. */
  async function quickNewLatex() {
    try {
      const r = await api("/api/papers", { name: "", template: null, key_value: "", authors: [], outline: [], vault: true });
      state.workspace = await api("/api/workspace").catch(() => state.workspace);
      await openPaper(r.name);
      LoreShell.toast("已建立空白 LaTeX 草稿，按 ⌘S 自動歸檔");
    } catch (e) {
      LoreShell.toast(e.message, { err: true, ms: 6000 });
    }
  }

  // ── Level 2: Word ─────────────────────────────────────
  async function drawWord(box, focus) {
    const head = el("div", "home-head");
    head.append(iconButton("back", "返回", () => show(1)), el("h2", "", "Word"), el("span", "grow"));

    const actions = el("div", "home-actions");
    const quickAct = actionCard("plus", "新增空白 Word", "立即開寫，存檔自動標籤並歸檔至 3 層資料夾", () => quickNewWord());
    const tplAct = actionCard("layout", "從範本新增…", "選擇範本、自訂名稱或指定位置", (b) => newDocForm(b), true);
    const openAct = actionCard("openWord", "開啟 Word…", "直接編輯現有 .docx 或轉換 .doc", (b) => PCOpen.word(b), true);
    actions.append(quickAct, tplAct, openAct);

    const grid = el("div", "home-grid papers");
    box.append(head, block("01", "功能", actions), block("02", "文件", grid));
    if (focus) quickAct.focus();

    const fill = () => {
      const docs = (papers ?? []).filter((p) => p.kind === "docx");
      grid.replaceChildren(...docs.map(docCard));
    };
    if (papers) fill();
    await loadPapers();
    if (grid.isConnected) fill();
  }

  /** Zero-friction blank Word doc in Lore vault `_drafts/word/`. */
  async function quickNewWord() {
    try {
      const r = await api("/api/docs/new", { template: "blank-a4" });
      await PCDocxView.open(r.id);
      LoreShell.toast("已建立空白 Word 草稿，按 ⌘S 自動歸檔");
    } catch (e) {
      LoreShell.toast(e.message, { err: true, ms: 6000 });
    }
  }

  // ── Level 2: TXT ──────────────────────────────────────
  async function drawTxt(box, focus) {
    const head = el("div", "home-head");
    head.append(iconButton("back", "返回", () => show(1)), el("h2", "", "TXT"), el("span", "grow"));

    const actions = el("div", "home-actions");
    const quickTxt = actionCard("plus", "新增純文字 (.txt)", "立即開寫，存檔自動標籤與 3 層歸檔", () => quickNewTxt("txt"));
    const quickMd = actionCard("pen", "新增 Markdown (.md)", "純文字 Markdown 筆記，同樣自動歸檔", () => quickNewTxt("md"));
    const openAct = actionCard("openTxt", "開啟 TXT…", "開啟既有 .txt 或 .md 純文字檔", (b) => PCOpen.txt(b), true);
    const notesAct = actionCard("notebook", "筆記（L-Echo）", "檢視 L-Echo 整理的 LaTeX 筆記與靈感", () => PCNotes.open());
    actions.append(quickTxt, quickMd, openAct, notesAct);

    const grid = el("div", "home-grid papers");
    box.append(head, block("01", "功能", actions), block("02", "文件", grid));
    if (focus) quickTxt.focus();

    const fill = () => {
      const txts = (papers ?? []).filter((p) => p.kind === "txt");
      grid.replaceChildren(...txts.map(txtCard));
    };
    if (papers) fill();
    await loadPapers();
    if (grid.isConnected) fill();
  }

  /** Zero-friction blank TXT/MD draft in Lore vault `_drafts/txt/`. */
  async function quickNewTxt(ext = "txt") {
    try {
      const r = await api("/api/texts/new", { ext });
      await PCTxtView.open(r.id);
      LoreShell.toast("已建立文字草稿，按 ⌘S 自動歸檔");
    } catch (e) {
      LoreShell.toast(e.message, { err: true, ms: 6000 });
    }
  }

  // ── Cards & Recent List ───────────────────────────────
  function bookCard(b) {
    const art = el("div", "home-art page");
    const faux = () => fauxPage({ title: b.title, name: b.title });
    if (b.thumb) {
      const img = el("img");
      img.alt = "";
      img.loading = "lazy";
      img.src = `/api/home/papers/${encodeURIComponent(b.id)}/thumb?t=${b.modified}`;
      img.onerror = () => img.replaceWith(faux());
      art.append(img);
    } else art.append(faux());
    const badge = el("span", "home-badge", "寫書");
    art.append(badge);
    const c = card(art, b.title || b.id, () => openPaper(b.id));
    c.dataset.paper = b.id;
    c.title = b.path;
    c.setAttribute("aria-current", String(b.id === state.paper?.name));
    const item = el("div", "home-item");
    item.append(c);
    return item;
  }

  /** The list stays as it was when it cannot be read, and he is told: an empty list looked like lost papers. */
  async function loadPapers() {
    try { papers = await api("/api/home/papers"); }
    catch { papers = papers ?? []; LoreShell.toast("文件清單讀取失敗", { err: true, action: { label: "重試", run: () => show(level) } }); }
  }

  const PLACEHOLDER_TITLE = /^(article\s+title|paper\s+title|title|untitled(?:\s+document)?|your\s+title(?:\s+here)?|new\s+paper|新論文|論文標題)$/i;
  const isPlaceholderTitle = (t) => {
    const s = String(t ?? "").trim();
    return !s || PLACEHOLDER_TITLE.test(s);
  };
  function recentTitleParts(p) {
    const shortName = baseName(p.path) || p.name;
    const rawTitle = String(p.title ?? "").trim();
    if (p.kind === "docx") return { main: shortName, sub: rawTitle && rawTitle !== shortName ? rawTitle : "" };
    if (isPlaceholderTitle(rawTitle)) return { main: shortName, sub: rawTitle && rawTitle !== shortName ? rawTitle : "" };
    return { main: rawTitle, sub: shortName && shortName !== rawTitle ? shortName : "" };
  }

  function recentList(items) {
    const box = el("div", "open-recent");
    const ul = el("ul");
    for (const p of items) {
      const li = el("li");
      const b = el("button", "open-item");
      b.type = "button";
      b.dataset.paper = p.name;
      b.title = p.path ?? p.name;
      const docx = p.kind === "docx";
      const txt = p.kind === "txt";
      const ic = p.kind === "book" ? "modeBook" : docx ? "openWord" : txt ? "openTxt" : p.path ? "openLatex" : "modePaper";
      const { main, sub } = recentTitleParts(p);
      const whereText = p.vault?.l1
        ? [p.vault.l1, p.vault.l2, p.vault.l3].filter(Boolean).join(" › ")
        : p.vault?.in_drafts
          ? "草稿"
          : (p.path ? baseName(p.path.replace(/[\\/][^\\/]*[\\/]?$/, "")) : "");
      b.append(icon(ic), el("span", "open-name", main));
      if (sub) b.append(el("span", "open-sub", sub));
      const meta = el("span", "open-meta");
      if (whereText) meta.append(el("span", "open-where", whereText));
      if (p.vault?.tags?.length) {
        p.vault.tags.slice(0, 2).forEach((t) => meta.append(el("span", "vault-tag", t)));
      }
      if (meta.childNodes.length) b.append(meta);
      b.onclick = () => (docx ? PCDocxView.open(p.name) : txt ? PCTxtView.open(p.name) : openPaper(p.name));
      if (docx) b.oncontextmenu = (e) => docContext(e, p);
      else if (txt) b.oncontextmenu = (e) => txtContext(e, p);
      else if (p.kind !== "book") b.oncontextmenu = (e) => paperContext(e, p);
      li.append(b);
      ul.append(li);
    }
    box.append(ul);
    return box;
  }

  function paperCard(p) {
    const art = el("div", "home-art page");
    if (p.thumb) {
      const img = el("img");
      img.alt = "";
      img.loading = "lazy";
      img.src = `/api/home/papers/${encodeURIComponent(p.name)}/thumb?t=${p.modified}`;
      img.onerror = () => img.replaceWith(fauxPage(p));
      art.append(img);
    } else art.append(fauxPage(p));
    const c = card(art, recentTitleParts(p).main, () => openPaper(p.name));
    c.dataset.paper = p.name;
    c.oncontextmenu = (e) => paperContext(e, p);
    if (p.path) {
      c.title = p.path;
      const f = el("span", "home-where");
      f.append(icon("folder"));
      art.append(f);
    }
    c.setAttribute("aria-current", String(p.name === state.paper?.name && !window.PCDocxView?.isOpen() && !window.PCTxtView?.isOpen()));
    if (p.phase) {
      art.append(el("span", "home-badge", PHASES[p.phase] ?? p.phase));
    }
    const vm = vaultMetaEl(p);
    if (vm) c.append(vm);
    const item = el("div", "home-item");
    const more = iconButton("library", "整理與文獻", async () => { await openPaper(p.name); importCard(p.name); });
    more.classList.add("home-more");
    more.dataset.opensMenu = "";
    item.append(c, more);
    return item;
  }

  function docCard(p) {
    const art = el("div", "home-art page");
    const img = el("img");
    img.alt = "";
    img.loading = "lazy";
    img.src = `/api/home/docs/${encodeURIComponent(p.name)}/thumb?t=${p.modified}`;
    img.onerror = () => img.replaceWith(fauxPage(p));
    art.append(img);
    const f = el("span", "home-where");
    f.append(icon("openWord"));
    art.append(f);
    const c = card(art, baseName(p.path) || p.name, () => PCDocxView.open(p.name));
    c.dataset.paper = p.name;
    c.title = p.path ?? "";
    c.oncontextmenu = (e) => docContext(e, p);
    c.setAttribute("aria-current", String(p.name === window.PCDocxView?.current()?.id));
    const vm = vaultMetaEl(p);
    if (vm) c.append(vm);
    const item = el("div", "home-item");
    item.append(c);
    return item;
  }

  function txtCard(p) {
    const art = el("div", "home-art page");
    art.append(fauxPage({ title: p.title || baseName(p.path) || p.name, name: p.name }));
    const f = el("span", "home-where");
    f.append(icon("openTxt"));
    art.append(f);
    const c = card(art, p.title || baseName(p.path) || p.name, () => PCTxtView.open(p.name));
    c.dataset.paper = p.name;
    c.title = p.path ?? "";
    c.oncontextmenu = (e) => txtContext(e, p);
    c.setAttribute("aria-current", String(p.name === window.PCTxtView?.current()?.id));
    const vm = vaultMetaEl(p);
    if (vm) c.append(vm);
    const item = el("div", "home-item");
    item.append(c);
    return item;
  }

  // ── Context Menus ─────────────────────────────────────
  function docContext(e, p) {
    e.preventDefault();
    const at = { x: e.clientX, y: e.clientY };
    LoreShell.menu(at, [{ icon: "trash", label: "從清單移除", run: async () => {
      if (!(await LoreShell.ask(at, [`從清單移除「${baseName(p.path) || p.name}」？`, "檔案留在原處。"], [{ label: "取消", value: null }, { label: "移除", value: true, danger: true, primary: true }]))) return;
      if (window.PCDocxView?.current()?.id === p.name) await PCDocxView.close();
      try { await api(`/api/docs/${encodeURIComponent(p.name)}/forget`, {}); } catch (err) { LoreShell.toast(err.message, { err: true }); return; }
      papers = (papers ?? []).filter((x) => x.name !== p.name || x.kind !== "docx");
      refresh();
      LoreShell.toast("已從清單移除");
    } }]);
  }

  function txtContext(e, p) {
    e.preventDefault();
    const at = { x: e.clientX, y: e.clientY };
    LoreShell.menu(at, [{ icon: "trash", label: "從清單移除", run: async () => {
      if (!(await LoreShell.ask(at, [`從清單移除「${p.title || baseName(p.path) || p.name}」？`, "檔案留在原處。"], [{ label: "取消", value: null }, { label: "移除", value: true, danger: true, primary: true }]))) return;
      if (window.PCTxtView?.current()?.id === p.name) await PCTxtView.close();
      try { await api(`/api/texts/${encodeURIComponent(p.name)}/forget`, {}); } catch (err) { LoreShell.toast(err.message, { err: true }); return; }
      papers = (papers ?? []).filter((x) => x.name !== p.name || x.kind !== "txt");
      refresh();
      LoreShell.toast("已從清單移除");
    } }]);
  }

  /** 從範本新增 Word: optional folder (blank = Lore vault drafts with auto-filing). */
  async function newDocForm(anchor) {
    const nd = PCDocxNew.create({});
    const m = menuForm("從範本新增 Word", null, anchor);
    const name = el("input", "field");
    name.placeholder = "留空則存檔時自動命名";
    const tpl = el("select", "field");
    (await nd.templates()).forEach((t) => tpl.append(new Option(t.label, t.id)));
    let dir = "";
    const where = el("span", "nd-where", "Lore 專屬庫（自動歸檔）");
    where.title = "預設放入 Lore 專屬庫草稿區，按 ⌘S 自動歸類";
    const desktop = PCOpen.desktop();
    const dirIn = el("input", "field");
    dirIn.placeholder = "留空＝自動放進 Lore 專屬庫";
    dirIn.value = dir;
    const pick = el("button", "ghost small", "改選資料夾…");
    pick.onclick = async () => {
      try {
        const r = await api("/api/shell/dialog", { kind: "folder", ...(dir ? { start: dir } : {}) });
        if (r?.path) { dir = r.path; where.textContent = baseName(dir); where.title = dir; }
      } catch (e) { LoreShell.toast(e.message, { err: true }); }
    };
    const row = (label, ...c) => { const d = el("div", "nc-row"); d.append(el("span", "nc-label", label), ...c); m.append(d); };
    row("名稱", name);
    row("範本", tpl);
    if (desktop) row("放在", where, pick); else row("放在", dirIn);
    const err = el("div", "nd-err");
    const go = el("button", "primary small", "建立");
    const run = async () => {
      if (!desktop) dir = dirIn.value.trim();
      const rawName = name.value.trim();
      if (dir) {
        const bad = nd.validName(rawName);
        err.textContent = bad ?? "";
        if (bad) return;
      }
      go.disabled = true;
      let r;
      if (dir) {
        r = await nd.create({ dir, name: rawName, template: tpl.value });
      } else {
        try { r = await api("/api/docs/new", { ...(rawName ? { name: rawName } : {}), template: tpl.value }); }
        catch (e) { r = { error: e.message }; }
      }
      go.disabled = false;
      if (r.error) { err.textContent = r.error; return; }
      m.hidden = true;
      await PCDocxView.open(r.id);
    };
    go.onclick = run;
    name.onkeydown = (e) => { if (e.key === "Enter" && !e.isComposing) run(); };
    const foot = el("div", "form-foot");
    foot.append(err, go);
    m.append(foot);
    keepOnScreen(m);
    name.focus();
  }

  // ── 刪除論文 ──────────────────────────────────────────
  function paperContext(e, p) {
    e.preventDefault();
    const at = { x: e.clientX, y: e.clientY };
    LoreShell.menu(at, [{ icon: "trash", label: p.path ? "從清單移除" : "刪除論文…", run: () => removePaper(p.name, at) }]);
  }

  async function removePaper(name, anchor) {
    let p = papers?.find((x) => x.name === name && x.kind !== "docx" && x.kind !== "txt");
    if (!p) {
      try { papers = await api("/api/home/papers"); } catch {}
      p = papers?.find((x) => x.name === name && x.kind !== "docx" && x.kind !== "txt") ?? { name };
    }
    if (p.kind === "book") return;
    const lines = p.path ? [`從清單移除「${name}」？`, "資料夾留在原處。"] : [`刪除「${name}」？`, "移到垃圾桶，可從那裡復原。"];
    const go = p.path ? "移除" : "刪除";
    if (!(await LoreShell.ask(anchor, lines, [{ label: "取消", value: null }, { label: go, value: true, danger: true, primary: true }]))) return;
    const open = state.paper?.name === name;
    if (open) await PCFrame.settle();
    let r;
    try { r = await api(`/api/papers/${encodeURIComponent(name)}/delete`, {}); }
    catch (err) { LoreShell.toast(err.message, { err: true, ms: 6000 }); return; }
    papers = (papers ?? []).filter((x) => x.name !== name || x.kind === "docx" || x.kind === "txt");
    if (store.get("pc.paper", null) === name) store.set("pc.paper", null);
    if (open) {
      state.paper = null;
      PCFrame.setName("—", "");
      render(true);
      show(2, "latex");
    } else refresh();
    state.workspace = await api("/api/workspace").catch(() => state.workspace);
    if (typeof refreshGit === "function") refreshGit();
    LoreShell.toast(r.action === "trashed" ? "已移到垃圾桶" : "已從清單移除");
  }

  function fauxPage(p) {
    const f = el("div", "faux");
    f.append(el("div", "t", p.title || p.name));
    for (let i = 0; i < 9; i++) f.append(el("i"));
    return f;
  }

  function onKey(e) {
    if (!isOpen() || document.querySelector("dialog[open]")) return;
    if (e.key === "Escape") {
      if (!$("#fileMenu").hidden) return;
      if (level === 2) show(1);
      else if (state.paper || window.PCDocxView?.isOpen() || window.PCTxtView?.isOpen()) close();
      return;
    }
    const keys = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    if (!keys[e.key] || e.target.closest?.("input, textarea, select, #fileMenu")) return;
    const cards = [...root().querySelectorAll(".home-card:not(:disabled), .home-action:not(:disabled), .home-head button")];
    const i = cards.indexOf(document.activeElement);
    if (i < 0) { cards[0]?.focus(); e.preventDefault(); return; }
    const [dx, dy] = keys[e.key];
    const r = cards[i].getBoundingClientRect();
    const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    let best = null, bd = Infinity;
    cards.forEach((c, j) => {
      if (j === i) return;
      const q = c.getBoundingClientRect();
      const x = q.left + q.width / 2 - cx, y = q.top + q.height / 2 - cy;
      if ((dx && Math.sign(x) !== dx) || (dy && Math.sign(y) !== dy) || (dx && Math.abs(y) > r.height / 2)) return;
      const d = dx ? Math.abs(x) : Math.abs(y) * 4 + Math.abs(x);
      if (d < bd) { bd = d; best = c; }
    });
    if (best) { best.focus(); e.preventDefault(); }
  }

  function wire() {
    document.addEventListener("keydown", onKey);
  }

  const refresh = () => { if (isOpen()) draw(false); };

  return { show, close, isOpen, refresh, wire, removePaper, MODES };
})();
window.PCHome = PCHome;
