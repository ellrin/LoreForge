// 功能列表 (design §4, server: actions.rs): 整理成筆記, 存成文件, 做成知識卡, 記下靈感, 記到 Chron, 加里程碑.
// Each opens a preview in place of the history (the header and the dialogue box stay); the
// author edits it and confirms, nothing is saved before. While the model drafts, the character
// shows `noting`. After a save: a one-line toast with 打開 (LoreLinks).
// Hooked from app.js: LoreEchoActions.run(tool) from the choice rows, .escape() from Esc,
// .close() from 新對話 / collapsing. Needs LoreShell, LoreLinks, window.L-Echo.
(() => {
  const A = { panel: null, ctrl: null, dirty: false };

  function el(tag, attrs = {}, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (v == null || v === false) continue;
      if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else if (k === "class") e.className = v;
      else if (k === "value") e.value = v;
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null) e.append(c);
    return e;
  }

  async function post(path, body, signal) {
    const r = await fetch(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body), signal });
    const data = await r.json().catch(() => ({}));
    if (!r.ok) { const e = new Error(data.error || `${r.status}`); e.status = r.status; e.body = data; throw e; }
    return data;
  }

  // ── the panel (in the card, in place of the history) ──
  function open(kind, ...kids) {
    close();
    const card = document.querySelector("#win .card");
    const hist = document.getElementById("hist");
    hist.hidden = true;
    A.panel = el("section", { class: `act act-${kind}`, "aria-label": { note: "整理成筆記", doc: "存成文件", cards: "做成知識卡", idea: "記下靈感", fix: "修正知識卡", chron: "記到 Chron", milestone: "加里程碑" }[kind] }, ...kids);
    card.append(A.panel);
    A.dirty = false;
    A.panel.addEventListener("input", () => { A.dirty = true; });
    return A.panel;
  }

  function close() {
    A.ctrl?.abort();
    A.ctrl = null;
    A.panel?.remove();
    A.panel = null;
    A.dirty = false;
    const hist = document.getElementById("hist");
    if (hist) hist.hidden = false;
  }

  function head(title) {
    return el("div", { class: "act-head" }, el("span", { class: "act-title" }, title), el("button", { type: "button", class: "ico small", "aria-label": "取消", title: "取消", onclick: close }, el("span", { "data-icon": "x" })));
  }

  function foot(...btns) { return el("div", { class: "act-foot" }, ...btns); }

  function busy(kind, title) {
    open(kind, head(title), el("div", { class: "act-wait" }, "整理中…"), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消")));
    paint();
  }

  function paint() { if (A.panel) window.paintIcons?.(A.panel); }

  /** A failed draft: the message, and 「改用本機／改用 Claude」 when the server offers it. */
  function failed(kind, title, e, retry) {
    const alt = e.body?.alternative;
    open(kind, head(title), el("div", { class: "act-err" }, e.message),
      foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"),
        alt?.engine ? el("button", { type: "button", class: "btn primary", onclick: () => retry(alt.engine) }, alt.label || "改用另一個") : null));
    paint();
  }

  /** The draft call, with the character `noting` meanwhile. */
  async function draft(path, engine) {
    const msgs = window.LoreEcho?.messages?.() ?? [];
    A.ctrl = new AbortController();
    const ctrl = A.ctrl;
    const run = () => post(path, { messages: msgs, character: window.LoreEcho?.character()?.id, engine }, ctrl.signal);
    const r = window.LoreEcho?.whileState ? await window.LoreEcho.whileState("noting", run) : await run();
    if (ctrl.signal.aborted) throw new DOMException("aborted", "AbortError");
    return r;
  }

  function hasTalk() {
    if ((window.LoreEcho?.messages?.() ?? []).some((m) => m.role === "user" && m.text.trim())) return true;
    LoreShell.toast("還沒有對話");
    return false;
  }

  function saved(msg, app, params) {
    LoreShell.toast(msg, { action: { label: "打開", run: () => window.LoreLinks?.open(app, params) } });
  }

  const tagsOf = (s) => s.split(/[,，、]/).map((t) => t.trim()).filter(Boolean);
  const FORMAT_LABEL = { txt: "TXT", md: "Markdown", word: "Word" };
  const layerTrail = (r) => [r?.l1, r?.l2, r?.l3].filter(Boolean).join(" › ") || r?.rel_path || "";

  // ── KaTeX (vendor/katex, loaded the first time a preview needs it) ──
  let katexReady = null;
  function loadKatex() {
    if (window.katex) return Promise.resolve();
    katexReady ??= new Promise((ok) => {
      document.head.append(el("link", { rel: "stylesheet", href: "vendor/katex/katex.min.css" }));
      const s = el("script", { src: "vendor/katex/katex.min.js" });
      s.onload = ok; s.onerror = ok;
      document.head.append(s);
    });
    return katexReady;
  }

  const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
  function tex(src, display) {
    if (!window.katex) return `<code>${esc(src)}</code>`;
    try { return katex.renderToString(src, { displayMode: display, throwOnError: false, strict: "ignore", output: "html" }); }
    catch { return `<code>${esc(src)}</code>`; }
  }

  /** A note's LaTeX body as HTML: sections, lists, bold/italic, \ref as a tag, math through KaTeX. */
  function latexHtml(src) {
    const math = [];
    const keep = (html) => `\u0000${math.push(html) - 1}\u0000`;
    let s = src.replace(/%[^\n]*/g, (m, i) => (src[i - 1] === "\\" ? m : ""));   // comments
    s = s.replace(/\\begin\{(equation|align|gather|multline)\*?\}([\s\S]*?)\\end\{\1\*?\}/g, (_, env, body) => {
      const labels = [...body.matchAll(/\\label\{([^}]*)\}/g)].map((m) => m[1]);
      const inner = body.replace(/\\label\{[^}]*\}/g, "");
      return keep(`<div class="eq">${tex(env === "equation" ? inner : `\\begin{aligned}${inner}\\end{aligned}`, true)}${labels.map((l) => `<span class="lbl">${esc(l)}</span>`).join("")}</div>`);
    });
    s = s.replace(/\\\[([\s\S]*?)\\\]|\$\$([\s\S]*?)\$\$/g, (_, a, b) => keep(`<div class="eq">${tex(a ?? b, true)}</div>`));
    s = s.replace(/\\\(([\s\S]*?)\\\)|(?<!\\)\$([^$]+?)(?<!\\)\$/g, (_, a, b) => keep(tex(a ?? b, false)));
    s = esc(s);
    const arg = "\\{([^{}]*)\\}";
    s = s.replace(new RegExp(`\\\\(sub)?section\\*?${arg}`, "g"), (_, sub, t) => `\n\n<h${sub ? 5 : 4}>${t}</h${sub ? 5 : 4}>\n\n`)
      .replace(new RegExp(`\\\\textbf${arg}`, "g"), "<b>$1</b>")
      .replace(new RegExp(`\\\\(?:emph|textit)${arg}`, "g"), "<i>$1</i>")
      .replace(new RegExp(`\\\\texttt${arg}`, "g"), "<code>$1</code>")
      .replace(new RegExp(`\\\\(?:eq)?ref${arg}`, "g"), '<span class="ref">$1</span>')
      .replace(new RegExp(`\\\\label${arg}`, "g"), "")
      .replace(/\\(%|&amp;|#|_|\$)/g, "$1")
      .replace(/\\\\/g, "<br>");
    // lists
    s = s.replace(/\\begin\{(itemize|enumerate)\}([\s\S]*?)\\end\{\1\}/g, (_, kind, body) => {
      const items = body.split(/\\item\b/).slice(1).map((x) => `<li>${x.trim()}</li>`).join("");
      return `\n\n<${kind === "itemize" ? "ul" : "ol"}>${items}</${kind === "itemize" ? "ul" : "ol"}>\n\n`;
    });
    const out = s.split(/\n\s*\n/).map((p) => p.trim()).filter(Boolean).map((p) => (/^<(h\d|ul|ol)/.test(p) || /^\u0000\d+\u0000$/.test(p) ? p : `<p>${p}</p>`)).join("");
    return out.replace(/\u0000(\d+)\u0000/g, (_, i) => math[+i]);
  }

  // ── lore-notation findings ──
  function findingsList(list) {
    const box = el("ul", { class: "findings" });
    paintFindings(box, list);
    return box;
  }
  function paintFindings(box, list) {
    box.replaceChildren(...(list || []).map((f) => el("li", { class: `f-${f.severity}` }, f.message)));
    box.hidden = !list?.length;
  }
  const blocks = (list) => (list || []).some((f) => f.severity === "error");

  // ── 整理成筆記 ──
  async function note(engine) {
    if (!hasTalk()) return;
    busy("note", "整理成筆記");
    let d;
    try { d = await draft("/api/actions/note/draft", engine); }
    catch (e) { if (e.name !== "AbortError") failed("note", "整理成筆記", e, note); return; }
    await loadKatex();
    const title = el("input", { class: "set-input act-name", value: d.title, "aria-label": "標題", placeholder: "標題" });
    const src = el("textarea", { class: "act-src", spellcheck: "false", "aria-label": "LaTeX", hidden: true }, d.body);
    const view = el("div", { class: "act-view tex" });
    const tags = el("input", { class: "set-input", value: (d.tags || []).join(", "), "aria-label": "標籤", placeholder: "標籤" });
    let kb = (d.kb || []).map((id, i) => ({ id, title: d.kb_titles?.[i] || id }));
    const kbRow = el("div", { class: "act-links" });
    const paintKb = () => kbRow.replaceChildren(...kb.map((c) => el("span", { class: "link-chip" }, c.title, el("button", { type: "button", class: "x", "aria-label": `拿掉 ${c.title}`, onclick: () => { kb = kb.filter((x) => x !== c); A.dirty = true; paintKb(); } }, "×"))));
    paintKb();
    const finds = findingsList(d.findings);
    const save = el("button", { type: "button", class: "btn primary" }, "存到 L-Paper");
    const DEST_OPTS = [
      ["note", "筆記（LaTeX）", "存到 L-Paper"],
      ["txt", "TXT", "存成 TXT"],
      ["word", "Word", "存成 Word"],
    ];
    let dest = "note";
    let blocking = !!d.blocking;
    let saving = false;
    function syncSave() {
      const opt = DEST_OPTS.find(([v]) => v === dest) || DEST_OPTS[0];
      save.textContent = opt[2];
      save.disabled = saving || (dest === "note" && blocking);
    }
    const destSeg = el("div", { class: "seg", role: "group", "aria-label": "存成" },
      ...DEST_OPTS.map(([val, label]) => el("button", {
        type: "button",
        "aria-pressed": String(val === dest),
        onclick: (e) => {
          dest = val;
          for (const b of destSeg.children) b.setAttribute("aria-pressed", String(b === e.currentTarget));
          syncSave();
        },
      }, label)));
    const mode = el("div", { class: "seg", role: "group" },
      el("button", { type: "button", "aria-pressed": "true", onclick: (e) => setMode(e, false) }, "預覽"),
      el("button", { type: "button", "aria-pressed": "false", onclick: (e) => setMode(e, true) }, "LaTeX"));
    function setMode(e, edit) {
      for (const b of mode.children) b.setAttribute("aria-pressed", String(b === e.currentTarget));
      src.hidden = !edit; view.hidden = edit;
      if (edit) src.focus(); else view.innerHTML = latexHtml(src.value);
    }
    const render = () => { view.innerHTML = latexHtml(src.value); };
    let t = 0;
    const recheck = async () => {
      if (!A.panel) return;
      try {
        const r = await post("/api/actions/note/check", { body: src.value });
        paintFindings(finds, r.findings);
        blocking = !!r.blocking;
        syncSave();
      } catch {}
    };
    src.addEventListener("input", () => { clearTimeout(t); t = setTimeout(recheck, 500); });
    syncSave();
    save.addEventListener("click", async () => {
      saving = true;
      syncSave();
      if (dest === "note") {
        try {
          const r = await post("/api/actions/note/save", { title: title.value, body: src.value, kind: "note", tags: tagsOf(tags.value), kb: kb.map((c) => c.id) });
          close();
          saved("筆記已存", "pc", { note: r.id });
        } catch (e) {
          if (e.body?.findings) { paintFindings(finds, e.body.findings); blocking = blocks(e.body.findings); }
          LoreShell.toast(e.message, { err: true });
          saving = false;
          syncSave();
        }
      } else {
        try {
          const r = await post("/api/actions/export/save", { format: dest, title: title.value, body: src.value, tags: tagsOf(tags.value) });
          close();
          const trail = layerTrail(r);
          const fmt = FORMAT_LABEL[dest] || dest.toUpperCase();
          saved(trail ? `已存成 ${fmt} · ${trail}` : `已存成 ${fmt}`, "pc", { path: r.path });
        } catch (e) {
          LoreShell.toast(e.message, { err: true });
          saving = false;
          syncSave();
        }
      }
    });
    open("note", head("整理成筆記"),
      el("div", { class: "act-body" }, title, el("div", { class: "act-bar" }, mode, el("span", { class: "act-engine" }, d.label || "")), view, src, finds,
        el("div", { class: "act-field" }, el("span", { class: "k" }, "存成"), destSeg),
        el("label", { class: "act-field" }, el("span", { class: "k" }, "標籤"), tags),
        kb.length ? el("div", { class: "act-field" }, el("span", { class: "k" }, "相關卡"), kbRow) : null),
      foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), save));
    render();
    paint();
  }

  // ── 存成文件（TXT / Markdown / Word） ──
  function doc() {
    if (!hasTalk()) return;
    const msgs = window.LoreEcho?.messages?.() ?? [];
    const who = window.LoreEcho?.character?.()?.name || "L-Echo";
    const firstUser = (msgs.find((m) => m.role === "user" && m.text?.trim())?.text || "").replace(/\s+/g, " ").trim();
    const chars = [...firstUser];
    const defaultTitle = chars.length > 32 ? chars.slice(0, 32).join("") : (firstUser || "對話記錄");
    const transcript = msgs
      .filter((m) => m.text && m.text.trim())
      .map((m) => `## ${m.role === "user" ? "我" : who}\n${m.text.trim()}`)
      .join("\n\n");

    let format = "txt";
    let summarizing = false;
    let saving = false;

    const title = el("input", { class: "set-input act-name", value: defaultTitle, "aria-label": "標題", placeholder: "標題" });
    const body = el("textarea", { class: "act-src", style: "flex:1", spellcheck: "false", "aria-label": "內容", placeholder: "文件內容…" }, transcript);
    const tags = el("input", { class: "set-input", value: "", "aria-label": "標籤", placeholder: "選填，逗號分隔（留空自動分類）" });
    const engineLbl = el("span", { class: "act-engine" });

    const fmtSeg = el("div", { class: "seg", role: "group", "aria-label": "格式" },
      ...[
        ["txt", "TXT (.txt)"],
        ["md", "Markdown (.md)"],
        ["word", "Word (.docx)"],
      ].map(([val, label]) => el("button", {
        type: "button",
        "aria-pressed": String(val === format),
        onclick: (e) => {
          format = val;
          for (const b of fmtSeg.children) b.setAttribute("aria-pressed", String(b === e.currentTarget));
        },
      }, label)));

    const aiBtn = el("button", { type: "button", class: "btn" }, "AI 精簡整理");
    const save = el("button", { type: "button", class: "btn primary" }, "存進 Lore 庫並歸檔");

    const syncBusy = () => {
      aiBtn.disabled = summarizing || saving;
      save.disabled = summarizing || saving;
      aiBtn.textContent = summarizing ? "整理中…" : "AI 精簡整理";
    };

    aiBtn.addEventListener("click", async () => {
      if (summarizing || saving) return;
      summarizing = true;
      syncBusy();
      try {
        const d = await draft("/api/actions/note/draft");
        if (!A.panel) return;
        if (d.title) title.value = d.title;
        if (d.body) body.value = d.body;
        if (Array.isArray(d.tags)) tags.value = d.tags.join(", ");
        engineLbl.textContent = d.label || "";
        A.dirty = true;
      } catch (e) {
        if (e.name !== "AbortError") LoreShell.toast(e.message, { err: true });
      } finally {
        summarizing = false;
        syncBusy();
      }
    });

    save.addEventListener("click", async () => {
      if (summarizing || saving) return;
      if (!body.value.trim()) { body.focus(); return; }
      saving = true;
      syncBusy();
      try {
        const r = await post("/api/actions/export/save", {
          format,
          title: title.value.trim() || defaultTitle,
          body: body.value,
          tags: tagsOf(tags.value),
        });
        close();
        const trail = layerTrail(r);
        const fmt = FORMAT_LABEL[format] || format.toUpperCase();
        saved(trail ? `已歸檔至 ${trail}` : `已存成 ${fmt}`, "pc", { path: r.path });
      } catch (e) {
        LoreShell.toast(e.message, { err: true });
        saving = false;
        syncBusy();
      }
    });

    open("doc", head("存成文件"),
      el("div", { class: "act-body" },
        title,
        el("div", { class: "act-field" }, el("span", { class: "k" }, "格式"), fmtSeg),
        el("div", { class: "act-bar" }, aiBtn, engineLbl),
        body,
        el("label", { class: "act-field" }, el("span", { class: "k" }, "標籤"), tags)),
      foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), save));
    paint();
  }

  // ── 做成知識卡 ──
  async function cards(engine) {
    if (!hasTalk()) return;
    busy("cards", "做成知識卡");
    let d;
    try { d = await draft("/api/actions/cards/draft", engine); }
    catch (e) { if (e.name !== "AbortError") failed("cards", "做成知識卡", e, cards); return; }
    if (!d.cards?.length) {
      open("cards", head("做成知識卡"), el("div", { class: "act-wait" }, "這段對話沒有新的概念"), foot(el("button", { type: "button", class: "btn", onclick: close }, "關閉")));
      paint();
      return;
    }
    await loadKatex();
    const send = el("button", { type: "button", class: "btn primary" });
    const rows = d.cards.map((c) => {
      const on = el("input", { type: "checkbox", checked: true, "aria-label": "要這張" });
      const title = el("input", { class: "set-input act-name", value: c.title, "aria-label": "標題" });
      const summary = el("textarea", { class: "act-sum", rows: 2, "aria-label": "摘要" }, c.summary);
      const body = el("textarea", { class: "act-src", rows: 4, "aria-label": "內容", spellcheck: "false" }, c.body);
      let links = [...(c.links || [])];
      const linkRow = el("div", { class: "act-links" });
      const paintLinks = () => linkRow.replaceChildren(...links.map((l) => el("span", { class: "link-chip" }, l.title || l.to, el("button", { type: "button", class: "x", "aria-label": `拿掉 ${l.title}`, onclick: () => { links = links.filter((x) => x !== l); paintLinks(); } }, "×"))));
      paintLinks();
      const tags = el("input", { class: "set-input", value: (c.tags || []).join(", "), "aria-label": "標籤", placeholder: "標籤" });
      const more = el("details", {}, el("summary", {}, "內容"), body);
      const card = el("li", { class: "cand" }, el("div", { class: "cand-head" }, on, title), summary, more,
        el("label", { class: "act-field" }, el("span", { class: "k" }, "標籤"), tags),
        links.length ? el("div", { class: "act-field" }, el("span", { class: "k" }, "連到"), linkRow) : null);
      on.addEventListener("change", () => { card.classList.toggle("off", !on.checked); count(); });
      return { on, li: card, get: () => ({ title: title.value, summary: summary.value, body: body.value, tags: tagsOf(tags.value), links: links.map(({ to, rel }) => ({ to, rel })) }) };
    });
    function count() {
      const n = rows.filter((r) => r.on.checked).length;
      send.textContent = n ? `送到待審（${n}）` : "送到待審";
      send.disabled = !n;
    }
    count();
    send.addEventListener("click", async () => {
      send.disabled = true;
      const topic = (window.LoreEcho?.messages?.() ?? []).find((m) => m.role === "user")?.text || "";
      try {
        const r = await post("/api/actions/cards/save", { cards: rows.filter((x) => x.on.checked).map((x) => x.get()), topic });
        close();
        const n = r.ids?.length || 0;
        saved(`${n} 張卡已放進待審`, "kb", { pending: r.ids?.[0] });
      } catch (e) { LoreShell.toast(e.message, { err: true }); count(); }
    });
    open("cards", head("做成知識卡"),
      el("div", { class: "act-body" }, el("div", { class: "act-bar" }, el("span"), el("span", { class: "act-engine" }, d.label || "")), el("ol", { class: "cands" }, rows.map((r) => r.li))),
      foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), send));
    paint();
  }

  // ── 修正知識卡 (server: fix.rs): Claude Haiku checks the card on the web; old and new side by
  // side with the sources; 套用 writes through L-Brain (it must be open) ──
  async function fix(cards = window.LoreEchoKb?.cited?.() ?? []) {
    const title = "修正知識卡";
    if (!cards.length) {
      open("fix", head(title), el("div", { class: "act-wait" }, "先說出卡名，或讓我引用那張卡"), foot(el("button", { type: "button", class: "btn", onclick: close }, "關閉")));
      paint();
      return;
    }
    // the most likely card right away; the others stay one click away (「不是這張？」)
    const card = cards[0], others = cards.slice(1);
    const swap = () => others.length ? el("div", { class: "act-field fix-swap" }, el("span", { class: "k" }, "不是這張？"),
      el("span", {}, others.map((c) => el("button", { type: "button", class: "link-chip", onclick: () => fix([c, ...cards.filter((x) => x !== c)]) }, c.title || c.id)))) : null;
    open("fix", head(`${title}〈${card.title || ""}〉`), swap(), el("div", { class: "act-wait" }, "上網查證中…"), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消")));
    paint();
    A.ctrl = new AbortController();
    const ctrl = A.ctrl;
    const msgs = window.LoreEcho?.messages?.() ?? [];
    let d;
    try {
      const run = () => post("/api/actions/fix/draft", { messages: msgs, card: card.id }, ctrl.signal);
      d = window.LoreEcho?.whileState ? await window.LoreEcho.whileState("searching", run) : await run();
    } catch (e) {
      if (e.name === "AbortError" || ctrl.signal.aborted) return;
      const kbClosed = e.status === 503 && /L-Brain/.test(e.message);
      open("fix", head(title), el("div", { class: "act-err" }, e.message),
        foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"),
          kbClosed ? el("button", { type: "button", class: "btn primary", onclick: () => window.LoreLinks?.open("kb", { node: card.id }) }, "打開 L-Brain") : null,
          el("button", { type: "button", class: "btn", onclick: () => fix([card]) }, "再試一次")));
      paint();
      return;
    }
    if (ctrl.signal.aborted) return;
    await loadKatex();
    const old = d.card, neu = d.fix;
    const fields = [["title", "標題"], ["summary", "摘要"], ["body", "內容"]];
    const edits = {};
    const rows = fields.filter(([k]) => (old[k] || "").trim() !== (neu[k] || "").trim()).map(([k, label]) => {
      const box = k === "title" ? el("input", { class: "set-input act-name", value: neu[k], "aria-label": label })
        : el("textarea", { class: k === "body" ? "act-src" : "act-sum", rows: k === "body" ? 5 : 2, "aria-label": label, spellcheck: "false" }, neu[k]);
      edits[k] = box;
      const before = el("div", { class: "fix-old" });
      before.innerHTML = k === "title" ? esc(old[k] || "") : latexHtml(old[k] || "");
      return el("li", { class: "cand" }, el("div", { class: "act-field" }, el("span", { class: "k" }, label)), before, box);
    });
    const link = (u, t) => el("a", { href: u, class: "fix-src", title: u, onclick: (e) => { e.preventDefault(); post("/api/actions/fix/source", { url: u }).catch((x) => LoreShell.toast(x.message, { err: true })); } }, t || u.replace(/^https?:\/\//, "").split("/")[0]);
    const why = el("ul", { class: "fix-why" }, (d.changes || []).map((c) => el("li", {}, c.what, c.why ? el("span", { class: "k" }, ` — ${c.why}`) : null, c.url ? [" ", link(c.url)] : null)));
    const srcs = (d.sources || []).length ? el("div", { class: "act-field fix-srcs" }, el("span", { class: "k" }, "來源"), el("span", {}, d.sources.map((s) => link(s.url, s.title)))) : null;
    if (!rows.length) {
      open("fix", head(`${title}〈${old.title}〉`), el("div", { class: "act-body" }, swap(), el("div", { class: "act-bar" }, el("span", {}, "查證後沒有要改的地方"), el("span", { class: "act-engine" }, d.label || "")), why, srcs),
        foot(el("button", { type: "button", class: "btn", onclick: close }, "關閉")));
      paint();
      return;
    }
    const apply = el("button", { type: "button", class: "btn primary" }, "套用");
    apply.addEventListener("click", async () => {
      apply.disabled = true;
      const val = (k) => (edits[k] ? edits[k].value : old[k] || "");
      try {
        await post("/api/actions/fix/save", { id: old.id, revision: old.revision, title: val("title"), summary: val("summary"), body: val("body"), sources: d.sources || [] });
        close();
        saved(`〈${val("title")}〉已修正`, "kb", { node: old.id });
      } catch (e) { LoreShell.toast(e.message, { err: true }); apply.disabled = e.status === 409; }
    });
    open("fix", head(`${title}〈${old.title}〉`),
      el("div", { class: "act-body" }, swap(), el("div", { class: "act-bar" }, el("span"), el("span", { class: "act-engine" }, d.label || "")), el("ol", { class: "cands" }, rows), why, srcs),
      foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), apply));
    paint();
  }

  // ── 記下靈感 (no model) ──
  function idea() {
    const input = document.getElementById("text");
    const line = el("textarea", { class: "act-idea", rows: 3, "aria-label": "靈感", placeholder: "一句話…" }, input?.value.trim() || "");
    const save = el("button", { type: "button", class: "btn primary" }, "存下");
    const go = async () => {
      if (!line.value.trim()) { line.focus(); return; }
      save.disabled = true;
      try {
        const r = await post("/api/actions/note/save", { body: line.value, kind: "idea" });
        if (input && input.value.trim() === line.value.trim()) { input.value = ""; input.dispatchEvent(new Event("input")); }
        close();
        saved("靈感已存", "pc", { note: r.id });
      } catch (e) { LoreShell.toast(e.message, { err: true }); save.disabled = false; }
    };
    save.addEventListener("click", go);
    line.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); go(); } });
    open("idea", head("記下靈感"), el("div", { class: "act-body" }, line), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), save));
    paint();
    line.focus();
  }

  // ── 記到 Chron / 加里程碑 (server: chronctx.rs): L-Chron parses the sentence (`/api/quick`) and shows
  // what it would write; nothing is saved before 存下 (the button, or him saying 好／對). L-Chron closed:
  // the server only writes its inbox and says so. ──
  const CH = { open: null, nudge: null, seen: "" };
  const YES = /^(好|好的|對|對的|可以|確定|存|存下|ok|okay|yes|yeah)[。.!！\s]*$/i;

  function chronInput(kind, text = "") {
    const title = kind === "milestone" ? "加里程碑" : "記到 Chron";
    const line = el("textarea", { class: "act-idea", rows: 3, "aria-label": title, placeholder: kind === "milestone" ? "例如：12 月底前寫完第三章（沒說期限就是無期限）" : "例如：今天讀了 20 頁、跑了 5 公里" }, text || document.getElementById("text")?.value.trim() || "");
    const go = el("button", { type: "button", class: "btn primary" }, "看看會記成什麼");
    const run = () => { if (!line.value.trim()) { line.focus(); return; } chronQuick(kind, line.value.trim()); };
    go.addEventListener("click", run);
    line.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); run(); } });
    open(kind === "milestone" ? "milestone" : "chron", head(title), el("div", { class: "act-body" }, line), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), go));
    paint();
    line.focus();
  }

  /** The sentence to L-Chron → its preview card, or the inbox note when it is closed. */
  async function chronQuick(kind, text, project) {
    const pk = kind === "milestone" ? "milestone" : "chron";
    const title = kind === "milestone" ? "加里程碑" : "記到 Chron";
    open(pk, head(title), el("div", { class: "act-wait" }, "L-Chron 整理中…"), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消")));
    paint();
    A.ctrl = new AbortController();
    const ctrl = A.ctrl;
    try {
      const run = () => post("/api/chron/quick", { text, kind, project }, ctrl.signal);
      const d = window.LoreEcho?.whileState ? await window.LoreEcho.whileState("noting", run) : await run();
      if (ctrl.signal.aborted) return;
      if (d.via === "inbox") { close(); window.LoreEcho?.say?.(d.message); LoreShell.toast(d.message); return; }
      chronPreview(kind, d);
    } catch (e) {
      if (e.name === "AbortError" || ctrl.signal.aborted) return;
      open(pk, head(title), el("div", { class: "act-err" }, e.message), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), el("button", { type: "button", class: "btn", onclick: () => chronQuick(kind, text, project) }, "再試一次")));
      paint();
    }
  }

  function chronPreview(kind, d) {
    const pv = structuredClone(d.preview);
    const st = { pid: pv.project, name: d.project_name || "" };
    const act = pv.action || {};
    const isMs = act.do === "milestone";
    const title = isMs ? "加里程碑" : "記到 Chron";
    const fields = {};
    const confirm = el("button", { type: "button", class: "btn primary" }, "存下");
    const draw = () => {
      const kids = [el("div", { class: "act-field" }, el("span", { class: "k" }, "專案"), el("span", { class: "set-name" }, st.name || st.pid || "（未指定）"))];
      const alts = (pv.alternatives || []).filter(([id]) => id !== st.pid);
      // unsure which project: the other likely ones are one click away
      if ((pv.confidence ?? 1) < 0.6 && alts.length) {
        kids.push(el("div", { class: "act-field fix-swap" }, el("span", { class: "k" }, "是哪一個專案？"),
          el("span", {}, alts.map(([id, n]) => el("button", { type: "button", class: "link-chip", onclick: () => { st.pid = id; st.name = n; redraw(); } }, n)))));
      }
      if (isMs) {
        const m = act.milestone;
        const none = el("input", { type: "checkbox", id: "ch-none" });
        const date = el("input", { type: "date", class: "set-input", "aria-label": "期限" });
        const dl = m.deadline;
        const rel = dl?.kind === "relative";
        if (dl?.kind === "date") date.value = dl.date;
        none.checked = !dl;
        date.disabled = none.checked;
        none.addEventListener("change", () => { date.disabled = none.checked; if (!none.checked && !date.value) date.focus(); });
        fields.title = el("input", { class: "set-input act-name", value: m.title, "aria-label": "里程碑" });
        fields.read = () => {
          m.title = fields.title.value.trim() || m.title;
          if (!rel) m.deadline = none.checked || !date.value ? null : { kind: "date", date: date.value };
          else if (none.checked) m.deadline = null;
        };
        kids.push(el("div", { class: "act-field" }, el("span", { class: "k" }, "里程碑"), fields.title));
        kids.push(rel
          ? el("div", { class: "act-field" }, el("span", { class: "k" }, "期限"), el("span", {}, `${dl.anchor} ${dl.offset_days >= 0 ? "+" : ""}${dl.offset_days} 天`), el("label", {}, none, " 無期限"))
          : el("div", { class: "act-field" }, el("span", { class: "k" }, "期限"), date, el("label", {}, none, " 無期限")));
      } else if (act.do === "entry") {
        const e = act.entry;
        fields.text = el("textarea", { class: "act-sum", rows: 3, "aria-label": "紀錄", spellcheck: "false" }, e.text);
        fields.read = () => { e.text = fields.text.value; };
        kids.push(el("div", { class: "act-field" }, el("span", { class: "k" }, "紀錄"), fields.text));
        kids.push(el("div", { class: "act-field" }, el("span", { class: "k" }, "日期"), el("span", {}, e.date + (e.time ? ` ${e.time.slice(0, 5)}` : ""))));
        const vals = Object.entries(e.values || {});
        if (vals.length) kids.push(el("div", { class: "act-field" }, el("span", { class: "k" }, "數值"), el("span", {}, vals.map(([k, v]) => `${k}：${Array.isArray(v) ? v.join("、") : v}`).join("　"))));
      } else {
        const vals = Object.entries(act.values || {});
        fields.read = () => {};
        kids.push(el("div", { class: "act-field" }, el("span", { class: "k" }, "數值"), el("span", {}, `${act.date}　` + vals.map(([k, v]) => `${k}：${Array.isArray(v) ? v.join("、") : v}`).join("　"))));
      }
      return el("div", { class: "act-body" }, ...kids);
    };
    const redraw = () => {
      fields.read?.();
      A.panel.querySelector(".act-body")?.replaceWith(draw());
      A.dirty = true;
      paint();
    };
    confirm.addEventListener("click", async () => {
      confirm.disabled = true;
      fields.read?.();
      try {
        const r = await post("/api/chron/commit", { preview: pv, project: st.pid });
        if (CH.open === confirm) CH.open = null;
        close();
        window.LoreEcho?.say?.(r.message);
        LoreShell.toast(r.message, { action: { label: "打開", run: () => fetch("/api/links/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ url: r.link }) }).catch(() => {}) } });
      } catch (e) { LoreShell.toast(e.message, { err: true }); confirm.disabled = false; }
    });
    CH.open = confirm;
    open(isMs ? "milestone" : "chron", head(title), draw(), foot(el("button", { type: "button", class: "btn", onclick: close }, "取消"), confirm));
    paint();
  }

  /** The sentence he just said, before it becomes a chat turn: 好／對 on a preview, the answer to a
   *  nudge from L-Chron, or 「記到 Chron」／「加里程碑」. True = handled here. */
  async function takeChron(text) {
    const t = text.trim();
    if (CH.open && A.panel && CH.open.isConnected) {
      if (YES.test(t)) { window.LoreEcho?.echoUser?.(t); CH.open.click(); return true; }
      return false;
    }
    if (CH.nudge) {
      const n = CH.nudge;
      CH.nudge = null;
      try {
        const r = await post("/api/lore/nudge/answer", { text: t });
        if (r.handled && n.app === "ch") {
          window.LoreEcho?.echoUser?.(t);
          if (r.via === "inbox") { window.LoreEcho?.say?.(r.message); LoreShell.toast(r.message); }
          else chronPreview("log", r);
          return true;
        }
      } catch (e) { LoreShell.toast(e.message, { err: true }); return true; }
      return false;
    }
    if (!/chron|里程碑|記到|記進/i.test(t)) return false;
    try {
      const r = await post("/api/chron/intent", { text: t });
      if (!r.kind) return false;
      window.LoreEcho?.echoUser?.(t);
      if (r.text) chronQuick(r.kind, r.text); else chronInput(r.kind);
      return true;
    } catch { return false; }
  }

  // L-Chron's question (POST /api/lore/nudge): shown in the line (and spoken when 朗讀回覆 is on); his next
  // sentence answers it (takeChron). Polled: a few seconds late is fine.
  async function pollNudge() {
    try {
      const r = await fetch("/api/lore/nudge");
      const { nudge } = await r.json();
      if (!nudge) { CH.nudge = null; return; }
      if (nudge.id === CH.seen) return;
      CH.seen = nudge.id;
      CH.nudge = nudge;
      window.LoreEcho?.show?.();
      window.LoreEcho?.say?.(nudge.text);
      if (window.LoreVoice?.wantsSpeech?.()) fetch("/api/voice/speak", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ text: nudge.text }) }).catch(() => {});
    } catch { /* the server is busy: next time */ }
  }
  setInterval(pollNudge, 10000);
  setTimeout(pollNudge, 1500);

  const TOOLS = { note: () => note(), doc: () => doc(), cards: () => cards(), idea, fix: () => fix(), chron: () => chronInput("log"), milestone: () => chronInput("milestone") };

  window.LoreEchoActions = {
    run(tool) {
      if (window.LoreEcho?.busy?.()) { LoreShell.toast("等這句回完"); return; }
      TOOLS[tool]?.();
    },
    /** Esc: closes an untouched preview (true = handled; an edited one stays). */
    escape() {
      if (!A.panel) return false;
      if (!A.dirty) close();
      return true;
    },
    close,
    takeChron,
    /** L-Chron's pending question (a nudge), if any. */
    nudge: () => CH.nudge,
    /** 「這張卡寫錯了」 in the chat (kbcards.js): the cards it may mean, [{id, title}]. */
    fix: (cards) => fix(cards),
    isOpen: () => !!A.panel,
    latexHtml,
  };
})();
