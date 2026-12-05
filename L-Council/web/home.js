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
    { id: "revise", icon: "pen", label: "改論文", desc: "L-Paper 的論文 · 逐段", doc: "have", focus: "doc" },
  ];
  const NAME = { talk: "討論", idea: "研究發想", revise: "改論文", plan: "寫計劃書" };
  const DOCS = [["none", "不編輯"], ["have", "選現有的"]];
  const EFFORT = [["low", "低"], ["medium", "中"], ["high", "高"]];
  const DEFAULT = { model: "sonnet", effort: "high" };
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

  function mount(root, api, { open }) {
    let fixed = [];      // the seats every meeting has that ask a cloud model: [{ id, name, cloud }]
    let models = [];     // the Claude models of 設定 → 模型: [{ id, label }]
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
          const b = el("button", "open-item"); b.type = "button";
          // a meeting about a paper is known by what was to be discussed, else by its paper
          b.append(el("span", "open-name", firstLine(m.purpose) || m.topic.title || m.topic.doc));
          const scene = NAME[m.scene] || (paper ? NAME.revise : NAME.talk);
          b.append(el("span", "open-where", [scene, paper ? m.topic.title || m.topic.doc : "", m.contents ? `${m.contents} 份` : ""].filter(Boolean).join(" · ")));
          b.append(el("time", "", day(m.created)));
          b.onclick = () => open(m.id);
          row(rows, b);
        }
      }).catch(() => { recent.hidden = true; });
    }

    // ── level 2: the template ──────────────────────────────────
    function level2(scene) {
      const inner = el("div", "home-inner");
      const head = el("div", "home-head");
      head.append(icoBtn("back", "返回", level1), el("h2", "", scene.label));
      head.firstChild.classList.remove("small");

      let files = [];            // Content, as the server read them
      let doc = scene.doc;       // "none" | "have"
      let topic = null;          // the paper chosen under 選現有的
      let experts = [];
      let adding = 0;

      // 01 內容
      const b1 = block("01", "內容"), rows = list(true), add = el("button", "btn"), under = el("div", "line");
      add.type = "button"; add.append(ic("plus"), el("span", "", "加入檔案"));
      under.append(add); b1.body.append(rows, under);
      const more = () => rows.classList.toggle("more", rows.scrollHeight - rows.scrollTop > rows.clientHeight + 4);
      rows.onscroll = more;
      function drawFiles() {
        rows.replaceChildren();
        rows.hidden = !files.length;
        for (const f of files) {
          const line = el("div", "open-item");
          line.title = f.path;
          line.append(ic(f.kind === "pdf" ? "pdf" : "file"), el("span", "open-name", f.title));
          const where = el("span", "open-where", f.chars ? (f.pages ? `${f.pages} 頁` : "") : f.note || "讀不到文字");
          if (!f.chars) where.classList.add("warn");
          line.append(where);
          row(rows, line, icoBtn("x", "拿掉", () => { files = files.filter((x) => x.id !== f.id); drawFiles(); }));
        }
        b1.setCount(files.length ? String(files.length) : "");
        window.paintIcons?.(rows);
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
      add.onclick = () => api.pickFiles().then((r) => addPaths(r.paths)).catch((e) => tell(e.message, true));
      // the desktop shell hands over files dropped on the window
      window.LCDrop = (paths) => { addPaths(paths); };

      // 02 文件
      const b2 = block("02", "文件"), seg = el("div", "seg"), papers = list(), wait = el("div", "say");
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

      // 03 議題
      const b3 = block("03", "議題"), line = el("div", "line multi"), field = el("textarea"), find = el("button", "btn primary", "找專家"), say = el("div", "say");
      field.rows = 1; field.placeholder = "這次要討論什麼"; field.setAttribute("aria-label", "這次要討論什麼");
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
      function tell(text, err) { say.textContent = text || ""; say.classList.toggle("err", !!err); say.hidden = !text; }

      // The model and effort of one role, as two small menus; `c` is changed in place.
      function cloudPick(c, name) {
        const m = el("select", "pick"), e = el("select", "pick");
        m.setAttribute("aria-label", `${name}的雲端模型`); m.title = "雲端模型";
        e.setAttribute("aria-label", `${name}的思考程度`); e.title = "思考程度";
        const all = models.some((x) => x.id === c.model) ? models : [{ id: c.model, label: c.model }, ...models];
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
      // what the template needs before experts can be looked for: a paper, or a topic in words
      const ready = () => (doc === "have" ? !!topic : !!field.value.trim());
      function check() {
        find.disabled = !ready() || adding > 0;
        plus.hidden = experts.length >= 4;
        const named = experts.filter((x) => x.name.trim()).length;
        go.disabled = !ready() || adding > 0 || experts.length < 2 || experts.length > 4 || named !== experts.length;
      }
      plus.onclick = () => { experts.push({ name: "", field: "", cloud: { ...(experts[0]?.cloud || DEFAULT) } }); drawExperts(); seats.children[experts.length - 1]?.querySelector("input")?.focus(); };
      const chosen = () => (doc === "have" ? topic : null);

      find.onclick = async () => {
        if (!ready()) return;
        find.disabled = true; tell("");
        try { experts = ((await api.suggest(chosen(), field.value.trim(), files)).experts || []).map((x) => ({ name: x.name || "", field: x.field || "", why: x.why || "", cloud: { ...DEFAULT, ...x.cloud } })); }
        catch (e) { tell(e.message, true); if (experts.length < 2) experts = [{ name: "", field: "", cloud: { ...DEFAULT } }, { name: "", field: "", cloud: { ...DEFAULT } }]; }
        who.hidden = false; drawExperts();
        find.classList.remove("primary");   // 開會 is the one main action now
        who.scrollIntoView({ block: "nearest", behavior: "smooth" });
      };
      go.onclick = async () => {
        go.disabled = true; tell("");
        try {
          const made = await api.createMeeting({
            scene: scene.id, topic: chosen(), purpose: field.value.trim(), contents: files,
            experts: experts.map((x) => ({ name: x.name.trim(), field: x.field.trim(), cloud: x.cloud })),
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
      (scene.focus === "files" ? add : scene.focus === "topic" ? field : head.firstChild).focus();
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
      Promise.resolve(window.LoreShell?.engines?.get()).then((d) => { models = (d?.claude?.models || []).map((x) => ({ id: x.id, label: x.label })); redraw?.(); }).catch(() => {});
    }

    return { show };
  }

  window.Home = { mount };
})();
