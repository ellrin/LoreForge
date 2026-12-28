// Writing toolbar over the page: text style, math, inserted elements and
// links, 潤飾 and 收藏句型. Inline tools act at the caret of the paragraph being edited (or
// start editing the current one); blocks (equation, figure, list) become a
// paragraph of their own after the caret or after the current paragraph.

const PCWrite = (() => {
  const SYMBOLS = [
    ["α", "alpha"], ["β", "beta"], ["γ", "gamma"], ["δ", "delta"], ["ε", "epsilon"], ["ζ", "zeta"], ["η", "eta"], ["θ", "theta"],
    ["κ", "kappa"], ["λ", "lambda"], ["μ", "mu"], ["ν", "nu"], ["ξ", "xi"], ["π", "pi"], ["ρ", "rho"], ["σ", "sigma"],
    ["τ", "tau"], ["φ", "phi"], ["χ", "chi"], ["ψ", "psi"], ["ω", "omega"],
    ["Γ", "Gamma"], ["Δ", "Delta"], ["Θ", "Theta"], ["Λ", "Lambda"], ["Π", "Pi"], ["Σ", "Sigma"], ["Φ", "Phi"], ["Ψ", "Psi"], ["Ω", "Omega"],
    ["∑", "sum"], ["∏", "prod"], ["∫", "int"], ["∂", "partial"], ["∇", "nabla"], ["√", "sqrt{}"], ["∞", "infty"],
    ["±", "pm"], ["×", "times"], ["·", "cdot"], ["÷", "div"], ["∘", "circ"], ["⊗", "otimes"], ["⊕", "oplus"],
    ["≤", "leq"], ["≥", "geq"], ["≠", "neq"], ["≈", "approx"], ["≡", "equiv"], ["∝", "propto"], ["∼", "sim"],
    ["∈", "in"], ["∉", "notin"], ["⊂", "subset"], ["⊆", "subseteq"], ["∪", "cup"], ["∩", "cap"], ["∅", "emptyset"],
    ["→", "rightarrow"], ["←", "leftarrow"], ["⇒", "Rightarrow"], ["⇔", "Leftrightarrow"], ["↦", "mapsto"],
    ["∀", "forall"], ["∃", "exists"], ["¬", "neg"], ["∧", "land"], ["∨", "lor"],
    ["ℝ", "mathbb{R}"], ["ℕ", "mathbb{N}"], ["ℤ", "mathbb{Z}"], ["𝔼", "mathbb{E}"], ["ℓ", "ell"],
    ["x̂", "hat{x}"], ["x̄", "bar{x}"], ["x̃", "tilde{x}"], ["ẋ", "dot{x}"], ["‖·‖", "|x\\|"],
  ];
  const REF_PREFIX = { fig: "Fig.~\\ref", tab: "Table~\\ref", sec: "Section~\\ref", alg: "Algorithm~\\ref", thm: "Theorem~\\ref", eq: "\\eqref" };

  const active = () => document.querySelector(".para textarea");

  /** The textarea to work in: the one open, or the current paragraph opened for editing. */
  function editor() {
    const ta = active();
    if (ta) return ta;
    if (!state.paper || !curSection()) { LoreShell.toast("先開啟一篇論文"); return null; }
    const p = paraEl(state.cur.s, state.cur.p);
    if (!p) { LoreShell.toast("先點一下要寫的段落"); return null; }
    edit(p, state.cur.s, state.cur.p);
    const t = active();
    if (t) t.setSelectionRange(t.value.length, t.value.length);
    return t;
  }

  function changed(ta) { ta.dispatchEvent(new Event("input")); ta.focus(); }

  /** Wrap the selection (or a placeholder) in before…after, selecting the inside. */
  function wrap(before, after, placeholder = "") {
    const ta = editor();
    if (!ta) return;
    const { selectionStart: a, selectionEnd: b } = ta;
    const inner = ta.value.slice(a, b) || placeholder;
    ta.setRangeText(before + inner + after, a, b, "end");
    ta.setSelectionRange(a + before.length, a + before.length + inner.length);
    changed(ta);
  }

  /** Insert text at the caret; the caret goes to `caret` within it (default: end). */
  function put(text, caret = text.length) {
    const ta = editor();
    if (!ta) return;
    const a = ta.selectionStart;
    ta.setRangeText(text, a, ta.selectionEnd, "end");
    ta.setSelectionRange(a + caret, a + caret);
    changed(ta);
  }

  // Inside $…$ (an odd number of unescaped $ before the caret)?
  function inMath(ta) {
    const before = ta.value.slice(0, ta.selectionStart).replace(/\\\$/g, "");
    return (before.match(/\$/g)?.length ?? 0) % 2 === 1 || /\\begin\{(equation|align|gather|multline)\*?\}(?![\s\S]*\\end\{)/.test(before);
  }

  /** A block on its own paragraph: at the caret while editing, else after the current paragraph. */
  async function block(text, caret) {
    const ta = active();
    if (ta) {
      const a = ta.selectionStart;
      const pre = ta.value.slice(0, a).replace(/\s+$/, "");
      const post = ta.value.slice(ta.selectionEnd).replace(/^\s+/, "");
      const head = pre ? `${pre}\n\n` : "";
      ta.value = `${head}${text}${post ? `\n\n${post}` : ""}`;
      ta.setSelectionRange(head.length + caret, head.length + caret);
      changed(ta);
      return;
    }
    if (!state.paper || !curSection()) return LoreShell.toast("先開啟一篇論文");
    const si = state.cur.s, pi = sections()[si].paragraphs.length ? state.cur.p + 1 : 0;
    sections()[si].paragraphs.splice(pi, 0, text);
    try { await saveSection(si); } catch (e) { LoreShell.toast(`儲存失敗：${e.message}`, { err: true }); }
    state.cur = { s: si, p: pi };
    refreshSection(si);
    const p = paraEl(si, pi);
    if (!p) return;
    edit(p, si, pi);
    active()?.setSelectionRange(caret, caret);
  }

  // ── popovers ──
  function popover(anchor, build) {
    document.querySelector(".wb-pop")?.remove();
    const p = el("div", "pop wb-pop");
    build(p);
    document.body.append(p);
    const r = anchor.getBoundingClientRect();
    const h = p.offsetHeight;
    // below the anchor; above it when there is no room (a right-click near the bottom)
    p.style.top = `${r.bottom + 6 + h > innerHeight - 8 && r.top - h - 6 > 8 ? r.top - h - 6 : Math.max(8, Math.min(r.bottom + 6, innerHeight - h - 8))}px`;
    p.style.left = `${Math.max(8, Math.min(r.left, innerWidth - p.offsetWidth - 8))}px`;
    const close = (e) => { if (!p.contains(e.target) && e.target !== anchor) { p.remove(); document.removeEventListener("mousedown", close, true); } };
    setTimeout(() => document.addEventListener("mousedown", close, true));
    p.addEventListener("keydown", (e) => { if (e.key === "Escape") { p.remove(); active()?.focus(); } });
    return p;
  }

  function symbols(anchor) {
    const ta = editor();
    if (!ta) return;
    popover(anchor, (p) => {
      p.classList.add("sym-pop");
      const q = el("input", "search");
      q.placeholder = "alpha、leq…";
      const grid = el("div", "sym-grid");
      const draw = () => {
        grid.innerHTML = "";
        const f = q.value.trim().toLowerCase();
        SYMBOLS.filter(([, cmd]) => !f || cmd.toLowerCase().includes(f)).forEach(([glyph, cmd]) => {
          const b = el("button", "sym", glyph);
          b.title = `\\${cmd}`;
          b.onmousedown = (e) => e.preventDefault();
          b.onclick = () => {
            const tex = `\\${cmd}`;
            const caret = tex.includes("{}") ? tex.indexOf("{}") + 1 : tex.length;
            if (inMath(ta)) put(tex, caret);
            else put(`$${tex}$`, caret + 1);
          };
          grid.append(b);
        });
      };
      q.oninput = draw;
      q.onkeydown = (e) => { if ((e.key === "Enter" && !e.isComposing)) grid.querySelector("button")?.click(); };
      draw();
      p.append(q, grid);
      setTimeout(() => q.focus());
    });
  }

  /** What a reference to `key` writes: the template's form (tex.js) or the default prefix. */
  function refSnippet(kind, key, atSentenceStart) {
    return PCTex.refSnippet?.(kind, key, atSentenceStart) ?? `${REF_PREFIX[kind] ?? "\\ref"}{${key}}`;
  }
  /** Nothing but spaces since the last . ! ? (or the paragraph's start). */
  const sentenceStart = (before) => { const t = before.replace(/[\s~]+$/, ""); return !t || /[.!?]$/.test(t); };

  // ── what each label stands for: a caption's start, a heading, an equation ──
  const labelCache = new Map(); // paragraph text → { key: [text, isTex] }
  /** Inside of the {…} group opening at i. */
  function groupAt(s, i) {
    let d = 0;
    for (let k = i; k < s.length; k++) {
      if (s[k] === "\\") { k++; continue; }
      if (s[k] === "{") d++;
      else if (s[k] === "}" && --d === 0) return s.slice(i + 1, k);
    }
    return s.slice(i + 1);
  }
  const plain = (tex) => PCFind.mask(tex).replace(/[\0\u0001]/g, "").replace(/[\s~]+/g, " ").trim();
  function labelTexts(text) {
    let out = labelCache.get(text);
    if (out) return out;
    out = {};
    const opened = (re) => [...text.matchAll(re)].map((m) => ({ at: m.index, body: groupAt(text, m.index + m[0].length - 1) }));
    const caps = opened(/\\caption\*?\s*(?:\[[^\]]*\])?\s*\{/g);
    const heads = opened(/\\(?:sub)*section\*?\s*\{/g);
    const near = (list, at) => [...list].reverse().find((c) => c.at < at) ?? list.find((c) => c.at > at);
    for (const m of text.matchAll(/\\label\s*\{([^}]*)\}/g)) {
      const c = near(caps, m.index) ?? near(heads, m.index);
      if (c) { out[m[1]] = [plain(c.body), false]; continue; }
      // an equation: its own LaTeX up to the label
      const b = text.lastIndexOf("\\begin{", m.index);
      const from = b < 0 ? 0 : text.indexOf("}", b) + 1;
      out[m[1]] = [text.slice(from, m.index).replace(/\s+/g, " ").trim(), true];
    }
    if (labelCache.size > 2000) labelCache.clear();
    labelCache.set(text, out);
    return out;
  }
  function describeLabels() {
    const all = {};
    sections().forEach((s) => {
      (s.tail?.match(/\\label\{([^}]*)\}/g) ?? []).forEach((l) => (all[l.slice(7, -1)] = [plain(s.title), false]));
      s.paragraphs.forEach((t) => { if (t.includes("\\label")) Object.assign(all, labelTexts(t)); });
    });
    return all;
  }

  /** Pick a label to refer to: number and the start of its caption, heading or
   *  equation. Without `pick` the reference goes in at the caret of the
   *  paragraph being edited; with it, pick(kind, key) inserts it. */
  function references(anchor, pick) {
    const labels = PCTex.labels, kinds = PCTex.kinds;
    const ORDER = ["fig", "tab", "eq", "thm", "alg", "sec"];
    const rank = (k) => { const i = ORDER.indexOf(kinds[k]); return i < 0 ? ORDER.length : i; };
    const keys = Object.keys(labels).map((k, i) => [k, i]).sort((a, b) => rank(a[0]) - rank(b[0]) || a[1] - b[1]).map(([k]) => k);
    if (!keys.length) return LoreShell.toast("論文裡還沒有 \\label");
    const ta = pick ? null : editor();
    if (!pick && !ta) return;
    const texts = describeLabels();
    return popover(anchor, (p) => {
      p.classList.add("ref-pop");
      const q = el("input", "search");
      q.placeholder = "搜尋圖、表、式、章節";
      const list = el("div", "ref-pick");
      const NAME = { fig: "Fig.", tab: "Table", eq: "", sec: "Section", alg: "Algorithm", thm: "Theorem" };
      // each row reads as the reference will read in the text (the journal's word; equations as (1))
      const label = (k) => {
        const kind = kinds[k], n = labels[k];
        const w = (PCTex.refWord?.(kind, false, NAME) ?? NAME[kind] ?? "").trim();
        return (kind === "eq" ? `${w} (${n})` : `${w} ${n}`).trim();
      };
      const choose = (k) => {
        p.remove();
        if (pick) return pick(kinds[k], k);
        put(refSnippet(kinds[k], k, sentenceStart(ta.value.slice(0, ta.selectionStart))));
      };
      const draw = () => {
        list.innerHTML = "";
        const f = q.value.trim().toLowerCase();
        keys.forEach((k) => {
          const what = label(k);
          const [cap, tex] = texts[k] ?? ["", false];
          if (f && ![k, what, cap].some((x) => x.toLowerCase().includes(f))) return;
          const b = el("button");
          b.title = k;
          b.append(el("span", "what", what), el("span", `cap${tex || !cap ? " tex" : ""}`, cap || k));
          b.onmousedown = (e) => e.preventDefault();
          b.onclick = () => choose(k);
          list.append(b);
        });
        if (!list.firstChild) list.append(el("p", "empty", "沒有符合的項目"));
      };
      const move = (d) => {
        const bs = [...list.querySelectorAll("button")];
        const i = bs.indexOf(document.activeElement);
        (i + d < 0 ? q : bs[Math.min(i + d, bs.length - 1)])?.focus();
      };
      q.oninput = draw;
      p.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); move(e.key === "ArrowDown" ? 1 : -1); }
        else if ((e.key === "Enter" && !e.isComposing) && e.target === q) list.querySelector("button")?.click();
      });
      draw();
      p.append(q, list);
      setTimeout(() => q.focus());
    });
  }

  // ── collect a sentence into the phrase bank ──
  /** The selection: inside the paragraph being edited, else on the page. */
  function selectedText() {
    const ta = active();
    if (ta && ta.selectionEnd > ta.selectionStart) return ta.value.slice(ta.selectionStart, ta.selectionEnd);
    return String(document.getSelection() ?? "");
  }

  /** Select a sentence, click: the engine splits it into a pattern and
   *  phrases, the user ticks what to keep, and it is saved in one step. */
  async function collect(anchor, picked) {
    const text = (picked ?? selectedText()).trim();
    if (!text) return LoreShell.toast("先選取想收藏的句子");
    const section = roleOf(curSection()?.title ?? "Any");
    const { row, wait } = PCWait.row("拆解中");
    const p = popover(anchor, (p) => {
      p.classList.add("collect-pop");
      p.append(row);
    });
    // closing the popover stops the request too
    const gone = new MutationObserver(() => { if (!p.isConnected) { wait.stop(); gone.disconnect(); } });
    gone.observe(document.body, { childList: true });
    let props;
    try {
      props = await api("/api/decompose", { text, section, engine: chosenEngine() }, "POST", { signal: wait.signal });
    } catch (e) {
      p.innerHTML = "";
      if (PCWait.aborted(e)) { p.remove(); return; }
      p.append(el("p", "note bad", e.message));
      return;
    } finally { wait.end(); gone.disconnect(); }
    p.innerHTML = "";
    const picks = [];
    const group = (label, items, show, kind) => {
      if (!items.length) return;
      const head = el("div", "prop-head");
      head.append(label, el("span", "c", String(items.length)));
      const ul = el("ul", "prop");
      items.forEach((x) => {
        const li = el("li");
        const cb = el("input"); cb.type = "checkbox"; cb.checked = true;
        const [meta, main, sub] = show(x);
        const body = el("div");
        const t = el("div", "t");
        t.append(kind === "phrases" ? slotted(main) : main);
        body.append(el("div", "meta", meta), t);
        if (sub) body.append(el("div", "u", sub));
        li.append(cb, body);
        ul.append(li);
        picks.push([cb, kind, x]);
      });
      p.append(head, ul);
    };
    group("句型", props.phrases, (x) => [`${x.section} · ${x.function} · ${x.position}`, x.template, x.example], "phrases");
    group("片語", props.expressions, (x) => [`${x.kind}${x.section ? " · " + x.section : ""}`, x.text, x.usage], "expressions");
    if (!picks.length) { p.append(el("p", "note", "這句沒有可收藏的句型")); return; }
    const save = el("button", "primary small", "加入句型庫");
    save.onclick = async () => {
      const chosen = { phrases: [], expressions: [] };
      picks.filter(([cb]) => cb.checked).forEach(([, kind, x]) => chosen[kind].push(x));
      if (!chosen.phrases.length && !chosen.expressions.length) { p.remove(); return; }
      // The database editor holds unsaved edits: add there, so its save does not drop these.
      const open = state.db?.dirty;
      if (open?.has("phrases.csv") || open?.has("expressions.csv")) {
        chosen.phrases.forEach((x) => addRow("phrases.csv", { section: x.section, function: x.function, position: x.position, template: x.template, example: x.example, tags: (x.tags ?? []).join(";") }));
        chosen.expressions.forEach((x) => addRow("expressions.csv", { kind: x.kind, text: x.text, usage: x.usage, section: x.section, example: x.example }));
        p.remove();
        return LoreShell.toast("資料庫有未儲存的修改：已加進編輯中的表格，記得儲存", { ms: 6000 });
      }
      save.disabled = true; save.textContent = "儲存中…";
      try {
        const r = await api("/api/phrases/add", chosen);
        const n = r.phrases.length + r.expressions.length;
        const guide = r.guide ?? 0;
        const skipped = chosen.phrases.length + chosen.expressions.length - n - guide;
        const notes = `${skipped ? `（${skipped} 筆已經有了）` : ""}${guide ? `（${guide} 筆是寫作指南的句子，不加入）` : ""}`;
        LoreShell.toast(n ? `已加入 ${n} 筆${notes}` : `沒有加入${notes || "：都已經在句型庫裡了"}`);
        try { state.profile = await api("/api/profile"); } catch {}
        if (typeof refreshGit === "function") refreshGit();
        p.remove();
      } catch (e) {
        save.disabled = false; save.textContent = "加入句型庫";
        LoreShell.toast(e.message, { err: true, ms: 6000 });
      }
    };
    p.append(save);
  }

  // ── 潤飾: the selection's LaTeX, a conversation (commons/ui/polish.js), 套用 as one undo step ──
  /** The selection as source { si, pi, a, b, src }: exact in the paragraph editor; on the drawn
   *  page through the right-click menu's mapper (PCContext.sourceRange). */
  function selectionSource(d) {
    const open = active();
    const ta = d?.ta ?? (open && open.selectionEnd > open.selectionStart ? open : null);
    if (ta) {
      const p = ta.closest(".para");
      const a = d?.ta ? d.a : ta.selectionStart, b = d?.ta ? d.b : ta.selectionEnd;
      return b > a && p ? { si: +p.dataset.s, pi: +p.dataset.p, a, b, src: ta.value } : null;
    }
    const sel = getSelection();
    const range = d?.range ?? (sel?.rangeCount && !sel.isCollapsed ? sel.getRangeAt(0) : null);
    if (!range) return null;
    const at = (n) => (n.nodeType === 3 ? n.parentElement : n)?.closest?.("#paper > .para");
    const p = at(range.startContainer);
    if (!p || at(range.endContainer) !== p) return p ? { cross: true } : null;
    const si = +p.dataset.s, pi = +p.dataset.p;
    const src = sections()[si]?.paragraphs[pi];
    const r = src == null ? null : PCContext.sourceRange(p, src, range);
    return r ? { si, pi, ...r, src } : null;
  }

  /** Put `after` in place of `text` in paragraph (si, pi) through its editor: one ⌘Z. */
  function applyPolish(s, text, after) {
    const p = paraEl(s.si, s.pi);
    let ta = active();
    if (!ta || ta.closest(".para") !== p) {
      if (!p || sections()[s.si]?.paragraphs[s.pi] == null) return "段落已變更，請重新選取";
      edit(p, s.si, s.pi);
      ta = active();
    }
    if (!ta) return "段落已變更，請重新選取";
    let a = s.a;
    if (ta.value.slice(a, a + text.length) !== text) {
      const i = ta.value.indexOf(text);
      if (i < 0 || ta.value.indexOf(text, i + 1) >= 0) return "這段文字已經改過，請重新選取";
      a = i;
    }
    ta.focus();
    ta.setSelectionRange(a, a + text.length);
    // insertText keeps the editor's own undo: ⌘Z takes the whole rewrite back
    if (!document.execCommand("insertText", false, after)) ta.setRangeText(after, a, a + text.length, "end");
    ta.setSelectionRange(a, a + after.length);
    ta.dispatchEvent(new Event("input"));
    return true;
  }

  /** The selection as a rewrite needs it: { paper, s, text, prefix, suffix, context, scope },
   *  `{ cross }` across paragraphs, or null (`d`: the right-click menu's capture). */
  function selectionAnchor(d) {
    const s = selectionSource(d);
    if (!s || s.cross) return s;
    const paras = sections()[s.si]?.paragraphs ?? [];
    return {
      paper: state.paper?.name, s, text: s.src.slice(s.a, s.b), prefix: s.src.slice(0, s.a), suffix: s.src.slice(s.b),
      context: [paras[s.pi - 1], paras[s.pi + 1]].filter(Boolean).join("\n\n"),
      scope: sections()[s.si]?.title ?? "",
    };
  }

  /** Put `after` in place of the anchored selection: one ⌘Z. true, or why not. */
  function applyRewrite(anc, after) {
    if (anc.paper !== state.paper?.name) return "段落已變更，請重新選取";
    return applyPolish(anc.s, anc.text, after);
  }

  /** 潤飾 the selection (`d`: the right-click menu's capture); `preset`: 用字 / 我的風格 pressed. */
  function polish(anchor, d, preset) {
    if (!state.paper) return LoreShell.toast("先開啟一篇論文");
    const anc = selectionAnchor(d);
    if (anc?.cross) return LoreShell.toast("一次潤飾一個段落裡的文字");
    if (!anc) return LoreShell.toast("先選取要潤飾的文字");
    const { text, prefix, suffix, context, scope } = anc;
    LorePolish.open({
      anchor, text, prefix, suffix, context, scope, preset,
      onEcho: window.LoreSelection ? () => sendSelection(null, anc) : undefined,
      apply: async (after) => applyRewrite(anc, after),
    });
  }

  // ── the selection through L-Echo (commons/ui/selection.js): its rewrites land on the anchor sent ──
  let sentAnchor = null;
  let menuCapture = null;   // the right-click menu's capture while 交給 L-Echo gathers
  let echoAnchor = null;    // a pre-resolved selection anchor (e.g. from 潤飾's 交給 L-Echo)
  // Echo can answer about more than it can safely replace. Only quote a selection
  // inside this manuscript. Do not borrow a previous paragraph's write target.
  function paperQuote(d) {
    const page = document.getElementById("paper");
    if (!page || page.closest("[hidden]")) return null;
    const input = d?.ta ?? document.activeElement;
    let text, origin;
    if (input?.matches("textarea, input")) {
      if (!input.matches("textarea.field-edit") || !page.contains(input)) return null;
      text = input.value.slice(d?.ta ? d.a : input.selectionStart, d?.ta ? d.b : input.selectionEnd);
      origin = input;
    } else {
      const sel = getSelection();
      const range = d?.range ?? (sel?.rangeCount && !sel.isCollapsed ? sel.getRangeAt(0) : null);
      if (!range || !page.contains(range.startContainer) || !page.contains(range.endContainer)) return null;
      const node = range.commonAncestorContainer;
      origin = node.nodeType === 1 ? node : node.parentElement;
      text = d?.range ? range.toString() : sel.toString();
    }
    if (!text?.trim()) return null;
    const field = origin?.closest("[data-field]")?.dataset.field;
    const scope = { title: "標題", abstract: "摘要", keywords: "關鍵字", author: "作者", affil: "作者單位" }[field] || "論文選文";
    sentAnchor = null;
    return { doc: state.paper.name, source: state.paper.title || state.paper.name, text, scope, readonly: true };
  }

  function selectionPayload() {
    if (!state.paper) return null;
    const anc = echoAnchor ?? selectionAnchor(menuCapture);
    if (!anc || anc.cross) return paperQuote(menuCapture);
    if (!anc.text.trim() || anc.paper !== state.paper.name) return null;
    sentAnchor = anc;   // the newest selection with text is the one that is (or was just) sent
    const { text, prefix, suffix, context, scope } = anc;
    return { doc: state.paper.name, source: state.paper.title || state.paper.name, text, prefix, suffix, context: context.slice(0, 2500), scope, keep: [] };
  }

  /** A rewrite from L-Echo: put in like 潤飾's 套用, then saved and the editor closed the way a
   *  click elsewhere does (app.js edit()'s onblur), so nothing is left 未儲存 while he is in L-Echo.
   *  The rewrite stays one step: ⌘Z (undoEcho) puts the paragraph back as it was, also saved. */
  let echoUndo = null;   // { paper, si, pi, before, after }: the last rewrite L-Echo applied
  async function applyFromEcho(after) {
    if (!sentAnchor) return "沒有選取的文字";
    const res = applyRewrite(sentAnchor, after);
    if (res !== true) return res;
    const ta = active(), p = ta?.closest(".para");
    if (!ta || !p) return true;
    const si = +p.dataset.s, pi = +p.dataset.p;
    // applyPolish leaves the rewrite selected: around it, the paragraph as it was (his typing kept)
    const before = (ta.value.slice(0, ta.selectionStart) + sentAnchor.text + ta.value.slice(ta.selectionEnd)).trim();
    const saving = ta.onblur?.();   // L-Paper is not focused: no blur would come (frame.js settle)
    ta.dataset.discard = "1";       // a later real blur writes nothing more
    await saving;
    const now = sections()[si]?.paragraphs[pi];
    echoUndo = now != null && now !== before ? { paper: state.paper?.name, si, pi, before, after: now } : null;
    return true;
  }

  /** ⌘Z outside a text field: the last L-Echo rewrite back, while the paragraph is still as it left it. */
  function undoEcho(e) {
    const u = echoUndo;
    if (!u || e.defaultPrevented || e.shiftKey || e.altKey || !(e.metaKey || e.ctrlKey) || (e.code !== "KeyZ" && e.key?.toLowerCase() !== "z")) return;
    if (e.target.matches?.("textarea, input, select, [contenteditable], [contenteditable] *") || document.querySelector("dialog[open]")) return;
    echoUndo = null;
    if (state.paper?.name !== u.paper || sections()[u.si]?.paragraphs[u.pi] !== u.after) return;   // changed since
    e.preventDefault();
    const back = async () => {
      sections()[u.si].paragraphs[u.pi] = u.before;
      try { await saveSection(u.si); } catch (err) { LoreShell.toast(`儲存失敗：${err.message}`, { err: true }); }
      refreshSection(u.si);
      refreshGit();
    };
    window.LoreSelection ? LoreSelection.quiet(back) : back();   // an undo is not a selection to hand over
  }

  /** 交給 L-Echo (the right-click menu, or 潤飾浮層): the selection that 潤飾 would take, L-Echo brought up. */
  function sendSelection(d, anc) {
    if (!window.LoreSelection) return null;
    menuCapture = d ?? null;
    echoAnchor = anc ?? null;
    try {
      return LoreSelection.send();   // gathers synchronously
    } finally {
      menuCapture = null;
      echoAnchor = null;
    }
  }

  /** 用字 / 我的風格 on the whole paragraph being edited (writing stages 2 and 3). */
  function polishParagraph(anchor, preset) {
    const ta = active();
    if (!ta || !ta.closest(".para")) return LoreShell.toast("先點一個段落開始編輯");
    const v = ta.value;
    const a = v.length - v.trimStart().length, b = v.trimEnd().length;
    if (b <= a) return LoreShell.toast("這個段落是空的");
    ta.setSelectionRange(a, b);
    polish(anchor, null, preset);
  }

  // ── the bar ──
  const TOOLS = [
    [["bold", "粗體　Ctrl+B", () => wrap("\\textbf{", "}")], ["italic", "斜體　Ctrl+I", () => wrap("\\emph{", "}")]],
    [
      ["mathInline", "行內數學", () => wrap("$", "$")],
      ["symbol", "符號", (b) => symbols(b)],
      ["equation", "方程式", () => { const t = "\\begin{equation}\n  \n  \\label{eq:}\n\\end{equation}"; block(t, t.indexOf("\n") + 3); }],
    ],
    [
      ["tableStyle", "表格", (b) => PCTable.insertNew(b)],
      ["image", "圖", (b) => {
        if (!state.paper || !curSection()) return LoreShell.toast("先開啟一篇論文");
        const items = [{ icon: "image", label: "插入圖片檔…", run: () => PCContext.insertFigure(b, "upload") }];
        if (window.PCFlow) items.push({ icon: "graph", label: "新建流程圖…", run: () => PCContext.insertFigure(b, "flow") });
        if (window.PCPlot) items.push({ icon: "chart", label: "新建數據圖…", run: () => PCContext.insertFigure(b, "plot") });
        items.push("-", { icon: "code", label: "插入空白圖表框", run: () => { const t = "\\begin{figure}[t]\n  \\centering\n  \\includegraphics[width=\\linewidth]{}\n  \\caption{}\n  \\label{fig:}\n\\end{figure}"; block(t, t.indexOf("]{}") + 2); } });
        LoreShell.menu(b, items);
      }],
      ["list", "項目清單", () => { const t = "\\begin{itemize}\n  \\item \n\\end{itemize}"; block(t, t.indexOf("\\item ") + 6); }],
      ["listOrdered", "編號清單（例如列出 contributions）", () => { const t = "\\begin{enumerate}\n  \\item \n  \\item \n\\end{enumerate}"; block(t, t.indexOf("\\item ") + 6); }],
    ],
    [
      ["quote", "引用", (b) => PCRefs.picker(b), "wbCite"],
      ["ref", "參照", (b) => references(b)],
      ["footnote", "註腳", () => wrap("\\footnote{", "}")],
    ],
    [["polish", "潤飾：選取一段，說或打要怎麼改", (b) => polish(b)], ["star", "收藏句型：選取喜歡的句子，拆解後加入句型庫", (b) => collect(b)]],
    [["text", "用字：這一段只改用詞", (b) => polishParagraph(b, "diction")], ["pen", "我的風格：這一段照你的寫法調整", (b) => polishParagraph(b, "voice")]],
  ];

  function build() {
    const bar = $("#writebar");
    bar.innerHTML = "";
    TOOLS.forEach((group) => {
      const g = el("div", "grp");
      group.forEach(([ic, label, fn, id]) => {
        const b = iconButton(ic, label);
        if (id) b.id = id;
        // keep the caret in the paragraph being edited
        b.onmousedown = (e) => e.preventDefault();
        b.onclick = () => fn(b);
        g.append(b);
      });
      bar.append(g);
    });
    document.addEventListener("keydown", (e) => {
      if (!(e.ctrlKey || e.metaKey) || !e.target.matches?.(".para textarea")) return;
      if (e.key === "b") { e.preventDefault(); wrap("\\textbf{", "}"); }
      if (e.key === "i") { e.preventDefault(); wrap("\\emph{", "}"); }
    });
    // while 骨架, 筆記, a Word or TXT file is open its editor answers; else the paper's paragraph
    const skeletonOpen = () => typeof PCSkeleton !== "undefined" && !!PCSkeleton.isOpen?.();
    const notesOpen = () => !!window.PCNotes?.isOpen?.();
    const wordOpen = () => !!window.PCDocxView?.isOpen();
    const txtOpen = () => !!window.PCTxtView?.isOpen();
    window.LoreSelection?.watch({
      gather: () => (skeletonOpen() ? PCSkeleton.gather() : notesOpen() ? PCNotes.gather() : wordOpen() ? PCDocxView.gather() : txtOpen() ? PCTxtView.gather() : selectionPayload()),
      apply: (after, item) => (skeletonOpen() ? PCSkeleton.apply(after, item) : notesOpen() ? PCNotes.apply(after, item) : wordOpen() ? PCDocxView.apply(after, item) : txtOpen() ? PCTxtView.apply(after, item) : applyFromEcho(after, item)),
    });
    document.addEventListener("keydown", undoEcho);   // after find.js / table.js / 骨架: theirs go first
    initMiniBar();
    initSlashMenu();
    initCommandPalette();
    initFocusMode();
  }

  // ── Shared helpers: caret geometry & fuzzy match ──
  function caretCoords(ta, idx) {
    const cs = getComputedStyle(ta);
    const mirror = document.createElement("div");
    const props = [
      "boxSizing", "width", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
      "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth",
      "fontFamily", "fontSize", "fontWeight", "fontStyle", "letterSpacing", "lineHeight",
      "textTransform", "wordSpacing", "tabSize", "whiteSpace", "wordWrap", "overflowWrap",
    ];
    Object.assign(mirror.style, {
      position: "fixed", left: "-9999px", top: "0", visibility: "hidden",
      whiteSpace: "pre-wrap", wordWrap: "break-word",
    });
    props.forEach((k) => { mirror.style[k] = cs[k]; });
    mirror.textContent = ta.value.slice(0, idx);
    const span = document.createElement("span");
    span.textContent = ta.value.slice(idx, idx + 1) || "\u200b";
    mirror.append(span);
    document.body.append(mirror);
    const taRect = ta.getBoundingClientRect();
    const lh = parseFloat(cs.lineHeight) || (parseFloat(cs.fontSize) || 14) * 1.45;
    const left = Math.max(taRect.left + 4, Math.min(taRect.left + span.offsetLeft - ta.scrollLeft, taRect.right - 4));
    const top = Math.max(taRect.top, Math.min(taRect.top + span.offsetTop - ta.scrollTop, taRect.bottom - lh));
    mirror.remove();
    return { left, top, bottom: top + lh, height: lh };
  }

  function fuzzyScore(query, hay) {
    const q = query.trim().toLowerCase();
    if (!q) return 1;
    const h = hay.toLowerCase();
    const idx = h.indexOf(q);
    if (idx >= 0) return 100 - idx;
    // Subsequence match
    let qi = 0, score = 0, streak = 0;
    for (let i = 0; i < h.length && qi < q.length; i++) {
      if (h[i] === q[qi]) { qi++; streak++; score += 2 + streak; }
      else streak = 0;
    }
    return qi === q.length ? score : 0;
  }

  function virtualAnchor(x, y) {
    const a = document.createElement("div");
    Object.assign(a.style, { position: "fixed", left: `${x}px`, top: `${y}px`, width: "1px", height: "1px", pointerEvents: "none" });
    document.body.append(a);
    setTimeout(() => a.remove(), 0);
    return a;
  }

  // ── 2. Floating Selection Mini-Toolbar (#pcMiniBar) ──
  let miniBar = null;
  let pointerDown = false;
  let miniRaf = 0;

  function hideMiniBar() {
    miniBar?.remove();
    miniBar = null;
  }

  function getSelectionContext() {
    if (!state.paper) return null;
    if (document.querySelector("dialog[open], #pcCmdBackdrop, #pcSlashMenu, .wb-pop, .menu:not([hidden])") || window.PCContext?.isOpen?.()) return null;
    const ta = active();
    if (ta && document.activeElement === ta && ta.selectionEnd > ta.selectionStart) {
      const text = ta.value.slice(ta.selectionStart, ta.selectionEnd);
      if (!text.trim()) return null;
      const aPos = caretCoords(ta, ta.selectionStart);
      const bPos = caretCoords(ta, ta.selectionEnd);
      const rect = {
        left: Math.min(aPos.left, bPos.left),
        right: Math.max(aPos.left + 40, bPos.left),
        top: Math.min(aPos.top, bPos.top),
        bottom: Math.max(aPos.bottom, bPos.bottom),
      };
      const p = ta.closest(".para");
      return {
        kind: "ta", ta, p,
        si: p ? +p.dataset.s : state.cur.s,
        pi: p ? +p.dataset.p : state.cur.p,
        a: ta.selectionStart, b: ta.selectionEnd, text, rect,
      };
    }
    const sel = getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return null;
    const text = String(sel);
    if (!text.trim()) return null;
    const range = sel.getRangeAt(0);
    const paperEl = $("#paper");
    if (!paperEl || !paperEl.contains(range.commonAncestorContainer)) return null;
    const startP = (range.startContainer.nodeType === 3 ? range.startContainer.parentElement : range.startContainer)?.closest?.("#paper > .para");
    const endP = (range.endContainer.nodeType === 3 ? range.endContainer.parentElement : range.endContainer)?.closest?.("#paper > .para");
    if (!startP || startP !== endP) return null;
    if (startP.matches(".tbl, .add-para, .comment-only") || startP.querySelector(".tex-figure")) return null;
    const rect = range.getBoundingClientRect();
    if (!rect || (!rect.width && !rect.height)) return null;
    return {
      kind: "prose", p: startP,
      si: +startP.dataset.s, pi: +startP.dataset.p,
      text, range: range.cloneRange(), rect,
    };
  }

  /** Apply an inline LaTeX wrapper to either the active textarea or a drawn prose selection. */
  function wrapCurrentSelection(ctx, before, after) {
    if (ctx.kind === "ta" && ctx.ta?.isConnected) {
      ctx.ta.focus();
      ctx.ta.setSelectionRange(ctx.a, ctx.b);
      wrap(before, after);
      return;
    }
    const src = selectionSource({ range: ctx.range });
    if (!src || src.cross) return LoreShell.toast("無法定位選取範圍的 LaTeX 原始碼");
    const p = paraEl(src.si, src.pi);
    if (!p) return;
    edit(p, src.si, src.pi);
    const ta = active();
    if (!ta) return;
    ta.focus();
    ta.setSelectionRange(src.a, src.b);
    wrap(before, after);
  }

  function showMiniBar() {
    if (pointerDown) return;
    const ctx = getSelectionContext();
    if (!ctx) return hideMiniBar();
    hideMiniBar();
    const bar = el("div");
    bar.id = "pcMiniBar";
    bar.setAttribute("role", "toolbar");
    bar.setAttribute("aria-label", "選取文字快捷工具列");
    bar.onmousedown = (e) => e.preventDefault();

    const addBtn = (text, title, cls, fn) => {
      const b = el("button", cls, text);
      b.type = "button";
      b.title = title;
      b.onmousedown = (e) => e.preventDefault();
      b.onclick = (e) => {
        e.stopPropagation();
        const anchorRect = b.getBoundingClientRect();
        hideMiniBar();
        fn(virtualAnchor(anchorRect.left, anchorRect.bottom));
      };
      bar.append(b);
      return b;
    };

    addBtn("B", "粗體 (\\textbf)", "mb-b", () => wrapCurrentSelection(ctx, "\\textbf{", "}"));
    addBtn("I", "斜體 (\\emph)", "mb-i", () => wrapCurrentSelection(ctx, "\\emph{", "}"));
    addBtn("$…$", "行內數學", "mb-m", () => wrapCurrentSelection(ctx, "$", "$"));
    bar.append(el("span", "mb-sep"));
    addBtn("引用", "插入文獻引用 (\\cite)", "", (anchor) => {
      if (ctx.kind === "ta" && ctx.ta?.isConnected) {
        ctx.ta.focus();
        ctx.ta.setSelectionRange(ctx.b, ctx.b);
        PCRefs.picker(anchor);
      } else {
        const src = selectionSource({ range: ctx.range });
        if (src && !src.cross) {
          const p = paraEl(src.si, src.pi);
          if (p) {
            edit(p, src.si, src.pi);
            const ta = active();
            if (ta) { ta.focus(); ta.setSelectionRange(src.b, src.b); }
          }
        }
        PCRefs.picker(anchor);
      }
    });
    addBtn("註解", "新增審閱註解", "", () => {
      if (ctx.kind === "ta") {
        window.PCReview?.comment({ si: ctx.si, pi: ctx.pi, ta: ctx.ta, a: ctx.a, b: ctx.b, text: ctx.text });
      } else {
        window.PCReview?.comment({ si: ctx.si, pi: ctx.pi, text: ctx.text, range: ctx.range });
      }
    });
    addBtn("潤飾", "AI 潤飾選取文字", "mb-accent", (anchor) => {
      const d = ctx.kind === "ta"
        ? { ta: ctx.ta, a: ctx.a, b: ctx.b, text: ctx.text }
        : { text: ctx.text, range: ctx.range };
      polish(anchor, d);
    });

    document.body.append(bar);
    miniBar = bar;
    const bw = bar.offsetWidth || 260;
    const bh = bar.offsetHeight || 38;
    const cx = (ctx.rect.left + ctx.rect.right) / 2;
    const left = Math.max(8, Math.min(cx - bw / 2, innerWidth - bw - 8));
    const aboveTop = ctx.rect.top - bh - 10;
    const top = aboveTop >= 54 ? aboveTop : Math.min(ctx.rect.bottom + 10, innerHeight - bh - 8);
    Object.assign(bar.style, { left: `${left}px`, top: `${top}px` });
  }

  function scheduleMiniBar() {
    cancelAnimationFrame(miniRaf);
    miniRaf = requestAnimationFrame(showMiniBar);
  }

  function initMiniBar() {
    document.addEventListener("mousedown", (e) => {
      if (miniBar?.contains(e.target)) return;
      if (e.button === 0) pointerDown = true;
      hideMiniBar();
    }, true);
    document.addEventListener("mouseup", (e) => {
      const wasDown = pointerDown;
      pointerDown = false;
      if (miniBar?.contains(e.target)) return;
      if (wasDown && e.button === 0) scheduleMiniBar();
    }, true);
    document.addEventListener("keyup", (e) => {
      if (e.key === "Escape") return hideMiniBar();
      if (e.shiftKey || e.metaKey || e.ctrlKey || ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"].includes(e.key)) {
        scheduleMiniBar();
      }
    }, true);
    document.addEventListener("contextmenu", hideMiniBar, true);
    $("#pageArea")?.addEventListener("scroll", hideMiniBar, { passive: true });
    addEventListener("resize", hideMiniBar);
  }

  // ── 3A. Slash Quick-Insert Menu (/) ──
  let slashMenu = null;
  let slashState = null; // { ta, start, end, items, idx }

  function closeSlashMenu() {
    slashMenu?.remove();
    slashMenu = null;
    slashState = null;
  }

  function slashCatalog() {
    return [
      {
        icon: "chart", label: "數據圖（LorePlot）", hint: "plot",
        kw: "數據圖 plot chart graph figure 繪圖 折線 長條",
        run: (a) => (window.PCPlot?.open ? window.PCPlot.open() : PCContext.insertFigure(a, "plot")),
      },
      {
        icon: "graph", label: "流程圖（LoreFlow）", hint: "flow",
        kw: "流程圖 flow diagram architecture 架構 流程",
        run: (a) => (window.PCFlow?.open ? window.PCFlow.open() : PCContext.insertFigure(a, "flow")),
      },
      {
        icon: "tableStyle", label: "插入表格", hint: "table",
        kw: "表格 table tabular booktabs",
        run: (a) => PCTable.insertNew(a),
      },
      {
        icon: "image", label: "上傳圖片", hint: "image",
        kw: "上傳圖片 image img figure upload png pdf 圖片",
        run: (a) => PCContext.insertFigure(a, "upload"),
      },
      {
        icon: "equation", label: "行間方程式", hint: "equation",
        kw: "方程式 equation math formula 公式 行間",
        run: () => {
          const t = "\\begin{equation}\n  \n  \\label{eq:}\n\\end{equation}";
          block(t, t.indexOf("\n") + 3);
        },
      },
      {
        icon: "quote", label: "插入引用 (\\cite)", hint: "cite",
        kw: "引用 cite citation bib ref 文獻",
        run: (a) => PCRefs.picker(a),
      },
      {
        icon: "ref", label: "交叉參照 (\\ref)", hint: "ref",
        kw: "交叉參照 ref eqref cref label 圖表 參照",
        run: (a) => references(a),
      },
      {
        icon: "alert", label: "待補標記 (\\pending)", hint: "pending",
        kw: "待補 pending todo mark 標記",
        run: () => wrap("\\pending{TODO}{", "}", "待補內容"),
      },
      {
        icon: "list", label: "項目清單", hint: "list",
        kw: "項目清單 list itemize bullet 清單 條列",
        run: () => {
          const t = "\\begin{itemize}\n  \\item \n\\end{itemize}";
          block(t, t.indexOf("\\item ") + 6);
        },
      },
      {
        icon: "comment", label: "新增註解", hint: "comment",
        kw: "新增註解 comment note review 註解 備註",
        run: () => window.PCReview?.comment?.(),
      },
    ];
  }

  function pickSlashItem(item) {
    if (!slashState || !item) return closeSlashMenu();
    const { ta, start, end } = slashState;
    const pos = caretCoords(ta, start);
    closeSlashMenu();
    if (ta.isConnected) {
      ta.focus();
      ta.setRangeText("", start, end, "end");
      ta.setSelectionRange(start, start);
      changed(ta);
    }
    item.run(virtualAnchor(pos.left, pos.bottom));
  }

  function renderSlashMenu(ta, start, end, query) {
    const ranked = slashCatalog()
      .map((it) => ({ it, sc: fuzzyScore(query, `${it.label} ${it.hint} ${it.kw}`) }))
      .filter((x) => x.sc > 0)
      .sort((a, b) => b.sc - a.sc)
      .map((x) => x.it);

    if (!slashMenu) {
      slashMenu = el("div");
      slashMenu.id = "pcSlashMenu";
      slashMenu.setAttribute("role", "listbox");
      document.body.append(slashMenu);
    }
    const prevIdx = slashState?.idx ?? 0;
    const idx = ranked.length ? Math.min(prevIdx, ranked.length - 1) : -1;
    slashState = { ta, start, end, items: ranked, idx };

    slashMenu.replaceChildren();
    if (!ranked.length) {
      slashMenu.append(el("div", "sl-empty", "沒有符合的快捷項目"));
    } else {
      ranked.forEach((item, i) => {
        const b = el("button", `sl-item${i === idx ? " on" : ""}`);
        b.type = "button";
        b.setAttribute("role", "option");
        b.append(icon(item.icon), el("span", "sl-lbl", item.label), el("span", "sl-hint", `/${item.hint}`));
        b.onmousedown = (e) => e.preventDefault();
        b.onmouseenter = () => setSlashIndex(i);
        b.onclick = (e) => { e.preventDefault(); e.stopPropagation(); pickSlashItem(item); };
        slashMenu.append(b);
      });
    }

    const pos = caretCoords(ta, start);
    const mw = slashMenu.offsetWidth || 268;
    const mh = slashMenu.offsetHeight || 240;
    const left = Math.max(8, Math.min(pos.left, innerWidth - mw - 8));
    const belowTop = pos.bottom + 6;
    const top = belowTop + mh <= innerHeight - 8 ? belowTop : Math.max(54, pos.top - mh - 6);
    Object.assign(slashMenu.style, { left: `${left}px`, top: `${top}px` });
  }

  function setSlashIndex(i) {
    if (!slashState || !slashState.items.length || !slashMenu) return;
    const n = slashState.items.length;
    slashState.idx = ((i % n) + n) % n;
    slashMenu.querySelectorAll(".sl-item").forEach((b, k) => {
      const on = k === slashState.idx;
      b.classList.toggle("on", on);
      if (on) b.scrollIntoView({ block: "nearest" });
    });
  }

  function updateSlashFromTextarea(ta) {
    if (!ta || !ta.matches?.(".para textarea") || ta.selectionStart !== ta.selectionEnd) {
      closeSlashMenu();
      return;
    }
    const caret = ta.selectionStart;
    const before = ta.value.slice(0, caret);
    const m = before.match(/(?:^|[\s\n])(\/([^\s\/]{0,24}))$/);
    if (!m) { closeSlashMenu(); return; }
    const triggerLen = m[1].length;
    const start = caret - triggerLen;
    renderSlashMenu(ta, start, caret, m[2] ?? "");
  }

  function initSlashMenu() {
    document.addEventListener("input", (e) => {
      if (e.target.matches?.(".para textarea")) updateSlashFromTextarea(e.target);
    }, true);
    document.addEventListener("keydown", (e) => {
      if (!slashState || !slashMenu) return;
      if (e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); setSlashIndex(slashState.idx + 1); return; }
      if (e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); setSlashIndex(slashState.idx - 1); return; }
      if ((e.key === "Enter" || e.key === "Tab") && !e.isComposing && slashState.items.length) {
        e.preventDefault(); e.stopPropagation();
        pickSlashItem(slashState.items[Math.max(0, slashState.idx)]);
        return;
      }
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeSlashMenu(); return; }
    }, true);
    document.addEventListener("mousedown", (e) => {
      if (slashMenu && !slashMenu.contains(e.target)) closeSlashMenu();
    }, true);
    document.addEventListener("focusout", (e) => {
      if (slashState && e.target === slashState.ta) setTimeout(() => {
        if (slashState && document.activeElement !== slashState.ta) closeSlashMenu();
      }, 120);
    }, true);
    $("#pageArea")?.addEventListener("scroll", closeSlashMenu, { passive: true });
  }

  // ── 3B. Global ⌘K Command Palette ──
  let cmdBackdrop = null;
  let cmdPrevFocus = null;

  function closeCommandPalette(restoreFocus = true) {
    if (!cmdBackdrop) return;
    cmdBackdrop.remove();
    cmdBackdrop = null;
    if (restoreFocus && cmdPrevFocus?.isConnected) cmdPrevFocus.focus();
    cmdPrevFocus = null;
  }

  function handoffToFind(query) {
    if (!window.PCFind) return LoreShell.toast("找不到搜尋模組");
    PCFind.open(false);
    const input = document.querySelector(".find-bar .find-row:not(.rep) .find-q");
    if (input) {
      input.value = query;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.focus();
      input.select();
    }
  }

  function paletteCommands() {
    const [mode] = PCPaperCommands.current();
    const documentActions = PCPaperCommands.items(mode);
    const hasPaper = !!state.paper;
    const anchor = () => $("#writebar") || document.body;
    const focusOn = document.body.classList.contains("pc-focus-mode");
    const inReview = window.PCReview?.mode === "review";
    const list = [
      // Writing & Formatting
      { group: "寫作與格式", icon: "bold", label: "粗體 (\\textbf)", kbd: "⌘B", kw: "bold 粗體 textbf", disabled: !hasPaper, run: () => wrap("\\textbf{", "}") },
      { group: "寫作與格式", icon: "italic", label: "斜體 (\\emph)", kbd: "⌘I", kw: "italic 斜體 emph", disabled: !hasPaper, run: () => wrap("\\emph{", "}") },
      { group: "寫作與格式", icon: "mathInline", label: "行內數學 ($…$)", kw: "math inline 行內數學 公式", disabled: !hasPaper, run: () => wrap("$", "$") },
      { group: "寫作與格式", icon: "symbol", label: "插入數學符號", kw: "symbol greek alpha 符號 希臘", disabled: !hasPaper, run: () => symbols(anchor()) },
      { group: "寫作與格式", icon: "polish", label: "AI 潤飾選取文字", kw: "polish rewrite ai 潤飾 改寫", disabled: !hasPaper, run: () => polish(anchor()) },
      { group: "寫作與格式", icon: "star", label: "收藏句型至句型庫", kw: "collect phrase 收藏 句型", disabled: !hasPaper, run: () => collect(anchor()) },
      // Insert
      { group: "插入元件", icon: "chart", label: "新建數據圖（LorePlot）", kw: "plot chart figure 數據圖 繪圖", disabled: !hasPaper || !window.PCPlot, run: () => (window.PCPlot?.open ? window.PCPlot.open() : PCContext.insertFigure(anchor(), "plot")) },
      { group: "插入元件", icon: "graph", label: "新建流程圖（LoreFlow）", kw: "flow diagram 流程圖 架構圖", disabled: !hasPaper || !window.PCFlow, run: () => (window.PCFlow?.open ? window.PCFlow.open() : PCContext.insertFigure(anchor(), "flow")) },
      { group: "插入元件", icon: "tableStyle", label: "插入表格", kw: "table tabular 插入表格 表格", disabled: !hasPaper, run: () => PCTable.insertNew(anchor()) },
      { group: "插入元件", icon: "image", label: "上傳並插入圖片", kw: "upload image figure 上傳圖片 圖片", disabled: !hasPaper, run: () => PCContext.insertFigure(anchor(), "upload") },
      { group: "插入元件", icon: "equation", label: "插入行間方程式", kw: "equation display math 方程式 公式", disabled: !hasPaper, run: () => { const t = "\\begin{equation}\n  \n  \\label{eq:}\n\\end{equation}"; block(t, t.indexOf("\n") + 3); } },
      { group: "插入元件", icon: "quote", label: "插入文獻引用 (\\cite)", kw: "cite citation ref bib 引用 文獻", disabled: !hasPaper, run: () => PCRefs.picker(anchor()) },
      { group: "插入元件", icon: "ref", label: "插入交叉參照 (\\ref)", kw: "ref eqref cref label 交叉參照 參照", disabled: !hasPaper, run: () => references(anchor()) },
      { group: "插入元件", icon: "alert", label: "插入待補標記 (\\pending)", kw: "pending todo 待補 標記", disabled: !hasPaper, run: () => wrap("\\pending{TODO}{", "}", "待補內容") },
      { group: "插入元件", icon: "list", label: "插入項目清單", kw: "itemize list bullet 項目清單 清單", disabled: !hasPaper, run: () => { const t = "\\begin{itemize}\n  \\item \n\\end{itemize}"; block(t, t.indexOf("\\item ") + 6); } },
      // Review, Table-Fix, Todos, Notation
      { group: "審閱與檢查", icon: "comment", label: "新增審閱註解", kw: "comment review 註解 審閱", disabled: !hasPaper || !window.PCReview, run: () => PCReview.comment() },
      { group: "審閱與檢查", icon: "comment", label: "貼上審稿意見", kw: "reviewer letter revision 審稿意見 改稿 修稿", disabled: !hasPaper || !window.PCRevisionWizard, run: () => PCRevisionWizard.open() },
      { group: "審閱與檢查", icon: "upload", label: "加入新實驗紀錄（增量骨架提案）", kw: "intake import results markdown csv 實驗結果 匯入 補值 數據圖 骨架", disabled: !hasPaper || !window.PCResultIntake, run: () => PCResultIntake.open() },
      { group: "審閱與檢查", icon: "pen", label: inReview ? "切換回寫作模式" : "切換至追蹤修訂模式", kw: "review mode track changes 修訂 寫作 模式", disabled: !hasPaper || !window.PCReview, run: () => PCReview.setMode(inReview ? "write" : "review") },
      { group: "審閱與檢查", icon: "spark", label: "表格一鍵修正排版", kw: "table fix format 表格 一鍵修正 排版", disabled: !hasPaper || !window.PCTable?.runFixActive, run: () => PCTable.runFixActive() },
      { group: "審閱與檢查", icon: "cards", label: "開啟實驗待補清單", kw: "todos experiment 待補 實驗 清單", disabled: !hasPaper || !window.PCTodos, run: () => PCTodos.open() },
      { group: "審閱與檢查", icon: "book", label: "開啟符號對照表", kw: "notation symbols 對照表 符號", disabled: !hasPaper || typeof PCNotation === "undefined", run: () => PCNotation.open() },
      // View & Export
      { group: "視窗與匯出", icon: "fit", label: focusOn ? "離開專注模式" : "開啟專注模式", kbd: "⌘⇧F", kw: "focus mode zen distraction free 專注模式 專注 全螢幕", run: () => toggleFocusMode() },
      { group: "視窗與匯出", icon: "pdf", label: "匯出 PDF（含行號）", kw: "export pdf line numbers 行號 匯出", disabled: !hasPaper || typeof PCExport === "undefined", run: () => PCExport.run("pdf", false, true) },
      { group: "視窗與匯出", icon: "pdf", label: "匯出 PDF（投稿版）", kw: "export submission final 投稿版 匯出", disabled: !hasPaper || typeof PCExport === "undefined", run: () => PCExport.run("pdf", true) },
      { group: "視窗與匯出", icon: "copy", label: "匯出 Word (.docx)", kw: "export word docx 匯出", disabled: !hasPaper || typeof PCExport === "undefined", run: () => PCExport.run("docx") },
      { group: "視窗與匯出", icon: "quote", label: "開啟本篇文獻", kw: "references bib 本篇文獻 文獻", disabled: !hasPaper || typeof openWindow !== "function", run: () => openWindow("dlgPaperRefs") },
      { group: "視窗與匯出", icon: "folder", label: "開啟資料庫", kw: "database phrases 資料庫 句型庫", disabled: typeof openDbTab !== "function", run: () => openDbTab(state.db?.name || "phrases.csv") },
      { group: "視窗與匯出", icon: "slides", label: "開啟期刊模板", kw: "templates venue publisher 模板 期刊", disabled: typeof openWindow !== "function", run: () => openWindow("dlgTpl") },
      { group: "視窗與匯出", icon: "spark", label: "開啟討論草稿", kw: "draft skeleton 討論草稿 草稿 骨架", disabled: !hasPaper || typeof openWindow !== "function", run: () => openWindow("dlgDraft") },
    ];
    return [...documentActions, ...list.filter(c => !c.disabled &&
      (mode === "paper" || !mode || c.group === "視窗與匯出"))];
  }

  function openCommandPalette() {
    if (cmdBackdrop) return closeCommandPalette();
    hideMiniBar();
    closeSlashMenu();
    cmdPrevFocus = document.activeElement;

    const backdrop = el("div");
    backdrop.id = "pcCmdBackdrop";
    const pal = el("div");
    pal.id = "pcCmdPalette";
    pal.setAttribute("role", "dialog");
    pal.setAttribute("aria-label", "指令面板");

    const head = el("div", "cmd-head");
    const input = el("input", "cmd-input");
    input.type = "text";
    const [mode, id] = PCPaperCommands.current();
    input.placeholder = mode === "paper" ? "輸入指令、插入元件，或直接搜尋論文文字…" : "搜尋文件指令…";
    input.setAttribute("aria-label", "指令搜尋");
    head.append(icon("search"), input);

    const listEl = el("div", "cmd-list");
    pal.append(head, listEl);
    backdrop.append(pal);
    document.body.append(backdrop);
    cmdBackdrop = backdrop;

    const allCmds = paletteCommands();
    let visible = [];
    let idx = 0;

    const setIdx = (next) => {
      if (!visible.length) { idx = -1; return; }
      idx = ((next % visible.length) + visible.length) % visible.length;
      listEl.querySelectorAll(".cmd-item").forEach((b, k) => {
        const on = k === idx;
        b.classList.toggle("on", on);
        if (on) b.scrollIntoView({ block: "nearest" });
      });
    };

    const runItem = async (item) => {
      closeCommandPalette(false);
      const [now, doc] = PCPaperCommands.current();
      if (mode !== now || id !== doc) return LoreShell.toast("文件已切換，請重新選擇指令");
      try { await item.run(); } catch (e) { LoreShell.toast(e.message, {err:true}); }
    };

    const draw = () => {
      const q = input.value.trim();
      const matched = allCmds
        .map((c) => ({ c, sc: fuzzyScore(q, `${c.label} ${c.group} ${c.kw || ""}`) }))
        .filter((x) => x.sc > 0)
        .sort((a, b) => (q ? b.sc - a.sc : 0))
        .map((x) => x.c);

      visible = [...matched];
      if (q && state.paper) {
        visible.push({
          group: "搜尋論文",
          icon: "search",
          label: `在論文中尋找「${q}」`,
          kbd: "↵",
          run: () => handoffToFind(q),
        });
      }

      listEl.replaceChildren();
      idx = visible.length ? 0 : -1;
      let lastGroup = "";
      visible.forEach((item, i) => {
        if (!q && item.group !== lastGroup) {
          lastGroup = item.group;
          listEl.append(el("div", "cmd-group", item.group));
        }
        const b = el("button", `cmd-item${i === 0 ? " on" : ""}`);
        b.type = "button";
        b.append(icon(item.icon || "spark"), el("span", "cmd-lbl", item.label));
        if (item.kbd) b.append(el("kbd", "", item.kbd));
        b.onmouseenter = () => setIdx(i);
        b.onclick = () => runItem(item);
        listEl.append(b);
      });
    };

    backdrop.onmousedown = (e) => { if (e.target === backdrop) closeCommandPalette(); };
    input.oninput = draw;
    input.onkeydown = (e) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeCommandPalette(); return; }
      if (e.key === "ArrowDown") { e.preventDefault(); setIdx(idx + 1); return; }
      if (e.key === "ArrowUp") { e.preventDefault(); setIdx(idx - 1); return; }
      if (e.key === "Enter" && !e.isComposing && idx >= 0 && visible[idx]) {
        e.preventDefault();
        runItem(visible[idx]);
      }
    };

    draw();
    setTimeout(() => input.focus());
  }

  function initCommandPalette() {
    document.addEventListener("keydown", (e) => {
      const mod = e.metaKey || e.ctrlKey;
      const key = e.code === "KeyK" || e.key?.toLowerCase() === "k";
      const docs = e.shiftKey && (e.code === "KeyP" || e.key?.toLowerCase() === "p");
      if (mod && !e.altKey && !e.isComposing && !e.repeat && (docs || (!e.shiftKey && key))) {
        if (window.PCBookJob?.id || (document.querySelector("dialog[open]") && !cmdBackdrop)) return;
        e.preventDefault();
        e.stopPropagation();
        openCommandPalette();
      }
    }, true);
  }

  // ── 6C. Distraction-Free Focus Mode (⌘⇧F) ──
  let focusBtn = null;

  function setFocusMode(on) {
    const activeNow = !!on;
    document.body.classList.toggle("pc-focus-mode", activeNow);
    if (activeNow) {
      if (!focusBtn) {
        focusBtn = el("button");
        focusBtn.id = "pcFocusExit";
        focusBtn.type = "button";
        focusBtn.textContent = "離開專注模式 (Esc)";
        focusBtn.onclick = () => setFocusMode(false);
        document.body.append(focusBtn);
      }
    } else {
      focusBtn?.remove();
      focusBtn = null;
    }
  }

  function toggleFocusMode() {
    setFocusMode(!document.body.classList.contains("pc-focus-mode"));
  }

  function initFocusMode() {
    document.addEventListener("keydown", (e) => {
      const mod = e.metaKey || e.ctrlKey;
      const isF = e.code === "KeyF" || e.key?.toLowerCase() === "f";
      if (mod && e.shiftKey && !e.altKey && isF) {
        if (document.querySelector("dialog[open]")) return;
        e.preventDefault();
        e.stopPropagation();
        toggleFocusMode();
        return;
      }
      if (e.key === "Escape" && document.body.classList.contains("pc-focus-mode")) {
        if (e.defaultPrevented) return;
        if (document.querySelector("dialog[open], #pcCmdBackdrop, #pcSlashMenu, .menu:not([hidden]), .pop:not([hidden]), .wb-pop")) return;
        if (window.PCFind?.isOpen?.()) return;
        if (e.target.matches?.("textarea, input, select, [contenteditable], [contenteditable] *")) return;
        e.preventDefault();
        setFocusMode(false);
      }
    });
  }

  return { build, wrap, put, block, references, collect, polish, sendSelection, popover, refSnippet, sentenceStart, openCommandPalette, toggleFocusMode, hideMiniBar };
})();
