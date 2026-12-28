// Export: compile the paper to PDF with the journal's class, or convert it to
// Word. The result opens in a small panel under the export button: pages and
// time, or the errors with a jump to the paragraph each one is in. The menu
// itself (PDF Word LaTeX 列印 在資料夾中顯示) is the shell's 匯出 ▾ (frame.js).

const PCExport = (() => {
  const KIND = { pdf: "PDF", docx: "Word", latex: "LaTeX" };
  let busy = false;
  let lastKind = "pdf";
  let lastSubmission = false;
  let lastLineNumbers = false;

  const paperUrl = () => `/api/papers/${encodeURIComponent(state.paper.name)}`;

  // Only a file from this build can be previewed. A blocked draft must never enable printing.
  function previewable(kind, r, submission) {
    return kind === "pdf" && !submission && r?.ok === false && !!r.file &&
      r.pages > 0 && !r.errors?.length;
  }

  /** → true when it compiled (列印 waits for it). */
  async function run(kind = "pdf", submission = false, lineNumbers = false) {
    if (!state.paper || busy) return false;
    // A paragraph being edited saves on blur; let that land first.
    const ta = document.querySelector(".para textarea");
    if (ta) { ta.blur(); await new Promise((r) => setTimeout(r, 400)); }
    busy = true;
    lastKind = kind;
    lastSubmission = submission;
    lastLineNumbers = lineNumbers;
    show(kind, null);
    let r;
    // 投稿版 (and the LaTeX package) is refused while 待補 marks remain; the list jumps to each
    try { r = await api(`${paperUrl()}/export`, { kind, final: submission, line_numbers: lineNumbers }); }
    catch (e) { r = { ok: false, errors: [{ message: e.message }] }; }
    busy = false;
    show(kind, r);
    // A compile knows every number: refresh labels and citations on the page.
    if (kind !== "docx" && (r.ok || previewable(kind, r, submission))) {
      try {
        const res = await api(paperUrl());
        PCTex.setNumbers(res.numbers);
        state.paper.bibliography = res.bibliography ?? [];
        render();
      } catch { /* keep the page as is */ }
    }
    return !!r.ok;
  }

  async function open(kind, reveal) {
    try { await api(`${paperUrl()}/export/open`, { kind, reveal }); }
    catch (e) { LoreShell.toast(e.message, { err: true }); }
  }

  // Where an error is: the section's title and paragraph, or the file name.
  function place(e) {
    const file = e.file?.split("/").pop();
    const si = sections().findIndex((s) => s.file === file);
    const name = si >= 0 ? sections()[si].title : (e.file ?? "");
    const at = [si >= 0 && e.para != null ? `¶${e.para + 1}` : "", e.line ? `第 ${e.line} 行` : ""].filter(Boolean).join(" · ");
    if (!name && !at) return null;
    const b = el("button", "ex-at");
    b.append(el("span", "ex-sec", name), el("span", "", at));
    if (si >= 0) {
      b.title = "點擊跳至該段落";
      b.append(el("span", "ex-go", "↗"));
      b.onclick = () => {
        close();
        const pi = e.para ?? 0;
        select(si, pi);
        PCLazy.jump(paraEl(si, pi) ?? document.getElementById(`sec-${si}`), { block: "center", behavior: "smooth", highlight: true });
      };
    } else b.disabled = true;
    return b;
  }

  function item(cls, text, extra = []) {
    const li = el("li", cls);
    li.append(el("span", "ex-msg", text), ...extra.filter(Boolean));
    return li;
  }

  function show(kind, r) {
    const p = $("#exportPop");
    p.innerHTML = "";
    const head = el("div", "ex-head");
    head.append(el("b", "", KIND[kind]));
    if (!r) {
      head.append(el("span", "ex-state busy", kind === "docx" ? "轉換中…" : "編譯中…"));
    } else if (r.ok) {
      const facts = [r.pages ? `${r.pages} 頁` : "", `${r.seconds} 秒`].filter(Boolean).join(" · ");
      const go = el("button", "primary small", r.blind_file ? "完整版" : "開啟");
      go.onclick = () => { close(); open(kind, kind === "latex"); };
      head.append(el("span", "ex-state ok", facts), go);
      // a double-blind journal: the blinded PDF next to the full one
      if (r.blind_file) { const bl = el("button", "small", "盲審版"); bl.onclick = () => { close(); open("blind", false); }; head.append(bl); }
      head.append(iconButton("folder", "在資料夾中顯示", () => open(kind, true)));
    } else if (previewable(kind, r, lastSubmission)) {
      const draft = el("button", "small", "查看草稿");
      draft.onclick = () => { close(); open(kind, false); };
      head.append(el("span", "ex-state bad", 'PDF 已產生，內容檢查未通過'), draft);
    } else {
      head.append(el("span", "ex-state bad", "失敗"));
    }
    p.append(head);

    if (r) {
      const ul = el("ul", "ex-list");
      (r.errors ?? []).forEach((e) => {
        if (e.message === "pandoc-missing") {
          const cmd = navigator.platform.startsWith("Mac") ? "brew install pandoc" : "pandoc.org/installing";
          ul.append(item("err", "需要 Pandoc", [el("code", "ex-hint", cmd)]));
          return;
        }
        ul.append(item("err", e.message, [e.context && el("code", "ex-ctx", e.context), e.hint && el("span", "ex-hint", e.hint), place(e)]));
      });
      // pdflatex stops on ≤ − ⁺ α …: one click writes them as LaTeX in the paper's files, then compile again
      if ((r.errors ?? []).some((e) => /Unicode character/.test(e.message))) {
        const fix = el("button", "small", "全部換成 LaTeX，再編譯");
        fix.onclick = async () => {
          fix.disabled = true;
          try { await api(`${paperUrl()}/fix-unicode`, {}); await openPaper(state.paper.name); run(kind, lastSubmission, lastLineNumbers); }
          catch (e) { LoreShell.toast(e.message, { err: true }); fix.disabled = false; }
        };
        ul.append(item("warn", "pdflatex 不認得的字元", [fix]));
      }
      if (r.undefined_cites?.length) ul.append(item("warn", "找不到的引用", [el("code", "ex-ctx", r.undefined_cites.join(", "))]));
      if (r.undefined_refs?.length) ul.append(item("warn", "找不到的標籤", [el("code", "ex-ctx", r.undefined_refs.join(", "))]));
      if (r.overfull) ul.append(item("warn", `${r.overfull} 行超出版面`));
      (r.warnings ?? []).forEach((w) => ul.append(item("warn", w)));
      if (ul.children.length) p.append(ul);
    }

    p.hidden = false;
    const b = $("#actExport").getBoundingClientRect();
    p.style.top = `${b.bottom + 6}px`;
    p.style.left = `${Math.max(8, Math.min(b.left, innerWidth - p.offsetWidth - 8))}px`;
  }

  function close() { $("#exportPop").hidden = true; }

  return {
    run, close, previewable,
    reveal: () => open(lastKind, true),
    get busy() { return busy; },
  };
})();

if (typeof module !== "undefined" && module.exports) module.exports = PCExport;
