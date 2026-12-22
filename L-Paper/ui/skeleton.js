// 骨架: the skeleton-first draft (docs/long-paper.md §G, docs/skeleton-api.md).
//   left    sections with their progress
//   middle  the skeleton, always there: section → frame (a few paragraphs under one purpose) →
//           paragraph (what it says → points → text). Drag, Alt+↑↓, ＋ between, undo.
//   right   the margin: threads anchored to paragraphs, like review comments. The AI asks, the
//           author answers, the next question shows at once while the answer is folded into the
//           paragraph (its points grow in place).
// Edits are ops on stable ids, applied here first and then sent in order; the page never sends a
// whole skeleton. While something runs on the server the view is polled.
// Drawing: every draw builds the tree again, then `morph` keeps each node whose data did not
// change (leaves carry a signature). So a poll never touches the box being typed in (an IME
// composition survives), positions animate, and what just grew plays its highlight once.
//   PCSkeleton.open(paper)              the dialog (made on first use)
//   PCSkeleton.mount(root, { call })    into any element (the demo page); call(path, body) → View
const PCSkeleton = window.PCSkeleton = (() => {
  const h = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
  const ico = (name, label, fn, cls = "ico small") => {
    const b = h("button", cls);
    b.type = "button";
    b.setAttribute("aria-label", label);
    if (typeof icon === "function") b.append(icon(name));
    if (fn) b.onclick = (e) => { e.stopPropagation(); fn(e); };
    return b;
  };
  const btn = (label, fn, cls = "btn small") => { const b = h("button", cls, label); b.type = "button"; b.onclick = (e) => { e.stopPropagation(); fn(e); }; return b; };
  function toast(msg, opt = {}) {
    if (window.LoreShell?.toast) return LoreShell.toast(msg, opt);
    // without the shell (the demo page): the same toast, simply
    document.querySelector(".toast-stack")?.remove();
    const s = h("div", "toast-stack");
    const t = h("div", `toast${opt.err ? " err" : ""}`);
    t.append(h("span", "", msg));
    if (opt.action) t.append(btn(opt.action.label, () => { s.remove(); opt.action.run(); }, "toast-act"));
    s.append(t);
    document.body.append(s);
    setTimeout(() => s.remove(), opt.ms ?? 2600);
  }
  // asked through the shell, next to the button; the demo page has no shell and goes ahead
  const sure = async (at, lines, label) => (window.LoreShell?.ask ? !!(await LoreShell.ask(at, lines, [{ label: "取消", value: null }, { label, value: true, danger: true, primary: true }])) : true);

  // IME: WebKit (the desktop app) ends the composition before the Enter that picks a candidate, so that
  // keydown has isComposing false; keyCode 229 or a composition that ended a moment ago still mark it
  let imeEnd = 0;
  document.addEventListener("compositionend", () => (imeEnd = performance.now()), true);
  const composing = (e) => e.isComposing || e.keyCode === 229 || performance.now() - imeEnd < 80;
  const STATES = ["outline", "points", "text", "done"];
  const KINDS = [["figure", "圖"], ["flow", "流程圖"], ["table", "表"], ["equation", "公式"], ["algorithm", "偽代碼"], ["finding", "發現"]];
  const TARGET_OF = { table: "table", figure: "figure", flow: "figure", equation: "equation" };
  const THREAD_ZH = { conflict: "不一致", choice: "取捨", missing: "要補", audit: "審稿", note: "你說", edit: "修補", refine: "細修", verify: "核查" };
  const BUSY_ZH = { fill: "整理中", write: "寫作中", refine: "細修中", repair: "修補中", verify: "核查中" };
  const VERDICT_ZH = { supported: "支持", partial: "部分支持", unsupported: "未提及／不支持", insufficient: "資料不足" };
  const PRESETS = [["wording", "用字"], ["style", "我的風格"], ["check", "檢查"]];
  const SEC_ZH = { introduction: "前言", related: "相關研究", methods: "方法", results: "結果", discussion: "討論", conclusion: "結論" };
  const ASKED = ["conflict", "choice", "missing", "audit"];
  const STALE = "有新的回答還沒寫進文字"; // the server's mark on a text older than an answer (plan.rs STALE_TEXT)
  const isStaleOrFailed = (p) =>
    (p.problems ?? []).some((x) => x === STALE || x.startsWith("寫作失敗"))
    || p.busy === "failed"
    || (!(p.text ?? "").trim() && (p.problems ?? []).length > 0);

  const fresh = () => ({
    root: null, call: null, view: null, err: null,
    tab: "skeleton",            // inventory | skeleton | refs | style
    hints: true,                // the hint layer (roles, links, jumps)
    active: null,               // the thread the author opened (else view.next)
    openThreads: new Set(),     // finished threads shown in full, open jump notes, open RAG details
    folded: new Set(),          // collapsed frames, sections, or paragraphs
    depth: "steps",             // "sections" | "paras" | "steps" | "prose"
    drawer: null,               // { paraId, pointKey, tab: "evidence"|"floats"|"threads"|"links"|"prose" }
    invAddKind: null,           // kind currently expanded for quick-add in 素材 tab
    editing: null,              // { id, field }
    drafts: {},                 // unsent text by key
    noteAt: null,               // anchor of the note being written
    moved: new Set(),           // paragraphs added or moved here (they show the reason line)
    grew: new Set(),            // keys that just appeared (one highlight)
    rose: new Set(),            // frames that just firmed up or had their last question answered
    inflight: 0, chain: Promise.resolve(), seq: 0, tmp: 0, poll: null, drag: null, style: null, inline: false,
    pendingCommit: null, redrawing: false, ro: null, jobSince: null, clock: null,
    cancelled: false, ac: null, pregenTriggeredForPlan: false, figTick: 0,
    refs: new Map(),            // key → ref object from /api/refs
    refsList: [],               // all workspace refs
    purposes: {},               // key → paper citation purpose
    refsTick: 0,
    citeMode: "numbered",       // "numbered" ([1]) | "author-year" ((Chen et al., 2020))
    refFilter: { q: "", mode: "all" }, // all | used | unused | missing
    highlightRef: null,         // key to highlight in 文獻 tab
  });
  let S = fresh();

  const modelOf = (step) => {
    const m = typeof PCDraft !== "undefined" && PCDraft.stepModel ? PCDraft.stepModel(step) : "";
    return m ? { model: m } : {};
  };
  const paperId = () => (typeof state !== "undefined" && state?.paper?.name) || new URLSearchParams(location.search).get("paper") || "";
  const figUrl = (file, v) => {
    const id = paperId();
    if (!id || !file) return "";
    return `/api/papers/${encodeURIComponent(id)}/figure?path=${encodeURIComponent(file)}&w=512${v ? `&v=${v}` : ""}`;
  };

  // ── references & paper-format citation numbering ───────
  async function loadRefs() {
    if (typeof api !== "function") return;
    try {
      const id = paperId();
      const [lib, cit] = await Promise.all([
        api("/api/refs").catch(() => null),
        id ? api(`/api/papers/${encodeURIComponent(id)}/citations`).catch(() => null) : Promise.resolve(null),
      ]);
      if (lib?.refs) {
        S.refsList = lib.refs;
        S.refs = new Map(lib.refs.map((r) => [r.key, r]));
      }
      if (cit?.purposes) S.purposes = cit.purposes;
      S.refsTick++;
      draw();
    } catch { /* demo page without /api/refs */ }
  }

  const cleanBib = (s) => (window.PCTex?.cleanBibMarkup ? PCTex.cleanBibMarkup(s) : String(s ?? ""));

  /** Extract cite keys appearing in LaTeX prose (`\cite{a,b}`). */
  function extractCiteKeys(text) {
    const out = [];
    const re = /\\cite[tp]?\{([^}]*)\}/g;
    for (let m; (m = re.exec(text || "")); ) {
      for (const k of m[1].split(",").map((x) => x.trim()).filter(Boolean)) out.push(k);
    }
    return out;
  }

  /** Build paper-order citation numbering and per-key paragraph occurrences across the skeleton. */
  function buildCiteIndex(v = S.view) {
    const numOf = new Map();     // key → 1-based paper number
    const order = [];            // keys in appearance order
    const usedIn = new Map();    // key → [{ id, n }]
    let pn = 0;
    for (const p of paras(v)) {
      pn++;
      const keys = [];
      for (const k of p.cites ?? []) if (k && !keys.includes(k)) keys.push(k);
      for (const k of extractCiteKeys(p.text)) if (k && !keys.includes(k)) keys.push(k);
      for (const k of keys) {
        if (!numOf.has(k)) {
          order.push(k);
          numOf.set(k, order.length);
        }
        if (!usedIn.has(k)) usedIn.set(k, []);
        usedIn.get(k).push({ id: p.id, n: pn });
      }
    }
    const missing = order.filter((k) => S.refs.size > 0 && !S.refs.has(k));
    return { numOf, order, usedIn, missing };
  }

  function formatCiteText(key, idx, cmd = "cite") {
    const r = S.refs.get(key);
    const n = idx.numOf.get(key);
    if (S.citeMode === "author-year") {
      if (r && (r.authors || r.year)) {
        const ay = [r.authors, r.year].filter(Boolean).join(cmd === "citet" ? " (" : ", ");
        return cmd === "citet" ? `${ay}${r.year ? ")" : ""}` : `(${ay})`;
      }
      return `(${key})`;
    }
    return n != null ? `[${n}]` : `[${key}]`;
  }

  function citeTooltip(key, idx) {
    const r = S.refs.get(key);
    const n = idx.numOf.get(key);
    const prefix = n != null ? `[${n}] ` : "";
    if (!r) return `${prefix}${key}（文獻庫找不到此篇）`;
    const meta = [r.authors, r.year, cleanBib(r.venue)].filter(Boolean).join(" · ");
    const title = cleanBib(r.title);
    return `${prefix}${meta}${title ? ` — ${title}` : ""}  [${key}]`;
  }

  async function openRefPdf(key) {
    if (typeof api !== "function") return;
    try { await api(`/api/refs/${encodeURIComponent(key)}/open`, {}); }
    catch (e) { toast(e.message, { err: true, ms: 4000 }); }
  }

  function triggerVerify(anchor, refKey, claim = "") {
    if (working()) { toast("目前有工作在進行，請稍候"); return; }
    const p = find(anchor)?.para;
    if (p) p.busy = "verify";
    S.tab = "skeleton";
    draw();
    post("/verify", { anchor, ref_key: refKey, claim }, "引文核查").then((v) => {
      const vt = (v?.threads ?? []).slice().reverse().find((t) => t.kind === "verify" && t.anchor === anchor);
      if (vt) { S.openThreads.add(vt.id); draw(); reveal(vt.id); }
    });
  }

  function closePopovers() {
    document.querySelectorAll(".sk-refpop, .sk-citepick, .sk-selbar").forEach((n) => n.remove());
  }

  function showSelectionBar() {
    document.querySelectorAll(".sk-selbar").forEach((n) => n.remove());
    if (!S.root || S.tab !== "skeleton" || S.editing || S.drag) return;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return;
    const text = sel.toString().replace(/\s+/g, " ").trim();
    if (text.length < 2) return;
    const range = sel.getRangeAt(0);
    const anc = range.commonAncestorContainer;
    const el = anc.nodeType === 1 ? anc : anc.parentElement;
    if (!el || !S.root.contains(el) || el.closest("textarea, input, .sk-thread, .sk-refpop, .sk-citepick, .sk-selbar")) return;
    const paraEl = el.closest(".sk-para");
    if (!paraEl) return;
    const paraId = paraEl.dataset.id;
    const p = find(paraId)?.para;
    if (!paraId || !p || paraId.startsWith("tmp")) return;

    // Detect citations inside the highlighted range first, else fall back to all citations on this paragraph
    const inSel = [];
    for (const node of paraEl.querySelectorAll("[data-cite-key]")) {
      try {
        if (range.intersectsNode(node) && !inSel.includes(node.dataset.citeKey)) inSel.push(node.dataset.citeKey);
      } catch { /* ignore */ }
    }
    const paraCites = [];
    for (const k of p.cites ?? []) if (k && !paraCites.includes(k)) paraCites.push(k);
    for (const k of extractCiteKeys(p.text)) if (k && !paraCites.includes(k)) paraCites.push(k);
    const citeCandidates = inSel.length ? inSel : paraCites;
    const idx = buildCiteIndex();

    const rect = range.getBoundingClientRect();
    if (!rect.width && !rect.height) return;

    const bar = h("div", "sk-selbar");
    bar.onmousedown = (e) => e.preventDefault(); // keep browser selection visible while clicking

    const snippet = text.length > 160 ? `${text.slice(0, 160)}…` : text;
    const askSuggest = btn("給建議", () => {
      bar.remove();
      sel.removeAllRanges();
      if (working()) { toast("目前有工作在進行，請稍候"); return; }
      p.busy = "fill";
      draw();
      post("/note", { anchor: paraId, text: `針對這段文字「${snippet}」：請給修改建議，並確認表達是否精準。` }, "給建議").then((v) => {
        const nt = (v?.threads ?? []).slice().reverse().find((t) => t.anchor === paraId && (t.kind === "note" || t.kind === "verify"));
        if (nt) { S.openThreads.add(nt.id); draw(); reveal(nt.id); }
      });
    }, "btn small");
    askSuggest.disabled = working();

    bar.append(askSuggest);

    if (citeCandidates.length) {
      const verifyBtn = btn(
        inSel.length === 1 ? `核查 ${formatCiteText(inSel[0], idx)}` : "核查引文",
        (e) => {
          if (citeCandidates.length === 1) {
            bar.remove();
            sel.removeAllRanges();
            triggerVerify(paraId, citeCandidates[0], text);
          } else {
            menu(e.currentTarget, citeCandidates.map((k) => {
              const r = S.refs.get(k);
              const lbl = `${formatCiteText(k, idx)} ${r ? `${r.authors || k}${r.year ? ` (${r.year})` : ""}` : k}`;
              return [lbl, () => { bar.remove(); sel.removeAllRanges(); triggerVerify(paraId, k, text); }];
            }));
          }
        },
        "ghost small sk-sel-verify",
      );
      verifyBtn.disabled = working();
      bar.append(verifyBtn);
    }

    if (window.LoreSelection) {
      const snap = gatherFrom(paraEl, paraId, p, text, el);
      const echoBtn = btn("交給 Echo", () => {
        S.echoPending = snap;
        try {
          if (typeof PCWrite !== "undefined" && PCWrite.sendSelection) PCWrite.sendSelection();
          else LoreSelection.send();
        } finally {
          S.echoPending = null;
        }
        bar.remove();
      }, "ghost small");
      bar.append(echoBtn);
    }

    (S.root.closest("dialog") ?? document.body).append(bar);
    const bw = bar.offsetWidth || 220;
    const bh = bar.offsetHeight || 34;
    const left = Math.max(8, Math.min(rect.left + rect.width / 2 - bw / 2, innerWidth - bw - 8));
    const top = rect.top - bh - 8 > 8 ? rect.top - bh - 8 : rect.bottom + 8;
    bar.style.left = `${left}px`;
    bar.style.top = `${top}px`;
  }

  function placePopover(pop, at) {
    (S.root?.closest("dialog") ?? document.body).append(pop);
    const r = at.getBoundingClientRect();
    const pw = pop.offsetWidth || 360;
    const ph = pop.offsetHeight || 220;
    const left = Math.max(8, Math.min(r.left, innerWidth - pw - 12));
    const top = r.bottom + ph + 12 < innerHeight ? r.bottom + 6 : Math.max(8, r.top - ph - 6);
    pop.style.left = `${left}px`;
    pop.style.top = `${top}px`;
    setTimeout(() => addEventListener("pointerdown", function off(e) {
      if (!pop.contains(e.target) && !at.contains(e.target)) { pop.remove(); removeEventListener("pointerdown", off, true); }
    }, true));
  }

  function openRefPopover(at, key, paraId, idx) {
    closePopovers();
    const r = S.refs.get(key);
    const n = idx.numOf.get(key);
    const purpose = S.purposes[key] || "";
    const pop = h("div", "sk-refpop");
    const top = h("div", "sk-refpop-head");
    if (n != null) top.append(h("span", "sk-refpop-num", `[${n}]`));
    top.append(h("span", "sk-refpop-key mono", key));
    if (!r && S.refs.size > 0) top.append(h("span", "sk-refpop-miss", "未建檔"));
    top.append(h("span", "sk-grow"), ico("x", "關閉", () => pop.remove(), "ico tiny"));
    pop.append(top);
    if (r) {
      const bibLine = h("p", "sk-refpop-bib");
      if (r.authors) bibLine.append(h("b", "", r.authors), r.year ? ` (${r.year}). ` : ". ");
      if (r.title) bibLine.append(cleanBib(r.title), ". ");
      if (r.venue) bibLine.append(h("em", "", cleanBib(r.venue)), ".");
      pop.append(bibLine);
      if (purpose) pop.append(h("p", "sk-refpop-note", `本篇用途：${purpose}`));
      if (r.one_liner) pop.append(h("p", "sk-refpop-note", cleanBib(r.one_liner)));
      else if (r.summary) pop.append(h("p", "sk-refpop-note", cleanBib(r.summary).slice(0, 220)));
    } else {
      pop.append(h("p", "sk-refpop-note", "文獻庫（library.bib）中找不到這筆 key，可能是拼錯或尚未匯入。"));
    }
    const acts = h("div", "sk-refpop-acts");
    if (paraId) {
      acts.append(btn("核查是否支持本段", () => { pop.remove(); triggerVerify(paraId, key); }, "btn small"));
    }
    if (r?.pdf_found) {
      acts.append(btn("開 PDF", () => { pop.remove(); openRefPdf(key); }, "ghost small"));
    }
    if (r?.doi) {
      const a = h("a", "ghost small sk-refpop-link", "DOI");
      a.href = r.doi.startsWith("http") ? r.doi : `https://doi.org/${r.doi}`;
      a.target = "_blank";
      a.rel = "noopener";
      acts.append(a);
    }
    acts.append(btn("文獻表", () => { pop.remove(); S.highlightRef = key; S.tab = "refs"; draw(); }, "ghost small"));
    if (paraId) {
      const p = find(paraId)?.para;
      if (p && (p.cites ?? []).includes(key)) {
        acts.append(btn("移除", () => {
          pop.remove();
          op({ op: "edit", id: paraId, fields: { cites: p.cites.filter((x) => x !== key) } });
        }, "ghost small sk-danger"));
      }
    }
    pop.append(acts);
    placePopover(pop, at);
  }

  function openCitePicker(at, paraId) {
    closePopovers();
    const p = find(paraId)?.para;
    if (!p) return;
    const pop = h("div", "sk-citepick");
    const inp = h("input", "sk-input");
    inp.type = "search";
    inp.placeholder = "搜尋作者、年份、期刊、標題或 key…";
    const list = h("div", "sk-citepick-list");
    const renderList = () => {
      list.replaceChildren();
      const q = inp.value.trim().toLowerCase();
      const cur = new Set(find(paraId)?.para?.cites ?? []);
      const ranked = [...S.refsList].sort((a, b) => {
        const ap = S.purposes[a.key] ? 0 : 1;
        const bp = S.purposes[b.key] ? 0 : 1;
        return ap - bp || (b.year || "").localeCompare(a.year || "");
      });
      const shown = ranked.filter((r) => {
        if (!q) return true;
        const hay = `${r.key} ${r.authors} ${r.year} ${cleanBib(r.venue)} ${cleanBib(r.title)} ${cleanBib(r.one_liner)} ${S.purposes[r.key] || ""}`.toLowerCase();
        return q.split(/\s+/).every((w) => hay.includes(w));
      }).slice(0, 40);
      if (!shown.length) { list.append(h("p", "sk-citepick-empty", S.refsList.length ? "沒有符合的文獻" : "文獻庫是空的")); return; }
      for (const r of shown) {
        const on = cur.has(r.key);
        const row = h("button", `sk-citepick-row${on ? " on" : ""}`);
        row.type = "button";
        const head = h("div", "sk-citepick-top");
        head.append(h("span", "sk-citepick-auth", `${r.authors || r.key}${r.year ? ` (${r.year})` : ""}`));
        if (r.venue) head.append(h("span", "sk-citepick-venue", cleanBib(r.venue)));
        if (on) head.append(h("span", "sk-citepick-on", "已引用"));
        row.append(head, h("div", "sk-citepick-title", cleanBib(r.title) || r.key));
        row.onclick = (e) => {
          e.stopPropagation();
          const now = find(paraId)?.para?.cites ?? [];
          const next = on ? now.filter((k) => k !== r.key) : [...now, r.key];
          op({ op: "edit", id: paraId, fields: { cites: next } });
          renderList();
        };
        list.append(row);
      }
    };
    inp.oninput = renderList;
    inp.onkeydown = (e) => { e.stopPropagation(); if (e.key === "Escape") pop.remove(); };
    pop.append(inp, list);
    renderList();
    placePopover(pop, at);
    inp.focus();
  }

  function citeChipNode(key, idx, paraId, cmd = "cite") {
    const missing = S.refs.size > 0 && !S.refs.has(key);
    const b = h("button", `sk-cite${missing ? " sk-cite-miss" : ""}`, formatCiteText(key, idx, cmd));
    b.type = "button";
    b.dataset.citeKey = key;
    b.title = citeTooltip(key, idx);
    b.onclick = (e) => { e.stopPropagation(); openRefPopover(b, key, paraId, idx); };
    return b;
  }
  function floatCardData(label) {
    const inv = (S.view?.inventory ?? []).find((x) => x.label === label);
    const info = typeof PCDraft !== "undefined" && PCDraft.floatInfo ? PCDraft.floatInfo(label) : null;
    const tool = inv?.tool || info?.tool || (inv?.kind === "flow" ? "flow" : "");
    const title = inv?.title || info?.title || "";
    const caption = info?.caption || inv?.note || info?.supports || "";
    const file = info?.file || "";
    const v = info?.v || S.figTick || 0;
    return { label, tool, title, caption, file, v };
  }
  function triggerMakeFloat(label, tool, file) {
    if (typeof PCDraft === "undefined" || !PCDraft.makeFloat) return;
    Promise.resolve(PCDraft.makeFloat(label, tool, file)).then((r) => {
      if (r) { S.figTick++; draw(); }
    });
  }
  function floatCardNode(label) {
    const d = floatCardData(label);
    const card = h("div", "sk-fig-card");
    const url = figUrl(d.file, d.v);
    if (url) {
      const img = h("img", "sk-fig-thumb");
      img.src = url;
      img.alt = d.title || label;
      img.loading = "lazy";
      img.onerror = () => img.remove();
      card.append(img);
    }
    const info = h("div", "sk-fig-info");
    const top = h("div", "sk-fig-top");
    top.append(h("span", "sk-ref", label));
    if (d.title) top.append(h("span", "sk-fig-title", d.title));
    info.append(top);
    if (d.caption && d.caption !== d.title) {
      const cap = h("div", "sk-fig-cap", d.caption);
      cap.title = d.caption;
      info.append(cap);
    }
    card.append(info);
    if (d.tool === "flow" || d.tool === "plot") {
      const lbl = d.tool === "flow" ? "畫流程圖" : "繪圖";
      const b = btn(lbl, () => triggerMakeFloat(label, d.tool, d.file), "ghost small sk-fig-btn");
      if (d.file) b.title = d.tool === "flow" ? "編輯流程圖" : "編輯圖表";
      card.append(b);
    }
    return card;
  }

  // ── the view ─────────────────────────────────────────
  const paras = (v = S.view) => (v?.sections ?? []).flatMap((s) => s.blocks.flatMap((b) => b.paras));
  const blocks = (v = S.view) => (v?.sections ?? []).flatMap((s) => s.blocks);
  const levelOf = (b) => (b.paras.length ? STATES[Math.min(...b.paras.map((p) => STATES.indexOf(p.state)))] : "outline");
  function find(id, v = S.view) {
    for (const s of v?.sections ?? []) {
      if (s.id === id) return { section: s };
      for (const [bi, b] of s.blocks.entries()) {
        if (b.id === id) return { section: s, block: b, at: bi };
        for (const [pi, p] of b.paras.entries()) if (p.id === id) return { section: s, block: b, para: p, at: pi };
      }
    }
    return null;
  }
  const thread = (id) => S.view?.threads.find((t) => t.id === id);
  const threadsAt = (id) => (S.view?.threads ?? []).filter((t) => t.anchor === id);
  const isOpenQ = (t) => !!t && t.status === "open" && ASKED.includes(t.kind);
  const nextThread = () => {
    const ts = S.view?.threads ?? [];
    return (isOpenQ(thread(S.active)) && S.active) || (isOpenQ(thread(S.view.next)) && S.view.next) || ts.find(isOpenQ)?.id || null;
  };
  /** Questions still open in a frame (on it or on its paragraphs). */
  const openIn = (b, v = S.view) => { const ids = new Set([b.id, ...b.paras.map((p) => p.id)]); return (v?.threads ?? []).filter((t) => isOpenQ(t) && ids.has(t.anchor)).length; };
  // a job that failed stays in the view with its error until the next action: nothing to wait for
  const working = () => !!S.view && ((!!S.view.job && !S.view.job.error) || paras().some((p) => p.busy && p.busy !== "failed") || S.view.threads.some((t) => t.status === "answered"));

  function setView(v, force) {
    if (!v || typeof v !== "object") return;
    const old = S.view;
    if (!force && old && v.rev <= old.rev) return; // nothing new: the page stays as it is
    if (old?.exists && v.exists) {
      const before = new Map(paras(old).map((p) => [p.id, p]));
      for (const p of paras(v)) {
        const o = before.get(p.id);
        if (!o) continue;
        const had = new Set(o.points.map((x) => x.text));
        p.points.forEach((x) => { if (!had.has(x.text)) S.grew.add(`pt:${p.id}:${x.text}`); });
        if (!o.text && p.text) S.grew.add(`tx:${p.id}`);
      }
      const was = new Map(blocks(old).map((b) => [b.id, [STATES.indexOf(levelOf(b)), openIn(b, old)]]));
      for (const b of blocks(v)) {
        const w = was.get(b.id);
        if (w && (STATES.indexOf(levelOf(b)) > w[0] || (w[1] > 0 && openIn(b, v) === 0))) S.rose.add(b.id);
      }
    }
    // the skeleton has just been made (planned, planned again, or converted): show it
    if (v.exists && old && (!old.exists || (old.job && !v.job && (old.job.kind === "plan" || old.job.kind === "convert")))) {
      S.tab = "skeleton";
      S.pregenTriggeredForPlan = false;
    }
    if (v.job && !v.job.error) S.jobSince ??= Date.now(); else S.jobSince = null;
    if (v.job?.error && v.job.error !== old?.job?.error) toast(v.job.error, { err: true });
    S.view = v;
    if (!working()) S.cancelled = false;
    if (!v.exists && S.tab !== "inventory") S.tab = "inventory";
    draw();
    watch();
    maybePregen(v);
  }

  function readyForPregen(v = S.view) {
    if (!v?.exists) return [];
    const blocked = new Set();
    for (const t of v.threads ?? []) {
      if (t.status === "open" || t.status === "answered") blocked.add(t.anchor);
    }
    const out = [];
    for (const s of v.sections ?? []) {
      for (const b of s.blocks ?? []) {
        if (blocked.has(b.id)) continue;
        for (const p of b.paras ?? []) {
          if (
            p.state !== "text" && p.state !== "done" &&
            !(p.text ?? "").trim() && !p.busy &&
            !(p.pending ?? []).length &&
            ((p.say ?? "").trim() || (p.points ?? []).length) &&
            !blocked.has(p.id)
          ) out.push(p);
        }
      }
    }
    return out;
  }

  function maybePregen(v = S.view) {
    if (!v?.exists || S.pregenTriggeredForPlan || S.cancelled || S.inflight || working()) return;
    if (!(v.threads ?? []).some(isOpenQ)) return;
    if (!readyForPregen(v).length) return;
    S.pregenTriggeredForPlan = true;
    S.inflight++;
    S.seq++;
    const p = S.chain.then(() => S.call("/pregen", { ...modelOf("write") }));
    S.chain = p.then(() => {}, () => {});
    p.then(
      (nv) => { S.inflight--; if (!S.inflight && nv) setView(nv, true); },
      () => { S.inflight--; },
    );
  }

  function cancelJob() {
    S.cancelled = true;
    clearTimeout(S.poll);
    S.ac?.abort();
    S.ac = null;
    draw();
    S.call("/cancel", {})
      .then(() => S.call(""))
      .then((v) => { if (v) setView(v, true); }, () => {});
  }

  function resumeWatch() {
    S.cancelled = false;
    draw();
    S.call("").then((v) => setView(v, true), () => {});
  }

  function watch() {
    clearTimeout(S.poll);
    if (S.cancelled || !working() || !S.root?.isConnected) return;
    S.poll = setTimeout(async () => {
      const seq = S.seq;
      if (!S.cancelled && !S.inflight && !S.drag) {
        try {
          S.ac?.abort();
          const ac = new AbortController();
          S.ac = ac;
          const v = await S.call("", undefined, { signal: ac.signal });
          if (S.ac === ac) S.ac = null;
          // something was done here meanwhile: that answer is on its way, this one is old
          if (!S.cancelled && seq === S.seq && !S.inflight && !S.drag) { setView(v); }
        } catch { /* next time or aborted */ }
      }
      watch();
    }, 800);
  }

  /** Send in order. The view that comes back is shown once nothing else is on its way. */
  function post(path, body, label) {
    S.cancelled = false;
    S.inflight++;
    S.seq++;
    const p = S.chain.then(() => S.call(path, body ?? {}));
    S.chain = p.then(() => {}, () => {});
    return p.then(
      (v) => { S.inflight--; if (!S.inflight) setView(v, true); return v; },
      (e) => {
        S.inflight--;
        toast(label ? `${label}：${e.message}` : e.message, { err: true });
        if (!S.inflight) S.call("").then((v) => setView(v, true), () => {});
        return null;
      },
    );
  }

  // ── ops: here first, then the server ─────────────────
  function local(o) {
    const v = S.view;
    if (o.op === "edit") {
      const f = find(o.id);
      Object.assign(f?.para ?? f?.block ?? {}, o.fields);
      if (f?.para) f.para.touched = true;
    } else if (o.op === "reason") { const p = find(o.id)?.para; if (p) p.reason = o.reason; }
    else if (o.op === "done") { const p = find(o.id)?.para; if (p && p.text) p.state = o.done ? "done" : "text"; }
    else if (o.op === "remove") {
      const f = find(o.id);
      if (f?.para) f.block.paras.splice(f.at, 1);
      else if (f?.block) f.section.blocks.splice(f.at, 1);
    } else if (o.op === "move") {
      const f = find(o.id);
      const to = find(o.to);
      if (!f || !to) return;
      if (f.para && to.block) {
        f.block.paras.splice(f.at, 1);
        to.block.paras.splice(Math.min(o.at, to.block.paras.length), 0, f.para);
        f.para.touched = true;
        S.moved.add(o.id);
      } else if (f.block && !f.para && to.section) {
        f.section.blocks.splice(f.at, 1);
        to.section.blocks.splice(Math.min(o.at, to.section.blocks.length), 0, f.block);
      }
    } else if (o.op === "add_para") {
      const b = find(o.block)?.block;
      b?.paras.splice(o.at, 0, { id: o.tmp, kind: "", say: "", points: [], link_prev: "", link_next: "", jump: null, floats: [], cites: [], sources: [], pending: [], text: "", state: "outline", busy: null, problems: [], reason: "", touched: true });
    } else if (o.op === "add_block") {
      const s = find(o.section)?.section;
      s?.blocks.splice(o.at, 0, { id: o.tmp, title: "", purpose: "", of: null, paras: [] });
    }
    v.dirty = true;
    v.can_undo = true;
  }

  /** Apply an op here and send it. What moves glides to its new place. */
  function op(o) {
    const first = rects();
    if (o.op !== "undo") local(o);
    draw();
    glide(first);
    const { tmp, ...wire } = o;
    return post("/ops", { ops: [wire] });
  }

  async function add(kind, where) {
    const tmp = `tmp${++S.tmp}`;
    const f = kind === "para" ? "say" : "title";
    const o = kind === "para" ? { op: "add_para", block: where.block, at: where.at, say: "", reason: "", tmp } : { op: "add_block", section: where.section, at: where.at, title: "", of: null, tmp };
    S.editing = { id: tmp, field: f };
    if (kind === "para") S.moved.add(tmp);
    const v = await op(o);
    if (!v) return;
    // the server's id for it: the one now at that place
    const real = kind === "para" ? find(where.block, v)?.block?.paras[where.at]?.id : find(where.section, v)?.section?.blocks[where.at]?.id;
    if (!real) return;
    if (kind === "para") { S.moved.delete(tmp); S.moved.add(real); }
    if (S.pendingCommit?.id === tmp) { const c = S.pendingCommit; S.pendingCommit = null; if (c.value) op({ op: "edit", id: real, fields: { [f]: c.value } }); else draw(); return; }
    if (S.editing?.id === tmp) {
      const typed = S.drafts[`${f}:${tmp}`];
      S.editing = { id: real, field: f };
      if (typed != null) { S.drafts[`${f}:${real}`] = typed; delete S.drafts[`${f}:${tmp}`]; }
    }
    draw();
  }

  function commit(id, field, value) {
    delete S.drafts[`${field}:${id}`];
    if (S.editing?.id === id && S.editing.field === field) S.editing = null;
    value = value.trim();
    const f = find(id);
    const obj = f?.para ?? f?.block;
    if (!obj) { draw(); return; }
    if (id.startsWith("tmp")) { S.pendingCommit = { id, value }; obj[field] = value; draw(); return; }
    if (value === (obj[field] ?? "")) { draw(); return; }
    op(field === "reason" ? { op: "reason", id, reason: value } : { op: "edit", id, fields: { [field]: value } });
  }

  function remove(id) {
    const f = find(id);
    if (!f) return;
    op({ op: "remove", id });
    toast(f.para ? "已刪除段落" : "已刪除框", { action: { label: "復原", run: () => op({ op: "undo" }) }, ms: 6000 });
  }

  function shift(id, d) {
    const f = find(id);
    if (!f) return;
    if (f.para) {
      const all = blocks();
      const bi = all.indexOf(f.block);
      if (f.at + d >= 0 && f.at + d < f.block.paras.length) op({ op: "move", id, to: f.block.id, at: f.at + d });
      else if (all[bi + d]) op({ op: "move", id, to: all[bi + d].id, at: d < 0 ? all[bi + d].paras.length : 0 });
    } else if (f.block) {
      const secs = S.view.sections;
      const si = secs.indexOf(f.section);
      if (f.at + d >= 0 && f.at + d < f.section.blocks.length) op({ op: "move", id, to: f.section.id, at: f.at + d });
      else if (secs[si + d]) op({ op: "move", id, to: secs[si + d].id, at: d < 0 ? secs[si + d].blocks.length : 0 });
    }
    S.root.querySelector(`.sk-canvas [data-id="${id}"]`)?.focus({ preventScroll: true });
  }

  // ── motion ───────────────────────────────────────────
  const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
  const rects = () => new Map([...(S.root?.querySelectorAll(".sk-canvas [data-id]") ?? [])].map((n) => [n.dataset.id, n.getBoundingClientRect()]));
  function glide(first) {
    if (calm()) return;
    S.root.querySelectorAll(".sk-canvas [data-id]").forEach((n) => {
      const a = first.get(n.dataset.id);
      if (!a) { n.animate([{ opacity: 0, transform: "scale(.98)" }, { opacity: 1, transform: "none" }], { duration: 180, easing: "ease-out" }); return; }
      const dy = a.top - n.getBoundingClientRect().top;
      if (Math.abs(dy) > 1) n.animate([{ transform: `translateY(${dy}px)` }, { transform: "none" }], { duration: 200, easing: "cubic-bezier(.2,.8,.2,1)" });
    });
  }
  /** A frame that just firmed up: one ring, and its mark pops. */
  function settle() {
    for (const id of S.rose) {
      const n = S.root.querySelector(`.sk-block[data-id="${id}"]`);
      if (!n || calm()) continue;
      n.animate([{ boxShadow: "0 0 0 0 var(--accent-soft)" }, { boxShadow: "0 0 0 7px var(--accent-soft)", offset: 0.4 }, { boxShadow: "0 0 0 0 transparent" }], { duration: 800, easing: "ease-out" });
      n.querySelector(".sk-level")?.animate([{ transform: "scale(.4)" }, { transform: "scale(1.25)", offset: 0.6 }, { transform: "none" }], { duration: 480, easing: "ease-out" });
    }
    S.rose.clear();
  }

  // ── keyed drawing ────────────────────────────────────
  /** A leaf: reused as it is while its signature stays the same. */
  const leaf = (node, key, sig) => { node.dataset.mk = key; node.__sig = typeof sig === "string" ? sig : JSON.stringify(sig); return node; };
  /** A container: its keyed children are matched one by one. */
  const group = (node, key) => { node.dataset.mk = key; return node; };
  function morph(old, neu) {
    for (const a of [...old.attributes]) if (a.name !== "style" && !neu.hasAttribute(a.name)) old.removeAttribute(a.name);
    for (const a of [...neu.attributes]) if (a.name !== "style" && old.getAttribute(a.name) !== a.value) old.setAttribute(a.name, a.value);
    const have = new Map([...old.children].map((c) => [c.dataset.mk, c]));
    let ref = old.firstElementChild;
    for (const n of [...neu.children]) {
      const o = have.get(n.dataset.mk);
      let use = n;
      if (o && o.tagName === n.tagName && (o.__sig === undefined) === (n.__sig === undefined)) {
        have.delete(n.dataset.mk);
        if (n.__sig === undefined) { morph(o, n); use = o; }
        else if (o.__sig === n.__sig) use = o;
        else { if (o === ref) ref = o.nextElementSibling; o.remove(); }
      }
      if (use === ref) ref = ref.nextElementSibling;
      else old.insertBefore(use, ref);
    }
    have.forEach((c) => c.remove());
  }

  // ── text ─────────────────────────────────────────────
  /** LaTeX prose as it reads: refs and cites in paper format (clickable), math through KaTeX. */
  function prose(src, paraId, idx) {
    const out = document.createDocumentFragment();
    const re = /\$([^$]+)\$|\\(ref|cite[tp]?|eqref)\{([^}]*)\}|\\pending\{([^}]*)\}\{([^}]*)\}|\\(?:emph|textit|textbf)\{([^}]*)\}|\\([%&#_$])|~/g;
    let at = 0;
    for (let m; (m = re.exec(src)); ) {
      if (m.index > at) out.append(src.slice(at, m.index));
      at = re.lastIndex;
      if (m[1] != null) {
        const s = h("span", "sk-math");
        if (window.katex) { try { katex.render(m[1], s, { throwOnError: false }); } catch { s.textContent = m[1]; } } else s.textContent = m[1];
        out.append(s);
      } else if (m[2]) {
        if (m[2] === "ref" || m[2] === "eqref") out.append(h("span", "sk-ref", m[3]));
        else {
          const keys = m[3].split(",").map((x) => x.trim()).filter(Boolean);
          const grp = h("span", "sk-citegrp");
          keys.forEach((k, i) => {
            if (i > 0) grp.append(" ");
            grp.append(citeChipNode(k, idx, paraId, m[2]));
          });
          out.append(grp);
        }
      }
      else if (m[4] != null) { const s = h("span", "sk-pend", m[5]); s.title = m[4]; out.append(s); }
      else if (m[6] != null) out.append(h("em", "", m[6]));
      else if (m[7]) out.append(m[7]);
      else out.append(" ");
    }
    if (at < src.length) out.append(src.slice(at));
    return out;
  }

  const isEditing = (id, name) => S.editing?.id === id && S.editing.field === name;
  /** A field that turns into an editor in place. */
  function field(id, name, value, cls, placeholder, multiline) {
    const key = `${name}:${id}`;
    if (isEditing(id, name)) {
      const t = h("textarea", `sk-edit ${cls}`);
      t.rows = 1;
      t.dataset.k = key;
      t.placeholder = placeholder;
      t.value = S.drafts[key] ?? value ?? "";
      const fit = () => { t.style.height = "auto"; t.style.height = `${t.scrollHeight}px`; };
      t.oninput = () => { S.drafts[key] = t.value; fit(); };
      t.onkeydown = (e) => {
        e.stopPropagation();
        if (e.key === "Enter" && !composing(e) && !(multiline && !(e.metaKey || e.ctrlKey))) { e.preventDefault(); commit(id, name, t.value); }
        else if (e.key === "Escape") { e.preventDefault(); delete S.drafts[key]; S.editing = null; draw(); }
      };
      t.onblur = () => { if (isEditing(id, name) && !S.redrawing && t.isConnected) commit(id, name, t.value); };
      t.onclick = (e) => e.stopPropagation();
      queueMicrotask(fit); // once it is in the page
      return t;
    }
    const d = h("div", `${cls}${value ? "" : " sk-empty"}`, value || placeholder);
    d.onclick = (e) => { e.stopPropagation(); S.editing = { id, field: name }; draw(); };
    return d;
  }
  const editingOn = (id) => (S.editing?.id === id ? S.editing.field : "");

  // ── the skeleton ─────────────────────────────────────
  const dot = (state, busy, big) => {
    const d = h("i", "sk-dot");
    d.dataset.s = state;
    if (busy) d.dataset.busy = "1";
    if (big && state === "done" && typeof icon === "function") { d.classList.add("sk-tick"); d.append(icon("check")); }
    return d;
  };

  const ZH_NUM = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二", "十三", "十四", "十五", "十六", "十七", "十八", "十九", "二十"];
  const zhNum = (n) => ZH_NUM[n] || String(n);

  /** Build document-order numbering for figures/tables/equations across the skeleton + inventory. */
  function buildFloatIndex(v = S.view) {
    const invByLabel = new Map();
    for (const it of v?.inventory ?? []) {
      if (it.label) invByLabel.set(it.label, it);
    }
    const kindOf = (lbl) => {
      const it = invByLabel.get(lbl);
      if (it) return it.kind === "table" ? "table" : it.kind === "equation" ? "equation" : "figure";
      if (lbl.startsWith("tab:")) return "table";
      if (lbl.startsWith("eq:")) return "equation";
      return "figure";
    };
    const counts = { figure: 0, table: 0, equation: 0 };
    const map = new Map(); // label -> { kind, num, zh, pending, firstPara }
    const seen = new Set();
    const register = (lbl, paraId) => {
      if (!lbl || seen.has(lbl)) return;
      seen.add(lbl);
      const kind = kindOf(lbl);
      const num = ++counts[kind];
      const prefix = kind === "table" ? "表" : kind === "equation" ? "式" : "圖";
      const it = invByLabel.get(lbl);
      const pending = !!(it?.pending || it?.readiness === "awaiting" || it?.readiness === "partial");
      map.set(lbl, { kind, num, zh: `${prefix}${zhNum(num)}`, pending, firstPara: paraId || null, inv: it || null });
    };
    for (const p of paras(v)) {
      for (const pt of p.points ?? []) {
        for (const lbl of pt.floats ?? []) register(lbl, p.id);
      }
      for (const lbl of p.floats ?? []) register(lbl, p.id);
    }
    for (const it of v?.inventory ?? []) {
      if (it.keep && it.label) register(it.label, null);
    }
    return map;
  }

  function floatBadgeNode(lbl, paraId, pointIdx, fidx) {
    const info = fidx.get(lbl);
    const isFirst = !info?.firstPara || info.firstPara === paraId;
    const base = info ? info.zh : lbl;
    const text = info?.pending
      ? `[${base}·待補]`
      : isFirst ? `[${base}]` : `見${base}`;
    const cls = `sk-fbadge${!isFirst && !info?.pending ? " ref" : ""}${info?.pending ? " pending" : ""}`;
    const b = h("button", cls, text);
    b.type = "button";
    b.title = info?.inv?.title ? `${lbl}：${info.inv.title}` : lbl;
    b.onclick = (e) => {
      e.stopPropagation();
      toggleDrawer(paraId, pointIdx, "floats");
    };
    return b;
  }

  function toggleDrawer(paraId, pointKey = null, tab = "evidence") {
    const d = S.drawer;
    if (d && d.paraId === paraId && d.pointKey === pointKey && d.tab === tab) {
      S.drawer = null;
    } else {
      S.drawer = { paraId, pointKey, tab };
    }
    draw();
  }

  function drawerNode(p, pointKey, idx, fidx, blockThreads = []) {
    const d = S.drawer;
    if (!d || d.paraId !== p.id) return null;
    const pt = pointKey != null ? (p.points ?? []).find((x, i) => (x.id || `i${i}`) === pointKey) : null;
    const ts = [...threadsAt(p.id), ...blockThreads];
    const openQs = ts.filter(isOpenQ).length;
    const pFloats = pt?.floats?.length ? pt.floats : (p.floats ?? []);
    const box = h("div", "sk-drawer");
    box.onclick = (e) => e.stopPropagation();

    const tabs = h("div", "sk-drawer-tabs");
    const tabDefs = [
      ["evidence", "依據"],
      ["floats", pFloats.length ? `圖表 (${pFloats.length})` : "圖表"],
      ["threads", openQs ? `問答 (${openQs})` : ts.length ? `問答 (${ts.length})` : "問答"],
      ["links", "銜接"],
      ["prose", p.text ? "正文" : "寫正文"],
    ];
    for (const [tid, label] of tabDefs) {
      const b = h("button", `sk-dtab${d.tab === tid ? " active" : ""}`, label);
      b.type = "button";
      b.onclick = () => { S.drawer = { paraId: p.id, pointKey, tab: tid }; draw(); };
      tabs.append(b);
    }
    tabs.append(h("span", "sk-grow"), ico("x", "收合 Esc", () => { S.drawer = null; if (S.noteAt === p.id) S.noteAt = null; draw(); }, "ico tiny"));
    box.append(tabs);

    const body = h("div", "sk-drawer-body");
    if (d.tab === "evidence") {
      if (pt?.detail) body.append(h("p", "sk-dtext", pt.detail));
      const stepSrcs = pt?.sources ?? [];
      const paraSrcs = p.evidence_ids?.length ? p.evidence_ids : (p.sources ?? []);
      if (pt && stepSrcs.length) {
        const grp = h("div", "sk-rag-group");
        grp.append(h("span", "sk-rag-lbl", "步驟來源"), ...stepSrcs.map((s) => h("span", "sk-src", s)));
        body.append(grp);
      }
      if (paraSrcs.length) {
        const grp = h("div", "sk-rag-group");
        grp.append(h("span", "sk-rag-lbl", pt ? "本段來源" : "來源"), ...paraSrcs.map((s) => h("span", "sk-src", s)));
        body.append(grp);
      }
      const cites = p.cites ?? [];
      const cgrp = h("div", "sk-rag-group");
      cgrp.append(h("span", "sk-rag-lbl", "引文"));
      if (cites.length) cites.forEach((k) => cgrp.append(citeChipNode(k, idx, p.id)));
      else cgrp.append(h("span", "sk-dempty", "尚未指定"));
      if (!p.id.startsWith("tmp") && S.refsList.length > 0) {
        const addCite = h("button", "sk-cite-add", "＋引用");
        addCite.type = "button";
        addCite.onclick = (e) => { e.stopPropagation(); openCitePicker(addCite, p.id); };
        cgrp.append(addCite);
      }
      body.append(cgrp);
      if ((p.pending ?? []).length) {
        const pgrp = h("div", "sk-rag-group");
        pgrp.append(h("span", "sk-rag-lbl", "待補"), ...p.pending.map((x) => h("span", "sk-pend", x)));
        body.append(pgrp);
      }
      const cards = p.used_cards ?? [];
      const phrases = p.used_phrases ?? [];
      if (cards.length) {
        const grp = h("div", "sk-rag-group");
        grp.append(h("span", "sk-rag-lbl", "知識卡"), ...cards.map((c) => h("span", "sk-rag-item", c)));
        body.append(grp);
      }
      if (phrases.length) {
        const grp = h("div", "sk-rag-group");
        grp.append(h("span", "sk-rag-lbl", "句型"), ...phrases.map((x) => h("span", "sk-rag-item mono", x)));
        body.append(grp);
      }
      if (!pt?.detail && !stepSrcs.length && !paraSrcs.length && !cites.length && !(p.pending ?? []).length && !cards.length && !phrases.length) {
        body.append(h("p", "sk-dempty", "這一步目前沒有額外展開依據。"));
      }
    } else if (d.tab === "floats") {
      const allLabels = [...new Set([...(pt?.floats ?? []), ...(p.floats ?? [])])];
      if (!allLabels.length) {
        body.append(h("p", "sk-dempty", "這一段目前沒有掛載圖表或公式。"));
      } else {
        const fl = h("div", "sk-floats-drawer");
        for (const lbl of allLabels) fl.append(floatCardNode(lbl));
        body.append(fl);
      }
    } else if (d.tab === "threads") {
      for (const t of ts) body.append(threadNode(t));
      if (S.noteAt === p.id) body.append(noteNode(p.id));
      else if (!p.id.startsWith("tmp")) {
        const acts = h("div", "sk-acts");
        acts.append(btn("＋對這段補充一句", () => openNote(p.id), "ghost small"));
        body.append(acts);
      }
    } else if (d.tab === "links") {
      if (p.link_prev) body.append(h("p", "sk-dlink", `↑ 承接上段：${p.link_prev}`));
      if (p.link_next) body.append(h("p", "sk-dlink", `↓ 引導下段：${p.link_next}`));
      if (p.jump) {
        const w = h("div", "sk-jumpwhy");
        w.append(h("span", "", `邏輯跳躍：${p.jump.why}`), h("b", "", `建議：${p.jump.fix}`));
        body.append(w);
      }
      if (!p.link_prev && !p.link_next && !p.jump) body.append(h("p", "sk-dempty", "尚無銜接備註。"));
      body.append(field(p.id, "reason", p.reason, "sk-reason", "修改或移動理由（可空）"));
    } else if (d.tab === "prose") {
      const busy = working();
      if (p.text) {
        if (isEditing(p.id, "text")) body.append(field(p.id, "text", p.text, "sk-text sk-drawer-prose", "", true));
        else {
          const t = h("div", "sk-text sk-drawer-prose");
          t.append(prose(p.text, p.id, idx));
          t.ondblclick = (e) => { e.stopPropagation(); S.editing = { id: p.id, field: "text" }; draw(); };
          body.append(t);
        }
        const acts = h("div", "sk-acts");
        const edBtn = btn("編輯正文", () => { S.editing = { id: p.id, field: "text" }; draw(); }, "ghost small");
        const rwBtn = btn("重寫這段", async (e) => {
          if (working()) return;
          if (!(await sure(e.currentTarget, ["重寫這一段？", "現在的文字會被換掉，可以復原。"], "重寫"))) return;
          post("/write", { id: p.id, ...modelOf("write") }, "寫文字");
        }, "ghost small");
        rwBtn.disabled = busy;
        acts.append(edBtn, rwBtn);
        body.append(acts);
      } else {
        body.append(h("p", "sk-dempty", "這一段尚未生成英文正文。"));
        const wBtn = btn("生成這段正文", () => { if (!working()) post("/write", { id: p.id, ...modelOf("write") }, "寫文字"); }, "btn small");
        wBtn.disabled = busy;
        body.append(wBtn);
      }
    }

    box.append(body);
    return box;
  }

  function paraNode(p, n, idx, fidx, blockThreads = []) {
    const ts = [...threadsAt(p.id), ...blockThreads];
    const openQs = ts.filter(isOpenQ);
    const act = nextThread();
    const anchored = ts.some((t) => t.id === act) || S.noteAt === p.id || S.drawer?.paraId === p.id;
    const busy = working();
    const reasonLine = !!p.reason || (p.touched && S.moved.has(p.id)) || isEditing(p.id, "reason");
    const floatSigs = [...(p.floats ?? []), ...(p.points ?? []).flatMap((x) => x.floats ?? [])].map((lbl) => [lbl, fidx.get(lbl)?.zh ?? "", fidx.get(lbl)?.pending ?? false, floatCardData(lbl)]);
    const citeNums = (p.cites ?? []).map((k) => [k, idx.numOf.get(k) ?? null, S.refs.has(k)]);
    const folded = S.depth === "paras" || S.folded.has(`p:${p.id}`);
    const drawerHere = S.drawer?.paraId === p.id ? S.drawer : null;
    const li = leaf(
      h("article", "sk-para"),
      p.id,
      [p, n, anchored, S.hints, S.depth, folded, editingOn(p.id), drawerHere, busy, reasonLine, floatSigs, citeNums, S.citeMode, S.refsTick, ts, act, S.noteAt === p.id, [...S.openThreads]],
    );
    const id = p.id;
    li.dataset.id = id;
    li.dataset.s = p.state;
    li.tabIndex = 0;
    if (anchored) li.classList.add("sk-anchor");
    if (p.busy) li.dataset.busy = p.busy;
    const hasText = !!p.text;

    const head = h("header", "sk-phead");
    const grip = h("span", "sk-grip");
    grip.onpointerdown = (e) => dragStart(e, id, "para");
    const caret = h("button", "sk-caret", folded ? "▸" : "▾");
    caret.type = "button";
    caret.setAttribute("aria-label", folded ? "展開步驟" : "摺疊步驟");
    caret.onclick = (e) => {
      e.stopPropagation();
      if (S.depth === "paras") S.depth = "steps";
      else toggle(S.folded, `p:${id}`);
      draw();
    };
    head.append(grip, caret, dot(p.state, p.busy && p.busy !== "failed", true), h("span", "sk-n", `¶${n}`));
    head.append(field(id, "say", p.say, "sk-say-inline", "這段要說什麼"));
    if (p.update_badge) head.append(h("span", "sk-ubadge", p.update_badge));
    if (p.busy && p.busy !== "failed") head.append(h("span", "sk-busy", BUSY_ZH[p.busy] ?? p.busy));
    if (openQs.length) {
      const qb = h("button", "sk-qbadge", `${openQs.length} 題`);
      qb.type = "button";
      qb.onclick = (e) => { e.stopPropagation(); S.active = openQs[0].id; toggleDrawer(id, null, "threads"); };
      head.append(qb);
    }
    if (hasText && S.depth !== "prose") {
      const enBtn = h("button", `sk-enbtn${drawerHere?.tab === "prose" ? " on" : ""}`, "正文");
      enBtn.type = "button";
      enBtn.onclick = (e) => { e.stopPropagation(); toggleDrawer(id, null, "prose"); };
      head.append(enBtn);
    }
    const tools = h("span", "sk-tools");
    if (!id.startsWith("tmp")) {
      tools.append(ico("comment", "對這段說一句", () => openNote(id)));
      const writeBtn = ico("spark", hasText ? "重寫文字" : "寫文字", async (e) => {
        if (working()) return;
        if (hasText && !(await sure(e.currentTarget, ["重寫這一段？", "現在的文字會被換掉，可以復原。"], "重寫"))) return;
        post("/write", { id, ...modelOf("write") }, "寫文字");
      });
      writeBtn.disabled = busy;
      tools.append(writeBtn);
      if (hasText) {
        const polishBtn = ico("polish", "細修", (e) => {
          if (working()) return;
          menu(e.currentTarget, PRESETS.map(([preset, label]) => [label, () => post("/refine", { para: id, preset }, label)]));
        });
        polishBtn.disabled = busy;
        tools.append(polishBtn);
        const done = ico("check", p.state === "done" ? "取消完成" : "這段完成", () => op({ op: "done", id, done: find(id)?.para?.state !== "done" }));
        if (p.state === "done") done.setAttribute("aria-pressed", "true");
        tools.append(done);
      }
      tools.append(ico("trash", "刪除", () => remove(id)));
    }
    head.append(tools);
    li.append(head);

    // Level 3: numbered steps with inline dynamic float badges & in-place rightward detail drawer
    const stepFloatsShown = new Set();
    if (!folded && (p.points ?? []).length) {
      const ol = h("ol", "sk-steps");
      p.points.forEach((x, pi) => {
        const ptKey = x.id || `i${pi}`;
        const step = h("li", `sk-step${drawerHere && drawerHere.pointKey === ptKey ? " active" : ""}`);
        if (x.from) step.dataset.from = x.from;
        if (S.grew.delete(`pt:${id}:${x.text}`)) step.classList.add("sk-grew");

        const line = h("div", "sk-step-line");
        line.append(h("span", "sk-step-num", `${pi + 1}.`));
        const txt = h("button", "sk-step-txt", x.text);
        txt.type = "button";
        txt.onclick = (e) => { e.stopPropagation(); toggleDrawer(id, ptKey, "evidence"); };
        line.append(txt);

        const pFloats = x.floats ?? [];
        if (pFloats.length) {
          const badges = h("span", "sk-step-badges");
          for (const lbl of pFloats) {
            stepFloatsShown.add(lbl);
            badges.append(floatBadgeNode(lbl, id, ptKey, fidx));
          }
          line.append(badges);
        }
        step.append(line);

        if (drawerHere && drawerHere.pointKey === ptKey) {
          const dn = drawerNode(p, ptKey, idx, fidx, blockThreads);
          if (dn) step.append(dn);
        }
        ol.append(step);
      });
      li.append(ol);
    }

    // Paragraph-level float badges not already displayed on a step
    const remFloats = (p.floats ?? []).filter((lbl) => !stepFloatsShown.has(lbl));
    if (!folded && remFloats.length) {
      const pb = h("div", "sk-step-badges sk-para-badges");
      for (const lbl of remFloats) pb.append(floatBadgeNode(lbl, id, null, fidx));
      li.append(pb);
    }

    // Full prose inline only in "prose" depth mode or when actively editing text outside drawer
    if (hasText && (S.depth === "prose" || (isEditing(id, "text") && !drawerHere))) {
      if (isEditing(id, "text")) li.append(field(id, "text", p.text, "sk-text", "", true));
      else {
        const t = h("div", "sk-text");
        t.append(prose(p.text, id, idx));
        if (S.grew.delete(`tx:${id}`)) t.classList.add("sk-grew");
        t.ondblclick = (e) => { e.stopPropagation(); S.editing = { id, field: "text" }; draw(); };
        li.append(t);
      }
    }

    // Paragraph-level drawer (e.g. from question badge, float badge, or "正文" button)
    if (drawerHere && drawerHere.pointKey == null) {
      const dn = drawerNode(p, null, idx, fidx, blockThreads);
      if (dn) li.append(dn);
    }

    // Keep critical stale/failure alerts visible even when drawer is closed
    for (const x of p.problems ?? []) {
      const pr = h("p", "sk-problem", x);
      if (x === STALE || x.startsWith("寫作失敗") || !hasText) {
        const rb = btn("重寫", () => post("/write", { id, ...modelOf("write") }, "寫文字"), "ghost sk-inlinebtn");
        rb.disabled = busy;
        pr.append(rb);
      }
      li.append(pr);
    }

    if (reasonLine && !(drawerHere && drawerHere.tab === "links")) {
      li.append(field(id, "reason", p.reason, "sk-reason", "理由（可空）"));
    }

    li.onkeydown = (e) => {
      if (e.target !== li) return;
      if (e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { e.preventDefault(); shift(id, e.key === "ArrowUp" ? -1 : 1); }
      else if (e.key === "Enter") { e.preventDefault(); S.editing = { id, field: hasText && S.depth === "prose" ? "text" : "say" }; draw(); }
      else if (e.key === "Escape" && S.drawer?.paraId === id) { e.preventDefault(); S.drawer = null; draw(); }
      else if ((e.key === "Backspace" || e.key === "Delete") && !hasText) { e.preventDefault(); remove(id); }
      else if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); const all = [...S.root.querySelectorAll(".sk-para")]; all[all.indexOf(li) + (e.key === "ArrowDown" ? 1 : -1)]?.focus(); }
    };
    return li;
  }

  const gap = (key, fn) => {
    const g = leaf(h("button", "sk-gap"), key, key);
    g.type = "button";
    g.setAttribute("aria-label", "在這裡加一段");
    g.append(h("span", "", "＋"));
    g.onclick = (e) => { e.stopPropagation(); fn(); };
    return g;
  };

  function blockNode(b, count, idx, fidx, showHeader) {
    const id = b.id;
    const level = levelOf(b);
    const folded = S.folded.has(id);
    const box = group(h("section", "sk-block sk-block-lite"), id);
    box.dataset.id = id;
    box.dataset.s = level;
    if (folded) box.dataset.folded = "1";

    if (showHeader) {
      const busy = working();
      const head = leaf(h("header", "sk-bhead sk-bhead-lite"), "head", [id, b.title, level, folded, editingOn(id), busy]);
      const grip = h("span", "sk-grip");
      grip.onpointerdown = (e) => dragStart(e, id, "block");
      const caret = h("button", "sk-caret", folded ? "▸" : "▾");
      caret.type = "button";
      caret.onclick = (e) => { e.stopPropagation(); toggle(S.folded, id); draw(); };
      head.append(grip, caret, field(id, "title", b.title, "sk-btitle-lite", "小節主題"));
      const tools = h("span", "sk-tools");
      if (!id.startsWith("tmp")) {
        if (b.paras.some((p) => !p.text)) {
          const bWrite = ico("spark", "寫這組還沒寫的段落", () => { if (!working()) post("/write", { id, ...modelOf("write") }, "寫文字"); });
          bWrite.disabled = busy;
          tools.append(bWrite);
        }
        tools.append(ico("trash", "刪除", () => remove(id)));
      }
      head.append(tools);
      box.append(head);
    }

    if (folded) { count.n += b.paras.length; return box; }
    const list = group(h("div", "sk-paras"), "paras");
    list.dataset.block = id;
    list.append(gap(`g:${id}:0`, () => add("para", { block: id, at: 0 })));
    const bThreads = threadsAt(id);
    b.paras.forEach((p, i) => {
      list.append(paraNode(p, count.n++, idx, fidx, i === 0 ? bThreads : []), gap(`g:${id}:${i + 1}`, () => add("para", { block: id, at: i + 1 })));
    });
    box.append(list);
    return box;
  }

  function hudBar(idx) {
    const v = S.view;
    const all = paras(v);
    const left = (v.threads ?? []).filter(isOpenQ).length;
    const inv = v.inventory ?? [];
    const figKeep = inv.filter((x) => x.keep && (x.kind === "figure" || x.kind === "flow")).length;
    const tabKeep = inv.filter((x) => x.keep && x.kind === "table").length;
    const figTgt = v.targets?.figure ? `${v.targets.figure[0]}–${v.targets.figure[1]}` : "";
    const tabTgt = v.targets?.table ? `${v.targets.table[0]}–${v.targets.table[1]}` : "";
    const refCount = idx.order.length;
    const missCount = idx.missing.length;

    const hud = leaf(
      h("div", "sk-hud"),
      "hud",
      [all.length, figKeep, tabKeep, figTgt, tabTgt, left, refCount, missCount, S.depth, v.sections.map((s) => [s.id, s.title, s.blocks.flatMap((b) => b.paras.map((p) => p.state))])],
    );
    const top = h("div", "sk-hud-top");
    const stats = h("div", "sk-hud-stats");
    stats.append(
      h("span", "sk-hud-stat", `${all.length} 段`),
      h("span", "sk-hud-sep", "·"),
      h("span", "sk-hud-stat", `圖 ${figKeep}${figTgt ? `/${figTgt}` : ""}`),
      h("span", "sk-hud-sep", "·"),
      h("span", "sk-hud-stat", `表 ${tabKeep}${tabTgt ? `/${tabTgt}` : ""}`),
    );
    top.append(stats);

    if (left) {
      const qPill = h("button", "sk-hud-pill accent", `待答 ${left} 題`);
      qPill.type = "button";
      qPill.onclick = () => {
        const nid = nextThread();
        const t = thread(nid);
        if (!t) return;
        const found = find(t.anchor);
        const pId = found?.para?.id || found?.block?.paras?.[0]?.id;
        if (pId) {
          if (found?.section) S.folded.delete(`s:${found.section.id}`);
          if (found?.block) S.folded.delete(found.block.id);
          S.folded.delete(`p:${pId}`);
          if (S.depth === "sections") S.depth = "steps";
          S.active = nid;
          S.drawer = { paraId: pId, pointKey: null, tab: "threads" };
          draw();
          reveal(nid);
        }
      };
      top.append(qPill);
    }

    const refPill = h("button", `sk-hud-pill${missCount ? " warn" : ""}`, missCount ? `文獻 ${refCount}（${missCount} 缺）` : `文獻 ${refCount}`);
    refPill.type = "button";
    refPill.onclick = () => { S.tab = "refs"; draw(); };
    top.append(refPill);

    top.append(h("span", "sk-grow"));

    const depthSeg = h("div", "seg sk-depth");
    for (const [d, lbl] of [["sections", "章"], ["paras", "段"], ["steps", "步驟"], ["prose", "正文"]]) {
      const b = btn(lbl, () => {
        S.depth = d;
        if (d === "steps" || d === "prose") S.folded.clear();
        draw();
      }, "");
      b.setAttribute("aria-pressed", String(S.depth === d));
      depthSeg.append(b);
    }
    top.append(depthSeg);
    hud.append(top);

    const secbar = h("nav", "sk-secbar");
    for (const s of v.sections) {
      const b = h("button", "sk-secpill");
      b.type = "button";
      b.append(h("span", "", SEC_ZH[s.role] ?? s.title));
      const dots = h("span", "sk-secbar-dots");
      s.blocks.flatMap((x) => x.paras).forEach((p) => { const i = h("i"); i.dataset.s = p.state; dots.append(i); });
      b.append(dots);
      b.onclick = () => {
        S.folded.delete(`s:${s.id}`);
        if (S.depth === "sections") S.depth = "steps";
        draw();
        S.root.querySelector(`[data-sec="${s.id}"]`)?.scrollIntoView({ behavior: calm() ? "auto" : "smooth", block: "start" });
      };
      secbar.append(b);
    }
    hud.append(secbar);
    return hud;
  }

  function canvas(idx) {
    const fidx = buildFloatIndex(S.view);
    const c = group(h("div", "sk-canvas"), "canvas");
    const count = { n: 1 };
    for (const s of S.view.sections) {
      const sec = group(h("section", "sk-section"), s.id);
      sec.dataset.sec = s.id;
      const secFolded = S.depth === "sections" || S.folded.has(`s:${s.id}`);
      const secParas = s.blocks.reduce((acc, b) => acc + b.paras.length, 0);
      const sh = leaf(h("header", "sk-shead"), "shead", [s.id, s.title, secFolded, secParas]);
      const tog = h("button", "sk-sec-toggle");
      tog.type = "button";
      tog.append(h("span", "sk-caret", secFolded ? "▸" : "▾"), h("h3", "sk-stitle", SEC_ZH[s.role] ?? s.title));
      tog.onclick = () => {
        if (S.depth === "sections") S.depth = "steps";
        else toggle(S.folded, `s:${s.id}`);
        draw();
      };
      sh.append(tog, h("span", "sk-smeta", `${secParas} 段`));
      sec.append(sh);

      if (secFolded) {
        count.n += secParas;
      } else {
        const list = group(h("div", "sk-blocks"), "blocks");
        list.dataset.section = s.id;
        const showBlockHeader = s.blocks.length >= 2;
        s.blocks.forEach((b) => list.append(blockNode(b, count, idx, fidx, showBlockHeader)));
        const more = leaf(btn("＋ 新增段落組", () => add("block", { section: s.id, at: find(s.id).section.blocks.length }), "ghost sk-addblock"), "add", s.id);
        sec.append(list, more);
      }
      c.append(sec);
    }
    return c;
  }

  // ── the margin ───────────────────────────────────────
  const toggle = (set, k) => (set.has(k) ? set.delete(k) : set.add(k));
  const mic = (ta) => LoreChoices.mic(ta);

  function formatChangeVal(c, val) {
    if (c.field === "cites") {
      try {
        const arr = JSON.parse(val || "[]");
        if (Array.isArray(arr)) return arr.length ? arr.join(", ") : "（無引用）";
      } catch { /* fallback */ }
    }
    return val;
  }

  function changeNode(t, c) {
    const d = h("div", "sk-change");
    d.dataset.s = c.state;
    const bef = formatChangeVal(c, c.before);
    const aft = formatChangeVal(c, c.after);
    if (bef) d.append(h("del", "", bef));
    d.append(h("ins", "", aft));
    if (c.why) d.append(h("p", "sk-why", c.why));
    const acts = h("div", "sk-acts");
    const send = (accept) => post("/change", { thread: t.id, change: c.id, accept });
    if (c.state === "proposed") acts.append(btn("採用", () => send(true), "btn small"), btn("不採用", () => send(false), "ghost"));
    else if (c.state === "applied" && t.kind === "edit") acts.append(btn("還原", () => send(false), "ghost"));
    else acts.append(h("span", "sk-cstate", { applied: "已採用", reverted: "已還原", rejected: "不採用" }[c.state] ?? ""));
    d.append(acts);
    return d;
  }

  function answer(tid, text, picked, skip) {
    const t = thread(tid);
    text = (text ?? "").trim();
    if (!t || (!skip && !text && !picked.length)) return;
    delete S.drafts[`ans:${tid}`];
    if (skip) t.status = "skipped";
    else {
      t.status = "answered";
      t.messages.push({ who: "me", text: text || t.options.filter((o) => picked.includes(o.id)).map((o) => o.text).join("；") });
      const p = find(t.anchor)?.para;
      if (p) p.busy = "fill";
    }
    S.active = null;
    S.view.next = null;
    draw();
    reveal(nextThread());
    post("/answer", { thread: tid, text, picked, skip: !!skip, ...modelOf("fill") }, "回答");
  }

  function threadNode(t) {
    const id = t.id;
    const act = nextThread() === id;
    const openQ = isOpenQ(t);
    const full = act || S.openThreads.has(id) || ((t.kind === "refine" || t.kind === "verify" || t.kind === "note") && t.changes.some((c) => c.state === "proposed"));
    const d = leaf(h("div", "sk-thread"), `t:${id}`, [t, act, full, S.refsTick, S.citeMode]);
    d.dataset.thread = id;
    d.dataset.anchor = t.anchor;
    d.dataset.kind = t.kind;
    d.dataset.s = t.status;
    if (act) d.classList.add("sk-active");
    const tag = h("span", "sk-tag", THREAD_ZH[t.kind] ?? t.kind);
    if (!full) {
      // one line: what it is and where it stands
      const line = h("button", "sk-line");
      line.type = "button";
      const txt = t.status === "answered" ? (t.kind === "verify" ? "核查中…" : "整理中") : t.status === "skipped" ? "略過" : t.conclusion || t.question || t.changes[0]?.why || "";
      line.append(tag, h("span", "sk-ltext", txt));
      line.onclick = () => { if (isOpenQ(thread(id))) S.active = id; else toggle(S.openThreads, id); draw(); reveal(id); };
      d.append(line);
      return d;
    }
    const top = h("div", "sk-thead");
    top.append(tag);
    if (!act && S.openThreads.has(id)) top.append(ico("x", "收起來", () => { S.openThreads.delete(id); draw(); }, "ico tiny"));
    d.append(top);
    if (openQ) {
      d.append(h("p", "sk-q", t.question));
      const key = `ans:${id}`;
      const ta = h("textarea", "sk-answer");
      ta.rows = 2;
      ta.dataset.k = key;
      ta.placeholder = t.options.length ? "都不是，我自己說" : "回答";
      ta.value = S.drafts[key] ?? "";
      const opts = h("div", "sk-opts");
      t.options.forEach((o, i) => {
        const b = h("button", "sk-opt");
        b.type = "button";
        b.append(h("kbd", "", String(i + 1)), h("span", "", o.text));
        // a click answers with it; Shift-click puts it in the box to change first
        b.onclick = (e) => { if (e.shiftKey) { ta.value = o.text; S.drafts[key] = o.text; ta.focus(); } else answer(id, "", [o.id]); };
        opts.append(b);
      });
      ta.oninput = () => { S.drafts[key] = ta.value; };
      ta.onkeydown = (e) => {
        e.stopPropagation();
        if (e.key === "Enter" && !e.shiftKey && !composing(e)) { e.preventDefault(); answer(id, ta.value, []); }
        else if (!ta.value && /^[1-9]$/.test(e.key) && t.options[e.key - 1]) { e.preventDefault(); answer(id, "", [t.options[e.key - 1].id]); }
      };
      const row = h("div", "sk-acts");
      row.append(btn("略過", () => answer(id, "", [], true), "ghost"), h("span", "sk-grow"));
      const m = mic(ta);
      if (m) row.append(m);
      row.append(ico("send", "送出 Enter", () => answer(id, ta.value, []), "ico small sk-send"));
      d.append(opts, ta, row);
      return d;
    }
    if (t.verify) {
      const v = t.verify;
      const vbar = h("div", "sk-vmeta");
      const vbadge = h("span", `sk-verdict sk-v-${v.verdict || "insufficient"}`, VERDICT_ZH[v.verdict] ?? v.verdict);
      vbar.append(vbadge);
      if (v.ref_key) {
        const idx = buildCiteIndex();
        vbar.append(citeChipNode(v.ref_key, idx, t.anchor));
      }
      if (v.source_label) vbar.append(h("span", "sk-vsrc", v.source_label));
      d.append(vbar);
    }
    for (const m of t.messages) d.append(h("p", `sk-msg ${m.who}`, m.text));
    if (t.status === "answered") {
      d.append(h("p", "sk-msg sk-busy", t.kind === "verify" ? "核查中，正在檢索文獻與比對原文…" : "整理中…"));
    }
    if (t.verify?.quotes?.length) {
      const ql = h("div", "sk-vquotes");
      for (const q of t.verify.quotes) {
        const bq = h("blockquote", "sk-vquote");
        if (q.page != null) {
          const pg = h("button", "sk-vpage", `p.${q.page}`);
          pg.type = "button";
          pg.title = "開啟本機 PDF";
          pg.onclick = (e) => { e.stopPropagation(); if (t.verify.ref_key) openRefPdf(t.verify.ref_key); };
          bq.append(pg, " ");
        }
        bq.append(document.createTextNode(q.text));
        ql.append(bq);
      }
      d.append(ql);
    }
    if (t.conclusion) d.append(h("p", "sk-concl", t.conclusion));
    for (const c of t.changes) d.append(changeNode(t, c));
    return d;
  }

  function openNote(anchor) {
    S.noteAt = anchor;
    const found = find(anchor);
    const pId = found?.para?.id || found?.block?.paras?.[0]?.id;
    if (pId) {
      if (found?.section) S.folded.delete(`s:${found.section.id}`);
      if (found?.block) S.folded.delete(found.block.id);
      if (S.depth === "sections") S.depth = "steps";
      S.drawer = { paraId: pId, pointKey: null, tab: "threads" };
    }
    draw();
    S.root.querySelector(`[data-k="${CSS.escape(`note:${anchor}`)}"]`)?.focus({ preventScroll: true });
  }

  function noteNode(anchor) {
    const key = `note:${anchor}`;
    const d = leaf(h("div", "sk-thread sk-active"), key, key);
    d.dataset.thread = key;
    d.dataset.anchor = anchor;
    d.dataset.kind = "note";
    const ta = h("textarea", "sk-answer");
    ta.rows = 2;
    ta.dataset.k = key;
    ta.placeholder = "想補充、想改的，或問 AI 某篇引用有沒有提到某件事";
    ta.value = S.drafts[key] ?? "";
    ta.oninput = () => { S.drafts[key] = ta.value; };
    const close = () => { S.noteAt = null; delete S.drafts[key]; draw(); };
    const go = () => {
      const text = ta.value.trim();
      if (!text) return;
      S.noteAt = null;
      delete S.drafts[key];
      const p = find(anchor)?.para;
      if (p) p.busy = "fill";
      draw();
      post("/note", { anchor, text }, "補充");
    };
    ta.onkeydown = (e) => { e.stopPropagation(); if (e.key === "Enter" && !e.shiftKey && !composing(e)) { e.preventDefault(); go(); } else if (e.key === "Escape") { e.preventDefault(); close(); } };
    const row = h("div", "sk-acts");
    row.append(btn("取消", close, "ghost"), h("span", "sk-grow"));
    const m = mic(ta);
    if (m) row.append(m);
    row.append(ico("send", "送出 Enter", go, "ico small sk-send"));
    const top = h("div", "sk-thead");
    top.append(h("span", "sk-tag", THREAD_ZH.note));
    d.append(top, ta, row);
    return d;
  }

  function margin() {
    const m = group(h("aside", "sk-margin"), "margin");
    for (const t of S.view.threads) m.append(threadNode(t));
    if (S.noteAt) m.append(noteNode(S.noteAt));
    return m;
  }

  /** Each thread beside its paragraph; the one being answered sits exactly there, the others make room. */
  function place() {
    const m = S.root.querySelector(".sk-margin");
    if (!m || S.inline) return;
    const base = m.getBoundingClientRect().top;
    const cards = [...m.children].map((n) => {
      let a = S.root.querySelector(`.sk-canvas [data-id="${n.dataset.anchor}"]`);
      // a folded frame is put away with its threads; only one still being answered stays, at the frame
      if (!a && n.classList.contains("sk-active")) { const b = find(n.dataset.anchor)?.block; a = b && S.root.querySelector(`.sk-canvas [data-id="${b.id}"]`); }
      return { n, a };
    });
    cards.forEach((c) => (c.n.hidden = !c.a));
    const live = cards.filter((c) => c.a).map((c) => ({ n: c.n, want: c.a.getBoundingClientRect().top - base, hgt: c.n.offsetHeight, act: c.n.classList.contains("sk-active") })).sort((x, y) => x.want - y.want);
    const act = live.find((c) => c.act);
    let y = 0;
    for (const c of live) {
      let top = c === act ? c.want : Math.max(c.want, y);
      if (act && c !== act && top < act.want + act.hgt + 8 && top + c.hgt + 8 > act.want) top = act.want + act.hgt + 8;
      // a card seen for the first time appears in place; the others glide
      if (!c.n.style.top) { c.n.style.transition = "none"; c.n.style.top = `${top}px`; void c.n.offsetHeight; c.n.style.transition = ""; }
      else c.n.style.top = `${top}px`;
      y = Math.max(y, top + c.hgt + 8);
    }
    m.style.minHeight = `${y}px`;
  }

  /** Bring a thread's paragraph and card into view and put the caret in its answer box. Right after a
   *  draw, never on a later frame: a frame may not come (a hidden or throttled window). */
  function reveal(threadId) {
    if (!threadId) return;
    const anchor = thread(threadId)?.anchor;
    const found = find(anchor);
    const pId = found?.para?.id || found?.block?.paras?.[0]?.id;
    if (pId) {
      if (found?.section) S.folded.delete(`s:${found.section.id}`);
      if (found?.block) S.folded.delete(found.block.id);
      if (S.depth === "sections") S.depth = "steps";
      if (S.drawer?.paraId !== pId || S.drawer?.tab !== "threads") {
        S.drawer = { paraId: pId, pointKey: null, tab: "threads" };
        draw();
      }
    }
    const a = S.root.querySelector(`.sk-canvas [data-id="${pId || anchor}"]`);
    const card = S.root.querySelector(`.sk-thread[data-thread="${threadId}"]`);
    const sc = S.root.querySelector(".sk-scroll");
    card?.querySelector(".sk-answer")?.focus({ preventScroll: true });
    if (!a || !sc) return;
    const box = sc.getBoundingClientRect();
    const top = a.getBoundingClientRect().top;
    const bottom = Math.max(a.getBoundingClientRect().bottom, card?.getBoundingClientRect().bottom ?? 0);
    if (top < box.top + 40 || bottom > box.bottom - 24) sc.scrollTo({ top: sc.scrollTop + top - box.top - 90, behavior: calm() ? "auto" : "smooth" });
  }

  // ── dragging (pointer events: smooth in the desktop web view, where HTML drag is not) ──
  function dragStart(e, id, kind) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const src = S.root.querySelector(`.sk-canvas [data-id="${id}"]`);
    const r = src.getBoundingClientRect();
    const d = { id, kind, x0: e.clientX, y0: e.clientY, dx: e.clientX - r.left, dy: e.clientY - r.top, on: false, to: null, x: e.clientX, y: e.clientY };
    S.drag = d;
    const sc = S.root.querySelector(".sk-scroll");
    const target = () => {
      const lists = [...S.root.querySelectorAll(kind === "para" ? ".sk-paras" : ".sk-blocks")];
      let best = null;
      for (const l of lists) {
        if (kind === "block" && src.contains(l)) continue;
        const lr = l.getBoundingClientRect();
        const items = [...l.children].filter((n) => n.matches(kind === "para" ? ".sk-para" : ".sk-block") && n !== src);
        const dist = d.y < lr.top ? lr.top - d.y : d.y > lr.bottom ? d.y - lr.bottom : 0;
        if (best && dist >= best.dist) continue;
        let at = items.length, lineY = items.length ? items[items.length - 1].getBoundingClientRect().bottom + 3 : lr.top + 4;
        for (const [i, n] of items.entries()) { const nr = n.getBoundingClientRect(); if (d.y < nr.top + nr.height / 2) { at = i; lineY = nr.top - 5; break; } }
        best = { dist, to: kind === "para" ? l.dataset.block : l.dataset.section, at, lineY, left: lr.left, width: lr.width };
      }
      d.to = best;
      if (best) { d.bar.style.transform = `translate(${best.left}px, ${best.lineY}px)`; d.bar.style.width = `${best.width}px`; }
    };
    const move = (ev) => {
      d.x = ev.clientX;
      d.y = ev.clientY;
      if (!d.on) {
        if (Math.hypot(d.x - d.x0, d.y - d.y0) < 4) return;
        d.on = true;
        S.seq++;
        d.ghost = src.cloneNode(true);
        d.ghost.classList.add("sk-ghost");
        d.ghost.style.width = `${r.width}px`;
        d.ghost.querySelectorAll("[data-k], [data-mk]").forEach((n) => { n.removeAttribute("data-k"); n.removeAttribute("data-mk"); });
        d.bar = h("div", "sk-dropbar");
        (S.root.closest("dialog") ?? document.body).append(d.ghost, d.bar);
        src.classList.add("sk-dragging");
        S.root.classList.add("sk-dragmode");
      }
      d.ghost.style.transform = `translate(${d.x - d.dx}px, ${d.y - d.dy}px)`;
      target();
    };
    // near the top or bottom edge the list scrolls by itself
    const tick = () => {
      if (S.drag !== d) return;
      if (d.on) { const b = sc.getBoundingClientRect(); const v = d.y < b.top + 56 ? -1 : d.y > b.bottom - 56 ? 1 : 0; if (v) { sc.scrollTop += v * 10; target(); } }
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    const up = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", up);
      S.drag = null;
      d.ghost?.remove();
      d.bar?.remove();
      S.root.querySelector(".sk-dragging")?.classList.remove("sk-dragging");
      S.root.classList.remove("sk-dragmode");
      if (!d.on) return;
      const f = find(id);
      const same = f && d.to && (kind === "para" ? f.block.id === d.to.to : f.section.id === d.to.to);
      if (!f || !d.to || (same && d.to.at === f.at)) { watch(); return; }
      if (kind === "para") S.editing = { id, field: "reason" };
      op({ op: "move", id, to: d.to.to, at: d.to.at });
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", up);
  }

  // ── menus ────────────────────────────────────────────
  function menu(at, items) {
    document.querySelector(".menu.sk-menu")?.remove();
    const m = h("div", "menu sk-menu");
    for (const [label, fn] of items) m.append(btn(label, () => { m.remove(); fn(); }, ""));
    (at.closest("dialog") ?? document.body).append(m);
    const r = at.getBoundingClientRect();
    m.style.top = `${Math.min(r.bottom + 4, innerHeight - m.offsetHeight - 8)}px`;
    m.style.left = `${Math.min(r.left, innerWidth - m.offsetWidth - 8)}px`;
    setTimeout(() => addEventListener("pointerdown", function off(e) { if (!m.contains(e.target)) { m.remove(); removeEventListener("pointerdown", off, true); } }, true));
  }

  // ── left: sections and progress ──────────────────────
  function nav(idx) {
    const all = paras();
    const left = S.view.threads.filter(isOpenQ).length;
    const refCount = idx.order.length;
    const missCount = idx.missing.length;
    const n = leaf(h("nav", "sk-nav"), "nav", [S.view.sections.map((s) => [s.id, s.title, s.blocks.flatMap((b) => b.paras.map((p) => p.state))]), left, refCount, missCount]);
    for (const s of S.view.sections) {
      const b = h("button", "sk-navsec");
      b.type = "button";
      b.append(h("span", "sk-navname", SEC_ZH[s.role] ?? s.title));
      const bar = h("span", "sk-bar");
      s.blocks.flatMap((x) => x.paras).forEach((p) => { const i = h("i"); i.dataset.s = p.state; bar.append(i); });
      b.append(bar);
      b.onclick = () => S.root.querySelector(`[data-sec="${s.id}"]`)?.scrollIntoView({ behavior: calm() ? "auto" : "smooth", block: "start" });
      n.append(b);
    }
    const sum = h("div", "sk-sum");
    const cell = (v, label) => { const c = h("span"); c.append(h("b", "", String(v)), label); return c; };
    sum.append(cell(all.length, "段"), cell(all.filter((p) => p.text).length, "有文字"), cell(all.filter((p) => p.state === "done").length, "完成"));
    if (left) sum.append(cell(left, "題"));
    const refBtn = h("button", `sk-sum-ref${missCount ? " warn" : ""}`);
    refBtn.type = "button";
    refBtn.append(h("b", "", String(refCount)), missCount ? `文獻（${missCount} 缺）` : "篇文獻");
    refBtn.onclick = () => { S.tab = "refs"; draw(); };
    sum.append(refBtn);
    n.append(sum);
    return n;
  }

  // ── 文獻總表（比照論文 References 格式）─────────────────
  function refsView(idx) {
    const allKeys = [...idx.order];
    for (const k of Object.keys(S.purposes)) if (!allKeys.includes(k)) allKeys.push(k);
    const f = S.refFilter;
    const q = f.q.trim().toLowerCase();
    const items = allKeys.map((key) => {
      const r = S.refs.get(key) || null;
      const n = idx.numOf.get(key) ?? null;
      const uses = idx.usedIn.get(key) ?? [];
      const purpose = S.purposes[key] || "";
      const missing = S.refs.size > 0 && !r;
      return { key, r, n, uses, purpose, missing };
    });
    const shown = items.filter((it) => {
      if (f.mode === "used" && !it.uses.length) return false;
      if (f.mode === "unused" && it.uses.length) return false;
      if (f.mode === "missing" && !it.missing) return false;
      if (!q) return true;
      const hay = `${it.key} ${it.r?.authors || ""} ${it.r?.year || ""} ${cleanBib(it.r?.venue || "")} ${cleanBib(it.r?.title || "")} ${cleanBib(it.r?.one_liner || "")} ${it.purpose}`.toLowerCase();
      return q.split(/\s+/).every((w) => hay.includes(w));
    });

    const wrap = h("div", "sk-refs");
    const bar = h("div", "sk-refs-bar");
    const search = h("input", "sk-input sk-refs-search");
    search.type = "search";
    search.dataset.k = "refs:search";
    search.placeholder = "搜尋作者、年份、期刊、標題、key…";
    search.value = f.q;
    search.oninput = () => { S.refFilter.q = search.value; draw(); };

    const filters = h("div", "seg");
    const counts = {
      all: items.length,
      used: items.filter((x) => x.uses.length).length,
      unused: items.filter((x) => !x.uses.length).length,
      missing: items.filter((x) => x.missing).length,
    };
    for (const [id, label] of [
      ["all", `全部 ${counts.all}`],
      ["used", `骨架已引用 ${counts.used}`],
      ["unused", `本篇未排入 ${counts.unused}`],
      ...(counts.missing ? [["missing", `未建檔 ${counts.missing}`]] : []),
    ]) {
      const b = btn(label, () => { S.refFilter.mode = id; draw(); }, "");
      b.setAttribute("aria-pressed", String(f.mode === id));
      filters.append(b);
    }

    const fmtSeg = h("div", "seg");
    for (const [m, label] of [["numbered", "[1] 數字制"], ["author-year", "作者年份"]]) {
      const b = btn(label, () => { S.citeMode = m; draw(); }, "");
      b.setAttribute("aria-pressed", String(S.citeMode === m));
      fmtSeg.append(b);
    }
    bar.append(search, filters, h("span", "sk-grow"), fmtSeg);
    wrap.append(bar);

    const list = h("div", "sk-refs-list");
    if (!shown.length) {
      list.append(h("p", "sk-wait", items.length ? "沒有符合條件的文獻" : "這份骨架目前還沒有引用任何文獻"));
    }
    for (const it of shown) {
      const row = h("article", `sk-refrow${it.missing ? " miss" : ""}${S.highlightRef === it.key ? " hi" : ""}`);
      const numCol = h("div", "sk-ref-num");
      if (it.missing) numCol.append(h("span", "sk-ref-badge miss", "!"));
      else if (it.n != null) numCol.append(h("span", "sk-ref-badge", S.citeMode === "numbered" ? `[${it.n}]` : String(it.n)));
      else numCol.append(h("span", "sk-ref-badge unused", "—"));

      const body = h("div", "sk-ref-body");
      const bibLine = h("div", "sk-ref-bib");
      if (it.r) {
        if (it.r.authors) bibLine.append(h("span", "sk-ref-auth", it.r.authors), it.r.year ? ` (${it.r.year}). ` : ". ");
        if (it.r.title) bibLine.append(h("span", "sk-ref-title", cleanBib(it.r.title)), ". ");
        if (it.r.venue) bibLine.append(h("em", "sk-ref-venue", cleanBib(it.r.venue)), ".");
      } else {
        bibLine.append(h("span", "sk-ref-title", it.key), " — 文獻庫（library.bib）找不到此筆資料");
      }
      bibLine.append(" ", h("span", "sk-ref-key mono", it.key));
      body.append(bibLine);

      if (it.purpose) body.append(h("div", "sk-ref-note", `本篇用途：${it.purpose}`));
      if (it.r?.one_liner) body.append(h("div", "sk-ref-note", cleanBib(it.r.one_liner)));

      if (it.uses.length) {
        const uses = h("div", "sk-ref-uses");
        uses.append(h("span", "sk-ref-ulbl", "引用於"));
        for (const u of it.uses) {
          const jump = h("button", "sk-ref-para", `¶${u.n}`);
          jump.type = "button";
          jump.title = find(u.id)?.para?.say || `跳到第 ${u.n} 段`;
          jump.onclick = () => {
            S.highlightRef = null;
            S.tab = "skeleton";
            draw();
            const a = S.root.querySelector(`.sk-canvas [data-id="${u.id}"]`);
            a?.scrollIntoView({ block: "center", behavior: calm() ? "auto" : "smooth" });
            a?.focus();
          };
          uses.append(jump);
        }
        body.append(uses);
      }

      const acts = h("div", "sk-ref-acts");
      if (it.uses.length) {
        const vBtn = btn("核查", (e) => {
          if (it.uses.length === 1) triggerVerify(it.uses[0].id, it.key);
          else menu(e.currentTarget, it.uses.map((u) => [`核查 ¶${u.n}：${(find(u.id)?.para?.say || "").slice(0, 22)}`, () => triggerVerify(u.id, it.key)]));
        }, "btn small");
        vBtn.disabled = working();
        acts.append(vBtn);
      }
      if (it.r?.pdf_found) acts.append(btn("開 PDF", () => openRefPdf(it.key), "ghost small"));
      if (it.r?.doi) {
        const a = h("a", "ghost small sk-refpop-link", "DOI");
        a.href = it.r.doi.startsWith("http") ? it.r.doi : `https://doi.org/${it.r.doi}`;
        a.target = "_blank";
        a.rel = "noopener";
        acts.append(a);
      }
      row.append(numCol, body, acts);
      list.append(row);
    }
    wrap.append(list);
    return wrap;
  }

  // ── 素材（單欄由上到下，隱藏空類別）─────────────────────
  function inventory() {
    const v = S.view;
    const scroll = group(h("div", "sk-scroll"), "inv-scroll");
    const main = group(h("div", "sk-inv"), "inv");
    const keep = () => S.view.inventory.filter((x) => x.keep).map((x) => x.id);
    for (const [kind, zh] of KINDS) {
      const items = v.inventory.filter((x) => x.kind === kind);
      const showAdd = S.invAddKind === kind;
      if (!items.length && !showAdd) continue;
      const tk = TARGET_OF[kind];
      const range = (kind !== "flow" && tk && v.targets?.[tk]) || null;
      const n = range ? v.inventory.filter((x) => x.keep && TARGET_OF[x.kind] === tk).length : 0;
      const invFloatSigs = items.map((x) => (x.label ? floatCardData(x.label) : null));
      const sec = leaf(h("section", "sk-invsec"), kind, [items, range, n, invFloatSigs, showAdd]);
      const hd = h("header", "sk-invhead");
      hd.append(h("h3", "", zh), h("span", "sk-count", String(items.filter((x) => x.keep).length)));
      if (range) {
        const t = h("span", "sk-target", `${kind === "figure" && n !== items.filter((x) => x.keep).length ? `含流程圖 ${n}・` : ""}期刊 ${range[0]}–${range[1]}`);
        if (n < range[0] || n > range[1]) t.classList.add("off");
        hd.append(t);
      }
      sec.append(hd);
      for (const x of items) {
        const row = h("label", "sk-invrow");
        const cb = h("input");
        cb.type = "checkbox";
        cb.checked = x.keep;
        cb.onchange = () => { const it = S.view.inventory.find((y) => y.id === x.id); if (it) it.keep = cb.checked; draw(); post("/inventory", { keep: keep(), add: [] }, "素材"); };
        const fd = x.label ? floatCardData(x.label) : null;
        const body = h("span", "sk-invbody");
        const topLine = h("span", "sk-inv-top");
        topLine.append(h("b", "sk-inv-title", x.title));
        const acts = h("span", "sk-inv-acts");
        if (x.pending) acts.append(h("span", "sk-pend", "等資料"));
        const toolKind = x.tool === "flow" || x.kind === "flow" ? "flow" : x.tool === "plot" ? "plot" : null;
        if (toolKind && x.label && typeof PCDraft !== "undefined" && PCDraft.makeFloat) {
          const b = h("button", "ghost small sk-fig-btn", toolKind === "flow" ? "畫流程圖" : "繪圖");
          b.type = "button";
          if (fd?.file) b.title = toolKind === "flow" ? "編輯流程圖" : "編輯圖表";
          b.onclick = (e) => { e.preventDefault(); e.stopPropagation(); triggerMakeFloat(x.label, toolKind, fd?.file || ""); };
          acts.append(b);
        }
        if (acts.children.length) topLine.append(acts);
        body.append(topLine);

        if (x.label || x.evidence.length) {
          const meta = h("span", "sk-inv-meta");
          if (x.label) meta.append(h("span", "sk-ref", x.label));
          x.evidence.forEach((e) => meta.append(h("span", "sk-src", e)));
          body.append(meta);
        }

        const cap = fd?.caption && fd.caption !== x.title ? fd.caption : "";
        if (x.note) body.append(h("span", "sk-invnote", x.note));
        else if (cap) body.append(h("span", "sk-invnote", cap));
        const url = fd?.file ? figUrl(fd.file, fd.v) : "";
        if (url) {
          const img = h("img", "sk-inv-thumb");
          img.src = url;
          img.alt = x.title || x.label;
          img.loading = "lazy";
          img.onerror = () => img.remove();
          body.append(img);
        }
        row.append(cb, body);
        sec.append(row);
      }
      if (showAdd) {
        const addRow = h("div", "sk-invadd");
        const inp = h("input", "sk-input");
        const key = `inv:${kind}`;
        inp.placeholder = `輸入新的${zh}名稱，按 Enter 加入（Esc 取消）`;
        inp.dataset.k = key;
        inp.value = S.drafts[key] ?? "";
        inp.oninput = () => { S.drafts[key] = inp.value; };
        inp.onkeydown = (e) => {
          if (e.key === "Escape") { e.preventDefault(); S.invAddKind = null; draw(); }
          else if (e.key === "Enter" && !composing(e) && inp.value.trim()) {
            const title = inp.value.trim();
            delete S.drafts[key];
            inp.value = "";
            S.invAddKind = null;
            post("/inventory", { keep: keep(), add: [{ kind, title, note: "" }] }, "素材");
          }
        };
        addRow.append(inp);
        sec.append(addRow);
      }
      main.append(sec);
    }

    const addBar = leaf(h("div", "sk-inv-addbar"), "inv-addbar", [S.invAddKind]);
    addBar.append(h("span", "sk-inv-addlbl", "新增素材"));
    for (const [kind, zh] of KINDS) {
      const b = h("button", `sk-secpill${S.invAddKind === kind ? " active" : ""}`, `＋ ${zh}`);
      b.type = "button";
      b.onclick = () => {
        S.invAddKind = S.invAddKind === kind ? null : kind;
        draw();
        if (S.invAddKind) S.root.querySelector(`[data-k="inv:${kind}"]`)?.focus();
      };
      addBar.append(b);
    }
    main.append(addBar);

    const unused = v.unused_results ?? [];
    if (unused.length) {
      const usec = leaf(h("section", "sk-invsec sk-unused-sec"), "unused", [unused]);
      const uhd = h("header", "sk-invhead");
      uhd.append(h("h3", "", "未單獨成表的實驗結果（已保留於證據庫）"), h("span", "sk-count", String(unused.length)));
      usec.append(uhd);
      for (const u of unused) {
        const row = h("div", "sk-invrow sk-unused-row");
        const body = h("div", "sk-invbody");
        const topLine = h("div", "sk-inv-top");
        topLine.append(h("b", "sk-inv-title", u.title || u.id), h("span", "sk-src", u.id));
        body.append(topLine);
        if (u.reason) body.append(h("span", "sk-unused-note", u.reason));
        row.append(body);
        usec.append(row);
      }
      main.append(usec);
    }
    const busy = working();
    const foot = leaf(h("div", "sk-invfoot"), "foot", [v.exists, v.can_convert, busy]);
    if (!v.exists && v.can_convert) {
      const conv = btn("改用骨架", () => { S.pregenTriggeredForPlan = false; post("/convert", {}, "改用骨架"); }, "btn");
      conv.disabled = busy;
      foot.append(conv);
    }
    const go = btn(v.exists ? "重排骨架" : "排骨架", async (e) => {
      if (working()) return;
      if (S.view.exists && !(await sure(e.currentTarget, ["重排骨架？", "現在的骨架會先存一份。"], "重排"))) return;
      S.pregenTriggeredForPlan = false;
      post("/plan", { redo: !!S.view.exists, ...modelOf("skeleton") }, "排骨架");
    }, v.exists ? "btn" : "btn primary");
    go.disabled = busy;
    foot.append(go);
    main.append(foot);
    scroll.append(main);
    return scroll;
  }

  // ── 風格 ─────────────────────────────────────────────
  function styleView() {
    const main = leaf(h("div", "sk-style"), "style", [S.style]);
    if (!S.style) { main.append(h("p", "sk-wait", "…")); S.call("/style").then((r) => { S.style = r; if (S.tab === "style") draw(); }, (e) => toast(e.message, { err: true })); return main; }
    const fmt = (x) => (Number.isInteger(x) ? String(x) : Math.abs(x) < 1 ? x.toFixed(2) : x.toFixed(1));
    for (const s of S.style.sections) {
      const sec = h("section", "sk-invsec");
      const hd = h("div", "sk-srow sk-shead");
      hd.append(h("h3", "", SEC_ZH[find(s.id)?.section?.role] ?? s.title), h("span"), h("span", "sk-sval", "草稿"), h("span", "sk-smine", "我的"));
      sec.append(hd);
      for (const r of s.rows) {
        const row = h("div", "sk-srow");
        if (r.ok === false) row.classList.add("off");
        row.append(h("span", "sk-slabel", r.label));
        const track = h("span", "sk-track");
        const one = r.mine && r.mine[0] === r.mine[1];
        if (r.mine && r.draft != null) {
          // the author's range is the middle half of the track, the draft's value on the same scale;
          // a single typical value is a tick in the middle, the draft left or right of it
          const [lo, hi] = r.mine;
          const pos = one ? (r.draft === lo ? 50 : r.draft < lo ? 22 : 78) : Math.max(0, Math.min(100, 25 + ((r.draft - lo) / (hi - lo)) * 50));
          const mark = h("i", "sk-mark");
          mark.style.left = `${pos}%`;
          track.append(h("i", one ? "sk-band one" : "sk-band"), mark);
        } else track.classList.add("none");
        row.append(track, h("span", "sk-sval", r.draft == null ? "—" : fmt(r.draft)), h("span", "sk-smine", !r.mine ? "" : one ? fmt(r.mine[0]) : `${fmt(r.mine[0])}–${fmt(r.mine[1])}`));
        sec.append(row);
      }
      for (const p of s.paras) {
        const b = h("button", "sk-sissue");
        b.type = "button";
        b.append(h("span", "sk-n", `¶${paras().findIndex((x) => x.id === p.id) + 1}`), h("span", "", p.issues.join("、")));
        b.onclick = () => { S.tab = "skeleton"; draw(); const a = S.root.querySelector(`.sk-canvas [data-id="${p.id}"]`); a?.scrollIntoView({ block: "center" }); a?.focus(); };
        sec.append(b);
      }
      main.append(sec);
    }
    return main;
  }

  // ── the frame of the page ────────────────────────────
  function head() {
    const v = S.view;
    const allParas = paras();
    const written = allParas.some((p) => p.text);
    const busy = working();
    const staleCount = allParas.filter(isStaleOrFailed).length;
    const bar = leaf(h("div", "sk-head"), "head", [S.tab, v.exists, v.job, v.dirty, v.can_undo, S.hints, written, busy, S.cancelled, staleCount, v.sections.map((s) => [s.id, s.title])]);
    const tabs = h("div", "seg");
    for (const [id, label] of [["inventory", "素材"], ["skeleton", "骨架"], ["refs", "文獻"], ["style", "風格"]]) {
      const b = btn(label, () => { S.tab = id; if (id === "style") S.style = null; if (id === "refs") S.highlightRef = null; draw(); }, "");
      b.setAttribute("aria-pressed", S.tab === id);
      b.disabled = id !== "inventory" && !v.exists;
      tabs.append(b);
    }
    bar.append(tabs);
    if (v.job?.error) bar.append(h("span", "chip err", `${v.job.label}：${v.job.error}`));
    else if (S.cancelled) {
      bar.append(h("span", "chip sk-interrupted", "已停止監看"), btn("恢復檢查", resumeWatch, "ghost small sk-resume"));
    } else if (busy) {
      // a long job counts its seconds, so waiting never looks like being stuck (tick() keeps it current)
      const c = h("span", "chip busy sk-job", jobText() || "處理中");
      bar.append(c, btn("停止", cancelJob, "ghost small sk-stop"));
    }
    bar.append(h("span", "sk-grow"));
    if (v.exists && S.tab === "skeleton") {
      const undo = ico("undo", "復原 ⌘Z", () => op({ op: "undo" }), "ico");
      undo.disabled = !v.can_undo;
      const lay = btn("提示", () => { S.hints = !S.hints; draw(); }, "ghost sk-layer");
      lay.setAttribute("aria-pressed", S.hints);
      const writeIn = async (at, id) => {
        if (working()) return;
        const left = S.view.threads.filter(isOpenQ).length;
        if (left && !(await sure(at, [`還有 ${left} 題沒答`, "現在寫，之後的回答要再重寫那幾段。"], "照寫"))) return;
        post("/write", { id, ...modelOf("write") }, "寫文字");
      };
      const write = btn("寫文字", (e) => {
        if (working()) return;
        const at = e.currentTarget;
        const readyN = readyForPregen().length;
        menu(at, [
          ["還沒寫的全部", () => writeIn(at, "all")],
          ...(readyN > 0 ? [[`預生成無待答段落 (${readyN})`, () => post("/pregen", { ...modelOf("write") }, "背景預生成")]] : []),
          ...S.view.sections.map((s) => [SEC_ZH[s.role] ?? s.title, () => writeIn(at, s.id)]),
        ]);
      }, "btn small");
      write.disabled = busy;
      const save = btn("暫存", () => post("/save", {}, "暫存"), "btn small sk-save");
      save.disabled = !v.dirty || busy;
      if (v.dirty) save.dataset.dirty = "1";
      const place = btn("放進論文", async (e) => {
        if (!(await sure(e.currentTarget, ["放進論文？", "論文裡這些章節原有的文字會先存一份，並自動生成尚未產出的流程圖與統計圖。"], "放進論文"))) return;
        const res = await post("/place", { auto_floats: true }, "放進論文");
        if (res) {
          if (typeof PCDraft !== "undefined" && PCDraft.syncPlacedFloats) await PCDraft.syncPlacedFloats();
          toast(res.job?.kind === "floats" ? "已放進論文，背景生成圖表中…" : "已放進論文");
        }
      }, "btn small");
      place.disabled = !written || busy;
      bar.append(undo, lay, h("span", "vsep"), save);
      if (window.PCResultIntake && paperId()) {
        const intakeBtn = btn("匯入新結果", () => PCResultIntake.open(paperId()), "ghost small");
        intakeBtn.disabled = busy;
        bar.append(intakeBtn);
      }
      if (staleCount > 0) {
        const retryStale = btn(`重寫失敗／過期段落 (${staleCount})`, () => post("/rewrite-stale", {}, "重寫過期段落"), "ghost small sk-retry-stale");
        retryStale.disabled = busy;
        bar.append(retryStale);
      }
      bar.append(write, place);
    }
    return bar;
  }

  const jobText = () => {
    const j = S.view?.job;
    if (!j) return "";
    const label = j.label === "預先寫段落" ? "背景預生成中…" : j.label;
    const sec = S.jobSince ? Math.round((Date.now() - S.jobSince) / 1000) : 0;
    return `${label}${j.total > 1 ? ` ${j.done}/${j.total}` : ""}${sec >= 3 ? `　${sec} 秒` : ""}`;
  };
  const tick = () => { const c = S.root?.querySelector(".sk-job"); if (c) c.textContent = jobText() || "處理中"; };

  function build() {
    const v = S.view;
    const top = h("div");
    if (!v) { top.append(leaf(h("p", "sk-wait", S.err ?? "…"), "wait", S.err ?? "")); return top; }
    top.append(head());
    const idx = buildCiteIndex(v);
    const body = group(h("div", "sk-body"), `body:${v.exists ? S.tab : "inventory"}`);
    if (S.tab === "inventory" || !v.exists) body.append(inventory());
    else if (S.tab === "refs") body.append(refsView(idx));
    else if (S.tab === "style") body.append(styleView());
    else {
      body.classList.add("sk-single-col");
      body.append(hudBar(idx));
      const scroll = group(h("div", "sk-scroll"), "scroll");
      const page = group(h("div", "sk-page"), "page");
      page.append(canvas(idx));
      scroll.append(page);
      body.append(scroll);
    }
    top.append(body);
    return top;
  }

  function draw() {
    if (!S.root) return;
    // what is being typed survives a redraw, also when its card had to be rebuilt
    const a = document.activeElement;
    const keep = a && S.root.contains(a) && a.dataset?.k ? { k: a.dataset.k, s: a.selectionStart, e: a.selectionEnd } : null;
    S.inline = S.root.clientWidth < 900;
    S.root.classList.toggle("sk-inline", S.inline);
    S.root.classList.toggle("sk-nohints", !S.hints);
    const next = build();
    S.redrawing = true;
    // morph keeps the root's own attributes: only the children are matched
    const shell = S.root.cloneNode(false);
    shell.append(...next.children);
    morph(S.root, shell);
    S.redrawing = false;
    place();
    settle();
    const now = document.activeElement;
    const want = keep?.k ?? (S.editing ? `${S.editing.field}:${S.editing.id}` : null);
    if (want && now?.dataset?.k !== want) {
      const n = S.root.querySelector(`[data-k="${CSS.escape(want)}"]`);
      if (n) {
        n.focus({ preventScroll: true });
        try { keep ? n.setSelectionRange(keep.s, keep.e) : n.setSelectionRange(n.value.length, n.value.length); } catch { /* not a text field */ }
      }
    }
  }

  function mount(root, opt) {
    clearTimeout(S.poll);
    clearInterval(S.clock);
    S.ro?.disconnect();
    S = fresh();
    S.clock = setInterval(tick, 1000);
    S.root = root;
    S.call = opt.call;
    root.replaceChildren();
    root.classList.add("sk-root");
    root.onkeydown = (e) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "z" && !e.shiftKey && !e.target.matches("textarea, input")) {
        e.preventDefault();
        if (S.view?.can_undo) op({ op: "undo" });
      } else if (!e.metaKey && !e.ctrlKey && !e.altKey && /^[1-9]$/.test(e.key) && !e.target.matches("textarea, input")) {
        const t = thread(nextThread());
        const opt = isOpenQ(t) ? t.options[+e.key - 1] : null;
        if (opt) { e.preventDefault(); answer(t.id, "", [opt.id]); }
      }
    };
    root.onmouseup = () => setTimeout(showSelectionBar, 10);
    root.onkeyup = (e) => {
      if (e.shiftKey && e.key.startsWith("Arrow")) setTimeout(showSelectionBar, 10);
      else if (e.key === "Escape") {
        closePopovers();
        if (S.drawer && !e.target.matches("textarea, input")) { S.drawer = null; draw(); }
      }
    };
    root.onmousedown = (e) => { if (!e.target.closest?.(".sk-selbar")) document.querySelectorAll(".sk-selbar").forEach((n) => n.remove()); };
    S.ro = new ResizeObserver(() => { if ((root.clientWidth < 900) !== S.inline) draw(); else place(); });
    S.ro.observe(root);
    draw();
    loadRefs();
    return S.call("").then((v) => setView(v, true), (e) => { S.err = e.message; draw(); });
  }

  function open(paper) {
    let dlg = document.querySelector("#dlgSkeleton");
    if (!dlg) {
      dlg = h("dialog", "dialog big sk-dialog");
      dlg.id = "dlgSkeleton";
      dlg.setAttribute("aria-label", "骨架");
      const box = h("div", "dlg");
      const hd = h("div", "dlg-head");
      hd.append(h("h2", "", "骨架"), ico("x", "關閉 Esc", () => dlg.close(), "ico close"));
      const root = h("div");
      root.id = "skRoot";
      box.append(hd, root);
      dlg.append(box);
      document.body.append(dlg);
      dlg.addEventListener("close", () => { clearTimeout(S.poll); clearInterval(S.clock); });
    }
    const base = `/api/papers/${encodeURIComponent(paper)}/draft/skeleton`;
    dlg.showModal();
    return mount(dlg.querySelector("#skRoot"), { call: (path, body, extra) => api(base + path, body, undefined, extra) });
  }

  /** Stop looking for changes (the page is put away; mount starts again). */
  const stop = () => { clearTimeout(S.poll); clearInterval(S.clock); S.ac?.abort(); S.ac = null; S.ro?.disconnect(); closePopovers(); };

  // ── L-Echo selection bridge (LoreSelection.watch in write.js) ──
  const isOpen = () => !!(S.root?.isConnected && S.root.getBoundingClientRect().width > 0 && S.view?.exists && S.tab === "skeleton");

  function gatherFrom(paraEl, paraId, p, text, el) {
    const found = find(paraId);
    if (!found?.para) return null;
    const field = el?.closest?.(".sk-text") ? "text" : el?.closest?.(".sk-say") ? "say" : (p.text ? "text" : "say");
    const full = p[field] || "";
    const pos = full.indexOf(text);
    const prefix = pos >= 0 ? full.slice(Math.max(0, pos - 120), pos) : "";
    const suffix = pos >= 0 ? full.slice(pos + text.length, pos + text.length + 120) : "";

    // Include cited papers' bibliographic info in context so L-Echo knows what [1], [2]... refer to
    const idx = buildCiteIndex();
    const citeKeys = [];
    for (const k of p.cites ?? []) if (k && !citeKeys.includes(k)) citeKeys.push(k);
    for (const k of extractCiteKeys(p.text)) if (k && !citeKeys.includes(k)) citeKeys.push(k);
    let refCtx = "";
    if (citeKeys.length) {
      refCtx = "\n\n引用文獻對照：\n" + citeKeys.map((k) => {
        const r = S.refs.get(k);
        const num = idx.numOf.get(k);
        const tag = num != null ? `[${num}]` : `[${k}]`;
        if (!r) return `${tag} ${k}（文獻庫未建檔）`;
        const meta = [r.authors, r.year, cleanBib(r.venue)].filter(Boolean).join(", ");
        const note = S.purposes[k] || cleanBib(r.one_liner || "");
        return `${tag} ${k} (${meta}) — ${cleanBib(r.title)}${note ? `；重點：${note}` : ""}`;
      }).join("\n");
    }
    const secName = SEC_ZH[found.section?.role] ?? found.section?.title ?? "";
    const context = (`段落大意：${p.say}\n${p.text ? `正文：${p.text}` : ""}${refCtx}`).slice(0, 2500);
    S.echoSel = { paraId, field, rawText: text };
    return {
      doc: paperId(),
      source: secName ? `骨架 · ${secName}` : "骨架",
      text,
      prefix,
      suffix,
      context,
      scope: found.section?.title ?? "",
      keep: [],
    };
  }

  function gather() {
    if (S.echoPending) return S.echoPending;
    if (!isOpen()) return null;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return null;
    const text = sel.toString().replace(/\s+/g, " ").trim();
    if (text.length < 2) return null;
    const range = sel.getRangeAt(0);
    const anc = range.commonAncestorContainer;
    const el = anc.nodeType === 1 ? anc : anc.parentElement;
    if (!el || !S.root.contains(el) || el.closest("textarea, input, .sk-thread, .sk-refpop, .sk-citepick, .sk-selbar")) return null;
    const paraEl = el.closest(".sk-para");
    const paraId = paraEl?.dataset?.id;
    const p = paraId ? find(paraId)?.para : null;
    if (!p) return null;
    return gatherFrom(paraEl, paraId, p, text, el);
  }

  function apply(after) {
    const es = S.echoSel;
    if (!es) return "沒有選取的文字";
    const p = find(es.paraId)?.para;
    if (!p) return "段落已不存在";
    const cur = p[es.field] || "";
    if (!cur.includes(es.rawText)) return "原文已變動，請重新選取";
    const updated = cur.replace(es.rawText, after);
    op({ op: "edit", id: es.paraId, fields: { [es.field]: updated } });
    return true;
  }

  return { open, mount, stop, isOpen, gather, apply, state: () => S, redraw: draw };
})();
