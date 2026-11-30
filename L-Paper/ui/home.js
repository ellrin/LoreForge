// Start screen (封面). Level 1: what to do, one large card per mode (MODES:
// a new mode is one entry), then 最近 (one list, both kinds of papers). At launch the
// paper that was open last opens again. Level 2 (寫論文): new paper, import, and the
// workspace's papers to continue, most recently edited first. Level 2 (寫書): 新書 and
// the books in books.toml, most recently edited first.
// The brand and 首頁 in the paper menu come back here.

const PCHome = (() => {
  // 討論草稿 phases (session.json `phase`) as draft.js names its steps
  const PHASES = { topic: "主題", record: "實驗記錄", plan: "題組", interview: "對話", claims: "主張", review: "校正", outline: "大綱", draft: "草稿", audit: "審稿", revise: "修訂" };

  const MODES = [
    { id: "paper", icon: "modePaper", label: "寫論文", enabled: true, onOpen: () => show(2) },
    { id: "book", icon: "modeBook", label: "寫書", enabled: true, onOpen: () => show(2, "book") },
    { id: "latex", icon: "openLatex", label: "開啟 LaTeX", enabled: true, onOpen: (card) => PCOpen.latex(card) },
    { id: "word", icon: "openWord", label: "Word 文件", enabled: true, onOpen: () => show(2, "word") },
    { id: "notes", icon: "notebook", label: "筆記", enabled: true, onOpen: () => PCNotes.open() },
  ];

  let level = 1;
  let mode = "paper"; // which level 2: "paper" (寫論文) or "book" (寫書)
  let papers = null; // last /api/home/papers
  let books = null; // last /api/books
  const root = () => $("#home");
  const isOpen = () => !root().hidden;

  function show(n = level, m = n === 2 ? mode : "paper") {
    level = n;
    mode = m;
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


  function card(art, label, onClick, enabled = true) {
    const b = el("button", "home-card");
    b.type = "button";
    b.disabled = !enabled;
    b.append(art, el("span", "home-label", label));
    if (enabled && onClick) b.onclick = () => onClick(b);
    return b;
  }

  /** A numbered section of the start panel (same as L-Slide's 01 開始 / 02 最近). */
  function block(n, title, body) {
    const b = el("section", "home-block");
    const h = el("div", "home-bh");
    h.append(el("span", "n", n), el("h3", "", title));
    b.append(h, body);
    return b;
  }

  function iconArt(name) {
    const a = el("div", "home-art");
    a.append(icon(name));
    return a;
  }

  async function draw(focus) {
    let box = root();
    box.innerHTML = "";
    box.dataset.level = level;
    if (level === 1) {
      const inner = el("div", "home-inner");
      const grid = el("div", "home-grid modes");
      MODES.forEach((m) => {
        const c = card(iconArt(m.icon), m.label, m.onOpen, m.enabled);
        c.dataset.mode = m.id;
        c.dataset.opensMenu = ""; // a mode may open a form in the paper menu
        grid.append(c);
      });
      inner.append(block("01", "開始", grid));
      box.append(inner);
      if (focus) grid.querySelector(".home-card:not(:disabled)")?.focus();
      // 最近: one list, the workspace's papers and the folders opened where they are
      try { papers = await api("/api/home/papers"); } catch { papers = papers ?? []; }
      if (grid.isConnected && level === 1 && papers.length) inner.append(block("02", "最近", recentList(papers.slice(0, 6))));
      return;
    }

    const inner = el("div", "home-inner wide");
    box.append(inner);
    box = inner;
    if (mode === "book") return drawBooks(box, focus);
    if (mode === "word") return drawWord(box, focus);
    const head = el("div", "home-head");
    const back = iconButton("back", "返回", () => show(1));
    const add = el("button", "primary small", "＋ 新論文");
    add.onclick = () => PCNew.open();
    const opener = (label, ic, fn) => {
      const b = el("button", "ghost", label);
      b.prepend(icon(ic));
      b.dataset.opensMenu = "";
      b.onclick = () => fn(b);
      return b;
    };
    head.append(back, el("h2", "", "寫論文"), el("span", "grow"), add, opener("LaTeX…", "openLatex", PCOpen.latex), opener("Word…", "openWord", PCOpen.word));
    // the desktop app opens files where they are; arXiv still downloads into the workspace
    if (PCOpen.desktop()) head.append(opener("arXiv", "upload", importForm));
    const sub = el("div", "home-sub", "繼續");
    const grid = el("div", "home-grid papers");
    box.append(head, sub, grid);
    if (focus) add.focus();
    // the last list at once, then the fresh one
    const fill = () => {
      const had = grid.contains(document.activeElement) && document.activeElement.dataset.paper;
      sub.hidden = !papers?.some((p) => p.kind !== "book" && p.kind !== "docx");
      grid.replaceChildren(...(papers ?? []).filter((p) => p.kind !== "book" && p.kind !== "docx").map(paperCard));
      if (had) grid.querySelector(`[data-paper="${CSS.escape(had)}"]`)?.focus();
    };
    if (papers) fill();
    try { papers = await api("/api/home/papers"); }
    catch (e) { papers = papers ?? []; LoreShell.toast(e.message, { err: true, ms: 6000 }); }
    if (grid.isConnected) fill(); // unless the screen was redrawn or left meanwhile
  }

  // ── 寫書 ──────────────────────────────────────────────
  async function drawBooks(box, focus) {
    const head = el("div", "home-head");
    // one door: the start panel (what the book starts from, which book, how it looks)
    const add = el("button", "primary small", "＋ 新書");
    add.onclick = () => PCBookSetup.open();
    head.append(iconButton("back", "返回", () => show(1)), el("h2", "", "寫書"), el("span", "grow"), add);
    const jobsBox = el("div", "home-jobs");
    const sub = el("div", "home-sub", "繼續");
    const grid = el("div", "home-grid papers");
    box.append(head, jobsBox, sub, grid);
    if (focus) add.focus();
    const fill = () => {
      sub.hidden = !books?.books?.length;
      grid.replaceChildren(...(books?.books ?? []).map(bookCard));
    };
    if (books) fill();
    PCBookJob.list().then((jobs) => {
      // unfinished 寫書 jobs: waiting for the review, stopped, failed, interrupted
      jobsBox.replaceChildren(...jobs.map((j) => {
        const b = el("button", "home-job");
        const state = j.state === "review" ? "等你微調" : j.state === "running" ? "進行中" : j.state === "failed" ? "沒有完成" : `做到第 ${j.step ?? "?"} 步`;
        b.append(icon("bookWrite"), el("span", "open-name", j.title || "寫書"), el("span", "open-where", state));
        b.onclick = () => PCBookJob.open(j.id);
        return b;
      }));
    }).catch(() => {});
    try { books = await api("/api/books"); }
    catch (e) { books = books ?? { books: [] }; LoreShell.toast(e.message, { err: true, ms: 6000 }); }
    if (grid.isConnected) fill();
  }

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
    const c = card(art, b.title || b.id, () => openPaper(b.id));
    c.dataset.paper = b.id;
    c.title = b.path;
    c.setAttribute("aria-current", String(b.id === state.paper?.name));
    const item = el("div", "home-item");
    item.append(c);
    return item;
  }

  const baseName = (p) => String(p ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "";

  /** Name, and the folder it sits in (a paper opened where it is). */
  function recentList(items) {
    const box = el("div", "open-recent");
    const ul = el("ul");
    for (const p of items) {
      const li = el("li");
      const b = el("button", "open-item");
      b.type = "button";
      b.dataset.paper = p.name;
      b.title = p.path ?? p.name;
      const where = p.path ? baseName(p.path.replace(/[\\/][^\\/]*[\\/]?$/, "")) : "";
      const docx = p.kind === "docx";
      b.append(icon(p.kind === "book" ? "modeBook" : docx ? "openWord" : p.path ? "openLatex" : "modePaper"), el("span", "open-name", docx ? baseName(p.path) : p.name), el("span", "open-where", where));
      b.onclick = () => (docx ? PCDocxView.open(p.name) : openPaper(p.name));
      if (p.kind !== "book" && !docx) b.oncontextmenu = (e) => paperContext(e, p);
      if (docx) b.oncontextmenu = (e) => docContext(e, p);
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
    const c = card(art, p.name, () => openPaper(p.name));
    c.dataset.paper = p.name;
    c.oncontextmenu = (e) => paperContext(e, p);
    // opened where it is: a folder mark, the place on hover
    if (p.path) {
      c.title = p.path;
      const f = el("span", "home-where");
      f.append(icon("folder"));
      art.append(f);
    }
    c.setAttribute("aria-current", String(p.name === state.paper?.name && !window.PCDocxView?.isOpen()));
    if (p.phase) {
      const b = el("span", "home-badge", PHASES[p.phase] ?? p.phase);
      art.append(b);
    }
    const item = el("div", "home-item");
    // the paper's journal template, tidying and .bib (what the old paper menu offered)
    const more = iconButton("library", "整理與文獻", async () => { await openPaper(p.name); importCard(p.name); });
    more.classList.add("home-more");
    more.dataset.opensMenu = "";
    item.append(c, more);
    return item;
  }

  // ── Word 文件 ─────────────────────────────────────────
  // Level 2 of 「Word 文件」: 新增 (blank or one of the author's templates), 開啟…, and the Word files opened before.
  async function drawWord(box, focus) {
    const head = el("div", "home-head");
    const add = el("button", "primary small", "＋ 新增文件");
    add.dataset.opensMenu = "";
    add.onclick = () => newDocForm(add);
    const openB = el("button", "ghost", "開啟…");
    openB.prepend(icon("openWord"));
    openB.dataset.opensMenu = "";
    openB.onclick = () => PCOpen.word(openB);
    head.append(iconButton("back", "返回", () => show(1)), el("h2", "", "Word 文件"), el("span", "grow"), add, openB);
    const sub = el("div", "home-sub", "繼續");
    const grid = el("div", "home-grid papers");
    box.append(head, sub, grid);
    if (focus) add.focus();
    const fill = () => {
      const docs = (papers ?? []).filter((p) => p.kind === "docx");
      sub.hidden = !docs.length;
      grid.replaceChildren(...docs.map(docCard));
    };
    if (papers) fill();
    try { papers = await api("/api/home/papers"); } catch (e) { papers = papers ?? []; }
    if (grid.isConnected) fill();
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
    const item = el("div", "home-item");
    item.append(c);
    return item;
  }

  /** Right-click on a Word file: 從清單移除 (the file stays where it is). */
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

  /** 新增文件: name, template, folder (the last one used; the desktop app picks with the system dialog). */
  async function newDocForm(anchor) {
    const nd = PCDocxNew.create({});
    const m = menuForm("新增 Word 文件", null, anchor);
    const name = el("input", "field");
    name.placeholder = "名稱";
    const tpl = el("select", "field");
    (await nd.templates()).forEach((t) => tpl.append(new Option(t.label, t.id)));
    let dir = nd.defaultFolder() ?? "";
    const where = el("span", "nd-where", dir ? baseName(dir) : "（選一個資料夾）");
    where.title = dir;
    const desktop = PCOpen.desktop();
    const dirIn = el("input", "field");
    dirIn.placeholder = "資料夾的完整路徑";
    dirIn.value = dir;
    const pick = el("button", "ghost small", "選資料夾…");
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
      const bad = nd.validName(name.value) ?? (dir ? null : "請選一個資料夾");
      err.textContent = bad ?? "";
      if (bad) return;
      go.disabled = true;
      const r = await nd.create({ dir, name: name.value.trim(), template: tpl.value });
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
  /** Right-click on a paper: 刪除論文… (workspace) or 從清單移除 (opened where it is). */
  function paperContext(e, p) {
    e.preventDefault();
    const at = { x: e.clientX, y: e.clientY };
    LoreShell.menu(at, [{ icon: "trash", label: p.path ? "從清單移除" : "刪除論文…", run: () => removePaper(p.name, at) }]);
  }

  /** Ask, then the server trashes a workspace paper or unlists one opened elsewhere (remove.rs). */
  async function removePaper(name, anchor) {
    // a paper and the Word file made from it can share a name: only the paper (review 2026-12-01)
    let p = papers?.find((x) => x.name === name && x.kind !== "docx");
    if (!p) {
      try { papers = await api("/api/home/papers"); } catch {}
      p = papers?.find((x) => x.name === name && x.kind !== "docx") ?? { name };
    }
    if (p.kind === "book") return;
    const lines = p.path ? [`從清單移除「${name}」？`, "資料夾留在原處。"] : [`刪除「${name}」？`, "移到垃圾桶，可從那裡復原。"];
    const go = p.path ? "移除" : "刪除";
    if (!(await LoreShell.ask(anchor, lines, [{ label: "取消", value: null }, { label: go, value: true, danger: true, primary: true }]))) return;
    const open = state.paper?.name === name;
    if (open) await PCFrame.settle(); // the paragraph being edited lands before the folder goes
    let r;
    try { r = await api(`/api/papers/${encodeURIComponent(name)}/delete`, {}); }
    catch (err) { LoreShell.toast(err.message, { err: true, ms: 6000 }); return; }
    papers = (papers ?? []).filter((x) => x.name !== name || x.kind === "docx");
    if (store.get("pc.paper", null) === name) store.set("pc.paper", null);
    if (open) {
      state.paper = null;
      PCFrame.setName("—", "");
      render(true);
      show(2, "paper");
    } else refresh();
    state.workspace = await api("/api/workspace").catch(() => state.workspace);
    if (typeof refreshGit === "function") refreshGit();
    LoreShell.toast(r.action === "trashed" ? "已移到垃圾桶" : "已從清單移除");
  }

  /** A page drawn from the title when the paper has not been compiled yet. */
  function fauxPage(p) {
    const f = el("div", "faux");
    f.append(el("div", "t", p.title || p.name));
    for (let i = 0; i < 9; i++) f.append(el("i"));
    return f;
  }

  // arrows move between cards; Esc goes back a level (or to the open paper)
  function onKey(e) {
    if (!isOpen() || document.querySelector("dialog[open]")) return;
    if (e.key === "Escape") {
      if (!$("#fileMenu").hidden) return; // the menu closes first
      if (level === 2) show(1);
      else if (state.paper || window.PCDocxView?.isOpen()) close();
      return;
    }
    const keys = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    if (!keys[e.key] || e.target.closest?.("input, textarea, select, #fileMenu")) return;
    const cards = [...root().querySelectorAll(".home-card:not(:disabled), .home-head button")];
    const i = cards.indexOf(document.activeElement);
    if (i < 0) { cards[0]?.focus(); e.preventDefault(); return; }
    const [dx, dy] = keys[e.key];
    const r = cards[i].getBoundingClientRect();
    const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
    // nearest card in that direction
    let best = null, bd = Infinity;
    cards.forEach((c, j) => {
      if (j === i) return;
      const q = c.getBoundingClientRect();
      const x = q.left + q.width / 2 - cx, y = q.top + q.height / 2 - cy;
      if ((dx && Math.sign(x) !== dx) || (dy && Math.sign(y) !== dy) || (dx && Math.abs(y) > r.height / 2) ) return;
      const d = dx ? Math.abs(x) : Math.abs(y) * 4 + Math.abs(x);
      if (d < bd) { bd = d; best = c; }
    });
    if (best) { best.focus(); e.preventDefault(); }
  }

  function wire() {
    document.addEventListener("keydown", onKey);
  }

  /** Redraw level 2 after the papers changed (sync, import). */
  const refresh = () => { if (isOpen()) draw(false); };

  return { show, close, isOpen, refresh, wire, removePaper, MODES };
})();
