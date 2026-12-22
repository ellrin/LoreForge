// 流程圖 in a paper or a book (lore-flow, docs/flow-figures.md §6): the shared editor from /flow/;
// figures saved as figures/<stem>.pdf + <stem>.flow.json by the server (crates/server/src/flow.rs),
// the maths set with TeX glyphs (LoreFlow.paperSvg → the shared mathsvg.js).
//
//   PCFlow.create()   → { file, caption } | null   (context.js inserts the figure block through figure-block)
//   PCFlow.reedit(p)  → re-edit figures/x.pdf when its .flow.json is next to it (the figure's 編輯 button)
(() => {
  const base = () => `/api/papers/${encodeURIComponent(state.paper.name)}`;
  let loading = null;
  function load() {
    if (window.LoreFlow?.edit) return Promise.resolve();
    if (loading) return loading;
    const css = document.createElement("link");
    css.rel = "stylesheet";
    css.href = "/flow/editor.css";
    document.head.append(css);
    loading = new Promise((ok, no) => {
      const s = document.createElement("script");
      s.src = "/flow/editor.js";
      s.onload = ok;
      s.onerror = () => no(new Error("讀不到 /flow/editor.js"));
      document.head.append(s);
    });
    loading.catch(() => (loading = null));
    return loading;
  }
  let macroCache = { paper: null, value: null, promise: null };
  function invalidateMacros() {
    macroCache.value = null;
  }
  async function loadMacros(force = false) {
    const paper = state.paper?.name ?? "";
    if (!paper) return {};
    if (!force && macroCache.paper === paper) {
      if (macroCache.value) return macroCache.value;
      if (macroCache.promise) return macroCache.promise;
    }
    const p = (async () => {
      try {
        const r = await fetch(`${base()}/plot/macros`);
        const data = r.ok ? await r.json() : {};
        const map = data && typeof data === "object" && !Array.isArray(data) ? data : {};
        if (macroCache.paper === paper) macroCache.value = map;
        return map;
      } catch {
        return {};
      } finally {
        if (macroCache.paper === paper && macroCache.promise === p) macroCache.promise = null;
      }
    })();
    macroCache = { paper, value: null, promise: p };
    return p;
  }
  function canonLatex(latex) {
    if (!latex) return "";
    let s = String(latex).trim().replace(/^\$+|\$+$/g, "").replace(/\s+/g, "");
    s = s.replace(/\\(bm|mathbf|mathbold|pmb)\{/g, "\\boldsymbol{").replace(/\\(bm|mathbf)([a-zA-Z])/g, "\\boldsymbol{$2}");
    s = s.replace(/\\widetilde/g, "\\tilde").replace(/\\widehat/g, "\\hat").replace(/\\overline/g, "\\bar");
    s = s.replace(/\\(tilde|hat|bar|vec|dot)(\\[a-zA-Z]+|[a-zA-Z])/g, "\\$1{$2}");
    s = s.replace(/([_^])(\\[a-zA-Z]+|[a-zA-Z0-9])/g, "$1{$2}");
    return s;
  }
  function openNotation(target) {
    invalidateMacros();
    const arg = target && typeof Event !== "undefined" && target instanceof Event ? undefined : target;
    return window.PCNotation?.open?.(arg);
  }
  async function registerNotation({ id, kind, latex, meaning, meaning_en, label } = {}) {
    if (!state.paper?.name) throw new Error("尚未開啟論文");
    const url = `${base()}/notation`;
    const r = await fetch(url);
    if (!r.ok) throw new Error((await r.text()) || r.statusText);
    const data = await r.json();
    const notation = data?.notation ?? { version: 1, entries: [], conventional: [], ignored: [] };
    if (!Array.isArray(notation.entries)) notation.entries = [];
    const cleanLatex = String(latex ?? "").trim().replace(/^\$+|\$+$/g, "").trim();
    const cleanCanon = canonLatex(cleanLatex);
    let entryId = String(id ?? "").trim();
    const existing = notation.entries.find((e) =>
      (entryId && e.id === entryId) ||
      (cleanCanon && e.latex && canonLatex(e.latex) === cleanCanon)
    );
    if (existing) return { ok: true, id: existing.id };
    if (!entryId) {
      const slug = cleanCanon.replace(/\\/g, "").replace(/[^A-Za-z0-9]+/g, "_").replace(/^_|_$/g, "").toLowerCase() || (kind || "sym");
      entryId = slug;
      let k = 2;
      while (notation.entries.some((e) => e.id === entryId)) entryId = `${slug}_${k++}`;
    }
    const entry = {
      id: entryId,
      kind: kind || "symbol",
      latex: cleanLatex,
      meaning: meaning || "",
      meaning_en: meaning_en || "",
      tags: ["flow-draft"],
      origin: "document",
    };
    if (label && String(label).trim()) entry.label = String(label).trim();
    notation.entries.push(entry);
    const put = await fetch(url, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(notation),
    });
    if (!put.ok) throw new Error((await put.text()) || put.statusText);
    invalidateMacros();
    return { ok: true, id: entryId };
  }
  async function source() {
    try { const r = await fetch(`${base()}/flow/source`); return r.ok ? (await r.json()).text ?? "" : ""; } catch { return ""; }
  }
  async function sourceWithTimeout(ms = 800) {
    let timer = null;
    try {
      return await Promise.race([
        source(),
        new Promise((ok) => { timer = setTimeout(() => ok(""), ms); }),
      ]);
    } catch {
      return "";
    } finally {
      if (timer) clearTimeout(timer);
    }
  }
  /** Build starting material text for an L-Reader paper (metadata + highlights/quotes/notes + symbols). */
  async function loadReaderPaper(p) {
    const head = [
      p.title ? `Title: ${p.title}` : "",
      p.authors || p.year || p.venue ? `Meta: ${[p.authors, p.year, p.venue].filter(Boolean).join(" · ")}` : "",
    ].filter(Boolean);
    try {
      const r = await fetch(`/api/reader/papers/${encodeURIComponent(p.sha)}`);
      if (!r.ok) return head.join("\n\n");
      const data = await r.json();
      const lines = [...head];
      const items = (data.items ?? []).slice(0, 24);
      if (items.length) {
        lines.push("Notes & Excerpts:\n" + items.map((it) => {
          const parts = [it.text?.trim(), it.note?.trim() ? `（筆記：${it.note.trim()}）` : ""].filter(Boolean);
          return parts.length ? `- ${parts.join(" ")}` : "";
        }).filter(Boolean).join("\n"));
      }
      const syms = (data.symbols ?? []).filter((s) => s.latex).slice(0, 20);
      if (syms.length) {
        lines.push("Symbols:\n" + syms.map((s) => `- $${s.latex}$: ${s.meaning || s.meaning_en || s.id}`).join("\n"));
      }
      return lines.join("\n\n").slice(0, 9000);
    } catch {
      return head.join("\n\n");
    }
  }
  /** Papers read in L-Reader, as other starting points (title + notes/excerpts). */
  async function sources() {
    const own = await source();
    const out = own ? [{ label: state.paper?.title || state.paper?.name || "這篇", text: own }] : [];
    try {
      const q = state.paper?.name ? `?paper=${encodeURIComponent(state.paper.name)}` : "";
      const r = await fetch(`/api/reader/papers${q}`);
      if (!r.ok) return out;
      const data = await r.json();
      if (!data?.available || !Array.isArray(data.papers)) return out;
      for (const p of data.papers.slice(0, 25)) {
        if (!p?.sha || !p?.title?.trim()) continue;
        const yr = p.year ? ` (${p.year})` : "";
        const counts = [p.quotes ? `${p.quotes} 引` : "", p.marks ? `${p.marks} 註` : ""].filter(Boolean).join("·");
        const suffix = counts ? ` [${counts}]` : "";
        out.push({
          label: `讀過：${p.title.trim()}${yr}${suffix}`,
          text: `Title: ${p.title.trim()}`,
          load: () => loadReaderPaper(p),
        });
      }
    } catch {
      return out;
    }
    return out;
  }
  async function save(spec, replace) {
    const svg = await LoreFlow.paperSvg({ spec, api: "/flow/api", doc: state.paper.name, macros: await loadMacros() });
    const stem = (spec.dsl ?? "").match(/^fig\s+(\S+)/m)?.[1] ?? (spec.timeline ? "timeline" : "flow");
    const r = await fetch(`${base()}/flow`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ stem, replace, spec, svg }) });
    if (!r.ok) throw new Error((await r.text()) || r.statusText);
    invalidateMacros();
    return r.json();
  }
  // the frame (pt, 1/72 in) of a new figure: the paper's column width as its class sets it (PCPage,
  // figplot.js), height in proportion; 175 mm when it cannot be measured
  const MM_PT = 72 / 25.4;
  const frame = (mm) => { const w = Math.round((mm ?? 175) * MM_PT * 10) / 10; return [w, Math.round((w * 300) / 496)]; };

  async function create(seed = null) {
    const sourceP = seed?.dsl ? Promise.resolve("") : sourceWithTimeout(800);
    const macrosP = loadMacros(true);
    const widthP = Promise.resolve(window.PCPage?.width?.()).catch(() => null);
    try { await load(); } catch (e) { LoreShell.toast(e.message, { err: true }); return null; }
    const [pageWidth, paperMacros, paperSource] = await Promise.all([widthP, macrosP, sourceP]);
    let out = null;
    await LoreFlow.edit({
      target: "paper",
      title: "新流程圖",
      localOnly: !!seed?.localOnly,
      ...(seed?.dsl ? { spec: { ...seed.look, lore_flow: 1, dsl: seed.dsl, frame: frame(pageWidth) } } : {}),
      api: "/flow/api",
      doc: state.paper.name,
      frame: frame(pageWidth),
      pageWidth,
      source: paperSource || "",
      sources,
      labels: window.PCTex?.labels ?? {},
      macros: paperMacros,
      openNotation,
      registerNotation,
      save: async ({ spec }) => {
        try {
          const r = await save(spec, null);
          if (r.registered?.length) LoreShell.toast(`對照表加入 ${r.registered.join("、")}`, { ms: 5000 });
          out = { file: r.file, caption: r.caption ?? "" };
          return true;
        } catch (e) { return e.message; }
      },
    });
    return out;
  }

  async function reedit(path) {
    const r = await fetch(`${base()}/flow?file=${encodeURIComponent(path)}`).catch(() => null);
    if (!r?.ok) return false;
    const { spec } = await r.json();
    const macrosP = loadMacros(true);
    const widthP = Promise.resolve(window.PCPage?.width?.()).catch(() => null);
    try { await load(); } catch (e) { LoreShell.toast(e.message, { err: true }); return true; }
    const [pageWidth, paperMacros] = await Promise.all([widthP, macrosP]);
    await LoreFlow.edit({
      spec,
      target: "paper",
      title: path.split("/").pop(),
      api: "/flow/api",
      doc: state.paper.name,
      sources,
      pageWidth,
      labels: window.PCTex?.labels ?? {},
      macros: paperMacros,
      openNotation,
      registerNotation,
      save: async ({ spec }) => {
        try {
          const saved = await save(spec, path);
          window.PCFigures?.reload(path, saved.file);
          if (saved.file !== path) LoreShell.toast(`另存為 ${saved.file}`);
          return true;
        } catch (e) { return e.message; }
      },
    });
    return true;
  }

  window.PCFlow = { create, reedit };
})();
