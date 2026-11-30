// 閱讀筆記 (format `reading`): one paper's reading note as a page of its own, not the shared form
// (server: readnote.rs, /api/readnote/<id>…; the note is built by L-Reader's 輸出筆記).
// A format may have its own display: hub.js opens `HubDisplays[item.format]` in place of the
// form when there is one. This is the first; another format adds itself the same way.
//
// The page reads like a reading report: the paper on top, then its sections; each point has its
// page (a link back to that page in L-Reader), what kind it is, the paper's words it refers to,
// and the point itself. A point's text is changed in place (it is then his: a later export from
// L-Reader never replaces it), a point of his own is added under a section, and a point becomes a
// knowledge card: drafted from a web search, shown before it is kept, linked both ways.
"use strict";

(() => {
  const KIND = { mine: "我的", asked: "問答", quote: "引用", open: "待釐清" };
  const enc = encodeURIComponent;
  const el = (tag, attrs = {}, ...kids) => {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (v == null || v === false) continue;
      if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else if (k === "class") e.className = v;
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) e.append(c);
    return e;
  };
  async function api(method, path, body) {
    const r = await fetch(path, { method, headers: body ? { "content-type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined, cache: "no-store" });
    const data = await r.json().catch(() => ({}));
    if (!r.ok) { const e = new Error(data.error || `${r.status}`); e.status = r.status; e.data = data; throw e; }
    return data;
  }

  /** The detail of item `id` for hub.js: `ctx` = { close, fail, toast, refresh }. */
  function display(id, ctx) {
    const root = el("aside", { class: "h-detail rn" }, el("div", { class: "rn-load" }, "…"));
    const S = { d: null };
    const base = `/api/readnote/${enc(id)}`;
    const fail = (e) => (ctx.fail ? ctx.fail(e) : console.error(e));
    // a stale revision: someone else (a new export) changed it meanwhile: read it again
    const guarded = async (run) => {
      try { await run(); }
      catch (e) { if (e.status === 409) { await load(); ctx.toast?.("筆記已更新，請再試一次"); } else fail(e); }
    };
    async function load() {
      try { S.d = await api("GET", base); draw(); }
      catch (e) { root.replaceChildren(el("div", { class: "rn-load" }, e.message)); }
    }
    const link = (page) => (S.d.reader_url && S.d.note.paper?.sha && page ? `${S.d.reader_url}/open?sha=${enc(S.d.note.paper.sha)}&page=${page}` : null);

    function pointRow(p) {
      const row = el("li", { class: `rn-pt k-${p.kind}` });
      const text = el("div", { class: "rn-text", contenteditable: "plaintext-only", spellcheck: "false", "data-ph": p.kind === "mine" ? "我的想法" : "" }, p.text ?? "");
      text.addEventListener("blur", () => {
        const now = text.innerText.replace(/\n+$/, "");
        if (now === (p.text ?? "") || !now.trim()) { text.textContent = p.text ?? ""; return; }
        guarded(async () => { const r = await api("PUT", `${base}/points/${enc(p.id)}`, { text: now, revision: S.d.revision }); S.d.revision = r.revision; Object.assign(p, r.point); draw(); });
      });
      const href = link(p.page);
      const cards = (p.cards ?? []).map((cid) => el("a", { class: "rn-card", href: `#/node/${cid}` }, S.titles?.[cid] ?? "知識卡"));
      const more = el("button", { type: "button", class: "rn-more", "aria-label": "這一點", onclick: (e) => LoreShell.menu(e.currentTarget, [
        { icon: "cards", label: "做成知識卡…", run: () => cardFlow(p) },
        "-",
        { icon: "trash", label: "移除這一點", run: () => guarded(async () => { const r = await api("DELETE", `${base}/points/${enc(p.id)}?revision=${S.d.revision}`); S.d.revision = r.revision; await load(); ctx.refresh?.(); }) },
      ]) }, "⋯");
      row.append(
        el("div", { class: "rn-side" }, href ? el("a", { class: "rn-pg", href, target: "_blank", rel: "noopener", title: "在 L-Reader 打開這一頁" }, `p.${p.page}`) : el("span", { class: "rn-pg none" }, p.page ? `p.${p.page}` : "")),
        el("div", { class: "rn-main" },
          el("div", { class: "rn-meta" }, el("span", { class: "rn-kind" }, KIND[p.kind] ?? ""), p.kind === "asked" ? el("span", { class: "rn-by", title: p.by || "" }, "L-Echo 的回答") : null, p.edited ? el("span", { class: "rn-by" }, "改過") : null, el("span", { class: "grow" }), more),
          p.quote ? el("blockquote", { class: "rn-quote" }, p.quote) : null,
          p.kind === "open" && !p.text ? null : text,
          cards.length ? el("div", { class: "rn-cards" }, cards) : null));
      return row;
    }

    function addRow(sec) {
      const input = el("input", { class: "rn-add", placeholder: "加一點我的想法", "aria-label": `在「${sec.title || "整篇"}」加一點` });
      input.addEventListener("keydown", (e) => {
        if (e.key !== "Enter" || e.isComposing || !input.value.trim()) return;
        e.preventDefault();
        const v = input.value;
        guarded(async () => { const r = await api("POST", `${base}/points`, { section: sec.title, text: v, revision: S.d.revision }); S.d.revision = r.revision; await load(); ctx.refresh?.(); });
      });
      return input;
    }

    /** 做成知識卡: a name, a draft from a web search, his check, then the card (or a link to the one that exists). */
    async function cardFlow(p) {
      const short = (p.text ?? "").trim().split(/\s+/).length <= 6 && (p.text ?? "").trim().length <= 40;
      let title = short ? p.text.trim() : "";
      const ask = await LoreShell.form({
        title: "做成知識卡",
        build: (body) => {
          const name = el("input", { class: "set-input", style: "width:100%", placeholder: "卡片名稱", "aria-label": "卡片名稱", value: title });
          name.addEventListener("input", () => { title = name.value; });
          body.append(p.quote ? el("blockquote", { class: "rn-quote" }, p.quote) : "", name);
          setTimeout(() => name.focus(), 0);
        },
        actions: [{ label: "取消" }, { id: "go", label: "上網查並起草", primary: true, run: () => (title.trim() ? undefined : false) }],
      });
      if (ask !== "go") return;
      ctx.toast?.("正在上網查並起草…");
      let d;
      try { d = await api("POST", `${base}/points/${enc(p.id)}/card/draft`, { title: title.trim() }); }
      catch (e) { fail(e); return; }
      if (d.exists) {
        const useIt = await LoreShell.form({ title: "已經有這張卡", build: (body) => body.append(el("p", {}, d.exists.title)), actions: [{ label: "取消" }, { id: "link", label: "連到這張卡", primary: true }] });
        if (useIt === "link") await guarded(async () => { const r = await api("POST", `${base}/points/${enc(p.id)}/card`, { link: d.exists.id, revision: S.d.revision }); S.d.revision = r.revision; await load(); });
        return;
      }
      const draft = { title: d.title, summary: d.summary, body: d.body };
      const ok = await LoreShell.form({
        title: "知識卡草稿",
        build: (body) => {
          const f = (label, key, rows) => { const t = el(rows ? "textarea" : "input", { class: "set-input", style: "width:100%", rows: rows || null, "aria-label": label }); t.value = draft[key] ?? ""; t.addEventListener("input", () => { draft[key] = t.value; }); return el("label", { class: "rn-f" }, el("span", {}, label), t); };
          body.append(f("名稱", "title"), f("一句話", "summary", 2), f("說明", "body", 6),
            el("div", { class: "rn-src" }, el("span", {}, "來源"), (d.sources ?? []).map((s) => el("a", { href: s.ref, target: "_blank", rel: "noopener" }, s.title || s.ref))));
        },
        actions: [{ label: "取消" }, { id: "save", label: "存成知識卡", primary: true, run: () => (draft.title.trim() && draft.summary.trim() ? undefined : false) }],
      });
      if (ok !== "save") return;
      await guarded(async () => {
        const r = await api("POST", `${base}/points/${enc(p.id)}/card`, { ...draft, sources: d.sources ?? [], revision: S.d.revision });
        S.d.revision = r.revision ?? S.d.revision;
        ctx.toast?.(`已存成知識卡：${r.node?.title ?? draft.title}`);
        await load();
      });
    }

    function draw() {
      const n = S.d.note, total = n.sections.reduce((a, s) => a + s.points.length, 0), cards = n.sections.reduce((a, s) => a + s.points.reduce((b, p) => b + (p.cards?.length ?? 0), 0), 0);
      const open = link(1);
      root.replaceChildren(
        el("div", { class: "hd" }, el("div", { class: "rn-head" },
          el("div", { class: "rn-cap" }, "閱讀筆記"),
          el("h3", {}, S.d.title || n.paper?.title || ""),
          el("div", { class: "ln" }, `${total} 點`, cards ? ` · ${cards} 張卡` : "", n.exported_at ? ` · ${n.exported_at.slice(0, 10)}` : "", open ? [" · ", el("a", { href: open, target: "_blank", rel: "noopener" }, "在 L-Reader 打開")] : "")),
          el("button", { type: "button", class: "x", "aria-label": "關閉", onclick: () => ctx.close?.() }, "✕")),
        ...n.sections.map((s) => el("section", { class: `rn-sec${s.title === "待釐清" ? " open" : ""}` },
          el("h4", {}, s.title || "整篇"),
          el("ul", { class: "rn-pts" }, s.points.map(pointRow)),
          s.title === "待釐清" ? null : addRow(s))));
      if (typeof paintIcons === "function") paintIcons(root);
    }

    // the titles of the cards made from points (the page lists them by name)
    fetch("/api/nodes?limit=5000", { cache: "no-store" }).then((r) => r.json()).then((v) => { S.titles = Object.fromEntries((v.nodes ?? v.items ?? []).map((x) => [x.id, x.title])); if (S.d) draw(); }).catch(() => {});
    load();
    return root;
  }

  window.HubDisplays = { ...(window.HubDisplays ?? {}), reading: display };
})();
