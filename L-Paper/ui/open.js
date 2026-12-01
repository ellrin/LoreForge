// 開啟 LaTeX… / 開啟 Word…: papers edited where they are (opened.rs).
// Desktop: native dialogs through /api/shell/dialog, then a card for what
// happens next (the restructuring preview, where to unpack or convert).
// Browser (501): the old import for LaTeX, an upload for Word.
// Also: noticing edits made elsewhere (another editor, git pull). The recent list is the start screen's (home.js).

const PCOpen = (() => {
  const desktop = () => state.workspace?.shell === "desktop";
  const baseName = (p) => String(p ?? "").split(/[\\/]/).filter(Boolean).pop() ?? "";
  const parentOf = (p) => String(p ?? "").replace(/[\\/][^\\/]*[\\/]?$/, "");

  async function dialog(kind, extra = {}) {
    try { return (await api("/api/shell/dialog", { kind, ...extra }))?.path ?? null; }
    catch (e) { if (e.status === 501) return undefined; throw e; }
  }

  /** 開啟 LaTeX…: a project's .tex (its folder opens) or an archive. */
  async function latex(anchor) {
    if (!desktop()) { importForm(anchor); return; }
    const p = await dialog("latex").catch((e) => { LoreShell.toast(e.message, { err: true, ms: 6000 }); return null; });
    if (p) await path(p, anchor);
  }

  /** An old .doc: a new .docx beside it, after the author agrees (docx/newdoc.js). */
  function docCard(r, anchor) {
    const m = menuForm(`開啟 ${baseName(r.path)}`, null, anchor);
    m.append(el("p", "nc-note", "舊的 .doc 會轉成一份新的 .docx 放在旁邊，原檔不動；標題樣式與圖片可能遺失。"), el("p", "nc-note", `新檔：${baseName(r.dest)}`));
    foot(m, "轉成 .docx", async () => {
      const out = await PCDocxNew.create({}).convert(r.path);
      if (out.error) throw new Error(out.error);
      m.hidden = true;
      await PCDocxView.open(out.id);
      PCHome.refresh();
    });
  }

  /** 開啟 Word…: a .docx (or an old .doc) opens as Word, where it is (docx/view.js). */
  async function word(anchor) {
    if (!desktop()) { uploadWord(); return; }
    const p = await dialog("word").catch((e) => { LoreShell.toast(e.message, { err: true, ms: 6000 }); return null; });
    if (p) await path(p, anchor);
  }

  /** 開啟 TXT…: a .txt or .md opens in TXT mode (txt/view.js). */
  async function txt(anchor) {
    if (!desktop()) { uploadTxt(); return; }
    const p = await dialog("txt").catch((e) => { LoreShell.toast(e.message, { err: true, ms: 6000 }); return null; });
    if (p) await path(p, anchor);
  }

  function uploadTxt() {
    const f = el("input");
    f.type = "file";
    f.accept = ".txt,.md,.markdown,text/plain";
    f.onchange = async () => {
      const file = f.files[0];
      if (!file) return;
      try {
        const content = await file.text();
        const ext = file.name.toLowerCase().endsWith(".md") ? "md" : "txt";
        const r = await api("/api/texts/new", { content, ext });
        $("#fileMenu").hidden = true;
        await PCTxtView.open(r.id);
        PCHome.refresh();
      } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
    };
    f.click();
  }

  function uploadWord() {
    const f = el("input");
    f.type = "file";
    f.accept = ".docx";   // browser mode: the upload becomes a Word file in the workspace's documents/
    f.onchange = async () => {
      const file = f.files[0];
      if (!file) return;
      LoreShell.toast("上傳中…", { ms: 60000 });
      try {
        const r = await fetch(`/api/open/word-upload?name=${encodeURIComponent(file.name)}`, { method: "POST", body: file });
        if (!r.ok) throw new Error(await r.text());
        await route(await r.json(), $("#actFile"));
      } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
    };
    f.click();
  }

  /** Open whatever `p` is: a paper, a LaTeX folder, an archive, a .docx. */
  async function path(p, anchor = $("#actFile")) {
    let r;
    try { r = await api("/api/open/inspect", { path: p }); }
    catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); return; }
    await route(r, anchor);
  }

  async function route(r, anchor) {
    if (r.kind === "paper") return done(r);
    if (r.kind === "docx") { $("#fileMenu").hidden = true; await PCDocxView.open(r.id); PCHome.refresh(); return; }
    if (r.kind === "txt") { $("#fileMenu").hidden = true; await PCTxtView.open(r.id); PCHome.refresh(); return; }
    if (r.kind === "doc") return docCard(r, anchor);
    if (r.kind === "latex") return preview(r, anchor);
    if (r.kind === "archive") return destCard(r, anchor, "存到", "解壓縮", "/api/open/extract");
    if (r.kind === "word") {
      if (r.earlier) return againCard(r, anchor);
      if (!r.pandoc) return pandocCard(anchor);
      return destCard(r, anchor, "存到", "轉成 LaTeX", "/api/open/word");
    }
  }

  async function done(r) {
    $("#fileMenu").hidden = true;
    state.workspace = await api("/api/workspace").catch(() => state.workspace);
    await openPaper(r.id);
    PCHome.refresh();
    const c = r.converted;
    if (c) {
      const bits = [`${c.sections} 節`];
      if (c.changes) bits.push(`${c.changes} 處修訂`);
      if (c.comments) bits.push(`${c.comments} 則註解`);
      if (c.notation?.length) bits.push(`${c.notation.length} 處編號沒對上，已列在審閱`);
      LoreShell.toast(`已轉成 LaTeX：${bits.join("、")}`, { ms: c.notation?.length ? 12000 : 5000 });
      if (c.changes || c.comments || c.notation?.length) window.PCReview?.setMode("review");
    }
  }

  const row = (m, label, ...content) => {
    const d = el("div", "nc-row");
    d.append(el("span", "nc-label", label), ...content);
    m.append(d);
    return d;
  };
  const list = (items) => {
    const ul = el("ul", "nc-list");
    items.forEach((parts) => { const li = el("li"); li.append(...parts); ul.append(li); });
    return ul;
  };
  const code = (t) => el("code", "", t);

  function foot(m, okLabel, onOk) {
    const f = el("div", "form-foot");
    const no = el("button", "ghost small", "取消");
    no.onclick = () => { m.hidden = true; };
    const ok = el("button", "primary small", okLabel);
    ok.onclick = async () => {
      ok.disabled = true; no.disabled = true;
      try { await onOk(); } catch (e) { pandocOr(e, null); ok.disabled = false; no.disabled = false; }
    };
    f.append(no, ok);
    m.append(f);
    keepOnScreen(m);
    ok.focus();
    return ok;
  }

  /**
   * First open of a LaTeX folder. Default: open it as it is (own file names,
   * own \input structure; only .papercomposer/ is added). 整理成章節檔 is the
   * other choice: it lists every change and says the originals are kept.
   */
  function preview(r, anchor) {
    const plan = r.plan;
    const m = menuForm(`開啟 ${baseName(plan.dir)}`, null, anchor);
    m.classList.add("next-card", "open-card");
    m.append(el("div", "open-path", plan.dir));
    row(m, "主檔", code(plan.main));
    const keep = plan.sections.length > 0;
    if (keep) row(m, "章節", list(plan.sections.map(([f, t]) => [code(f), " ", t])));
    if (plan.inline_sections) row(m, "主檔內", `${plan.inline_sections} 個章節直接寫在主檔，不列為章節`);
    row(m, "設定", code(".papercomposer/"));

    // the opt-in restructuring: hidden until asked for
    const re = el("div", "open-restructure");
    re.hidden = true;
    if (plan.restructure_error) re.append(el("div", "open-warn", plan.restructure_error));
    else {
      const created = plan.created.filter((f) => !(f === "main.tex" && plan.main !== "main.tex"));
      if (plan.main !== "main.tex") row(re, "主檔", code(plan.main), " → ", code("main.tex"));
      if (created.length) row(re, "新增", list(created.map((f) => [code(f)])));
      if (plan.changed.length) row(re, "改寫", list(plan.changed.map((f) => [code(f)])));
      const merged = plan.merged.filter(([f]) => f !== plan.main);
      if (merged.length) row(re, "併入", list(merged.map(([f, into]) => [code(f), " → ", code(into)])));
      if (plan.moved.length) row(re, "移動", list(plan.moved.map(([f, to]) => [code(f), " → ", code(to)])));
      row(re, "原檔", "先複製到 ", code(".papercomposer/original/"));
    }
    m.append(re);

    const f = el("div", "form-foot");
    const no = el("button", "ghost small", "取消");
    no.onclick = () => { m.hidden = true; };
    const alt = el("button", "ghost small", "整理成章節檔…");
    alt.hidden = !!plan.restructure_error;
    const ok = el("button", "primary small", keep ? "開啟" : "整理並開啟");
    let restructure = !keep;
    if (!keep) re.hidden = false, alt.hidden = true;
    alt.onclick = () => {
      restructure = !restructure;
      re.hidden = !restructure;
      ok.textContent = restructure ? "整理並開啟" : "開啟";
      alt.textContent = restructure ? "保持原樣" : "整理成章節檔…";
      keepOnScreen(m);
    };
    ok.disabled = !keep && !!plan.restructure_error;
    ok.onclick = async () => {
      ok.disabled = true; no.disabled = true; alt.disabled = true;
      try { await done(await api("/api/open/latex", { path: r.path, stamp: plan.stamp, restructure })); }
      catch (e) { LoreShell.toast(e.message, { err: true, ms: 7000 }); ok.disabled = false; no.disabled = false; alt.disabled = false; }
    };
    f.append(no, alt, ok);
    m.append(f);
    keepOnScreen(m);
    ok.focus();
  }

  /** Where an archive unpacks / a .docx converts to: beside it, or a folder picked. */
  function destCard(r, anchor, label, okLabel, endpoint) {
    const m = menuForm(baseName(r.path), null, anchor);
    m.classList.add("next-card", "open-card");
    let dest = r.dest;
    const where = el("span", "open-path", dest);
    const change = el("button", "ghost small", "更改…");
    change.onclick = async () => {
      const dir = await dialog("folder", { start: parentOf(dest) }).catch(() => null);
      if (dir) { dest = `${dir.replace(/[\\/]$/, "")}/${baseName(dest)}`; where.textContent = dest; }
    };
    const line = row(m, label, where);
    if (desktop()) line.append(change);
    foot(m, okLabel, async () => {
      LoreShell.toast(`${okLabel}中…`, { ms: 120000 });
      const res = await api(endpoint, { path: r.path, dest });
      LoreShell.toast("", { ms: 1 });
      if (res.kind === "paper") await done(res);
      else await route(res, anchor);
    });
  }

  /** The .docx was converted before and changed since: open that paper, or convert again into a new folder (the old one stays). */
  function againCard(r, anchor) {
    const m = menuForm(baseName(r.path), null, anchor);
    m.classList.add("next-card", "open-card");
    row(m, "已轉換過", el("span", "open-path", r.earlier));
    const f = el("div", "form-foot");
    const no = el("button", "ghost small", "取消");
    no.onclick = () => { m.hidden = true; };
    const anew = el("button", "ghost small", "重新轉換成新的一份");
    anew.onclick = () => { m.hidden = true; route({ ...r, earlier: null }, anchor); };
    const ok = el("button", "primary small", "開啟原本的論文");
    ok.onclick = async () => { m.hidden = true; await path(r.earlier, anchor); };
    f.append(no, anew, ok);
    m.append(f);
    keepOnScreen(m);
    ok.focus();
  }

  function pandocCard(anchor) {
    const m = menuForm("需要 pandoc", null, anchor);
    m.classList.add("next-card", "open-card");
    const cmd = navigator.platform.startsWith("Mac") ? "brew install pandoc" : "pandoc.org/installing";
    row(m, "安裝", code(cmd));
    const f = el("div", "form-foot");
    const ok = el("button", "ghost small", "好");
    ok.onclick = () => { m.hidden = true; };
    f.append(ok);
    m.append(f);
    keepOnScreen(m);
  }

  function pandocOr(e, anchor) {
    if (String(e.message).includes("pandoc-missing")) pandocCard(anchor ?? $("#actFile"));
    else LoreShell.toast(e.message, { err: true, ms: 7000 });
  }

  // ── Edits made elsewhere ──────────────────────────────
  let asking = null;

  /** 檔案在別處改過: 重新載入 / 保留我的版本. One question at a time. */
  function conflict() {
    if (asking) return asking;
    asking = new Promise((resolve) => {
      const bar = el("div", "open-conflict");
      bar.setAttribute("role", "alertdialog");
      const reload = el("button", "primary small", "重新載入");
      const mine = el("button", "ghost small", "保留我的版本");
      const end = (v) => { bar.remove(); asking = null; resolve(v); };
      reload.onclick = () => end("reload");
      mine.onclick = () => end("mine");
      bar.append(el("span", "", "這篇在別處改過"), reload, mine);
      document.body.append(bar);
    });
    return asking;
  }

  const editing = () => document.querySelector("#paper .para > textarea, #paper textarea.field-edit");

  async function check() {
    const p = state.paper;
    if (!p?.stamp || document.hidden || PCHome.isOpen() || asking) return;
    let now;
    try { now = (await api(`/api/papers/${encodeURIComponent(p.name)}/stamp`)).stamp; } catch { return; }
    if (state.paper !== p || now === p.stamp) return;
    const ta = editing();
    if (!ta) {
      await openPaper(p.name, { keepHome: true });
      LoreShell.toast("已載入別處的修改");
      return;
    }
    const pick = await conflict();
    if (state.paper !== p) return;
    if (pick === "reload") {
      ta.dataset.discard = "1"; // its blur does not save
      await openPaper(p.name, { keepHome: true });
    } else {
      // my paragraph is written over theirs when it is saved, then the rest is read again
      p.force = true;
      p.stamp = now;
    }
  }

  function watch() {
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", check);
    setInterval(check, 4000);
  }

  return { latex, word, txt, path, conflict, watch, desktop };
})();
// bookjob.js looks it up as window.PCOpen
window.PCOpen = PCOpen;
