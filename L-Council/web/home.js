// The entrance (docs/l-council.md §11), in the look of L-Paper's opening screen. Two levels.
// Level 1: 01 開會, a card for each situation; 02 最近, the meetings held.
// Level 2: one template behind every situation, three parts the author may fill in any order:
//   01 內容  files he adds (a native dialog, or dropped on the window); may stay empty
//   02 文件  the document the meeting edits: none, or a paper of L-Paper
//   03 議題  what to discuss, then 找專家 (the model suggests 2–4, he edits them) and 開會
// A situation only decides what the template opens with. A card or a choice is drawn once its
// path works to the end (新增 LaTeX, 新增 Word and 寫計劃書 are not there yet).
// `Home.mount(el, api, { open })` → { show() }; `open(id)` enters a meeting.
(function () {
  "use strict";
  const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
  const ic = (name) => { const s = el("span", "art"); s.dataset.icon = name; return s; };
  const icoBtn = (name, label, onclick) => { const b = el("button", "ico small"); b.type = "button"; b.dataset.icon = name; b.title = label; b.setAttribute("aria-label", label); b.onclick = onclick; return b; };
  const day = (iso) => { const d = new Date(iso); return Number.isNaN(+d) ? "" : `${d.getMonth() + 1}/${d.getDate()}`; };
  const firstLine = (t) => String(t || "").split("\n").map((x) => x.trim()).find(Boolean) || "";

  // `doc`: what 02 文件 starts on; `focus`: where the cursor goes
  const SCENES = [
    { id: "talk", icon: "chat", label: "討論", desc: "議題 · 會議記錄", doc: "none", focus: "topic" },
    { id: "idea", icon: "spark", label: "研究發想", desc: "幾份 PDF · 腦力激盪", doc: "none", focus: "files" },
    { id: "project", icon: "folder", label: "專案", desc: "資料夾 · 會議記錄", doc: "none", focus: "folder" },
    { id: "revise", icon: "pen", label: "改論文", desc: "L-Paper 的論文 · 逐段", doc: "have", focus: "doc" },
  ];
  const NAME = { talk: "討論", idea: "研究發想", project: "專案", revise: "改論文", plan: "寫計劃書" };
  const DOCS = [["none", "不編輯"], ["have", "選現有的"]];
  const EFFORT = [["low", "低"], ["medium", "中"], ["high", "高"]];
  const DEFAULT = { model: "agy:gemini-4-hydrogen-medium", effort: "medium" };
  const OPENING = "正在打開 L-Paper…";

  function block(n, title) {
    const b = el("section", "home-block"), h = el("div", "home-bh"), c = el("span", "c"), body = el("div", "home-bb");
    h.append(el("span", "n", n), el("h3", "", title), c);
    b.append(h, body);
    b.body = body; b.setCount = (v) => { c.textContent = v || ""; };
    return b;
  }
  const list = (cap) => el("ul", "open-list" + (cap ? " cap" : ""));
  const row = (ul, ...kids) => { const li = el("li"); li.append(...kids); ul.append(li); return li; };

  function portraitLibrary(api) {
    const drawer = el("details", "lc-portraits"), toggle = el("summary", "", "頭像庫");
    const picker = el("input"), add = el("button", "btn", "加入圖片"), tray = el("div", "portrait-tray");
    const note = el("span", "portrait-note"), controls = el("div", "line");
    picker.type = "file";
    picker.accept = "image/png,image/jpeg,image/webp";
    picker.multiple = true;
    picker.hidden = true;
    add.type = "button";
    add.onclick = () => picker.click();
    note.setAttribute("role", "status");
    const hint = "開會時隨機分給專家，不重複。圖庫只存在本機。";
    note.textContent = hint;
    controls.append(add, note, picker);
    drawer.append(toggle, controls, tray);
    let generation = 0;
    async function refresh() {
      const id = ++generation;
      try {
        const { ids } = await api.portraits();
        if (id !== generation) return;
        toggle.textContent = "頭像庫　" + ids.length;
        tray.replaceChildren();
        for (const [i, key] of ids.entries()) {
          const cell = el("div", "portrait-cell"), img = el("img");
          img.alt = "頭像 " + (i + 1);
          img.src = "/api/portraits/" + encodeURIComponent(key);
          img.loading = "lazy";
          const del = icoBtn("x", "移除頭像 " + (i + 1), async () => {
            // not confirm(): in the Mac app it returns a promise, so the thing went without asking
            if (!(await LoreShell.ask(del, "從本機圖庫移除這張圖？已建立的會議會保留當時的頭像。", [{ label: "取消", value: null }, { label: "移除", value: true, danger: true }]))) return;
            del.disabled = true;
            try { await api.removePortrait(key); await refresh(); }
            catch (e) { note.textContent = e.message; del.disabled = false; }
          });
          cell.append(img, del);
          tray.append(cell);
        }
        window.paintIcons?.(tray);
      } catch (e) { note.textContent = e.message; }
    }
    picker.onchange = async () => {
      const files = Array.from(picker.files);
      picker.value = "";
      if (!files.length) return;
      add.disabled = true;
      let failure = "", count = 0;
      for (const [i, file] of files.entries()) {
        note.textContent = "加入中　" + (i + 1) + " / " + files.length;
        try {
          if (file.size > 5 * 1024 * 1024) throw new Error("圖片上限 5 MB");
          const url = await new Promise((resolve, reject) => {
            const reader = new FileReader();
            reader.onload = () => resolve(reader.result);
            reader.onerror = () => reject(new Error("讀取失敗"));
            reader.readAsDataURL(file);
          });
          await api.addPortrait(url);
        } catch (e) { count++; failure = e.message; }
      }
      note.textContent = failure ? count + " 張無法加入。" + failure : hint;
      await refresh();
      add.disabled = false;
    };
    drawer.ontoggle = () => { if (drawer.open) refresh(); };
    return drawer;
  }


  function mount(root, api, { open }) {
    let fixed = [];      // the seats every meeting has that ask a cloud model: [{ id, name, cloud }]
    let models = [];     // Claude + AGY models of 設定 → 模型: [{ id, label }]
    let redraw = null;   // draws the experts again once the roles or the models arrived

    // ── level 1 ────────────────────────────────────────────────
    function level1() {
      delete window.LCDrop;
      redraw = null;
      const inner = el("div", "home-inner"), grid = el("div", "home-grid");
      grid.style.setProperty("--n", SCENES.length);
      for (const s of SCENES) {
        const c = el("button", "home-card"); c.type = "button";
        c.append(ic(s.icon), el("span", "home-label", s.label), el("span", "home-desc", s.desc));
        c.onclick = () => level2(s);
        grid.append(c);
      }
      const start = block("01", "開會"), recent = block("02", "最近"), rows = list();
      start.body.append(grid); recent.body.append(rows); recent.hidden = true;
      inner.append(start, recent);
      root.replaceChildren(inner);
      window.paintIcons?.(root);
      api.meetings().then((r) => {
        const all = r.meetings || [];
        recent.hidden = !all.length;
        recent.setCount(all.length ? String(all.length) : "");
        for (const m of all) {
          const paper = m.topic.app !== "lc";
          const wrap = el("div", "open-row");
          const b = el("button", "open-item"); b.type = "button";
          const label = firstLine(m.purpose) || m.topic.title || m.topic.doc;
          // a meeting about a paper is known by what was to be discussed, else by its paper
          b.append(el("span", "open-name", label));
          const scene = NAME[m.scene] || (paper ? NAME.revise : NAME.talk);
          b.append(el("span", "open-where", [scene, paper ? m.topic.title || m.topic.doc : "", m.contents ? `${m.contents} 份` : ""].filter(Boolean).join(" · ")));
          b.append(el("time", "", day(m.created)));
          b.onclick = () => open(m.id);
          const del = icoBtn("x", "刪除這場討論", async (ev) => {
            ev.stopPropagation();
            if (!(await LoreShell.ask(del, `永久刪除「${label}」？無法復原。`, [{ label: "取消", value: null }, { label: "刪除", value: true, danger: true }]))) return;
            del.disabled = true;
            api.deleteMeeting(m.id).then(() => {
              window.LoreShell?.toast?.("已刪除討論");
              level1();
            }).catch((e) => {
              del.disabled = false;
              window.LoreShell?.toast?.(e?.message || "刪除失敗", { err: true });
            });
          });
          del.classList.add("open-del");
          wrap.append(b, del);
          row(rows, wrap);
        }
        window.paintIcons?.(rows);
      }).catch(() => { recent.hidden = true; });
    }

    // ── level 2: the template ──────────────────────────────────
    function level2(scene) {
      const inner = el("div", "home-inner");
      const head = el("div", "home-head");
      let suggestCtrl = null;
      head.append(icoBtn("back", "返回", () => { suggestCtrl?.abort(); suggestCtrl = null; level1(); }), el("h2", "", scene.label));
      head.firstChild.classList.remove("small");

      const isProject = scene.id === "project";
      let files = [];            // Content, as the server read them
      let projectDir = null;     // { root, name, total, truncated } when isProject
      let doc = scene.doc;       // "none" | "have"
      let topic = null;          // the paper chosen under 選現有的
      let experts = [];
      let adding = 0;

      // 01 內容 / 專案資料夾
      const b1 = block("01", isProject ? "專案資料夾" : "內容"), rows = list(true), under = el("div", "line");
      const add = el("button", "btn" + (isProject ? " primary" : ""));
      add.type = "button";
      add.append(ic(isProject ? "folder" : "plus"), el("span", "", isProject ? "選擇資料夾" : "加入檔案"));
      const folderBar = el("div", "folder-bar"); folderBar.hidden = true;
      const folderNote = el("div", "say"); folderNote.hidden = true;
      const folderInputLine = el("div", "line"); folderInputLine.hidden = true;
      const folderPathInput = el("input", "grow"); folderPathInput.placeholder = "貼上專案資料夾路徑（例如 /path/to/repo）"; folderPathInput.setAttribute("aria-label", "專案資料夾路徑");
      const folderLoadBtn = el("button", "btn", "讀取"); folderLoadBtn.type = "button";
      folderInputLine.append(folderPathInput, folderLoadBtn);
      under.append(add);
      if (isProject) {
        const addExtra = el("button", "btn"); addExtra.type = "button";
        addExtra.append(ic("plus"), el("span", "", "補加檔案"));
        addExtra.onclick = () => api.pickFiles().then((r) => addPaths(r.paths)).catch((e) => tell(e.message, true));
        under.append(addExtra);
        b1.body.append(folderBar, folderNote, rows, under, folderInputLine);
      } else {
        b1.body.append(rows, under);
      }
      const more = () => rows.classList.toggle("more", rows.scrollHeight - rows.scrollTop > rows.clientHeight + 4);
      rows.onscroll = more;
      function drawFiles() {
        rows.replaceChildren();
        rows.hidden = !files.length;
        if (isProject) {
          folderBar.hidden = !projectDir;
          if (projectDir) {
            folderBar.replaceChildren(
              ic("folder"),
              el("span", "folder-name", projectDir.name),
              el("span", "folder-path", projectDir.root),
            );
            add.classList.toggle("primary", false);
          }
          const note = projectDir
            ? (projectDir.truncated ? `共找到 ${projectDir.total} 份文件，已取前 ${files.length} 份。` : files.length ? "" : "這個資料夾裡沒有找到可讀的文件。")
            : "";
          folderNote.textContent = note;
          folderNote.classList.toggle("err", !!projectDir && !files.length);
          folderNote.hidden = !note;
        }
        for (const f of files) {
          const line = el("div", "open-item");
          line.title = f.path;
          line.append(ic(f.kind === "pdf" ? "pdf" : "file"), el("span", "open-name", f.title));
          const where = el("span", "open-where", f.chars ? (f.pages ? `${f.pages} 頁` : `${Math.max(1, Math.round(f.chars / 1000))}k 字`) : f.note || "讀不到文字");
          if (!f.chars) where.classList.add("warn");
          line.append(where);
          row(rows, line, icoBtn("x", "拿掉", () => { files = files.filter((x) => x.id !== f.id); drawFiles(); }));
        }
        b1.setCount(files.length ? String(files.length) : "");
        window.paintIcons?.(b1);
        more(); check();
      }
      async function addPaths(paths) {
        if (!paths || !paths.length) return;
        adding++; add.disabled = true; tell("");
        try {
          const got = (await api.addContents(paths)).contents || [];
          for (const c of got) if (!files.some((x) => x.id === c.id)) files.push(c);
        } catch (e) { tell(e.message, true); }
        if (!--adding) add.disabled = false;
        drawFiles();
      }
      async function loadProjectFolder(path) {
        if (!path || !path.trim()) return;
        adding++; add.disabled = true; folderLoadBtn.disabled = true; tell("");
        try {
          const res = await api.scanFolder(path.trim());
          projectDir = { root: res.root, name: res.name, total: res.total || 0, truncated: !!res.truncated };
          files = res.contents || [];
          folderInputLine.hidden = true;
        } catch (e) {
          tell(e.message, true);
        }
        if (!--adding) { add.disabled = false; folderLoadBtn.disabled = false; }
        drawFiles();
        if (isProject && files.length) await suggestExperts();
      }
      if (isProject) {
        add.onclick = () => api.pickFolder().then((r) => {
          if (r.paths && r.paths.length) loadProjectFolder(r.paths[0]);
        }).catch((e) => {
          if (e.status === 501) { folderInputLine.hidden = false; folderPathInput.focus(); }
          else tell(e.message, true);
        });
        folderLoadBtn.onclick = () => loadProjectFolder(folderPathInput.value);
        folderPathInput.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); loadProjectFolder(folderPathInput.value); } });
        window.LCDrop = (paths) => { if (paths && paths.length) loadProjectFolder(paths[0]); };
      } else {
        add.onclick = () => api.pickFiles().then((r) => addPaths(r.paths)).catch((e) => tell(e.message, true));
        // the desktop shell hands over files dropped on the window
        window.LCDrop = (paths) => { addPaths(paths); };
      }

      // 02 文件
      const b2 = block("02", "文件"), seg = el("div", "seg"), papers = list(), wait = el("div", "say");
      if (isProject) b2.hidden = true;
      papers.classList.add("under"); wait.hidden = true;
      b2.body.append(seg, wait, papers);
      for (const [v, label] of DOCS) {
        const b = el("button", "", label); b.type = "button"; b.dataset.v = v;
        b.onclick = () => { doc = v; drawDoc(); };
        seg.append(b);
      }
      let loaded = false;
      function drawDoc() {
        for (const b of seg.children) b.setAttribute("aria-pressed", String(b.dataset.v === doc));
        papers.hidden = doc !== "have";
        wait.hidden = doc !== "have" || !wait.textContent;
        if (doc === "have" && !loaded) loadPapers();
        check();
      }
      function loadPapers() {
        loaded = true;
        // L-Paper is started in the background when it is not running: that takes a few seconds
        const slow = setTimeout(() => { wait.textContent = OPENING; wait.classList.remove("err"); wait.hidden = doc !== "have"; }, 800);
        const said = (text, err) => { clearTimeout(slow); wait.textContent = text || ""; wait.classList.toggle("err", !!err); wait.hidden = !text || doc !== "have"; };
        api.topics().then((r) => {
          const all = r.topics || [];
          said(all.length ? "" : "L-Paper 裡還沒有論文。");
          papers.replaceChildren();
          for (const t of all) {
            const b = el("button", "open-item"); b.type = "button";
            b.append(ic("modePaper"), el("span", "open-name", t.title || t.doc));
            if (t.title && t.title !== t.doc) b.append(el("span", "open-where", t.doc));
            b.onclick = () => {
              topic = t;
              for (const li of papers.children) li.firstChild.setAttribute("aria-current", String(li.firstChild === b));
              check(); field.focus();
            };
            row(papers, b);
          }
          window.paintIcons?.(papers);
          if (scene.focus === "doc") papers.querySelector("button")?.focus();
        }).catch((e) => {
          said(e.message, true);
          const again = el("button", "btn", "重新整理"); again.type = "button"; again.onclick = () => { papers.replaceChildren(); loadPapers(); };
          papers.replaceChildren(); row(papers, again);
        });
      }

      // 03 議題 (02 in project mode since 02 文件 is hidden)
      const b3 = block(isProject ? "02" : "03", isProject ? "議題與 KOL" : "議題"), line = el("div", "line multi"), field = el("textarea"), find = el("button", "btn" + (isProject ? "" : " primary"), isProject ? "產生 KOL" : "找專家"), say = el("div", "say");
      field.rows = 1; field.placeholder = isProject ? "選資料夾後會自動整理專案重點，或自訂討論方向" : "這次要討論什麼"; field.setAttribute("aria-label", field.placeholder);
      find.type = "button"; say.hidden = true;
      const grow = () => { field.style.height = "auto"; field.style.height = Math.min(field.scrollHeight + 2, 128) + "px"; };
      field.addEventListener("input", () => { grow(); check(); });
      field.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); find.click(); } });
      line.append(field);
      // the shared 按住說話, where every Lore app puts it: field → microphone → the button
      if (window.LoreChoices) line.append(LoreChoices.mic(field, () => {}));
      line.append(find);
      const who = el("div", "who"), seats = el("div", "rows"), end = el("div", "line end"), plus = el("button", "btn", "加一位"), go = el("button", "btn primary", "開會");
      plus.type = go.type = "button"; who.hidden = true;
      end.append(plus, go); who.append(seats, end);
      b3.body.append(line, say, who);
      if (api.portraits) b3.body.append(portraitLibrary(api));
      function tell(text, err) { say.textContent = text || ""; say.classList.toggle("err", !!err); say.hidden = !text; }

      // The model and effort of one role, as two small menus; `c` is changed in place.
      function cloudPick(c, name) {
        const m = el("select", "pick"), e = el("select", "pick");
        m.setAttribute("aria-label", `${name}的雲端模型`); m.title = "雲端模型";
        e.setAttribute("aria-label", `${name}的思考程度`); e.title = "思考程度";
        const all = models.some((x) => x.id === c.model) ? models : [{ id: c.model, label: away(c.model) }, ...models];
        for (const x of all) { const o = el("option", "", x.label || x.id); o.value = x.id; o.selected = x.id === c.model; m.append(o); }
        for (const [v, label] of EFFORT) { const o = el("option", "", label); o.value = v; o.selected = v === c.effort; e.append(o); }
        m.onchange = () => { c.model = m.value; };
        e.onchange = () => { c.effort = e.value; };
        return [m, e];
      }
      function drawExperts() {
        seats.replaceChildren(...experts.map((x, i) => {
          const l = el("div", "line");
          const name = el("input", "nm"); name.value = x.name; name.maxLength = 4; name.placeholder = "名字"; name.setAttribute("aria-label", "名字");
          const f = el("input", "grow"); f.value = x.field; f.placeholder = "領域"; f.setAttribute("aria-label", "領域"); f.title = x.why || "";
          name.oninput = () => { x.name = name.value; check(); };
          f.oninput = () => { x.field = f.value; };
          l.append(name, f, ...cloudPick(x.cloud, x.name || "專家"), icoBtn("x", "拿掉", () => { experts.splice(i, 1); drawExperts(); }));
          return l;
        }), ...fixed.map((x) => {
          const l = el("div", "line fixed");
          l.append(el("span", "nm", x.name), el("span", "grow"), ...cloudPick(x.cloud, x.name), el("span", "gap"));
          return l;
        }));
        window.paintIcons?.(seats);
        check();
      }
      redraw = () => { if (!who.hidden) drawExperts(); };
      // what the template needs before experts can be looked for: a paper, a topic, or project files
      const ready = () => (doc === "have" ? !!topic : isProject ? (files.length > 0 || !!field.value.trim()) : !!field.value.trim());
      const findLabel = isProject ? "產生 KOL" : "找專家";
      function check() {
        find.disabled = suggestCtrl ? false : (!ready() || adding > 0);
        plus.hidden = experts.length >= 4;
        const named = experts.filter((x) => x.name.trim()).length;
        const hasPurpose = !!field.value.trim() || (isProject && !!projectDir);
        go.disabled = !!suggestCtrl || !ready() || !hasPurpose || adding > 0 || experts.length < 2 || experts.length > 4 || named !== experts.length;
      }
      plus.onclick = () => { experts.push({ name: "", field: "", cloud: { ...(experts[0]?.cloud || DEFAULT) } }); drawExperts(); seats.children[experts.length - 1]?.querySelector("input")?.focus(); };
      const chosen = () => (doc === "have" ? topic : null);

      async function suggestExperts() {
        if (suggestCtrl) {
          suggestCtrl.abort();
          suggestCtrl = null;
          find.textContent = findLabel;
          tell("");
          check();
          return;
        }
        if (!ready()) return;
        const ctrl = new AbortController();
        suggestCtrl = ctrl;
        find.textContent = "取消";
        check();
        tell(isProject ? "正在讀專案文件並產生 KOL…" : "正在找專家…");
        try {
          const opts = isProject ? { readContents: true, project: projectDir?.name || "", signal: ctrl.signal } : { signal: ctrl.signal };
          const res = await api.suggest(chosen(), field.value.trim(), files, opts);
          if (ctrl.signal.aborted || suggestCtrl !== ctrl) return;
          if (isProject && res.summary && !field.value.trim()) {
            field.value = res.summary;
            grow();
          }
          experts = (res.experts || []).map((x) => ({ name: x.name || "", field: x.field || "", why: x.why || "", cloud: { ...DEFAULT, ...x.cloud }, ...(x.search ? { search: x.search } : {}) }));
          tell("");
        } catch (e) {
          if (ctrl.signal.aborted || e?.name === "AbortError" || suggestCtrl !== ctrl) return;
          tell(e.message, true);
          if (experts.length < 2) experts = [{ name: "", field: "", cloud: { ...DEFAULT } }, { name: "", field: "", cloud: { ...DEFAULT } }];
        } finally {
          if (suggestCtrl === ctrl) {
            suggestCtrl = null;
            find.textContent = findLabel;
          }
        }
        if (ctrl.signal.aborted) { check(); return; }
        who.hidden = false; drawExperts();
        find.classList.remove("primary");   // 開會 is the one main action now
        who.scrollIntoView({ block: "nearest", behavior: "smooth" });
      }
      find.onclick = suggestExperts;
      go.onclick = async () => {
        go.disabled = true; tell("");
        try {
          const purposeText = field.value.trim() || (projectDir ? `${projectDir.name} 專案討論` : "");
          const made = await api.createMeeting({
            scene: scene.id, topic: chosen(), purpose: purposeText, contents: files,
            experts: experts.map((x) => ({ name: x.name.trim(), field: x.field.trim(), cloud: x.cloud, ...(x.search ? { search: x.search } : {}) })),
            clouds: Object.fromEntries(fixed.map((x) => [x.id, x.cloud])),
          });
          delete window.LCDrop;
          open(made.meeting.id);
        } catch (e) { tell(e.message, true); check(); }
      };

      inner.append(head, b1, b2, b3);
      root.replaceChildren(inner);
      window.paintIcons?.(root);
      drawFiles(); drawDoc(); grow();
      (scene.focus === "files" || scene.focus === "folder" ? add : scene.focus === "topic" ? field : head.firstChild).focus();
    }

    function show() {
      level1();
      // a role file that could not be read is said where a meeting is set up: the shared toast
      api.roles().then((r) => {
        if (r.warnings?.length) window.LoreShell?.toast?.(r.warnings.join(" "), { err: true });
        // one seat per role of these kinds, the seat's id is the role's
        fixed = (r.roles || []).filter((x) => x.kind === "scribe" || x.kind === "search").map((x) => ({ id: x.id, name: x.name, cloud: { ...DEFAULT, ...x.cloud } }));
        redraw?.();
      }).catch(() => {});
      Promise.resolve(window.LoreShell?.engines?.get()).then((d) => {
        const claudeModels = (d?.claude?.models || []).map((x) => ({ id: x.id, label: x.label || x.id }));
        models = [...claudeModels, ...others(d)];
        redraw?.();
      }).catch(() => {});
    }

    return { show };
  }

  /** The models beside Claude's that are connected (設定 → 模型): Antigravity, Codex, the own key. */
  function others(d) {
    const of = (list, ref, name) => (list || []).map((x) => ({ id: `${ref}:${x.id}`, label: `${name} · ${x.label || x.id}` }));
    const key = d?.key?.ready ? (d.key.models || []).filter((x) => x.id === d.key.model) : [];
    return [...of(d?.google?.models, "agy", "AGY"), ...of(d?.codex?.ready ? d.codex.models : [], "codex", "Codex"), ...of(d?.key?.ready && !key.length ? [{ id: d.key.model }] : key, "key", "自備金鑰")];
  }
  /** A seat's model this machine does not have: the default means the meeting's own order. */
  const away = (id) => (id === DEFAULT.model ? "自動" : id);

  window.Home = { mount, others, away };
})();
