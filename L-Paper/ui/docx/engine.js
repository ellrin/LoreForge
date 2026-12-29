// Word mode: PCDocxEngine over SuperDoc 1.47.2 (docs/word-mode.md §7 J1, contract in contract.js).
// This is the only file that knows which editor is inside. It runs in editor.html, where the global
// `SuperDoc` (ui/vendor/docx-engine/superdoc.min.js) is the class. Positions are ProseMirror
// positions of `sd.activeEditor.state`; paragraphs carry attrs.paraId (Word's w14:paraId).
"use strict";

(function (root) {
  const DOCX_TYPE = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
  const NOT_SUPPORTED = "不支援";
  const CM_PER_INCH = 2.54;
  const TWIPS_PER_INCH = 1440;
  const round2 = (n) => Math.round(n * 100) / 100;
  const clampCm = (n) => Math.max(0, Math.min(10, Number(n)));

  function readSectMarginsInches(sectPr) {
    const pg = sectPr?.elements?.find((x) => x?.name === "w:pgMar");
    const a = pg?.attributes;
    if (!a) return null;
    const pick = (k) => (a[k] != null && Number.isFinite(Number(a[k])) ? Number(a[k]) / TWIPS_PER_INCH : null);
    const out = { top: pick("w:top"), right: pick("w:right"), bottom: pick("w:bottom"), left: pick("w:left") };
    return Object.values(out).some((v) => v != null) ? out : null;
  }

  function writeSectMarginsInches(sectPr, inches) {
    const next = sectPr ? JSON.parse(JSON.stringify(sectPr)) : { type: "element", name: "w:sectPr", elements: [] };
    if (!Array.isArray(next.elements)) next.elements = [];
    let pg = next.elements.find((x) => x?.name === "w:pgMar");
    if (!pg) {
      pg = { type: "element", name: "w:pgMar", attributes: {} };
      const afterSz = next.elements.findIndex((x) => x?.name === "w:pgSz");
      next.elements.splice(afterSz >= 0 ? afterSz + 1 : 0, 0, pg);
    }
    pg.attributes ||= {};
    for (const k of ["top", "right", "bottom", "left"]) {
      if (typeof inches[k] === "number" && Number.isFinite(inches[k])) {
        pg.attributes[`w:${k}`] = String(Math.round(inches[k] * TWIPS_PER_INCH));
      }
    }
    return next;
  }

  // A cheap fingerprint of the document: length + FNV-1a hash of its JSON (block ids and revision
  // counters are editor bookkeeping, so they are left out).
  function fingerprint(doc) {
    const s = JSON.stringify(doc.toJSON(), function (k, v) {
      if (k === "sdBlockId" || k === "sdBlockRev") return undefined;
      // Export materializes empty child arrays on XML leaves such as w:pgMar.
      // Undo can restore the same Word properties with either representation.
      if (k === "elements" && this.type === "element" && this.name?.startsWith("w:") &&
          Array.isArray(v) && v.length === 0) return undefined;
      return v;
    });
    let h = 0x811c9dc5;
    for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; }
    return s.length + ":" + h;
  }

  // Image size in pixels from PNG / JPEG / GIF bytes (synchronously), or null.
  function imageSize(b) {
    if (b.length > 24 && b[0] === 0x89 && b[1] === 0x50) {
      const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
      return { width: dv.getUint32(16), height: dv.getUint32(20) };
    }
    if (b.length > 10 && b[0] === 0x47 && b[1] === 0x49) return { width: b[6] | (b[7] << 8), height: b[8] | (b[9] << 8) };
    if (b.length > 4 && b[0] === 0xff && b[1] === 0xd8) {
      let i = 2;
      while (i + 9 < b.length) {
        if (b[i] !== 0xff) { i++; continue; }
        const m = b[i + 1];
        if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return { height: (b[i + 5] << 8) | b[i + 6], width: (b[i + 7] << 8) | b[i + 8] };
        i += 2 + ((b[i + 2] << 8) | b[i + 3]);
      }
    }
    return null;
  }

  function create() {
    let sd = null;           // the SuperDoc instance
    let ed = null;           // its active editor
    let readOnly = false;
    let saved = null;        // fingerprint at the last markSaved
    let cache = { doc: null, fp: null };
    let query = null;        // last find: {q, matchCase}
    let initialBodySectPr = null;
    let lastBodySectPrJson = null;
    const listeners = {};
    const offs = [];
    const caps = { review: true, find: true, pages: true };

    const emit = (t, d) => (listeners[t] ?? []).slice().forEach((f) => { try { f(d); } catch (e) { console.error(e); } });
    const need = (c) => { if (!caps[c]) throw new Error(NOT_SUPPORTED); };
    const live = () => { if (!ed) throw new Error("not loaded"); return ed; };
    const fp = () => {
      const doc = live().state.doc;
      if (cache.doc !== doc) cache = { doc, fp: fingerprint(doc) };
      return cache.fp;
    };

    // ---- styles -------------------------------------------------------------------------------
    const styles = () => ed.converter?.translatedLinkedStyles?.styles ?? {};
    const defaults = () => ed.converter?.translatedLinkedStyles?.docDefaults ?? {};
    // First value of `get(style)` found walking the basedOn chain, or undefined.
    function inherited(styleId, get) {
      const all = styles();
      for (let id = styleId, n = 0; id && all[id] && n < 20; id = all[id].basedOn, n++) {
        const v = get(all[id]);
        if (v !== undefined && v !== null) return v;
      }
      return undefined;
    }
    const styleName = (id) => {
      const n = styles()[id]?.name ?? id ?? "Normal";
      return n.charAt(0).toUpperCase() + n.slice(1);   // Word stores "heading 1"; the author sees "Heading 1"
    };
    function headingLevel(node) {
      const pp = node.attrs.paragraphProperties ?? {};
      const own = pp.outlineLvl;
      if (typeof own === "number") return own < 9 ? own + 1 : 0;
      if (!pp.styleId) return 0;
      const lv = inherited(pp.styleId, (s) => s.paragraphProperties?.outlineLvl);
      if (typeof lv === "number") return lv < 9 ? lv + 1 : 0;
      // "heading 2" (Word's name) and "Heading2" (a style id or a custom name without the space, as
      // some journal templates have): the same rule as pc_core::docx::text (2026-12-01, a real file's
      // second-level headings were missing from the outline)
      const m = /^heading\s*(\d)$/i.exec(styles()[pp.styleId]?.name ?? "") ?? /^heading\s*(\d)$/i.exec(pp.styleId ?? "");
      return m ? +m[1] : 0;
    }
    const pid = (node) => node.attrs.paraId || node.attrs.sdBlockId;

    // ---- document walks -------------------------------------------------------------------------
    function paragraphs() {
      const out = [];
      ed.state.doc.descendants((n, pos) => { if (n.type.name === "paragraph") { out.push({ node: n, pos }); return false; } return true; });
      return out;
    }
    const paragraphAt = (pos) => {
      const $p = ed.state.doc.resolve(pos);
      for (let d = $p.depth; d >= 0; d--) if ($p.node(d).type.name === "paragraph") return { node: $p.node(d), pos: $p.before(d) };
      return null;
    };
    // The headings above a paragraph, outermost first; a heading paragraph's own level is not "above" it.
    const headingsAbove = (para) => {
      const out = [];
      let lvl = para ? headingLevel(para.node) || 99 : 99;
      const ps = paragraphs().filter((p) => p.pos < (para ? para.pos : 0));
      for (let i = ps.length - 1; i >= 0; i--) {
        const l = headingLevel(ps[i].node);
        if (l && l < lvl) { out.unshift(ps[i].node.textContent); lvl = l; }
      }
      return out;
    };
    const selRange = () => { const { from, to } = ed.state.selection; return { from, to }; };

    // ---- marks scan (tracked changes, comments) ------------------------------------------------
    function scanChanges() {
      const map = new Map();
      ed.state.doc.descendants((n) => {
        if (!n.isText) return;
        n.marks.forEach((m) => {
          const k = { trackInsert: "insert", trackDelete: "delete", trackFormat: "format" }[m.type.name];
          if (!k) return;
          const key = m.attrs.id + "|" + k;
          const c = map.get(key) ?? { id: m.attrs.id, kind: k, author: m.attrs.author ?? "", date: m.attrs.date ?? "", text: "" };
          c.text += n.text;
          map.set(key, c);
        });
      });
      const all = [...map.values()];
      // An insert and a delete of one replacement share an id; the delete gets a "#d" suffix.
      all.forEach((c) => { if (c.kind === "delete" && map.has(c.id + "|insert")) c.id = c.id + "#d"; });
      return all;
    }
    // SuperDoc's search plugin throws when the document changes under a live search session
    // (measured: replacing matches then searching again fails), so every edit made here ends it first.
    const clearSearch = () => { if (query) { try { ed.commands.clearSearchSession(); } catch {} } };
    const baseId = (id) => String(id).replace(/#d$/, "");

    function find(q, o = {}) {
      need("find");
      live();
      query = { q, matchCase: !!o.matchCase };
      if (!q) return [];
      const ms = ed.commands.search(q, { caseSensitive: query.matchCase, searchModel: "visible" }) ?? [];
      return ms.map((m, i) => ({ id: "h" + i, m }));
    }

    // Keep SuperDoc's converter & page layout in sync with doc.attrs.bodySectPr (e.g. margin edits and undo/redo).
    function syncBodySectPr(emitLayout) {
      if (!ed?.converter) return;
      const sect = ed.state.doc.attrs?.bodySectPr ?? initialBodySectPr;
      const key = JSON.stringify(sect ?? null);
      if (key === lastBodySectPrJson) return;
      lastBodySectPrJson = key;
      if (!sect) return;
      const cloned = JSON.parse(key);
      ed.converter.bodySectPr = cloned;
      const bodyTag = ed.converter.savedTagsToRestore?.find((x) => x?.name === "w:body");
      if (bodyTag && Array.isArray(bodyTag.elements)) {
        bodyTag.elements = [...bodyTag.elements.filter((x) => x?.name !== "w:sectPr"), JSON.parse(key)];
      }
      const m = readSectMarginsInches(cloned);
      if (m) {
        ed.converter.pageStyles ||= {};
        ed.converter.pageStyles.pageMargins ||= {};
        const pm = ed.converter.pageStyles.pageMargins;
        for (const k of ["top", "right", "bottom", "left"]) if (m[k] != null) pm[k] = m[k];
      }
      if (emitLayout && typeof ed.emit === "function") {
        try { ed.emit("pageStyleUpdate", { pageMargins: ed.converter.pageStyles?.pageMargins, pageStyles: ed.converter.pageStyles }); } catch {}
      }
    }

    function readMarginsCm() {
      const from = ed.state.selection.from;
      const secParas = [];
      ed.state.doc.descendants((n, pos) => {
        if (n.type?.name === "paragraph" && n.attrs?.paragraphProperties?.sectPr) secParas.push({ node: n, pos });
      });
      const hit = secParas.find((x) => from >= x.pos && from < x.pos + x.node.nodeSize) ?? secParas.find((x) => x.pos >= from);
      const sect = hit?.node.attrs?.paragraphProperties?.sectPr ?? ed.state.doc.attrs?.bodySectPr ?? ed.converter?.bodySectPr ?? null;
      const pm = ed.converter?.pageStyles?.pageMargins ?? {};
      const m = readSectMarginsInches(sect) ?? {};
      const pick = (k) => {
        const v = m[k] ?? (typeof pm[k] === "number" ? pm[k] : 1);
        return round2(v * CM_PER_INCH);
      };
      return { top: pick("top"), right: pick("right"), bottom: pick("bottom"), left: pick("left") };
    }

    function applyMarginsCm(value) {
      if (!value || typeof value !== "object") return false;
      const cur = readMarginsCm();
      const inches = {};
      let any = false;
      for (const k of ["top", "right", "bottom", "left"]) {
        if (value[k] !== undefined && value[k] !== null && Number.isFinite(Number(value[k]))) {
          inches[k] = clampCm(value[k]) / CM_PER_INCH;
          any = true;
        } else {
          inches[k] = cur[k] / CM_PER_INCH;
        }
      }
      if (!any) return false;
      clearSearch();
      const tr = ed.state.tr;
      // Apply across every section in the document in one undoable transaction so multi-section files stay consistent.
      ed.state.doc.descendants((node, pos) => {
        const sp = node.type?.name === "paragraph" ? node.attrs?.paragraphProperties?.sectPr : null;
        if (!sp) return;
        const nextSp = writeSectMarginsInches(sp, inches);
        const sm = readSectMarginsInches(nextSp) ?? {};
        const prevSm = node.attrs.sectionMargins ?? {};
        tr.setNodeMarkup(pos, undefined, {
          ...node.attrs,
          paragraphProperties: { ...node.attrs.paragraphProperties, sectPr: nextSp },
          sectionMargins: { ...prevSm, top: sm.top ?? prevSm.top ?? null, right: sm.right ?? prevSm.right ?? null, bottom: sm.bottom ?? prevSm.bottom ?? null, left: sm.left ?? prevSm.left ?? null },
        }, node.marks);
      });
      const baseBody = ed.state.doc.attrs?.bodySectPr ?? ed.converter?.bodySectPr ?? initialBodySectPr;
      const nextBody = writeSectMarginsInches(baseBody, inches);
      tr.setDocAttribute("bodySectPr", nextBody);
      tr.setMeta("forceUpdatePagination", true);
      ed.view.dispatch(tr);
      syncBodySectPr(true);
      return true;
    }

    const eng = {
      caps,

      async load(bytes, o = {}) {
        if (sd) throw new Error("already loaded");
        if (typeof root.SuperDoc !== "function") {
          throw new Error("Word 編輯器尚未安裝，請先執行 L-Paper/scripts/fetch-docx-engine.sh");
        }
        readOnly = !!o.readOnly;
        const name = o.user?.name || "Author";
        const file = new File([bytes], "document.docx", { type: DOCX_TYPE });
        let instance;
        await new Promise((resolve, reject) => {
          try {
            instance = sd = new root.SuperDoc({
              selector: "#doc",
              documentMode: readOnly ? "viewing" : "editing",
              telemetry: { enabled: false },
              // printing needs every page drawn; on screen only those near the view are (faster)
              ...(o.print ? { layoutEngineOptions: { virtualization: { enabled: false } } } : {}),
              user: { name, email: name.replace(/\s+/g, "").toLowerCase() + "@localhost" },
              documents: [{ id: "doc", type: "docx", data: file }],
              // SuperDoc still queues initial comments and tracked changes on
              // this turn. Let them finish before a caller can export/close.
              onReady: () => setTimeout(resolve, 0),
              onException: (e) => { emit("error", e?.error ?? e); reject(e?.error ?? e); },
            });
          } catch (e) { reject(e); }
        });
        if (!sd || sd !== instance) throw new DOMException("Document closed during load", "AbortError");
        ed = sd.activeEditor;
        initialBodySectPr = ed.state.doc.attrs?.bodySectPr ?? (ed.converter?.bodySectPr ? JSON.parse(JSON.stringify(ed.converter.bodySectPr)) : null);
        lastBodySectPrJson = JSON.stringify(initialBodySectPr);
        const c = ed.commands;
        caps.find = typeof c.search === "function" && typeof c.replaceAllSearchMatches === "function";
        caps.review = typeof c.acceptTrackedChangeById === "function" && typeof c.addComment === "function" && typeof sd.setDocumentMode === "function";
        caps.pages = !!ed.presentationEditor && typeof ed.presentationEditor.getPages === "function";
        const on = (t, f) => { ed.on(t, f); offs.push(() => ed.off && ed.off(t, f)); };
        on("update", () => { syncBodySectPr(true); emit("change"); });
        on("selectionUpdate", () => emit("selection"));
        saved = fp();
        emit("ready");
      },

      async exportDocx() {
        live();
        syncBodySectPr(false);
        const blob = await sd.export({ triggerDownload: false });
        // In the page's realm, so `instanceof Uint8Array` holds there.
        const U8 = (root.parent && root.parent.Uint8Array) || Uint8Array;
        return new U8(await blob.arrayBuffer());
      },
      dirty: () => fp() !== saved,
      markSaved() { saved = fp(); },
      on(t, f) {
        (listeners[t] ??= []).push(f);
        return () => { listeners[t] = (listeners[t] ?? []).filter((g) => g !== f); };
      },

      undo() { live(); return ed.commands.undo(); },
      redo() { live(); return ed.commands.redo(); },
      canUndo: () => live().can().undo(),
      canRedo: () => live().can().redo(),

      selection() {
        live();
        const { from, to } = selRange();
        if (from === to) return null;
        const doc = ed.state.doc;
        const p = paragraphAt(from);
        return {
          text: doc.textBetween(from, to, "\n", "\n"),
          before: doc.textBetween(0, from, "\n", "\n").slice(-400),
          after: doc.textBetween(to, doc.content.size, "\n", "\n").slice(0, 400),
          paragraph: p ? p.node.textContent : "",
          headings: headingsAbove(p),
        };
      },
      replaceSelection(text) {
        live();
        if (readOnly) return false;
        const { from, to } = selRange();
        if (from === to) return false;
        clearSearch();
        const st = ed.state;
        const tr = st.tr.insertText(String(text), from, to);
        const end = from + String(text).length;
        if (end > from) tr.setSelection(st.selection.constructor.create(tr.doc, from, end));
        ed.view.dispatch(tr);   // one transaction = one undo step
        return true;
      },

      outline() {
        live();
        return paragraphs().map((p) => ({ p, l: headingLevel(p.node) })).filter((x) => x.l)
          .map((x) => ({ id: pid(x.p.node), level: x.l, text: x.p.node.textContent }));
      },
      scrollTo(id) {
        live();
        const p = paragraphs().find((x) => pid(x.node) === id);
        if (!p) return;
        const at = p.pos + 1;
        ed.commands.setTextSelection({ from: at, to: at });
        if (ed.presentationEditor?.scrollToPosition) ed.presentationEditor.scrollToPosition(at);
      },
      currentHeading() {
        live();
        const head = ed.state.selection.head;
        let cur = null;
        for (const p of paragraphs()) {
          if (p.pos > head) break;
          if (headingLevel(p.node)) cur = pid(p.node);
        }
        return cur;
      },
      text: () => (live(), paragraphs().map((p) => p.node.textContent).join("\n")),

      format(cmd, value) {
        live();
        if (readOnly) return false;
        // `ed.commands` is bound to the state at access time, so it is read again for every call.
        const c = new Proxy({}, { get: (_, k) => (...a) => ed.commands[k](...a) });
        switch (cmd) {
          case "bold": return c.toggleBold();
          case "italic": return c.toggleItalic();
          case "underline": return c.toggleUnderline();
          case "style": {
            const all = styles();
            const want = String(value).toLowerCase();
            const id = Object.keys(all).find((k) => all[k].type === "paragraph" && (String(all[k].name).toLowerCase() === want || k.toLowerCase() === want));
            return id ? c.setStyleById(id) : false;
          }
          case "list": {
            const cur = eng.state().list;
            if (value === cur) return true;
            if (!value) return cur === "bullet" ? c.toggleBulletList() : c.toggleOrderedList();
            if (cur) (cur === "bullet" ? c.toggleBulletList() : c.toggleOrderedList());   // leave the other kind first
            return value === "bullet" ? c.toggleBulletList() : c.toggleOrderedList();
          }
          case "align": return c.setTextAlign(value);
          case "font": return c.setFontFamily(String(value));
          case "size": return c.setFontSize(Number(value) + "pt");
          case "table": return c.insertTable({ rows: value?.rows ?? 2, cols: value?.cols ?? 2 });
          case "image": {
            const bytes = value.bytes instanceof Uint8Array ? value.bytes : new Uint8Array(value.bytes);
            let bin = "";
            for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
            const src = `data:${value.type || "image/png"};base64,${btoa(bin)}`;
            const dim = imageSize(bytes) ?? { width: 200, height: 150 };
            const k = Math.min(1, 480 / dim.width);
            const node = ed.schema.nodes.image.create({ src, size: { width: Math.round(dim.width * k), height: Math.round(dim.height * k) } });
            ed.view.dispatch(ed.state.tr.replaceSelectionWith(node));
            return true;
          }
          case "margins": return applyMarginsCm(value);
          default: return false;
        }
      },
      margins() { live(); return readMarginsCm(); },
      state() {
        live();
        const p = paragraphAt(ed.state.selection.from);
        const pp = p?.node.attrs.paragraphProperties ?? {};
        const ts = ed.getAttributes("textStyle") ?? {};
        const J = { both: "justify", justify: "justify", center: "center", right: "right", end: "right" };
        const lr = p?.node.attrs.listRendering;
        let size = parseFloat(ts.fontSize);
        if (!(size > 0)) {
          const half = (p && pp.styleId && inherited(pp.styleId, (s) => s.runProperties?.fontSize)) ?? defaults().runProperties?.fontSize;
          size = half ? half / 2 : 11;
        }
        return {
          bold: !!ed.isActive("bold"),
          italic: !!ed.isActive("italic"),
          underline: !!ed.isActive("underline"),
          style: styleName(pp.styleId || "Normal"),
          font: ts.fontFamily ? String(ts.fontFamily).split(",")[0].trim() : "",
          size,
          align: J[pp.justification] ?? "left",
          list: lr ? (lr.numberingType === "bullet" ? "bullet" : "number") : "",
        };
      },

      // ---- find and replace ([caps.find]) ------------------------------------------------------
      find(q, o = {}) {
        return find(q, o).map(({ id, m }) => {
          const p = paragraphAt(m.from);
          return { id, text: m.text, context: p ? p.node.textContent : m.text };
        });
      },
      gotoHit(id) {
        need("find");
        const h = find(query?.q ?? "", { matchCase: query?.matchCase }).find((x) => x.id === id);
        if (h) sd.goToSearchResult(h.m);
      },
      replaceHit(id, text) {
        need("find");
        if (readOnly || !query) return false;
        const h = find(query.q, { matchCase: query.matchCase }).find((x) => x.id === id);
        if (!h) return false;
        clearSearch();
        ed.view.dispatch(ed.state.tr.insertText(String(text), h.m.from, h.m.to));
        return true;
      },
      replaceAll(q, text) {
        need("find");
        if (readOnly) return 0;
        const hits = find(q, { matchCase: query?.matchCase });
        if (!hits.length) return 0;
        clearSearch();
        const tr = ed.state.tr;
        // From the last match to the first so earlier positions stay valid; one transaction = one undo step.
        hits.slice().sort((a, b) => b.m.from - a.m.from).forEach((h) => tr.insertText(String(text), h.m.from, h.m.to));
        ed.view.dispatch(tr);
        return hits.length;
      },

      // ---- review ([caps.review]) --------------------------------------------------------------
      tracking() { need("review"); live(); return sd.config.documentMode === "suggesting"; },
      setTracking(on) { need("review"); live(); if (!readOnly) sd.setDocumentMode(on ? "suggesting" : "editing"); },
      changes() { need("review"); live(); return scanChanges(); },
      comments() {
        need("review");
        live();
        const quotes = new Map();
        ed.state.doc.descendants((n) => {
          if (!n.isText) return;
          n.marks.forEach((m) => {
            if (m.type.name !== "commentMark") return;
            for (const k of [m.attrs.commentId, m.attrs.importedId]) if (k != null) quotes.set(String(k), (quotes.get(String(k)) ?? "") + n.text);
          });
        });
        const strip = (h) => String(h ?? "").replace(/<[^>]*>/g, "").trim();
        const list = sd.commentsStore?.commentsList ?? [];
        return list.filter((c) => !c.trackedChange && !c.resolvedTime && !c.parentCommentId).map((c) => ({
          id: String(c.commentId),
          author: c.creatorName ?? "",
          date: typeof c.createdTime === "number" ? new Date(c.createdTime).toISOString() : String(c.createdTime ?? ""),
          text: strip(c.commentText),
          quote: quotes.get(String(c.commentId)) ?? quotes.get(String(c.importedId)) ?? "",
        }));
      },
      accept(id) { need("review"); live(); return !!ed.commands.acceptTrackedChangeById(baseId(id)); },
      reject(id) { need("review"); live(); return !!ed.commands.rejectTrackedChangeById(baseId(id)); },
      addComment(text) {
        need("review");
        live();
        if (readOnly || ed.state.selection.from === ed.state.selection.to) return false;
        return !!ed.commands.addComment(String(text));
      },

      // Test-only: the editor inside (tests/engine.html selects by position). Pages never call this.
      _internal: () => ({ sd, ed }),

      zoom(factor) { live(); sd.setZoom(Math.round(factor * 100)); },
      // the ProseMirror view itself (SuperDoc's setLocked needs a collaboration document)
      lock(on) { live(); ed.view.setProps({ editable: () => !on && !readOnly }); },
      destroy() {
        offs.splice(0).forEach((f) => { try { f(); } catch {} });
        try { sd && sd.destroy(); } catch {}
        sd = ed = null;
      },
    };
    return eng;
  }

  root.PCDocxEngine = { create, available: () => typeof root.SuperDoc === "function" };
})(window);
