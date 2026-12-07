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
  function selectionPayload() {
    if (!state.paper) return null;
    const anc = echoAnchor ?? selectionAnchor(menuCapture);
    if (!anc || anc.cross || !anc.text.trim() || anc.paper !== state.paper.name) return null;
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
    if (!u || e.defaultPrevented || e.shiftKey || e.altKey || !(e.metaKey || e.ctrlKey) || (e.code !== "KeyZ" && e.key.toLowerCase() !== "z")) return;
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
  }

  return { build, wrap, put, block, references, collect, polish, sendSelection, popover, refSnippet, sentenceStart };
})();
