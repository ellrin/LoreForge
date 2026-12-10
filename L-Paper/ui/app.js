// L-Paper UI.
// Top bar: this paper (picker, references, export), the workspace (database,
// templates as windows) and the app (sync, settings). The writing toolbar sits
// over the page. Below that:
// the right AI & sync, appearance and light/dark.
// Left: navigator of sections and paragraphs. Centre: the whole paper.
// Right: one-shot writing box and checks for the current paragraph.

const ROLES = ["Abstract", "Introduction", "Related work", "Method", "Result", "Discussion", "Conclusion", "Any"];
const TABLES = [
  ["phrases.csv", "句型"],
  ["expressions.csv", "片語"],
  ["vocabulary.csv", "用詞"],
  ["rules.csv", "規則"],
  ["exemplars.csv", "範例"],
  ["equations.csv", "公式"],
  ["authors.csv", "作者"],
  ["affiliations.csv", "機構"],
];

const $ = (s) => document.querySelector(s);
const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
const pad = (n) => String(n).padStart(2, "0");
// Choices worth keeping across devices also go to the workspace's
// config.toml (through /api/settings), which syncs with the rest of it.
const SYNCED = ["dim", "zoom", "engine", "composeModel", "claudeVia", "navOpen", "paper", "tableStyle", "tplKind", "template", "newTemplate"];
const store = {
  get(k, d) { try { return JSON.parse(localStorage.getItem(k)) ?? d; } catch { return d; } },
  set(k, v) {
    try { localStorage.setItem(k, JSON.stringify(v)); } catch {}
    if (SYNCED.includes(k.replace(/^pc\./, ""))) store.saveSoon();
  },
  saveSoon() {
    clearTimeout(store.t);
    store.t = setTimeout(() => {
      const ui = {};
      SYNCED.forEach((k) => { const v = store.get(`pc.${k}`, null); if (v !== null) ui[k] = v; });
      api("/api/settings", ui, "PUT").catch(() => {});
    }, 800);
  },
  /** Bring in config.toml; it wins over what this browser remembers. */
  async load() {
    let ui = {};
    try { ui = await api("/api/settings"); } catch { return; }
    Object.entries(ui).forEach(([k, v]) => { if (SYNCED.includes(k)) try { localStorage.setItem(`pc.${k}`, JSON.stringify(v)); } catch {} });
    // the theme an earlier version kept in config.toml becomes the shared choice, once
    if (!LoreTheme.chosen() && typeof ui.theme === "string") LoreTheme.choose(LoreTheme.nearest(ui.theme, ui.mode));
  },
};

const state = {
  workspace: null,
  paper: null,        // { name, sections: [{file, title, paragraphs}] }
  reports: [],        // per section: array of paragraph reports
  cur: { s: 0, p: 0 },
  profile: null,
  ruleText: {},
  engines: null,     // { local: {configured, status}, claude: {configured, model} }
  claude: null,
  composed: null,
  soft: {},           // soft-check results by section + paragraph text
  db: { name: "phrases.csv", tables: {}, dirty: new Set(), issues: {}, page: 1 },
};
window.state = state;

/** `extra.signal`: an AbortSignal (PCWait, editor.js) that stops the request. */
async function api(path, body, method, extra = {}) {
  const opts = body !== undefined
    ? { method: method ?? "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }
    : {};
  if (extra.signal) opts.signal = extra.signal;
  const r = await fetch(path, opts);
  if (!r.ok) {
    const raw = await r.text();
    const fail = routeFail(raw);
    const err = new Error(fail?.error ?? (raw || `${r.status}`));
    err.status = r.status;
    if (fail?.alternative) offerEngine(fail);
    throw err;
  }
  const text = await r.text();
  const out = text ? JSON.parse(text) : null;
  // a routing failure inside a result ({ error: "<RouteError payload>" }): its message, and the offer
  if (typeof out?.error === "string") {
    const fail = routeFail(out.error);
    if (fail) { out.error = fail.error; if (fail.alternative) offerEngine(fail); }
  }
  return out;
}

/** A lore-llm RouteError payload `{ error, alternative? }` sent as the error text (llm.rs route_error). */
function routeFail(s) {
  if (typeof s !== "string" || !s.startsWith('{"error"')) return null;
  try { const v = JSON.parse(s); return typeof v.error === "string" ? v : null; } catch { return null; }
}

/** 「改用本機」／「改用 Claude」: once, after the caller's own message (it replaces it). */
function offerEngine({ error, alternative: alt }) {
  LoreShell.toast(error, { err: true, action: { label: alt.label, run: () => {
    store.set("pc.engine", alt.engine === "local" ? "local" : "claude");
    store.set("pc.composeModel", alt.engine === "local" ? "local:current" : "claude:selected");
    renderEngineSwitch();
    renderStatus();
    LoreShell.toast(`已${alt.label}，再試一次`);
  } } });
}

// ── Look ───────────────────────────────────────────────
// The colour theme is the one all LoreForge apps share (theme.js, LoreTheme);
// only the dimmed page is this app's own choice.
function applyTheme() {
  const dim = store.get("pc.dim", false);
  document.documentElement.classList.toggle("dim-paper", dim);
  document.querySelectorAll("#lookPaper button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === (dim ? "dim" : "white"))));
}

// ── Paper ──────────────────────────────────────────────
const sections = () => state.paper?.sections ?? [];
const curSection = () => sections()[state.cur.s];
const roleOf = (title) => ROLES.find((r) => r.toLowerCase() === title.toLowerCase())
  ?? ROLES.find((r) => title.toLowerCase().startsWith(r.toLowerCase().slice(0, 5))) ?? "Any";
const rank = (s) => ({ info: 1, warning: 2, error: 3 }[s] ?? 0);

async function refreshPaperVaultChip() {
  const bar = $("#writebar");
  if (!bar) return;
  let slot = $("#paperVaultChip");
  if (!state.paper || !window.PCVault?.renderChip) { slot?.remove(); return; }
  if (!slot) {
    slot = el("div", "grp paper-vault-slot");
    slot.id = "paperVaultChip";
    bar.append(slot);
  }
  PCVault.renderChip(slot, {
    format: "latex",
    id: state.paper.name,
    path: state.paper.path,
    inDrafts: !!state.paper.inDrafts,
    inVault: Boolean(state.paper.vault || state.paper.inDrafts),
    vault: state.paper.vault ?? null,
    onUpdated: (res) => {
      if (!state.paper || !res) return;
      if (res.id) {
        state.paper.name = res.id;
        store.set("pc.paper", res.id);
        PCTex.setFigureBase(`/api/papers/${encodeURIComponent(res.id)}/figure`);
      }
      if (res.path) state.paper.path = res.path;
      if ("entry" in res) state.paper.vault = res.entry ?? null;
      if (res.moved) state.paper.inDrafts = false;
      else if (res.ok && res.path && /[\\/]_drafts[\\/]/.test(String(res.path))) state.paper.inDrafts = true;
      PCFrame.setName(state.paper.name, state.paper.path ?? state.paper.name);
      refreshPaperVaultChip();
      PCHome.refresh();
    },
  });
}
window.refreshPaperVaultChip = refreshPaperVaultChip;

async function openPaper(name, { keepHome = false } = {}) {
  window.PCVault?.closePopover?.();
  if (window.PCDocxView?.isOpen() && !(await PCDocxView.close())) return; // Word mode ends: the file saves first, or he stays
  if (window.PCTxtView?.isOpen() && !(await PCTxtView.close())) return;   // TXT mode ends: the file saves first, or he stays
  const same = state.paper?.name === name; // reopened (after a pull): keep the place
  if (!keepHome) PCHome.close();
  try {
    const res = await api(`/api/papers/${encodeURIComponent(name)}`);
    state.paper = { name, sections: res.sections, front: res.front ?? "", back: res.back ?? "", fields: res.fields ?? [], bibliography: res.bibliography ?? [], meta: res.meta ?? { key_value: "", authors: [] }, word_limits: res.word_limits ?? {}, ref_words: res.ref_words ?? {}, captions: res.captions ?? {}, limits: res.limits ?? {}, stamp: res.stamp, path: res.path ?? null, inDrafts: false, vault: null, base: {} };
    res.sections.forEach(setBase);
    PCTex.setMacros(res.macros ?? {});
    PCTex.setNumbers(res.numbers);
    PCTex.setFigureBase(`/api/papers/${encodeURIComponent(name)}/figure`);
    state.cur = { s: 0, p: 0 };
    store.set("pc.paper", name);
    if (state.paper.path && window.PCVault?.getEntry) {
      PCVault.getEntry(state.paper.path).then((v) => {
        if (!state.paper || state.paper.name !== name || !v) return;
        state.paper.inDrafts = !!v.in_drafts;
        state.paper.vault = v.entry ?? null;
        refreshPaperVaultChip();
      }).catch(() => {});
    }
  } catch (e) {
    state.paper = null;
  }
  PCFrame.setName(state.paper?.name ?? "—", state.paper?.path ?? state.paper?.name ?? "");
  // Unblock initial render: show typeset text immediately, then run checks and figure-size reads in the background.
  const opened = state.paper;
  state.reports = [];
  if (!same) $("#pageArea").scrollTop = 0;
  render(!same);
  refreshPaperVaultChip();
  PCBookOutline.load(state.paper?.name);
  window.PCReview?.load(); // review.js: tracked changes and comments
  window.PCTodos?.refresh?.(); // todos.js: experiment todo drawer & status pill
  window.PCDocxSwitch?.render(); // LaTeX｜Word (docx/view.js)
  if (opened) {
    loadFigureSizes(opened);
    checkAll(opened);
  }
}

/** Width and height of the paper's figures, read from their files by the server. */
async function loadFigureSizes(paper = state.paper) {
  if (!paper || state.paper !== paper) return;
  const all = [paper.front, ...paper.sections.flatMap((s) => s.paragraphs)].join("\n");
  const paths = [...new Set([...all.matchAll(/\\includegraphics\s*(?:\[[^\]]*\])?\s*\{([^}]*)\}/g)].map((m) => m[1].trim()))];
  if (!paths.length) return;
  try {
    const sizes = await api(`/api/papers/${encodeURIComponent(paper.name)}/figure-sizes`, { paths });
    if (state.paper !== paper || !sizes) return;
    PCTex.setFigureSizes(sizes);
    const paperEl = $("#paper");
    if (!paperEl) return;
    PCLazy.hold(paperEl, () => {
      paperEl.querySelectorAll("img.pending").forEach((img) => {
        const size = sizes[img._path];
        if (!size) return;
        img.width = Math.max(1, Math.round(size[0]));
        img.height = Math.max(1, Math.round(size[1]));
        img.style.aspectRatio = "";
      });
    });
  } catch {}
}

/** Apply a finished section check incrementally without rebuilding the whole page. */
function applySectionCheck(si) {
  document.querySelectorAll(`#nav .sec[data-s="${si}"] button[data-p]`).forEach((b) => {
    const rep = state.reports[si]?.[+b.dataset.p];
    const st = b.querySelector(".status");
    if (st) st.className = `status ${rep ? rep.status ?? "" : ""}`;
  });
  const paperEl = $("#paper");
  const sec = sections()[si];
  const reports = state.reports[si];
  if (paperEl && sec && reports?.some((r) => r?.findings?.length)) {
    const updated = [];
    PCLazy.hold(paperEl, () => {
      PCTex.lazily(() => {
        reports.forEach((rep, pi) => {
          if (!rep?.findings?.length) return;
          const cur = paraEl(si, pi);
          if (!cur || cur.classList.contains("editing") || cur.classList.contains("tbl")) return;
          const text = sec.paragraphs[pi];
          if (text == null) return;
          const next = paraNode(si, pi, text);
          cur.replaceWith(next);
          updated.push(next);
        });
      });
      if (updated.length) {
        PCTex.renumber(paperEl);
        PCLazy.watch(paperEl, updated);
        PCLazy.revealView(paperEl);
        markCurrent();
      }
    });
  }
  if (state.cur.s === si) renderSide();
}

async function checkSection(i, paper = state.paper) {
  const s = paper?.sections?.[i];
  if (!s) return;
  const text = s.paragraphs.join("\n\n");
  let res = [];
  try { res = text.trim() ? await api("/api/check", { text, section: roleOf(s.title) }) : []; }
  catch { res = []; }
  if (state.paper !== paper) return;
  state.reports[i] = res;
}
async function checkAll(paper = state.paper) {
  if (!paper) return;
  state.reports = [];
  await Promise.all(paper.sections.map((_, i) => checkSection(i, paper).then(() => {
    if (state.paper === paper) applySectionCheck(i);
  })));
}

/** A section as the server last gave it: a save says what it replaces. */
function setBase(sec) {
  if (state.paper && sec?.file) state.paper.base[sec.file] = { title: sec.title, paragraphs: [...sec.paragraphs] };
}

async function saveSection(i, force = false) {
  const s = sections()[i];
  const paper = state.paper;
  // the file changed elsewhere since it was read: ask before writing over it (open.js)
  const base = force || paper.force ? undefined : paper.base?.[s.file];
  let saved;
  state.saving = (state.saving ?? 0) + 1;
  PCFrame.status();
  try {
    saved = await api(`/api/papers/${encodeURIComponent(paper.name)}/sections/${encodeURIComponent(s.file)}`,
      { title: s.title, paragraphs: s.paragraphs, base }, "PUT");
    state.saveError = null;
  } catch (e) {
    if (e.status !== 409) { state.saveError = e.message; throw e; }
    if (await PCOpen.conflict() === "mine") return saveSection(i, true);
    await openPaper(paper.name, { keepHome: true });
    return;
  } finally {
    state.saving--;
    PCFrame.status();
  }
  const reread = paper.force;
  paper.force = false;
  if (saved.stamp) paper.stamp = saved.stamp;
  setBase(saved);
  // 保留我的版本: mine is written, the other sections are read again
  if (reread && state.paper === paper) { await openPaper(paper.name, { keepHome: true }); return; }
  sections()[i] = saved;
  window.PCReview?.refresh(); // the server may have recorded this save (review.js)
  await checkSection(i);
}

// Drawing the paper. render() rebuilds everything: opening a paper, and
// changes that reach past one section file (title block, numbers from a
// compile, sync). An edit inside one section goes through refreshSection(),
// which redraws only the paragraphs whose text changed and then renumbers
// (equations, figures, tables, theorems, \ref texts) without drawing any
// formula again. Formulas and figures are drawn near the view only (lazy.js).
function render(fresh) {
  const all = () => {
    PCTex.number(sections(), state.paper?.front ?? "");
    renderNav(); renderKeyValue(); renderPaper(); renderSide(); renderStatus();
  };
  if (fresh) all(); else keepPlace(all);
  PCLazy.revealView($("#paper")); // what is shown is drawn before the first paint
}

/** Rebuild the page without moving the paragraph at the top of the view. */
function keepPlace(fn) {
  const area = $("#pageArea"), paper = $("#paper"), top = area.getBoundingClientRect().top;
  let at = window.PCLazy?.firstVisible?.(paper) ?? null;
  while (at && !at.classList.contains("para")) at = at.nextElementSibling;
  if (!at) at = [...document.querySelectorAll("#paper > .para")].find((p) => p.getBoundingClientRect().bottom > top);
  const place = at && { s: at.dataset.s, p: at.dataset.p, y: at.getBoundingClientRect().top - top };
  fn();
  const now = place && paraEl(place.s, place.p);
  if (!now) return;
  PCLazy.reveal(now);
  area.scrollTop += now.getBoundingClientRect().top - top - place.y;
}

/** After the paragraphs of section si changed (state already holds them). */
function refreshSection(si) {
  const paper = $("#paper");
  const sec = sections()[si];
  const head = document.getElementById(`sec-${si}`);
  if (!state.paper || !sec || !head) { render(); return; }
  PCTex.number(sections(), state.paper.front);
  const old = [...paper.querySelectorAll(`:scope > [data-s="${si}"]`)];
  const pool = new Map();
  old.forEach((e) => { if (!pool.has(e._sig)) pool.set(e._sig, []); pool.get(e._sig).push(e); });
  // keep every paragraph whose text (and check marks) did not change
  const nodes = sec.paragraphs.map((text, pi) => {
    const kept = pool.get(paraSig(si, pi, text))?.shift();
    if (kept) { kept.dataset.p = pi; return kept; }
    return paraNode(si, pi, text); // drawn at once: this is where the user is
  });
  if (!sec.paragraphs.length) nodes.push(addParaNode(si));
  const keep = new Set(nodes);
  old.forEach((e) => { if (!keep.has(e)) e.remove(); });
  let at = head;
  nodes.forEach((n) => { if (at.nextSibling !== n) at.after(n); at = n; });
  PCTex.renumber(paper);
  PCLazy.watch(paper, nodes);
  renderNavSection(si);
  updateNavNumbers();
  markCurrent();
  renderSide();
  renderStatus();
  updatePendingChip();
  window.PCLineNumbers?.schedule?.();
}

// The Key value check under the bar, after a change (advice only; a rewrite clicked is saved).
function kvAdviceBar() {
  const bar = $("#keyValue");
  let box = $("#kvAdvice");
  if (!box) { box = el("div", "kv-advice"); box.id = "kvAdvice"; box.hidden = true; bar.after(box); }
  const name = state.paper?.name;
  PCNew.kvAdvice(state.paper?.meta?.key_value ?? "", box, async (t) => {
    if (state.paper?.name !== name) return;
    try {
      state.paper.meta = await api(`/api/papers/${encodeURIComponent(name)}/meta`, { key_value: t }, "PUT");
      state.soft = {};
      refreshGit();
    } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
    renderKeyValue();
  }, () => (state.paper?.name === name ? state.paper?.meta?.key_value ?? "" : ""));
}

// The paper's key value over the page: what every paragraph should serve.
// Click to change it. Study books hide it; publish books keep it editable and show the book outline toggle.
function renderKeyValue() {
  const bar = $("#keyValue");
  bar.innerHTML = "";
  const adv = $("#kvAdvice");
  if (adv && (!state.paper || adv.paper !== state.paper.name)) { adv.replaceChildren(); adv.hidden = true; }
  if (adv) adv.paper = state.paper?.name;
  const isPublishBook = state.paper?.meta?.kind === "book" && state.paper?.meta?.book_mode === "publish";
  // a study book has no key value; a publish book keeps its key value / thesis editable
  bar.hidden = !state.paper || (state.paper.meta?.kind === "book" && !isPublishBook);
  if (bar.hidden) {
    PCBookOutline.hide();
    return;
  }
  const kv = state.paper.meta?.key_value ?? "";
  bar.append(el("span", "k", isPublishBook ? "全書核心價值" : "KEY VALUE"));
  const v = el("button", kv ? "v" : "v empty", kv || (isPublishBook ? "尚未設定：點這裡填寫全書要論證的核心價值" : "尚未設定：點這裡填寫這篇論文通篇要強調的一件事"));
  v.title = "點擊修改。生成段落與 R106 離題檢查都以它為準。";
  v.onclick = () => {
    const input = el("input", "kv-edit");
    input.value = kv;
    const count = el("span", "np-count");
    const recount = () => { const [n, max, unit] = PCNew.kvLength(input.value); count.textContent = `${n} / ${max} ${unit}`; count.classList.toggle("bad", n > max); };
    const save = async () => {
      if (input.value.trim() === kv) { renderKeyValue(); return; }
      try {
        state.paper.meta = await api(`/api/papers/${encodeURIComponent(state.paper.name)}/meta`, { key_value: input.value }, "PUT");
        state.soft = {};
        LoreShell.toast("已更新 Key value");
        refreshGit();
        kvAdviceBar();
      } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
      renderKeyValue();
    };
    input.oninput = recount;
    input.onkeydown = (e) => { if ((e.key === "Enter" && !e.isComposing)) save(); if (e.key === "Escape") renderKeyValue(); };
    input.onblur = save;
    v.replaceWith(input, count);
    recount();
    input.focus();
  };
  bar.append(v);
  if (isPublishBook) {
    const toggle = el("button", "btn small", PCBookOutline.isOpen() ? "收起全書大綱" : "全書大綱");
    toggle.type = "button";
    toggle.onclick = () => { PCBookOutline.toggle(); toggle.textContent = PCBookOutline.isOpen() ? "收起全書大綱" : "全書大綱"; };
    bar.append(toggle);
  }
}

// ── 全書大綱 drawer/panel for Mode B (`publish`) books ───────────────────────
const PCBookOutline = (() => {
  const STATUS_LABEL = { outline: "大綱", drafting: "起草中", placed: "已寫入" };
  let S = { name: null, data: null, open: true, editing: false, draft: null, busy: false };

  function host() {
    let box = $("#bookOutlinePanel");
    if (!box) {
      box = el("section", "book-outline-panel");
      box.id = "bookOutlinePanel";
      box.hidden = true;
      const anchor = $("#kvAdvice") || $("#keyValue");
      if (anchor) anchor.after(box);
      else $("#paper")?.before(box);
    }
    return box;
  }

  function hide() {
    const box = $("#bookOutlinePanel");
    if (box) box.hidden = true;
  }

  async function load(name) {
    if (!name || state.paper?.name !== name || state.paper?.meta?.book_mode !== "publish") {
      S.name = null; S.data = null; S.editing = false; S.draft = null;
      hide();
      return;
    }
    const switched = S.name !== name;
    S.name = name;
    if (switched) { S.open = true; S.editing = false; S.draft = null; }
    try {
      const res = await api(`/api/papers/${encodeURIComponent(name)}/book/outline`);
      if (state.paper?.name !== name) return;
      S.data = res;
      render();
    } catch {
      hide();
    }
  }

  async function refresh() {
    if (state.paper?.name && state.paper?.meta?.book_mode === "publish") {
      await load(state.paper.name);
    }
  }

  function startEdit() {
    const o = S.data?.outline;
    if (!o) return;
    S.editing = true;
    S.draft = {
      title: o.title ?? "",
      premise: o.premise ?? "",
      key_value: o.key_value ?? "",
      audience: o.audience ?? "",
      cross_claims: [...(o.cross_claims ?? [])],
      chapters: (o.chapters ?? []).map((c) => ({ ...c })),
    };
    render();
  }

  async function saveEdit() {
    if (!S.name || !S.draft || S.busy) return;
    if (!S.draft.title.trim()) { LoreShell.toast("請填寫書名", { err: true }); return; }
    if (!S.draft.chapters.length) { LoreShell.toast("至少要有一章", { err: true }); return; }
    S.busy = true;
    render();
    try {
      const res = await api(`/api/papers/${encodeURIComponent(S.name)}/book/outline`, S.draft, "PUT");
      S.data = res;
      S.editing = false;
      S.draft = null;
      LoreShell.toast("已儲存全書大綱並同步章節檔");
      await openPaper(S.name);
    } catch (e) {
      LoreShell.toast(e.message, { err: true, ms: 6000 });
    } finally {
      S.busy = false;
      render();
    }
  }

  function jumpToChapter(file) {
    const idx = sections().findIndex((s) => s.file === file);
    if (idx >= 0) {
      const node = document.querySelector(`#paper .sec-block[data-s="${idx}"]`);
      node?.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  }

  function render() {
    const box = host();
    const isPub = state.paper?.name === S.name && state.paper?.meta?.book_mode === "publish" && S.data?.outline;
    if (!isPub || !S.open) {
      box.hidden = true;
      return;
    }
    box.hidden = false;
    box.replaceChildren();
    const o = S.data.outline;
    const progMap = new Map((S.data.chapters_progress ?? []).map((p) => [p.id, p]));

    const hd = el("div", "bko-head");
    hd.append(el("h3", "", "全書大綱"), el("span", "bko-mode-pill", "對外發表書籍"), el("span", "count", `${o.chapters.length} 章`));
    const spacer = el("span"); spacer.style.flex = "1";
    hd.append(spacer);
    if (!S.editing) {
      const editBtn = el("button", "btn small", "編輯大綱");
      editBtn.type = "button";
      editBtn.onclick = startEdit;
      hd.append(editBtn);
    } else {
      const cancelBtn = el("button", "btn small", "取消");
      cancelBtn.type = "button";
      cancelBtn.disabled = S.busy;
      cancelBtn.onclick = () => { S.editing = false; S.draft = null; render(); };
      const saveBtn = el("button", "btn primary small", S.busy ? "儲存中…" : "儲存大綱");
      saveBtn.type = "button";
      saveBtn.disabled = S.busy;
      saveBtn.onclick = saveEdit;
      hd.append(cancelBtn, saveBtn);
    }
    box.append(hd);

    if (S.editing && S.draft) {
      const form = el("div", "bko-edit-form");
      const mkInput = (label, value, placeholder, onInput, multi = false) => {
        const l = el("label", "", label);
        const f = el(multi ? "textarea" : "input", "set-input");
        f.value = value;
        f.placeholder = placeholder;
        f.oninput = (e) => onInput(e.target.value);
        l.append(f);
        return l;
      };
      form.append(
        mkInput("書名", S.draft.title, "書名", (v) => (S.draft.title = v)),
        mkInput("全書核心價值", S.draft.key_value, "Key Value", (v) => (S.draft.key_value = v)),
        mkInput("全書主旨（Premise）", S.draft.premise, "全書論述主軸", (v) => (S.draft.premise = v), true),
        mkInput("目標讀者", S.draft.audience, "目標讀者", (v) => (S.draft.audience = v)),
      );
      const list = el("div", "bks-ch-list");
      const swap = (i, j) => {
        if (j < 0 || j >= S.draft.chapters.length) return;
        [S.draft.chapters[i], S.draft.chapters[j]] = [S.draft.chapters[j], S.draft.chapters[i]];
        render();
      };
      S.draft.chapters.forEach((ch, idx) => {
        const rowEl = el("div", "bks-ch-row");
        rowEl.append(el("span", "bks-ch-num", `Ch ${idx + 1}`));
        const fields = el("div", "bks-ch-fields");
        const ti = el("input", "set-input"); ti.value = ch.title ?? ""; ti.placeholder = `第 ${idx + 1} 章標題`; ti.oninput = (e) => (ch.title = e.target.value);
        const gi = el("input", "set-input"); gi.value = ch.goal ?? ""; gi.placeholder = "本章目標"; gi.oninput = (e) => (ch.goal = e.target.value);
        fields.append(ti, gi);
        const acts = el("div", "bks-ch-acts");
        const up = el("button", "btn small", "↑"); up.type = "button"; up.disabled = idx === 0; up.onclick = () => swap(idx, idx - 1);
        const dn = el("button", "btn small", "↓"); dn.type = "button"; dn.disabled = idx === S.draft.chapters.length - 1; dn.onclick = () => swap(idx, idx + 1);
        const rm = el("button", "btn small", "×"); rm.type = "button"; rm.onclick = () => { S.draft.chapters.splice(idx, 1); render(); };
        acts.append(up, dn, rm);
        rowEl.append(fields, acts);
        list.append(rowEl);
      });
      const addCh = el("button", "btn small", "＋ 新增章節");
      addCh.type = "button";
      addCh.onclick = () => {
        const n = S.draft.chapters.length + 1;
        S.draft.chapters.push({ id: `ch${String(n).padStart(2, "0")}`, title: "", file: "", goal: "", status: "outline" });
        render();
      };
      form.append(list, addCh);
      box.append(form);
      return;
    }

    if (o.premise || o.audience || (o.cross_claims?.length ?? 0) > 0) {
      const meta = el("div", "bko-meta");
      if (o.premise) { const p = el("div"); p.append(el("b", "", "主旨："), o.premise); meta.append(p); }
      if (o.audience) { const p = el("div"); p.append(el("b", "", "讀者："), o.audience); meta.append(p); }
      if (o.cross_claims?.length) { const p = el("div"); p.append(el("b", "", "跨章主張："), o.cross_claims.join("；")); meta.append(p); }
      box.append(meta);
    }

    const list = el("div", "bko-chapters");
    o.chapters.forEach((ch, idx) => {
      const p = progMap.get(ch.id);
      const st = p?.status ?? ch.status ?? "outline";
      const rowEl = el("div", "bko-ch");
      const info = el("div", "bko-ch-info");
      const top = el("div", "bko-ch-top");
      const titleBtn = el("button", "bko-ch-title", `第 ${idx + 1} 章：${ch.title}`);
      titleBtn.type = "button";
      titleBtn.title = `捲動到 ${ch.file}`;
      titleBtn.onclick = () => jumpToChapter(ch.file);
      let badgeText = STATUS_LABEL[st] ?? st;
      if (st === "drafting" && p?.total_paras > 0) badgeText += `（${p.written_paras}/${p.total_paras} 段）`;
      top.append(titleBtn, el("span", `bko-status ${st}`, badgeText));
      info.append(top);
      if (ch.goal) info.append(el("div", "bko-ch-goal", ch.goal));

      const acts = el("div", "bko-ch-actions");
      const draftBtn = el("button", "btn primary small", "像論文一樣起草本章");
      draftBtn.type = "button";
      draftBtn.onclick = () => PCDraft.open({ chapter: ch.id, chapterTitle: ch.title, chapterIndex: idx + 1 });
      acts.append(draftBtn);

      rowEl.append(info, acts);
      list.append(rowEl);
    });
    box.append(list);
  }

  return {
    load,
    refresh,
    hide,
    isOpen: () => S.open,
    toggle: () => { S.open = !S.open; render(); },
  };
})();
window.PCBookOutline = PCBookOutline;

// ── 待補 on the page ──────────────────────────────────
// Counts both \pending…{P1} marks AND literal 999 placeholder numbers;
// clicking opens PCTodos when experiment todos are open, else jumps to the next mark.
const PENDING_RE = /\\pending(?:cell|para|dep)?\s*\{\s*([A-Za-z][\w-]*)\s*\}/g;
const PLACEHOLDER_999_RE = /(?<![\d.])999(?:\.9+)?(?![\d])/g;
function pendingPlaces() {
  const ids = new Set(), at = [];
  let n999 = 0;
  const frontClean = PCTex.stripComments(state.paper?.front ?? "");
  [...frontClean.matchAll(PENDING_RE)].forEach((m) => ids.add(m[1]));
  const front999 = [...frontClean.matchAll(PLACEHOLDER_999_RE)];
  n999 += front999.length;
  sections().forEach((sec, si) => sec.paragraphs.forEach((t, pi) => {
    const clean = PCTex.stripComments(t);
    const found = [...clean.matchAll(PENDING_RE)].map((m) => m[1]);
    const found999 = [...clean.matchAll(PLACEHOLDER_999_RE)];
    found.forEach((id) => ids.add(id));
    n999 += found999.length;
    if (found.length || found999.length) at.push([si, pi, [...new Set(found)], found999.length]);
  }));
  const sortedIds = [...ids].sort();
  return { ids: sortedIds, n999, total: sortedIds.length + n999, at, frontHas: front999.length > 0 };
}
function pendingChip() {
  const b = el("button", "pend");
  b.id = "pendChip";
  updatePendingChip(b);
  b.onclick = () => {
    if (window.PCTodos?.openCount?.() > 0) {
      window.PCTodos.open();
      return;
    }
    const { at, frontHas } = pendingPlaces();
    if (!at.length) {
      if (frontHas) PCLazy.jump(document.getElementById("front"), { block: "start", behavior: "smooth", highlight: true });
      else if (window.PCTodos) window.PCTodos.open();
      return;
    }
    const k = (state.pendingAt = ((state.pendingAt ?? -1) + 1) % at.length);
    const [si, pi] = at[k];
    select(si, pi);
    const p = paraEl(si, pi);
    PCLazy.jump(p);
    p?.classList.add("flash-pending");
    setTimeout(() => p?.classList.remove("flash-pending"), 1200);
  };
  return b;
}
function updatePendingChip(b = $("#pendChip")) {
  if (!b) return;
  const { ids, n999, total, at } = pendingPlaces();
  b.hidden = !total;
  b.textContent = `待補 ${total}`;
  const parts = [];
  if (ids.length) parts.push(`標記 ${ids.join("、")}`);
  if (n999) parts.push(`999 佔位 ${n999} 處`);
  b.title = `${parts.join(" · ")}（${at.length} 段）${window.PCTodos?.openCount?.() > 0 ? " · 點擊開啟實驗待辦清單" : ""}`;
}
window.updatePendingChip = updatePendingChip;

// ── Navigator ──────────────────────────────────────────
// Each section file, and inside it a tree of its heading paragraphs
// (\section, \subsection, \subsubsection) with their paragraphs. Files and
// headings fold; a folded node's items are only created when it is opened,
// so a book's navigator holds what is shown, not two thousand labels.
// Open/closed is kept in pc.navOpen: files by file name (open unless closed),
// headings by "file#label" or "file#level:title#n" (closed unless opened).
const NAV_LEVEL = { section: 0, subsection: 1, subsubsection: 2 };
const navOpen = () => store.get("pc.navOpen", {});
function setNavOpen(changes) {
  const open = navOpen();
  Object.entries(changes).forEach(([k, v]) => { open[k] = v; });
  store.set("pc.navOpen", open);
}

/** One file's paragraphs as a tree: { children: [{ pi } | { pi, head, key, children, n }] }. */
function navTree(sec) {
  const root = { children: [], n: { para: 0, eq: 0, fig: 0, tab: 0 } };
  const stack = [{ level: -1, node: root }];
  const seen = {};
  sec.paragraphs.forEach((text, pi) => {
    const t = PCTex.stripComments(text).trim();
    if (!t) return; // commented-out paragraphs stay on the page (faint %), not in the outline
    const head = PCTex.heading(text);
    if (head) {
      const level = NAV_LEVEL[head[0]] ?? 1;
      while (stack[stack.length - 1].level >= level) stack.pop();
      const lab = t.match(/\\label\{([^}]*)\}/)?.[1];
      const id = lab ? lab : `${head[0]}:${head[1]}`;
      seen[id] = (seen[id] ?? 0) + 1;
      const node = { pi, head, key: `${sec.file}#${id}${lab ? "" : `#${seen[id]}`}`, children: [], n: { para: 0, eq: 0, fig: 0, tab: 0 } };
      stack[stack.length - 1].node.children.push(node);
      stack.push({ level, node });
      return;
    }
    stack[stack.length - 1].node.children.push({ pi });
    const kind = navKind(text)?.[0];
    stack.forEach(({ node }) => {
      node.n.para++;
      if (kind === "式") node.n.eq++;
      else if (kind === "圖") node.n.fig++;
      else if (kind === "表") node.n.tab++;
    });
  });
  return root;
}

const navCountTitle = (n) => [`${n.para} 段`, n.eq && `${n.eq} 式`, n.fig && `${n.fig} 圖`, n.tab && `${n.tab} 表`].filter(Boolean).join(" · ");

function renderNav() {
  $("#navTitle").textContent = state.paper?.name ?? "";
  const nav = $("#nav");
  nav.innerHTML = "";
  if (!state.paper) { nav.append(el("li", "empty", "從「檔案」開啟論文")); return; }
  if (state.paper.front?.trim()) {
    const li = el("li", "sec front");
    const head = el("button");
    head.append(el("span", "caret", ""), el("span", "", "標題與摘要"));
    head.onclick = () => PCLazy.jump(document.getElementById("front"), { block: "start", behavior: "smooth", highlight: true });
    li.append(head);
    nav.append(li);
  }
  sections().forEach((sec, si) => nav.append(navSection(si)));
  nav.append(PCSections.addRow());
  PCLazy.watch(nav);
}

/** Redraw one file's part of the navigator (after its paragraphs changed). */
function renderNavSection(si) {
  const old = $(`#nav .sec[data-s="${si}"]`);
  if (!old) { renderNav(); return; }
  const li = navSection(si);
  old.replaceWith(li);
  PCLazy.watch($("#nav"), li.querySelectorAll("button"));
}

function isLongDoc() {
  const secs = sections();
  if (secs.length > 6) return true;
  let total = 0;
  for (const s of secs) {
    total += s.paragraphs.length;
    if (total > 150) return true;
  }
  return false;
}

function navSection(si) {
  const sec = sections()[si];
  const tree = navTree(sec);
  const li = el("li", "sec");
  li.dataset.s = si;
  const saved = navOpen()[sec.file];
  const open = saved !== undefined ? saved !== false : (!isLongDoc() || si === state.cur.s);
  li.dataset.open = String(open);
  const head = el("button", "sec-head");
  const title = el("span", "t");
  title.append(PCTex.render(sec.title));
  head.append(el("span", "caret", "▾"), title, el("span", "count", String(tree.n.para)));
  head.title = navCountTitle(tree.n);
  const ol = el("ol", "outline");
  const fill = () => { if (ol._filled) return; ol._filled = true; PCTex.lazily(() => navItems(ol, si, tree.children)); };
  if (li.dataset.open === "true") fill();
  li._tree = tree;
  li._fill = fill;
  head.onclick = (e) => {
    const now = li.dataset.open !== "true";
    if (e.altKey) setSubtree(li, tree, sec.file, now);
    li.dataset.open = String(now);
    setNavOpen({ [sec.file]: now });
    if (now) { fill(); PCLazy.watch($("#nav"), ol.querySelectorAll("button")); }
    PCLazy.jump(document.getElementById(`sec-${si}`), { block: "start", behavior: "smooth", highlight: true });
  };
  li.append(head, ol);
  PCSections.decorate(li, si); // ⋯ menu, drag to reorder (editor.js)
  return li;
}

function navItems(ol, si, children) {
  children.forEach((c) => ol.append(c.head ? navHeading(si, c) : navLeaf(si, c.pi)));
}

function navLeaf(si, pi) {
  const text = sections()[si].paragraphs[pi];
  const b = el("button");
  b.dataset.s = si;
  b.dataset.p = pi;
  b.setAttribute("aria-current", String(si === state.cur.s && pi === state.cur.p));
  const rep = state.reports[si]?.[pi];
  // Label: rendered first line; blocks show their kind and number.
  const t = el("span", "t");
  const kind = navKind(text);
  if (kind) { t.textContent = kind; b.dataset.kind = "1"; } // updateNavNumbers rewrites it
  else t.append(PCTex.render(PCTex.stripComments(text).trim().split("\n")[0]));
  b.append(el("span", `status ${rep ? rep.status ?? "" : ""}`), el("span", "i", pad(pi + 1)), t);
  b.onclick = () => { const s = +b.dataset.s, p = +b.dataset.p; select(s, p); PCLazy.jump(paraEl(s, p), { block: "center", behavior: "smooth", highlight: true }); };
  window.PCFind?.badge(b); // find.js: count of matches
  window.PCReview?.badge(b); // review.js: open review items
  const item = el("li");
  item.append(b);
  return item;
}

function navHeading(si, node) {
  const file = sections()[si].file;
  const li = el("li", `sub lv${NAV_LEVEL[node.head[0]] ?? 1}`);
  li.dataset.open = String(navOpen()[node.key] === true);
  li.dataset.key = node.key;
  const b = el("button", "sub-head");
  b.dataset.s = si;
  b.dataset.p = node.pi;
  b.setAttribute("aria-current", String(si === state.cur.s && node.pi === state.cur.p));
  const t = el("span", "t");
  t.append(PCTex.render(node.head[1]));
  b.append(el("span", "caret", "▾"), t, el("span", "count", String(node.n.para)));
  b.title = navCountTitle(node.n);
  const ol = el("ol", "outline");
  const fill = () => { if (ol._filled) return; ol._filled = true; PCTex.lazily(() => navItems(ol, si, node.children)); };
  if (li.dataset.open === "true") fill();
  li._fill = fill;
  li._node = node;
  // like a file: a click folds or opens it and goes to the heading; Alt+click does the whole subtree
  b.onclick = (e) => {
    const now = li.dataset.open !== "true";
    if (e.altKey) setSubtree(li, node, file, now);
    li.dataset.open = String(now);
    setNavOpen({ [node.key]: now });
    if (now) { fill(); PCLazy.watch($("#nav"), ol.querySelectorAll("button")); }
    const s = +b.dataset.s, p = +b.dataset.p;
    select(s, p);
    PCLazy.jump(paraEl(s, p), { block: "start", behavior: "smooth", highlight: true });
  };
  li.append(b, ol);
  return li;
}

/** Open or close every heading under a node (Alt+click), then redraw it. */
function setSubtree(li, node, file, open) {
  const changes = {};
  const walk = (n) => n.children.forEach((c) => { if (c.head) { changes[c.key] = open; walk(c); } });
  walk(node);
  setNavOpen(changes);
  const ol = li.querySelector(":scope > ol");
  ol.innerHTML = "";
  ol._filled = false;
  if (open || li.dataset.open === "true") { li._fill(); PCLazy.watch($("#nav"), ol.querySelectorAll("button")); }
}

/** Open or close every file and heading of the paper. */
function setAllNav(open) {
  const changes = {};
  sections().forEach((sec) => {
    changes[sec.file] = open;
    const walk = (n) => n.children.forEach((c) => { if (c.head) { changes[c.key] = open; walk(c); } });
    walk(navTree(sec));
  });
  setNavOpen(changes);
  renderNav();
  markCurrent();
}

/** Open the files and headings above paragraph (si, pi) so its item exists. */
function openNavPath(si, pi) {
  const li = $(`#nav .sec[data-s="${si}"]`);
  if (!li || !PCTex.stripComments(sections()[si]?.paragraphs[pi] ?? "").trim()) return null; // comments are not listed
  const opened = {};
  if (li.dataset.open !== "true") { li.dataset.open = "true"; opened[sections()[si].file] = true; }
  li._fill();
  let ol = li.querySelector(":scope > ol");
  for (;;) {
    const hit = ol.querySelector(`:scope > li > button[data-s="${si}"][data-p="${pi}"]`);
    if (hit) { if (Object.keys(opened).length) setNavOpen(opened); return hit; }
    // the heading whose span holds pi: the last one at this level starting at or before it
    const subs = [...ol.querySelectorAll(":scope > li.sub")].filter((s) => s._node.pi <= pi);
    const sub = subs[subs.length - 1];
    if (!sub) return null;
    if (sub.dataset.open !== "true") { sub.dataset.open = "true"; opened[sub.dataset.key] = true; }
    sub._fill();
    ol = sub.querySelector(":scope > ol");
  }
}

/** Equation, figure and table numbers in the navigator's labels, after renumbering. */
function updateNavNumbers() {
  const nav = $("#nav");
  nav.querySelectorAll('button[data-kind="1"]').forEach((b) => {
    const t = navKind(sections()[+b.dataset.s]?.paragraphs[+b.dataset.p] ?? "");
    const label = b.querySelector(".t");
    if (t && label.textContent !== t) label.textContent = t;
  });
  PCTex.updateRefs(nav);
}

// Navigator label for a block paragraph: its kind, number and title.
function navKind(text) {
  if (!PCTex.stripComments(text).trim()) return "註解";
  const head = PCTex.heading(text);
  if (head) return head[1];
  const t = PCTex.stripComments(text).trim();
  const env = t.match(/^\\begin\{([a-zA-Z*]+)\}/)?.[1];
  if (!env) return null;
  const lab = t.match(/\\label\{([^}]*)\}/)?.[1];
  const n = lab && PCTex.labels[lab] ? ` ${PCTex.labels[lab]}` : "";
  const base = env.replace("*", "");
  if (/^(equation|align|gather|multline|eqnarray|flalign|alignat)$/.test(base)) return `式${n ? ` (${n.trim()})` : ""}`;
  if (/^(figure|wrapfigure)$/.test(base)) return /\\begin\{tabular/.test(t) && !/\\includegraphics/.test(t) ? `表${n}` : `圖${n}`;
  if (/^(table|sidewaystable)$/.test(base)) return `表${n}`;
  if (/^algorithm/.test(base)) return `演算法${n}`;
  if (/^(itemize|enumerate|description)$/.test(base)) return "清單";
  if (/^(theorem|lemma|proposition|corollary|definition|remark|assumption|example|proof)$/.test(base)) return `${base[0].toUpperCase()}${base.slice(1)}${n}`;
  return null;
}

const paraEl = (si, pi) => document.querySelector(`#paper > .para[data-s="${si}"][data-p="${pi}"]`);

function renderPaper() {
  const paper = $("#paper");
  if (!state.paper) { paper.innerHTML = ""; return; }
  PCTex.resetCounters();
  const page = document.createDocumentFragment();
  PCTex.lazily(() => {
    // main.tex around the sections: title block first, back matter and references last
    if (state.paper.front.trim()) {
      const front = PCTex.frontNode(state.paper.front);
      front.id = "front";
      front.querySelectorAll("[data-field]").forEach((n) => (n.ondblclick = (e) => { e.stopPropagation(); editField(n); }));
      front.querySelectorAll(".tex-back-block").forEach(wireBackBlock);
      page.append(front);
    }
    sections().forEach((sec, si) => {
      const h = el("h2");
      h.append(PCTex.render(sec.title));
      h.id = `sec-${si}`;
      h.title = "雙擊改名";
      h.ondblclick = () => PCSections.rename(+h.id.slice(4));
      page.append(h);
      sec.paragraphs.forEach((text, pi) => page.append(paraNode(si, pi, text)));
      if (!sec.paragraphs.length) page.append(addParaNode(si));
    });
    const back = state.paper.back.trim();
    if (back) {
      const d = PCTex.backNode(state.paper.back);
      if (d.childElementCount) {
        d.querySelectorAll(".tex-back-block").forEach(wireBackBlock);
        page.append(d);
      }
    }
    if (state.paper.bibliography.length) page.append(PCTex.bibliographyNode(state.paper.bibliography));
  });
  paper.replaceChildren(page);
  PCLazy.watch(paper);
  markCurrent();
  window.PCLineNumbers?.schedule?.();
}

/** What a paragraph's drawing depends on: its text and, for prose, its check marks. */
function paraSig(si, pi, text) {
  if (PCTable.isTable(text)) return `T${pi}\u0001${text}`; // the table editor holds its place
  const rep = state.reports[si]?.[pi];
  return rep ? `${text}\u0001${JSON.stringify([rep.sentence_text, rep.findings.map((f) => [f.sentence, f.severity])])}` : text;
}

/** One paragraph of the page. Handlers read data-s/data-p, so a kept paragraph can move. */
function paraNode(si, pi, text) {
  const at = (p) => [+p.dataset.s, +p.dataset.p];
  let p;
  if (PCTable.isTable(text)) {
    p = el("div", "para");
    p.dataset.s = si;
    p.dataset.p = pi;
    PCTable.mount(p, si, pi, text);
  } else if (!PCTex.stripComments(text).trim()) {
    // only comments: keep a handle to edit it, nothing to read
    p = el("div", "para comment-only", "%");
    p.title = "註解";
  } else {
    const head = PCTex.heading(text);
    const block = PCTex.isDisplay(text);
    const whole = block || PCTex.needsWhole(text);
    p = el(head ? "div" : block ? "div" : "p", head ? `para head ${head[0]}` : block ? "para display" : "para");
    if (head) {
      p.append(PCTex.render(head[1]));
    } else if (whole) {
      // Blocks, and prose with comments or line breaks: render as a whole, without sentence marks.
      p.append(PCTex.render(text));
    } else {
      const rep = state.reports[si]?.[pi];
      const flagged = new Map();
      rep?.findings.forEach((f) => {
        if (f.sentence == null) return;
        if (rank(f.severity) > rank(flagged.get(f.sentence))) flagged.set(f.sentence, f.severity);
      });
      (rep?.sentence_text ?? [text.replace(/\s+/g, " ")]).forEach((s, i) => {
        const span = el("span", "s" + (flagged.has(i) ? ` flag ${flagged.get(i)}` : ""));
        span.append(PCTex.render(s), " ");
        p.append(span);
      });
    }
  }
  p.dataset.s = si;
  p.dataset.p = pi;
  p._sig = paraSig(si, pi, text);
  if (!p.classList.contains("tbl")) {
    p.onclick = () => select(...at(p));
    p.ondblclick = () => edit(p, ...at(p));
  }
  return p;
}

/** A new, empty paragraph at (si, pi), open for typing; left empty, it goes away. */
function insertParagraph(si, pi) {
  const list = sections()[si]?.paragraphs;
  if (!list) return;
  pi = Math.max(0, Math.min(pi, list.length));
  list.splice(pi, 0, "");
  refreshSection(si);
  edit(paraEl(si, pi), si, pi);
}

function addParaNode(si) {
  const p = el("p", "para add-para", "雙擊新增段落");
  p.dataset.s = si;
  p._sig = "\u0002add";
  p.ondblclick = () => {
    const s = +p.dataset.s;
    sections()[s].paragraphs.push("");
    refreshSection(s);
    edit(paraEl(s, 0), s, 0);
  };
  return p;
}

/** Make (si, pi) the current paragraph; its item in the navigator is opened and shown. */
function select(si, pi) {
  state.cur = { s: si, p: pi };
  const b = openNavPath(si, pi);
  markCurrent();
  if (b) {
    PCLazy.watch($("#nav"), $(`#nav .sec[data-s="${si}"]`)?.querySelectorAll("button") ?? []);
    // keep it in sight in the navigator's own scroll
    const pane = $("aside.left"), r = b.getBoundingClientRect(), pr = pane.getBoundingClientRect();
    if (r.top < pr.top || r.bottom > pr.bottom) pane.scrollTop += r.top - pr.top - pr.height / 2;
  }
  renderSide();
  renderStatus(); // the section name and its word count follow the selection
}

function markCurrent() {
  document.querySelectorAll("#paper > .para.current").forEach((p) => p.classList.remove("current"));
  paraEl(state.cur.s, state.cur.p)?.classList.add("current");
  document.querySelectorAll('#nav button[aria-current="true"]').forEach((b) => b.setAttribute("aria-current", "false"));
  $(`#nav button[data-s="${state.cur.s}"][data-p="${state.cur.p}"]`)?.setAttribute("aria-current", "true");
}

function edit(p, si, pi) {
  if (!p) return;
  select(si, pi);
  const ta = document.createElement("textarea");
  const was = sections()[si].paragraphs[pi] ?? "";
  ta.value = was;
  ta._was = was; // the status chip shows 未儲存 once it differs
  const fit = () => { ta.style.height = "auto"; ta.style.height = ta.scrollHeight + "px"; window.PCLineNumbers?.schedule?.(); };
  ta.oninput = () => { fit(); PCFrame.status(); };
  // Esc: put the text back as it was, nothing saved (a new paragraph goes away).
  // ⌘↵ / Ctrl+↵ or a click elsewhere saves. A blank line starts a new paragraph.
  ta.onkeydown = (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); cancelEdit(ta, si, pi, was); }
    else if ((e.key === "Enter" && !e.isComposing) && (e.metaKey || e.ctrlKey)) { e.preventDefault(); ta.blur(); }
  };
  ta.onblur = async () => {
    if (ta.dataset.discard) return; // Esc, or 重新載入 chose the other version (open.js)
    const v = ta.value.trim();
    const list = sections()[si].paragraphs;
    if (v === was.trim() && v) { refreshSection(si); PCFrame.status(); return; } // unchanged: nothing to write
    if (v) list[pi] = v; else list.splice(pi, 1);
    if (!v && !was.trim()) { refreshSection(si); PCFrame.status(); return; } // a new paragraph left empty
    try { await saveSection(si); } catch (e) { LoreShell.toast(`儲存失敗：${e.message}`, { err: true }); }
    refreshSection(si);
    refreshGit();
    // a \section{…} typed here becomes a section of its own (editor.js)
    if (/(^|\n)\s*\\section\{/.test(v) && !/(^|\n)\s*\\section\{/.test(was)) await PCSections.splitTyped(si);
  };
  p._sig = null; // holds the editor now: never kept as it is
  p.replaceChildren(ta);
  p.ondblclick = null;
  fit();
  // the writing toolbar is sticky: keep the editor's top below it (.page-area scroll-padding in styles.css)
  ta.focus({ preventScroll: true });
  ta.scrollIntoView({ block: "nearest" });
}

/** Leave a paragraph editor without saving: the paragraph as it was. */
function cancelEdit(ta, si, pi, was) {
  ta.dataset.discard = "1";
  const list = sections()[si]?.paragraphs;
  if (list && !was.trim() && list[pi] === was) list.splice(pi, 1); // opened for a new paragraph
  ta.blur();
  refreshSection(si);
  PCFrame.status();
}

// Edit one field of the title block in place: its LaTeX, saved into main.tex.
function editField(n) {
  const field = n.dataset.field, index = +n.dataset.index;
  const cur = state.paper.fields.find((f) => f.field === field && f.index === index)?.value ?? "";
  const ta = document.createElement("textarea");
  ta.className = "field-edit";
  ta.value = cur;
  const fit = () => { ta.style.height = "auto"; ta.style.height = ta.scrollHeight + "px"; window.PCLineNumbers?.schedule?.(); };
  ta.oninput = fit;
  // Esc: back as it was, nothing saved; ⌘↵ / Ctrl+↵ or a click elsewhere saves.
  ta.onkeydown = (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); ta.dataset.discard = "1"; ta.blur(); }
    else if ((e.key === "Enter" && !e.isComposing) && (e.metaKey || e.ctrlKey)) { e.preventDefault(); ta.blur(); }
  };
  ta.onblur = async () => {
    const v = ta.dataset.discard ? cur.trim() : ta.value.trim();
    if (v !== cur.trim()) {
      try {
        const r = await api(`/api/papers/${encodeURIComponent(state.paper.name)}/front`, { field, index, value: v }, "PUT");
        Object.assign(state.paper, { front: r.front, back: r.back, fields: r.fields });
        refreshGit();
      } catch (e) { LoreShell.toast(`儲存失敗：${e.message}`, { err: true, ms: 6000 }); }
    }
    render();
  };
  n.replaceChildren(ta);
  n.ondblclick = null;
  fit();
  ta.focus();
}

// ── Editable & Deletable Backmatter / Extra Front Blocks (.tex-back-block) ──
function spliceBackBlock(node, replacement) {
  const full = state.paper?.back ?? "";
  const start = Number(node.dataset.start);
  const end = Number(node.dataset.end);
  if (Number.isFinite(start) && Number.isFinite(end) && end >= start && end <= full.length) {
    return (full.slice(0, start) + replacement + full.slice(end)).replace(/\n{3,}/g, "\n\n").trim();
  }
  const raw = node.dataset.raw ?? "";
  if (raw && full.includes(raw)) {
    return full.replace(raw, replacement).replace(/\n{3,}/g, "\n\n").trim();
  }
  return replacement ? `${full}\n\n${replacement}`.trim() : full;
}

async function deleteBackBlock(node) {
  if (!state.paper) return;
  const name = state.paper.name;
  const zone = node.dataset.zone || "back";
  const raw = node.dataset.raw ?? "";
  try {
    const prevBack = state.paper.back ?? "";
    let r = await api(`/api/papers/${encodeURIComponent(name)}/back`, { remove: raw }, "PUT");
    // Fallback for back blocks if exact substring removal didn't match whitespace
    if (zone === "back" && r && typeof r.back === "string" && r.back === prevBack) {
      const nextBack = spliceBackBlock(node, "");
      r = await api(`/api/papers/${encodeURIComponent(name)}/back`, { tex: nextBack }, "PUT");
    }
    LoreShell.toast("已刪除區塊");
    await openPaper(name, { keepHome: true });
    refreshGit();
  } catch (e) {
    LoreShell.toast(`刪除失敗：${e.message}`, { err: true, ms: 6000 });
  }
}

function editBackBlock(node) {
  if (!state.paper || node.classList.contains("editing")) return;
  const name = state.paper.name;
  const zone = node.dataset.zone || "back";
  const origRaw = node.dataset.raw ?? "";
  node.classList.add("editing");
  node.querySelector(".back-block-hud")?.remove();

  const ta = document.createElement("textarea");
  ta.className = "back-edit";
  ta.value = origRaw;
  const fit = () => { ta.style.height = "auto"; ta.style.height = `${Math.max(64, ta.scrollHeight)}px`; window.PCLineNumbers?.schedule?.(); };
  ta.oninput = fit;

  const acts = el("div", "back-edit-acts");
  const saveBtn = el("button", "primary small", "儲存");
  saveBtn.type = "button";
  const cancelBtn = el("button", "ghost small", "取消");
  cancelBtn.type = "button";
  acts.append(cancelBtn, saveBtn);

  let settled = false;
  const cancel = () => {
    if (settled) return;
    settled = true;
    render();
  };
  const save = async () => {
    if (settled) return;
    settled = true;
    const nextRaw = ta.value.trim();
    if (nextRaw === origRaw.trim()) { render(); return; }
    try {
      if (!nextRaw) {
        await deleteBackBlock(node);
        return;
      }
      const payload = zone === "back"
        ? { tex: spliceBackBlock(node, nextRaw) }
        : { remove: origRaw, replace: nextRaw };
      await api(`/api/papers/${encodeURIComponent(name)}/back`, payload, "PUT");
      LoreShell.toast("已更新區塊");
      await openPaper(name, { keepHome: true });
      refreshGit();
    } catch (e) {
      LoreShell.toast(`儲存失敗：${e.message}`, { err: true, ms: 6000 });
      render();
    }
  };

  cancelBtn.onmousedown = (e) => e.preventDefault();
  saveBtn.onmousedown = (e) => e.preventDefault();
  cancelBtn.onclick = (e) => { e.stopPropagation(); cancel(); };
  saveBtn.onclick = (e) => { e.stopPropagation(); save(); };
  ta.onkeydown = (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); cancel(); }
    else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); save(); }
  };

  node.replaceChildren(ta, acts);
  node.ondblclick = null;
  fit();
  ta.focus();
}

function wireBackBlock(node) {
  if (!node || node._backWired) return;
  node._backWired = true;
  const hud = el("div", "back-block-hud");
  const editBtn = el("button", "bb-btn", "編輯");
  editBtn.type = "button";
  editBtn.onmousedown = (e) => e.stopPropagation();
  editBtn.onclick = (e) => { e.stopPropagation(); editBackBlock(node); };
  const delBtn = el("button", "bb-btn danger", "刪除");
  delBtn.type = "button";
  delBtn.onmousedown = (e) => e.stopPropagation();
  delBtn.onclick = (e) => { e.stopPropagation(); deleteBackBlock(node); };
  hud.append(editBtn, delBtn);
  node.append(hud);
  node.ondblclick = (e) => {
    if (e.target.closest(".back-block-hud, textarea, button")) return;
    e.stopPropagation();
    editBackBlock(node);
  };
}

// ── Right panel ────────────────────────────────────────
function renderSide() { renderFindings(); syncCompose(); }

// Check panel: the selected paragraph is brought in; hard rules show at
// once, soft rules (rules.csv, type soft) run on the model only when asked.
const softKey = () => {
  const sec = curSection();
  return sec ? `${roleOf(sec.title)}\n${sec.paragraphs[state.cur.p] ?? ""}` : "";
};

function renderFindings() {
  const ul = $("#findings");
  ul.innerHTML = "";
  const head = $("#chkHead");
  head.innerHTML = "";
  const box = $("#softBox");
  box.innerHTML = "";
  const sec = curSection();
  const r = state.reports[state.cur.s]?.[state.cur.p];
  if (!r) { ul.append(el("li", "empty", "選一個段落")); return; }
  head.append(el("span", "acc", `${sec.title} · ${pad(state.cur.p + 1)}`), el("span", "", `${r.sentences} 句 · ${r.words} 字`));

  // hard rules
  if (!r.findings.length) { const li = el("li"); li.append(el("span", "status"), el("span", "m", "格式規則都通過")); ul.append(li); }
  r.findings.forEach((f) => ul.append(findingItem(f.severity, f.message, null, f.rule, f.sentence)));

  // soft rules
  if (!r.pending.length) return;
  const done = state.soft[softKey()];
  const list = el("ul", "findings soft");
  if (done?.results) {
    done.results.forEach((x) => list.append(findingItem(x.pass ? "ok" : x.severity, x.message, x.reason, x.rule, x.sentence)));
  } else {
    r.pending.forEach((id) => list.append(findingItem("info", state.ruleText[id] ?? id, null, id, null, true)));
  }
  const bar = el("div", "soft-bar");
  const go = el("button", done?.busy ? "ghost small waiting" : "primary small", done?.busy ? `停止 · ${done.busy.secs()} 秒` : done?.results ? "重新檢查" : `檢查 ${r.pending.length} 條規則`);
  go.onclick = () => (done?.busy ? done.busy.stop() : softCheck(done?.results ? true : false));
  if (done?.busy) done.busy.button = go; // its seconds tick here
  bar.append(el("span", done?.error ? "note bad" : "note", done?.error ? (done.error === "no engine" ? "先連接引擎" : `失敗：${done.error}`) : "軟規則"), go);
  box.append(bar, list);
}

function findingItem(status, message, reason, rule, sentence, pending) {
  const li = el("li", pending ? "pending" : "");
  const body = el("span");
  body.append(el("span", "m", message));
  if (sentence != null) body.append(el("span", "where", `第 ${sentence + 1} 句`));
  body.append(el("span", "rid", rule));
  if (reason) body.append(el("span", "why", reason));
  li.append(el("span", `status ${status === "ok" ? "" : status}`), body);
  if (sentence != null) { li.classList.add("go"); li.onclick = () => pointAt(state.cur.s, state.cur.p, sentence); }
  return li;
}

/** Flash one sentence of a paragraph in the paper. */
function pointAt(si, pi, i) {
  const s = paraEl(si, pi)?.querySelectorAll(".s")[i];
  if (!s) return;
  PCLazy.jump(s);
  s.classList.remove("blink"); void s.offsetWidth; s.classList.add("blink");
}

async function softCheck(again) {
  const key = softKey();
  const sec = curSection();
  if (!key || !sec) return;
  const list = sec.paragraphs;
  const p = state.cur.p;
  const wait = PCWait.start((n) => { const b = state.soft[key]?.busy?.button; if (b?.isConnected) b.textContent = `停止 · ${n} 秒`; });
  state.soft[key] = { busy: wait };
  renderFindings();
  let res;
  try {
    res = await api("/api/check/soft", {
      text: list[p], section: roleOf(sec.title),
      before: list[p - 1] ?? null, after: list[p + 1] ?? null,
      engine: chosenEngine(),
      key_value: state.paper?.meta?.key_value || null,
    }, "POST", { signal: wait.signal });
  } catch (e) { res = PCWait.aborted(e) ? { stopped: true } : { error: e.message }; }
  finally { wait.end(); }
  state.soft[key] = res.stopped ? undefined : res.error ? { error: res.error } : { results: res.results };
  if (res.stopped) delete state.soft[key];
  if (!again && res.cached) LoreShell.toast("沿用上次的檢查結果");
  // Only redraw if the user is still on this paragraph.
  if (softKey() === key) renderFindings();
}

function syncCompose() {
  const sel = $("#cSection");
  if (!sel.options.length) ROLES.forEach((r) => sel.append(new Option(r === "Any" ? "自動" : r, r)));
  const sec = curSection();
  if (sec) sel.value = roleOf(sec.title);
}

const seg = (id) => $(`#${id} [aria-pressed="true"]`)?.dataset.v;

// ── Writing engine switch ──────────────────────────────
// Two engines in the UI: local, and Claude. Claude connects one of two ways,
// chosen by the user: their claude.ai login through Claude Code
// ("subscription") or an API key ("api"). The server is told which.
const VIA = { subscription: "訂閱", api: "API" };

/** How Claude connects: the saved choice, else whichever is set up. */
function claudeVia() {
  const e = state.engines;
  const want = store.get("pc.claudeVia", null);
  if (want && (!e || e[want]?.configured)) return want;
  if (e?.subscription.configured) return "subscription";
  if (e?.api.configured) return "api";
  return want ?? "subscription";
}
const claudeReady = () => !!state.engines?.[claudeVia()]?.configured;

/** Unified model display name aligned with commons/ui/shell.js. */
function formatModelRef(ref, d = window.LoreShell?.engines?.data) {
  if (!ref) return "";
  const i = ref.indexOf(":");
  if (i < 0) return ref;
  const kind = ref.slice(0, i), id = ref.slice(i + 1);
  if (kind === "agy") {
    return window.LoreShell?.refShort?.(ref, d)
      ?? ((d?.google?.models ?? []).find((m) => m.id === id)?.label ?? id);
  }
  if (kind.startsWith("claude")) {
    const models = d?.claude?.models ?? [];
    const targetId = id === "selected" ? (d?.claude?.model || state.engines?.model || "") : id;
    const hit = models.find((m) => m.id === targetId || m.alias === targetId);
    const lbl = hit?.label ?? (targetId ? modelName(targetId) : "Claude");
    return lbl.startsWith("Claude") ? lbl : `Claude ${lbl}`.trim();
  }
  if (kind === "local") {
    if (id === "current") {
      const name = d?.local?.label ?? d?.local?.model
        ?? state.engines?.local?.models?.find((x) => x.id === state.engines?.local?.running)?.name
        ?? "";
      return name ? `本機 ${name}` : "本機模型";
    }
    const hit = (d?.local?.models ?? []).find((m) => m.id === id);
    return `本機 ${hit?.label ?? id}`.trim();
  }
  return ref;
}

function refReady(ref, d = window.LoreShell?.engines?.data) {
  if (!ref) return false;
  if (ref.startsWith("local:")) {
    if (d) {
      if (!d.local?.state || d.local.state === "missing") return false;
      const id = ref.slice(6);
      return id === "current" || d.local.model === id || (d.local.models ?? []).some((m) => m.id === id);
    }
    return !!state.engines?.local?.configured || !!state.engines?.local?.models?.length;
  }
  if (ref.startsWith("claude")) {
    return d ? d.claude?.state === "ready" : claudeReady();
  }
  if (ref.startsWith("agy:")) {
    const id = ref.slice(4);
    return !!d?.google?.available && (d.google.models ?? []).some((m) => m.id === id);
  }
  return false;
}

/** Resolve the effective model ref for「寫作」(pc-compose-paragraph) from global 設定 → 模型. */
function effectiveWriteRef(d = window.LoreShell?.engines?.data) {
  if (d) {
    const t = (d.tasks ?? []).find((x) => x.id === "pc-compose-paragraph");
    const ov = d.overrides?.["pc-compose-paragraph"];
    if (ov && ov.includes(":")) return ov;
    const pm = (d.purposes ?? []).find((x) => x.id === (t?.purpose ?? "write"));
    if (pm?.model && pm.model.includes(":") && (t?.agy !== false || !pm.model.startsWith("agy:"))) return pm.model;
    const cands = [t?.default, t?.fallback].filter(Boolean);
    const live = cands.find((c) => refReady(c, d));
    if (live) return live;
    if (d.claude?.state === "ready") return `claude:${d.claude.model || "sonnet"}`;
    if (d.local?.state && d.local.state !== "missing") return `local:${d.local.model || "current"}`;
    const agy = d.google?.available ? (d.google.models ?? []).find((m) => !/^claude/i.test(m.id)) : null;
    if (agy) return `agy:${agy.id}`;
    return t?.default ?? "";
  }
  const e = state.engines;
  if (e?.local?.configured) return "local:current";
  if (claudeReady()) return `claude:${e?.model || "sonnet"}`;
  return "";
}

/** Single source of truth for the writing model (status bar + 01 寫作). */
function activeWriteInfo() {
  const d = window.LoreShell?.engines?.data ?? null;
  const globalRef = effectiveWriteRef(d);
  const globalLabel = globalRef ? formatModelRef(globalRef, d) : "尚未設定";
  const saved = store.get("pc.composeModel", "");
  const overrideRef = typeof saved === "string" && saved.includes(":") ? saved : "";
  const activeRef = overrideRef || globalRef;
  const ready = activeRef ? refReady(activeRef, d) : false;
  const label = activeRef ? formatModelRef(activeRef, d) : "連接引擎";
  return { d, globalRef, globalLabel, overrideRef, activeRef, ready, label };
}

function composeModelArg() {
  const { overrideRef } = activeWriteInfo();
  return overrideRef || null;
}

function polishEngineArg() {
  return composeModelArg() || chosenEngine() || undefined;
}

/** The engine sent to legacy Option<EngineChoice> endpoints: "local", "subscription", "api" or null. */
function chosenEngine() {
  const { activeRef, d } = activeWriteInfo();
  const localOk = d ? (d.local?.state && d.local.state !== "missing") : !!state.engines?.local?.configured;
  if (activeRef.startsWith("local:") && localOk) return "local";
  if (activeRef.startsWith("claude") && claudeReady()) return claudeVia();
  if (claudeReady()) return claudeVia();
  if (localOk) return "local";
  return null;
}

async function loadEngines(fresh = false) {
  const [stRes] = await Promise.allSettled([
    api(`/api/engines/status${fresh ? "?fresh=1" : ""}`),
    window.LoreShell?.engines?.get?.(fresh),
  ]);
  state.engines = stRes.status === "fulfilled" ? stRes.value : null;
  renderEngineSwitch();
  renderStatus();
  markSettings();
}

let agyPollTimer = null;
function renderAgyIndicator() {
  const on = !!state.agyReconnecting;
  const makeChip = (id) => {
    const c = el("span", "agy-reconnecting");
    c.id = id;
    c.title = "Antigravity CLI 斷線，正在自動重連";
    c.append(el("span", "dot"), "agy 重新連線中…");
    return c;
  };
  const slot = window.PCFrame?.shell?.slots?.right;
  if (slot) {
    const cur = slot.querySelector("#agyReconnectChip");
    if (on && !cur) slot.prepend(makeChip("agyReconnectChip"));
    else if (!on && cur) cur.remove();
  }
  const dlgHead = document.querySelector("#dlgDraft .dlg-head");
  if (dlgHead) {
    const cur = dlgHead.querySelector("#dfAgyReconnect");
    if (on && !cur) {
      const box = dlgHead.querySelector("#dfModelBox");
      if (box) box.before(makeChip("dfAgyReconnect"));
      else dlgHead.append(makeChip("dfAgyReconnect"));
    } else if (!on && cur) cur.remove();
  }
}
function syncAgyReconnecting(d) {
  const on = !!d?.google?.reconnecting;
  const changed = !!state.agyReconnecting !== on;
  state.agyReconnecting = on;
  renderAgyIndicator();
  if (changed) renderStatus();
  clearTimeout(agyPollTimer);
  agyPollTimer = null;
  if (on) {
    agyPollTimer = setTimeout(pollAgyReconnect, 10000);
  }
}
async function pollAgyReconnect() {
  clearTimeout(agyPollTimer);
  agyPollTimer = null;
  let d = null;
  try {
    if (window.LoreShell?.engines?.get) d = await LoreShell.engines.get(true);
    else { const r = await fetch("/api/engines", { cache: "no-store" }); if (r.ok) d = await r.json(); }
  } catch { /* ignore */ }
  if (d) syncAgyReconnecting(d);
  else if (state.agyReconnecting) agyPollTimer = setTimeout(pollAgyReconnect, 10000);
}
document.addEventListener("lore-engines", (e) => {
  syncAgyReconnecting(e.detail);
  renderEngineSwitch();
  renderStatus();
  markSettings();
});

/** claude-sonnet-5-5 → Sonnet 5.5 */
const modelName = (id) => {
  const parts = String(id).split("-");
  const family = parts[0] === "claude" ? (parts[1] ?? id) : parts[0];
  const ver = parts[0] === "claude" ? parts.slice(2) : parts.slice(1);
  return `${family ? family[0].toUpperCase() + family.slice(1) : ""} ${ver.join(".")}`.trim();
};

function renderEngineSwitch() {
  const sel = $("#cEngine");
  if (!sel) return;
  const { d, globalLabel, overrideRef } = activeWriteInfo();
  sel.replaceChildren();
  const defOpt = document.createElement("option");
  defOpt.value = "";
  defOpt.textContent = `跟隨設定（${globalLabel}）`;
  sel.append(defOpt);

  const localModels = d?.local?.state && d.local.state !== "missing" ? (d.local.models ?? []) : [];
  if (localModels.length) {
    const grp = document.createElement("optgroup");
    grp.label = "本機";
    for (const m of localModels) {
      const o = document.createElement("option");
      o.value = `local:${m.id}`;
      o.textContent = `本機 ${m.label ?? m.id}`;
      grp.append(o);
    }
    sel.append(grp);
  } else if ((d?.local?.state && d.local.state !== "missing") || state.engines?.local?.configured) {
    const grp = document.createElement("optgroup");
    grp.label = "本機";
    const o = document.createElement("option");
    o.value = "local:current";
    o.textContent = formatModelRef("local:current", d);
    grp.append(o);
    sel.append(grp);
  }

  const claudeModels = d?.claude?.state === "ready"
    ? (d.claude.models?.length ? d.claude.models : [{ id: "sonnet", label: "Sonnet" }])
    : (!d && claudeReady() ? (state.engines?.models ?? []).map((id) => ({ id, label: modelName(id) })) : []);
  if (claudeModels.length) {
    const grp = document.createElement("optgroup");
    grp.label = "Claude";
    for (const m of claudeModels) {
      const o = document.createElement("option");
      o.value = `claude:${m.id}`;
      const lbl = m.label ?? modelName(m.id);
      o.textContent = lbl.startsWith("Claude") ? lbl : `Claude ${lbl}`;
      grp.append(o);
    }
    sel.append(grp);
  }

  const agyModels = (d?.google?.available ? d.google.models ?? [] : []).filter((m) => !/^claude/i.test(m.id));
  if (agyModels.length) {
    const grp = document.createElement("optgroup");
    grp.label = "Antigravity";
    for (const m of agyModels) {
      const o = document.createElement("option");
      o.value = `agy:${m.id}`;
      o.textContent = formatModelRef(o.value, d);
      grp.append(o);
    }
    sel.append(grp);
  }

  const manageOpt = document.createElement("option");
  manageOpt.value = "__settings__";
  manageOpt.textContent = "管理模型設定…";
  sel.append(manageOpt);

  let chosen = overrideRef;
  if (chosen && ![...sel.options].some((o) => o.value === chosen)) {
    if (d) {
      chosen = "";
      store.set("pc.composeModel", "");
    } else {
      const keep = document.createElement("option");
      keep.value = chosen;
      keep.textContent = formatModelRef(chosen, d);
      sel.insertBefore(keep, manageOpt);
    }
  }
  sel.value = chosen;
  sel.title = chosen ? `已覆寫寫作模型：${formatModelRef(chosen, d)}` : `跟隨「設定 → 模型」：${globalLabel}`;
  sel.onchange = () => {
    if (sel.value === "__settings__") {
      sel.value = store.get("pc.composeModel", "") || "";
      LoreShell.settings("model");
      return;
    }
    store.set("pc.composeModel", sel.value || "");
    renderEngineSwitch();
    renderStatus();
  };
}

function slotted(template) {
  const frag = document.createDocumentFragment();
  template.split(/(\{[^}]*\})/).forEach((part) => {
    if (!part) return;
    if (part.startsWith("{")) frag.append(el("i", "", part)); else frag.append(part);
  });
  return frag;
}

async function compose() {
  if (state.composing) { state.composing.stop(); return; } // the button is 停止 while it runs
  const points = $("#points").value.trim();
  if (!points) { $("#points").focus(); return; }
  const list = curSection()?.paragraphs ?? [];
  const body = {
    points,
    section: $("#cSection").value,
    function: $("#cFunction").value || null,
    min_words: Number($("#cMin").value) || 120,
    max_words: Number($("#cMax").value) || 180,
    language: seg("cLang"),
    engine: composeModelArg(),
    // Neighbours, so the paragraph links into its place in the text.
    before: list[state.cur.p] ?? null,
    after: list[state.cur.p + 1] ?? null,
    key_value: state.paper?.meta?.key_value || null,
    // where the new paragraph goes: picks the guide's sentence structures (style/patterns.toml)
    index: list.length ? state.cur.p + 1 : 0,
    count: list.length + 1,
  };
  const btn = $("#generate");
  btn.classList.add("waiting");
  const wait = (state.composing = PCWait.start((n) => { btn.firstElementChild.textContent = `停止 · ${n} 秒`; }));
  try { state.composed = await api("/api/compose", body, "POST", { signal: wait.signal }); }
  catch (e) { state.composed = PCWait.aborted(e) ? null : { error: e.message, references: [] }; if (!state.composed) LoreShell.toast("已停止生成"); }
  finally { wait.end(); state.composing = null; btn.classList.remove("waiting"); btn.firstElementChild.textContent = "生成"; }
  renderResult();
}

function renderResult() {
  const box = $("#result");
  box.innerHTML = "";
  const r = state.composed;
  if (!r) return;
  const wrap = el("div", "result");
  if (r.draft) {
    const meta = el("div", "meta");
    const cov = el("span"); cov.append(el("b", "", `${r.check.covered}/${r.check.total}`), " 句用句型庫");
    meta.append(cov, el("span", "", `${r.check.words} 字`));
    wrap.append(meta);
    const d = el("div", "draft");
    r.draft.sentences.forEach((s) => {
      const span = el("span", "sent");
      span.append(PCTex.render(s.text));
      const ref = r.references.find((h) => h.phrase.id === s.phrase_id);
      if (ref) span.title = ref.phrase.template;
      d.append(span, el("sup", s.phrase_id ? "" : "free", s.phrase_id ?? "自由"), " ");
    });
    wrap.append(d);
    if (r.check.problems.length) {
      const ul = el("ul", "problems");
      r.check.problems.forEach((p) => ul.append(el("li", "", p)));
      wrap.append(ul);
    }
    const text = r.draft.sentences.map((s) => s.text).join("\n");
    const acts = el("div", "actions");
    acts.append(
      iconButton("insert", "插入到目前段落之後", () => placeDraft(text, "insert")),
      iconButton("replace", "取代目前段落", () => placeDraft(text, "replace")),
      iconButton("recast", "重新生成", compose),
      iconButton("copy", "複製", () => navigator.clipboard?.writeText(text.replace(/\n/g, " "))),
    );
    wrap.append(acts);
  } else {
    if (r.error === "no engine") {
      const go = el("button", "ghost", "連接引擎");
      go.onclick = () => Setup.open("claude");
      wrap.append(go);
    } else wrap.append(el("p", "note bad", `生成失敗：${r.error}`));
    if (r.prompt) {
      const acts = el("div", "actions");
      acts.append(iconButton("copy", "複製提示詞", () => navigator.clipboard?.writeText(`${r.prompt.system}\n\n${r.prompt.user}`)));
      wrap.append(acts);
    }
  }
  if (r.references?.length) {
    const ul = el("ul", "refs");
    r.references.forEach(({ phrase }) => {
      const li = el("li"); const t = el("span"); t.append(slotted(phrase.template));
      li.append(el("span", "", phrase.id), t); ul.append(li);
    });
    if (r.draft) { const det = el("details"); det.append(el("summary", "note", `參考句型 ${r.references.length}`), ul); wrap.append(det); }
    else wrap.append(ul);
  }
  box.append(wrap);
}

async function placeDraft(text, how) {
  const sec = curSection();
  if (!sec) return;
  if (how === "replace" && sec.paragraphs.length) sec.paragraphs[state.cur.p] = text;
  else {
    const at = sec.paragraphs.length ? state.cur.p + 1 : 0;
    sec.paragraphs.splice(at, 0, text);
    state.cur.p = at;
  }
  try { await saveSection(state.cur.s); } catch (e) { LoreShell.toast(`儲存失敗：${e.message}`, { err: true }); }
  refreshSection(state.cur.s);
  refreshGit();
}

function renderStatus() {
  if (window.PCDocxView?.isOpen()) return PCDocxView.renderStatus();
  if (window.PCTxtView?.isOpen()) return PCTxtView.renderStatus();
  const paras = sections().reduce((n, s) => n + s.paragraphs.length, 0);
  const sec = curSection();
  const bar = $("#statusbar");
  bar.innerHTML = "";
  bar.append(el("span", "accent", sec ? `${pad(state.cur.s + 1)} / ${sec.title}` : "—"), el("span", "", `${paras} 段`));
  if (state.paper) bar.lastChild.append(" · ", PCWords.button()); else PCWords.close();
  window.PCReview?.status(bar); // 「審閱 N」 in writing mode
  if (state.paper) bar.append(pendingChip()); // 「待補 N」: \pending + 999 placeholders
  if (state.paper) window.PCTodos?.status?.(bar); // 「實驗待辦 N」 HUD pill
  const info = activeWriteInfo();
  const eng = el("button", "sync model-pill");
  eng.type = "button";
  const dot = el("span", "dot");
  dot.style.background = info.ready ? "var(--ok)" : "var(--faint)";
  eng.append(dot, el("span", "lbl", info.label), el("span", "caret", "▾"));
  eng.title = "目前寫作模型 · 點擊開啟「設定 → 模型」";
  eng.onclick = () => LoreShell.settings("model");
  bar.append(eng);
  if (state.agyReconnecting) {
    const rc = el("span", "agy-reconnecting", "");
    rc.title = "Antigravity CLI 斷線，正在自動重連";
    rc.append(el("span", "dot"), "agy 重新連線中…");
    bar.append(rc);
  }
  if (state.paper && window.PCLineNumbers) bar.append(PCLineNumbers.control());
  bar.append(PCZoom.control());
  PCFrame.status();
}

// The gear carries a dot while the app still needs setting up: no workspace
// of the user's own, or no model to write with.
function markSettings() {
  const d = window.LoreShell?.engines?.data;
  const hasModel = !!(
    state.engines?.local?.status?.connected
    || state.engines?.subscription?.configured
    || state.engines?.api?.configured
    || (d?.local?.state && d.local.state !== "missing")
    || d?.claude?.state === "ready"
    || d?.google?.available
  );
  const need = !state.profile || state.profile.demo || !hasModel;
  const gear = $("#actSettings");
  if (!gear) return;
  gear.classList.toggle("attn", !!need);
  gear.setAttribute("aria-label", "設定 ⌘,");
  gear.title = state.profile?.demo ? "還沒連接你的工作區" : need ? "還沒連接模型" : "設定 ⌘,";
}

// ── Git sync ───────────────────────────────────────────
// Its state is part of the status chip in the top bar (frame.js).
async function refreshGit() {
  try { state.git = await api("/api/git/status"); } catch { state.git = null; }
  renderStatus();
}

async function syncNow() {
  if (!state.git?.repo || state.syncing) return;
  // Finish any paragraph being edited first, so it is part of the commit.
  const active = document.activeElement;
  if (active?.tagName === "TEXTAREA" && active.closest(".para")) { active.blur(); await new Promise((r) => setTimeout(r, 200)); }
  if (state.db.dirty.size) await saveDb();
  state.syncing = true;
  renderStatus();
  try {
    const r = await api("/api/git/sync", {});
    state.git = r.status;
    state.lastSync = new Date().toLocaleTimeString("zh-TW", { hour: "2-digit", minute: "2-digit", hour12: false });
    if (r.pulled && state.paper) await openPaper(state.paper.name, { keepHome: true });
    if (r.pulled) PCHome.refresh();
    LoreShell.toast(r.committed ? `已同步：${r.committed}` : "沒有新的修改");
    Setup.syncShown();
  } catch (e) {
    LoreShell.toast(e.message, { err: true, ms: 8000 });
    await refreshGit();
  } finally {
    state.syncing = false;
    renderStatus();
  }
}

// ── Windows ────────────────────────────────────────────
// The paper is always the page. Workspace tools (database, templates) and
// this paper's references open as windows over it; Esc or the backdrop
// closes them.
const dbOpen = () => $("#dlgDb").open;

function openWindow(id) {
  const d = $(`#${id}`);
  if (!d.open) d.showModal();
  if (id === "dlgTpl") PCTemplates.open();
  if (id === "dlgPaperRefs") PCRefs.paperPage();
  if (id === "dlgDraft") PCDraft.open();
}

// The database window: one tab per table, and the reference library.
function openDbTab(name) {
  state.db.name = name;
  if (!dbOpen()) $("#dlgDb").showModal();
  openDb();
}

// Closing with unsaved database edits asks first (next to the window's close button).
async function closeWindow(d) {
  const ask = (line) => LoreShell.ask(d.querySelector(".close"), line, [{ label: "取消", value: null }, { label: "關閉", value: true, danger: true, primary: true }]);
  if (d.id === "dlgDb" && state.db.dirty.size && !(await ask("資料庫有未儲存的修改，仍要關閉？"))) return;
  if (d.id === "dlgNew" && PCNew.dirty() && !(await ask("新論文還沒建立，填的內容會不見，仍要關閉？"))) return;
  d.close();
}

function wireWindows() {
  document.querySelectorAll("dialog.dialog:not(#dlgModel)").forEach((d) => {
    d.querySelector(".close")?.addEventListener("click", () => closeWindow(d));
    // A click on the backdrop lands on the <dialog> itself, not its content.
    // Windows you fill in (new paper) stay open on a stray click outside.
    if (d.id !== "dlgNew" && d.id !== "dlgDraft") d.addEventListener("click", (e) => { if (e.target === d) closeWindow(d); });
    // Esc fires "cancel" on the <dialog>; a file picker's Cancel fires "cancel" on its <input>, and
    // that one bubbles: only the dialog's own cancel closes the window.
    d.addEventListener("cancel", (e) => { if (e.target !== d) return; e.preventDefault(); closeWindow(d); });
  });
}

// A small form in the paper menu, under `anchor` (the paper button by
// default): back closes it, a title, an optional "?".
function menuForm(title, tip, anchor = $("#actFile")) {
  const m = $("#fileMenu");
  m.className = "menu form";
  m.innerHTML = "";
  m.hidden = false;
  LoreShell.place(m, anchor); // a hidden anchor (the home screen's picker): under the brand
  const head = el("div", "form-head");
  head.append(iconButton("back", "返回", () => { m.hidden = true; }), el("b", "", title));
  if (tip) { const h = el("button", "help", "?"); h.dataset.tip = tip; head.append(h); }
  m.append(head);
  return m;
}

function importForm(anchor) {
  const m = menuForm("匯入論文", "現有的 LaTeX 論文：壓縮檔（.zip、.tar.gz）、單一 .tex、整個資料夾，或 arXiv 上的論文（下載作者上傳的原始檔）。每個 \\section 會成為一個可編輯的章節。匯入後會列出可以整理的檔案與可加入文獻庫的參考文獻，由你決定要不要做。", anchor);
  const name = el("input", "field");
  name.placeholder = "論文名稱（可留空）";
  const kv = el("input", "field");
  kv.placeholder = "Key value（必填）：通篇要強調的一件事";
  name.kv = kv;
  queueMicrotask(() => { if (kv.isConnected) PCNew.kvCheck(kv); });
  const need = () => { if (kv.value.trim()) return true; LoreShell.toast("Key value 必填"); kv.focus(); return false; };
  const fromPc = el("div", "form-label", "從這台電腦");
  const row = el("div", "form-row");
  const file = el("button", "ghost wide", "壓縮檔或 .tex…");
  file.prepend(icon("upload"));
  file.title = ".zip、.tar.gz 或單一 .tex";
  file.onclick = () => { if (need()) pickProject(name); };
  const folder = el("button", "ghost wide", "資料夾…");
  folder.prepend(icon("folder"));
  folder.title = "含 main.tex 的論文資料夾（.git 等隱藏檔不會帶入）";
  folder.onclick = () => { if (need()) pickFolder(name); };
  row.append(file, folder);
  // the desktop app opens files where they are (開啟 LaTeX…): here only arXiv
  if (PCOpen.desktop()) { m.querySelector(".form-head b").textContent = "從 arXiv 匯入"; fromPc.hidden = row.hidden = true; }
  const fromArxiv = el("div", "form-label", "從 arXiv");
  const arow = el("div", "form-row");
  const arxiv = el("input", "field");
  arxiv.placeholder = "編號或網址，例如 2401.01234";
  const go = el("button", "primary small", "下載並匯入");
  const run = () => { if (need()) importArxiv(arxiv, name); };
  go.onclick = run;
  arxiv.onkeydown = (e) => { if ((e.key === "Enter" && !e.isComposing)) run(); if (e.key === "Escape") m.hidden = true; };
  arow.append(arxiv, go);
  m.append(name, kv, fromPc, row, fromArxiv, arow);
  keepOnScreen(m);
  name.focus();
}

async function importArxiv(input, nameInput) {
  const id = input.value.trim();
  if (!id) { input.focus(); return; }
  input.disabled = true;
  LoreShell.toast("從 arXiv 下載中…", { ms: 60000 });
  try {
    const r = await api("/api/papers/import-arxiv", { id, name: nameInput.value.trim() || null, key_value: nameInput.kv.value });
    await opened(r.name, r);
  } catch (e) {
    LoreShell.toast(e.message, { err: true, ms: 6000 });
    input.disabled = false;
    input.focus();
  }
}

const importName = (raw) => raw.replace(/\.(tar\.gz|tgz|zip|gz|tex)$/i, "").replace(/[^\p{L}\p{N} ._-]+/gu, "-").replace(/^[.-]+/, "") || "imported";

// Import a LaTeX project from a file: .zip, .tar.gz or .tex. The name box
// names it; empty takes the file's name.
function pickProject(input) {
  const f = el("input");
  f.type = "file";
  f.accept = ".zip,.tar.gz,.tgz,.gz,.tex";
  f.onchange = () => {
    const file = f.files[0];
    if (file) uploadProject(input, input.value.trim() || importName(file.name), file);
  };
  f.click();
}

// A whole folder: packed into a tar here (the server unpacks .tar like .tar.gz).
function pickFolder(input) {
  const f = el("input");
  f.type = "file";
  f.webkitdirectory = true;
  f.multiple = true;
  f.onchange = async () => {
    const files = [...f.files].filter((x) => !(x.webkitRelativePath || x.name).split("/").some((seg) => seg.startsWith(".")));
    if (!files.length) return;
    if (!files.some((x) => /\.tex$/i.test(x.name))) { LoreShell.toast("這個資料夾裡沒有 .tex 檔", { ms: 5000 }); return; }
    const top = (files[0].webkitRelativePath || "").split("/")[0];
    try {
      const tar = await packTar(files);
      uploadProject(input, input.value.trim() || importName(top), tar);
    } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
  };
  f.click();
}

/** A ustar archive of `files` (paths from webkitRelativePath). */
async function packTar(files) {
  const enc = new TextEncoder();
  const parts = [];
  const field = (h, off, len, str) => { const b = enc.encode(str); if (b.length > len) throw new Error(`路徑太長：${str}`); h.set(b, off); };
  const octal = (n, len) => n.toString(8).padStart(len - 1, "0") + "\0";
  for (const f of files) {
    const path = f.webkitRelativePath || f.name;
    const bytes = enc.encode(path);
    let name = path, prefix = "";
    if (bytes.length > 100) {
      // split at a "/" so that the name part fits in 100 bytes
      const cut = [...path].map((c, i) => (c === "/" ? i : -1)).filter((i) => i > 0 && enc.encode(path.slice(i + 1)).length <= 100 && enc.encode(path.slice(0, i)).length <= 155)[0];
      if (cut == null) throw new Error(`路徑太長：${path}`);
      prefix = path.slice(0, cut); name = path.slice(cut + 1);
    }
    const data = new Uint8Array(await f.arrayBuffer());
    const h = new Uint8Array(512);
    field(h, 0, 100, name);
    field(h, 100, 8, "0000644\0");
    field(h, 108, 8, "0000000\0");
    field(h, 116, 8, "0000000\0");
    field(h, 124, 12, octal(data.length, 12));
    field(h, 136, 12, octal(Math.floor((f.lastModified || Date.now()) / 1000), 12));
    h.fill(32, 148, 156); // checksum counted as spaces
    h[156] = 48; // "0": regular file
    field(h, 257, 6, "ustar\0");
    field(h, 263, 2, "00");
    field(h, 345, 155, prefix);
    const sum = h.reduce((a, b) => a + b, 0);
    field(h, 148, 8, octal(sum, 7) + " ");
    parts.push(h, data, new Uint8Array((512 - (data.length % 512)) % 512));
  }
  parts.push(new Uint8Array(1024));
  return new Blob(parts, { type: "application/x-tar" });
}

async function uploadProject(input, name, body) {
  input.disabled = true;
  LoreShell.toast("匯入中…", { ms: 60000 });
  try {
    const r = await fetch(`/api/papers/import?name=${encodeURIComponent(name)}&key_value=${encodeURIComponent(input.kv.value)}`, { method: "POST", body });
    if (!r.ok) throw new Error(await r.text());
    await opened(name, await r.json().catch(() => null));
  } catch (e) {
    LoreShell.toast(e.message, { err: true, ms: 6000 });
  } finally {
    input.disabled = false;
  }
}

async function opened(name, result) {
  state.workspace = await api("/api/workspace");
  $("#fileMenu").hidden = true;
  await openPaper(result?.name || name);
  refreshGit();
  LoreShell.toast(`已匯入 ${result?.name || name}`);
  if (result) importCard(result.name || name, result, true);
}

// After an import (or from the paper menu): which journal template the paper
// matched, what tidying would change, and how many references could go into
// the library. Nothing happens until a button says so.
async function importCard(name, info, fresh = false) {
  if (!info) {
    try { info = await api(`/api/papers/${encodeURIComponent(name)}/import-summary`); }
    catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); return; }
  }
  const m = menuForm(fresh ? "匯入完成：下一步" : "整理與文獻", "整理只動這篇論文的資料夾：圖檔改成沒有空格的名字（\\includegraphics 跟著改）、移除沒載入的 .cls，並讓 Git 略過編譯產生的 *-eps-converted-to.pdf。加入文獻庫會把論文自己的 .bib 條目複製到 refs/library.bib，已有的（同 key 或同 DOI）會略過。");
  m.classList.add("next-card");
  const line = (label, ...content) => {
    const d = el("div", "nc-row");
    d.append(el("span", "nc-label", label), ...content);
    m.append(d);
    return d;
  };
  // journal
  if (info.journal) {
    const row = line("期刊", el("span", "", info.journal_name || info.journal), el("span", "nc-sub", "由 .cls 比對出的模板"));
    // on a base format (not one journal): 選期刊 moves it onto a journal template (venue.js)
    (window.PCTemplates?.get ? window.PCTemplates.get() : api("/api/templates")).then((all) => {
      if (!all.find((t) => t.id === info.journal)?.hidden) return;
      const b = el("button", "primary small", "選期刊");
      b.onclick = () => PCVenue.chooseJournal(name, () => openPaper(name));
      row.append(b);
    }).catch(() => {});
  }
  else line("期刊", el("span", "nc-sub", "沒有對到 publishers/ 裡的模板；論文自帶的 class 照常使用"));
  if (fresh && info.authors) line("作者", info.authors.length ? el("span", "", info.authors.join("、")) : el("span", "nc-sub", "\\author 裡沒有作者資料庫的人"));
  // tidy
  const plan = info.tidy;
  const tidyBox = line("整理");
  if (info.tidied) tidyBox.append(el("span", "nc-ok", "已整理"));
  else if (!plan || (!plan.renames?.length && !plan.remove?.length && !plan.gitignore?.length)) tidyBox.append(el("span", "nc-sub", "不需要整理"));
  else {
    const ul = el("ul", "nc-list");
    for (const [from, to] of plan.renames ?? []) { const li = el("li"); li.append(el("code", "", from), " → ", el("code", "", to)); ul.append(li); }
    for (const f of plan.remove ?? []) { const li = el("li"); li.append("刪除沒用到的 ", el("code", "", f)); ul.append(li); }
    for (const g of plan.gitignore ?? []) { const li = el("li"); li.append(".gitignore 加入 ", el("code", "", g), "（編譯時產生的檔案，保留但不同步）"); ul.append(li); }
    const go = el("button", "primary small", "整理");
    go.onclick = async () => {
      go.disabled = true;
      try {
        const done = await api(`/api/papers/${encodeURIComponent(name)}/tidy`, {});
        const n = (done.renames?.length ?? 0) + (done.remove?.length ?? 0) + (done.gitignore?.length ?? 0);
        ul.replaceWith(el("span", "nc-ok", `已整理 ${n} 項`));
        go.remove();
        if (done.renames?.length) await openPaper(name);
        refreshGit();
      } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); go.disabled = false; }
    };
    tidyBox.append(ul, go);
  }
  // bibliography
  const bib = info.bib;
  const bibBox = line("文獻");
  if (!bib || !bib.files?.length) bibBox.append(el("span", "nc-sub", "論文沒有自己的 .bib"));
  else {
    const n = bib.added?.length ?? 0, k = bib.skipped?.length ?? 0;
    const txt = el("span", "", n ? `${bib.files.join("、")}：${n} 筆可加入文獻庫` : `${bib.files.join("、")} 的條目都已在文獻庫`);
    bibBox.append(txt);
    if (k) bibBox.append(el("span", "nc-sub", `${k} 筆已在庫中，會略過`));
    if (bib.errors?.length) bibBox.append(el("span", "nc-sub", `${bib.errors.length} 筆讀不懂：${bib.errors.slice(0, 2).join("；")}`));
    if (n) {
      const go = el("button", "primary small", "加入文獻庫");
      go.onclick = async () => {
        go.disabled = true;
        try {
          const done = await api(`/api/papers/${encodeURIComponent(name)}/bib/merge`, {});
          txt.replaceWith(el("span", "nc-ok", `已加入 ${done.added?.length ?? 0} 筆`));
          go.remove();
          refreshGit();
        } catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); go.disabled = false; }
      };
      bibBox.append(go);
    }
  }
  const foot = el("div", "form-foot");
  const ok = el("button", "ghost small", "完成");
  ok.onclick = () => { m.hidden = true; };
  foot.append(ok);
  m.append(foot);
  m.hidden = false;
  keepOnScreen(m);
}

/** A popup menu moved left as far as needed to stay inside a narrow window. */
function keepOnScreen(m) {
  const w = m.offsetWidth;
  const left = parseFloat(m.style.left) || 0;
  if (left + w > innerWidth - 8) m.style.left = `${Math.max(8, innerWidth - w - 8)}px`;
}

// templates

/** Open the Console key page in the system browser, then wait in the key field. */
async function openKeysPage(input) {
  try { await api("/api/open/anthropic-keys", {}); LoreShell.toast("建立 key 後貼回這裡"); }
  catch (e) { LoreShell.toast(e.message, { err: true, ms: 6000 }); }
  $(input).focus();
}

// ── Database editor ────────────────────────────────────
async function openDb() {
  const tabs = $("#dbTabs");
  if (!tabs.children.length) {
    TABLES.forEach(([name, label]) => {
      const b = el("button");
      b.setAttribute("role", "tab");
      b.dataset.name = name;
      b.append(label, el("span", "c", ""));
      b.onclick = () => showTable(name);
      tabs.append(b);
    });
    // the reference library shared by every paper
    const lib = el("button");
    lib.setAttribute("role", "tab");
    lib.dataset.name = "@refs";
    lib.append("文獻庫", el("span", "c", ""));
    lib.onclick = () => showTable("@refs");
    tabs.append(lib);
    const ds = $("#dbSection");
    ROLES.forEach((r) => ds.append(new Option(r === "Any" ? "自動" : r, r)));
    const dc = $("#dcSection");
    ROLES.forEach((r) => dc.append(new Option(r === "Any" ? "自動" : r, r)));
  }
  await Promise.all(TABLES.map(async ([name]) => {
    if (!state.db.dirty.has(name)) {
      try { state.db.tables[name] = await api(`/api/tables/${name}`); } catch { state.db.tables[name] = { headers: [], rows: [] }; }
    }
  }));
  $("#dcSection").value = roleOf(curSection()?.title ?? "Any");
  showTable(state.db.name);
}

const COL_CLASS = { id: "id", priority: "short", type: "short", kind: "short", position: "short", severity: "short", threshold: "short" };
const DB_PAGE_SIZE = 50;

function matchedRows(t) {
  const q = ($("#dbFilter")?.value ?? "").trim().toLowerCase();
  const sec = $("#dbSection")?.value ?? "";
  const si = t.headers.indexOf("section");
  const out = [];
  for (let ri = 0; ri < t.rows.length; ri++) {
    const row = t.rows[ri];
    const okQ = !q || row.some((c) => String(c ?? "").toLowerCase().includes(q));
    const okS = !sec || si < 0 || row[si] === sec || row[si] === "Any";
    if (okQ && okS) out.push({ row, ri });
  }
  return out;
}

function dbPagerEl() {
  let bar = $("#dbPager");
  if (!bar) {
    bar = el("div", "db-pager");
    bar.id = "dbPager";
    $(".grid-wrap")?.after(bar);
  }
  return bar;
}

function showTable(name, { keepPage = false } = {}) {
  const switched = state.db.name !== name;
  state.db.name = name;
  if (switched || !keepPage) state.db.page = 1;
  document.querySelectorAll("#dbTabs button").forEach((b) => {
    b.setAttribute("aria-selected", String(b.dataset.name === name));
    if (b.dataset.name !== "@refs") b.querySelector(".c").textContent = state.db.tables[b.dataset.name]?.rows.length ?? "";
  });
  const refs = name === "@refs";
  $("#dlgDb .db").hidden = refs;
  $("#refsPane").hidden = !refs;
  if (refs) { PCRefs.renderPage(); return; }
  const t = state.db.tables[name];
  $("#dbSection").hidden = !t.headers.includes("section");
  $("#dbDirty").hidden = !state.db.dirty.has(name);
  const iss = state.db.issues[name] ?? [];
  $("#dbIssues").textContent = iss.map((i) => `第 ${i.line} 行 ${i.column ?? ""}：${i.message}`).join("　");
  renderTablePage();
}

function renderTablePage() {
  const t = state.db.tables[state.db.name];
  if (!t) return;
  const grid = $("#dbGrid");
  grid.innerHTML = "";
  const thead = el("thead");
  const hr = el("tr");
  t.headers.forEach((h) => hr.append(el("th", "", h)));
  hr.append(el("th", "", ""));
  thead.append(hr);

  const matches = matchedRows(t);
  const total = matches.length;
  const pages = Math.max(1, Math.ceil(total / DB_PAGE_SIZE));
  if (state.db.page > pages) state.db.page = pages;
  if (state.db.page < 1) state.db.page = 1;
  const start = (state.db.page - 1) * DB_PAGE_SIZE;
  const slice = matches.slice(start, start + DB_PAGE_SIZE);

  const tbody = el("tbody");
  slice.forEach(({ row, ri }) => tbody.append(rowEl(t, row, ri)));
  grid.append(thead, tbody);

  const pager = dbPagerEl();
  pager.innerHTML = "";
  const filtered = total !== t.rows.length;
  pager.append(el("span", "db-pager-count", filtered ? `符合 ${total} / ${t.rows.length} 筆` : `共 ${total} 筆`));
  pager.append(el("span", "db-pager-spacer"));
  if (pages > 1) {
    const prev = el("button", "ghost small", "上一頁");
    prev.type = "button";
    prev.disabled = state.db.page <= 1;
    prev.onclick = () => { state.db.page--; renderTablePage(); $(".grid-wrap").scrollTop = 0; };
    const info = el("span", "db-pager-page", `第 ${state.db.page} / ${pages} 頁`);
    const next = el("button", "ghost small", "下一頁");
    next.type = "button";
    next.disabled = state.db.page >= pages;
    next.onclick = () => { state.db.page++; renderTablePage(); $(".grid-wrap").scrollTop = 0; };
    pager.append(prev, info, next);
  }
}

function cellEl(row, ci) {
  const span = el("div", "cell cell-view", row[ci] ?? "");
  span.tabIndex = 0;
  const activate = () => {
    const ta = el("textarea", "cell");
    ta.rows = 1;
    ta.value = row[ci] ?? "";
    ta.oninput = () => { row[ci] = ta.value; markDirty(); };
    ta.onblur = () => {
      if (ta.isConnected) ta.replaceWith(cellEl(row, ci));
    };
    ta.onkeydown = (e) => {
      if (e.key === "Escape") { e.stopPropagation(); ta.blur(); }
    };
    span.replaceWith(ta);
    ta.focus();
    try { ta.setSelectionRange(ta.value.length, ta.value.length); } catch {}
  };
  span.onclick = activate;
  span.onfocus = activate;
  return span;
}

function rowEl(t, row, ri) {
  const tr = el("tr");
  if (row._new) tr.className = "new";
  t.headers.forEach((h, ci) => {
    const td = el("td", COL_CLASS[h] ?? "");
    td.append(cellEl(row, ci));
    tr.append(td);
  });
  const td = el("td");
  const del = iconButton("trash", "刪除這一列", () => { t.rows.splice(ri, 1); markDirty(); showTable(state.db.name, { keepPage: true }); });
  del.classList.add("del");
  td.append(del);
  tr.append(td);
  return tr;
}

function markDirty(name = state.db.name) {
  state.db.dirty.add(name);
  if (name === state.db.name) $("#dbDirty").hidden = false;
}

function applyFilter() {
  state.db.page = 1;
  renderTablePage();
}

function nextId(t, prefix) {
  const ii = t.headers.indexOf("id");
  const max = Math.max(0, ...t.rows.map((r) => parseInt(String(r[ii] ?? "").replace(prefix, ""), 10)).filter((n) => !isNaN(n)));
  return `${prefix}${String(max + 1).padStart(3, "0")}`;
}
const PREFIX = { "phrases.csv": "P", "expressions.csv": "X", "rules.csv": "R", "exemplars.csv": "E", "equations.csv": "Q", "authors.csv": "A", "affiliations.csv": "F" };

function addRow(name, values = {}) {
  const t = state.db.tables[name];
  const row = t.headers.map(() => "");
  if (t.headers.includes("id") && PREFIX[name]) row[t.headers.indexOf("id")] = nextId(t, PREFIX[name]);
  Object.entries(values).forEach(([k, v]) => { const i = t.headers.indexOf(k); if (i >= 0) row[i] = v; });
  if (name === "phrases.csv" && !values.priority) row[t.headers.indexOf("priority")] = "3";
  row._new = true;
  t.rows.push(row);
  markDirty(name);
  return row;
}

async function saveDb() {
  const names = [...state.db.dirty];
  for (const name of names) {
    const t = state.db.tables[name];
    try {
      state.db.issues[name] = await api(`/api/tables/${name}`, { headers: t.headers, rows: t.rows.map((r) => [...r]) }, "PUT");
      state.db.dirty.delete(name);
      t.rows.forEach((r) => delete r._new);
    } catch (e) { LoreShell.toast(`${name} 儲存失敗：${e.message}`, { err: true }); }
  }
  try { state.profile = await api("/api/profile"); } catch {}
  showTable(state.db.name);
  const n = Object.values(state.db.issues).flat().length;
  LoreShell.toast(n ? `已儲存，有 ${n} 筆格式問題` : "已儲存");
  refreshGit();
}

// decompose
async function decompose() {
  const text = $("#dcText").value.trim();
  if (!text) { $("#dcText").focus(); return; }
  const out = $("#dcOut");
  const btn = $("#dcRun");
  btn.disabled = true; btn.textContent = "拆解中";
  out.innerHTML = "";
  try {
    const p = await api("/api/decompose", { text, section: $("#dcSection").value, engine: chosenEngine() });
    renderProposals(p);
  } catch (e) {
    out.append(el("p", "note", e.message));
  } finally { btn.disabled = false; btn.textContent = "拆解"; }
}

function renderProposals(p) {
  const out = $("#dcOut");
  out.innerHTML = "";
  const groups = [
    ["phrases.csv", "句型", p.phrases, (x) => [`${x.section} · ${x.function} · ${x.position}`, x.template, x.example]],
    ["expressions.csv", "片語", p.expressions, (x) => [`${x.kind}${x.section ? " · " + x.section : ""}`, x.text, x.usage]],
  ];
  const picks = [];
  groups.forEach(([name, label, items, show]) => {
    if (!items.length) return;
    const head = el("div", "prop-head"); head.append(label, el("span", "c", String(items.length)));
    const ul = el("ul", "prop");
    items.forEach((x) => {
      const li = el("li");
      const cb = el("input"); cb.type = "checkbox"; cb.checked = true;
      const [meta, main, sub] = show(x);
      const body = el("div");
      const t = el("div", "t"); t.append(name === "phrases.csv" ? slotted(main) : main);
      body.append(el("div", "meta", meta), t);
      if (sub) body.append(el("div", "u", sub));
      li.append(cb, body);
      ul.append(li);
      picks.push([cb, name, x]);
    });
    out.append(head, ul);
  });
  const add = el("button", "primary small", "加入勾選項目");
  add.style.marginTop = "8px";
  add.onclick = () => {
    let n = 0;
    picks.filter(([cb]) => cb.checked).forEach(([, name, x]) => {
      if (name === "phrases.csv") addRow(name, { section: x.section, function: x.function, position: x.position, template: x.template, example: x.example, tags: (x.tags ?? []).join(";") });
      else addRow(name, { kind: x.kind, text: x.text, usage: x.usage, section: x.section, example: x.example });
      n++;
    });
    out.innerHTML = "";
    out.append(el("p", "note", `已加入 ${n} 筆，記得儲存`));
    showTable(state.db.name);
  };
  out.append(add);
}

/** P1-6: Click a \ref in body prose (e.g. Fig. 1 / Table 1) to jump to its target and flash it. */
function jumpToLabel(key) {
  if (!key || !state.paper) return;
  const escaped = key.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const labRe = new RegExp(`\\\\label\\s*\\{\\s*${escaped}\\s*\\}`);
  if (labRe.test(state.paper.front ?? "")) {
    PCLazy.jump(document.getElementById("front"), { block: "start", behavior: "smooth", highlight: true });
    return;
  }
  const secs = sections();
  for (let si = 0; si < secs.length; si++) {
    const sec = secs[si];
    if (labRe.test(sec.tail ?? "")) {
      PCLazy.jump(document.getElementById(`sec-${si}`), { block: "start", behavior: "smooth", highlight: true });
      return;
    }
    for (let pi = 0; pi < sec.paragraphs.length; pi++) {
      if (labRe.test(sec.paragraphs[pi])) {
        const p = paraEl(si, pi);
        if (!p) return;
        select(si, pi);
        PCLazy.jump(p, { block: "center", behavior: "smooth", highlight: true });
        return;
      }
    }
  }
  const node = [...document.querySelectorAll("#paper .pc-num[data-key], #paper .pc-lab[data-key]")].find((n) => n.dataset.key === key);
  if (node) {
    const p = node.closest("#paper > .para");
    if (p) select(+p.dataset.s, +p.dataset.p);
    PCLazy.jump(p ?? node, { block: "center", behavior: "smooth", highlight: true });
  }
}

// ── Wiring ─────────────────────────────────────────────
function wire() {
  $("#paper").addEventListener("click", (e) => {
    const ref = e.target.closest?.(".ref:not(.missing)");
    if (!ref || ref.closest("textarea")) return;
    const sel = window.getSelection?.();
    if (sel && !sel.isCollapsed) return;
    const key = ref.dataset.refKey || ref.title;
    if (!key) return;
    e.stopPropagation();
    jumpToLabel(key);
  });
  PCGap.wire(); // ＋ between paragraphs (editor.js)
  document.querySelectorAll(".block .toggle").forEach((t) => {
    t.onclick = () => {
      const b = t.closest(".block");
      const open = b.dataset.open !== "true";
      b.dataset.open = String(open);
      t.textContent = open ? "−" : "+";
    };
  });

  document.addEventListener("click", (e) => {
    // a control that replaced itself (a menu turning into a form) is not "outside"
    if (!e.target.isConnected) return;
    if (!e.target.closest("#fileMenu, #actFile, [data-opens-menu], .menu, .ask")) $("#fileMenu").hidden = true;
    if (!e.target.closest("#exportPop, #actExport, .menu") && !PCExport.busy) PCExport.close();
  });
  document.addEventListener("keydown", (e) => {
    // Ctrl+P: export PDF for LaTeX or Word (no-op for TXT).
    if ((e.ctrlKey || e.metaKey) && e.key === "p") {
      e.preventDefault();
      if (document.querySelector("dialog[open]")) return;
      if (window.PCTxtView?.isOpen()) return;
      if (window.PCDocxView?.isOpen()) { PCDocxView.exportPdf(); return; }
      PCExport.run("pdf");
      return;
    }
    // Esc closes the paper menu's forms and the export panel; open windows close themselves.
    if (e.key !== "Escape" || document.querySelector("dialog[open]")) return;
    $("#fileMenu").hidden = true; PCExport.close();
  });

  PCZoom.init();
  window.PCLineNumbers?.init?.();
  PCNew.wire();
  wireWindows();

  document.querySelectorAll(".seg").forEach((s) => {
    s.querySelectorAll("button").forEach((b) => {
      b.onclick = () => s.querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
    });
  });
  document.querySelectorAll("#lookPaper button").forEach((b) => b.addEventListener("click", () => { store.set("pc.dim", b.dataset.v === "dim"); applyTheme(); }));
  $("#generate").onclick = compose;
  $("#points").onkeydown = (e) => { if ((e.key === "Enter" && !e.isComposing) && (e.ctrlKey || e.metaKey)) compose(); };

  let dbFilterTimer = null;
  $("#dbFilter").oninput = () => {
    clearTimeout(dbFilterTimer);
    dbFilterTimer = setTimeout(applyFilter, 150);
  };
  $("#dbSection").onchange = applyFilter;
  $("#dbAdd").onclick = () => {
    const sec = $("#dbSection").value;
    addRow(state.db.name, sec ? { section: sec } : {});
    const t = state.db.tables[state.db.name];
    const matches = matchedRows(t);
    state.db.page = Math.max(1, Math.ceil(matches.length / DB_PAGE_SIZE));
    showTable(state.db.name, { keepPage: true });
    const rows = document.querySelectorAll("#dbGrid tbody tr");
    const last = rows[rows.length - 1];
    const emptyCell = [...(last?.querySelectorAll(".cell") ?? [])].find((c) => !(c.value ?? c.textContent).trim());
    emptyCell?.focus();
  };
  $("#dbSave").onclick = saveDb;
  $("#dcRun").onclick = decompose;
}

async function boot() {
  // the shell's parts come from scripts after this one (review.js, setup.js)
  if (document.readyState === "loading") await new Promise((ok) => document.addEventListener("DOMContentLoaded", ok, { once: true }));
  PCFrame.mount();
  // formulas and figures are drawn near the view: the page (held in place
  // while they are drawn above it) and the navigator's open items
  PCLazy.attach($("#paper"), $("#pageArea"), (c) => c.children, true);
  PCLazy.attach($("#nav"), $("aside.left"), (c) => c.querySelectorAll("button"), false);
  $("#navOpenAll").onclick = () => setAllNav(true);
  $("#navCloseAll").onclick = () => setAllNav(false);
  PCWrite.build();
  window.PCFigures?.mountToolbarButton?.();
  paintIcons();
  applyTheme();
  PCHome.wire(); // before wire(): Esc on the start screen sees the menu still open
  wire();
  try { state.workspace = await api("/api/workspace"); } catch {}
  // Bring in work from other devices before showing anything.
  try {
    const r = await api("/api/git/pull", {});
    if (r?.pulled) LoreShell.toast("已從遠端更新");
  } catch (e) { LoreShell.toast(e.message, { err: true, ms: 8000 }); }
  await store.load();
  applyTheme();
  PCZoom.restore();
  window.PCLineNumbers?.restore?.();
  await refreshGit();
  try {
    state.profile = await api("/api/profile");
    state.ruleText = await api("/api/profile/rules");
    // The writing database's name sits in its window; a demo workspace
    // (none of the user's own connected yet) marks the gear.
    const pn = $("#profileName");
    pn.textContent = state.profile.error ? "資料庫讀取失敗" : state.profile.demo ? "示範資料" : state.profile.name;
    pn.title = state.profile.error ?? state.profile.path;
    pn.classList.toggle("warn", !!state.profile.error || state.profile.demo || state.profile.issues.length > 0);
    if (state.profile.issues.length) pn.title += "\n" + state.profile.issues.map((x) => `${x.file}:${x.line} ${x.column ?? ""} ${x.message}`).join("\n");
    markSettings();
    state.profile.functions.forEach((f) => $("#cFunction").append(new Option(f.replace(/_/g, " "), f)));
  } catch {
    LoreShell.toast("伺服器未啟動", { err: true, ms: 8000 });
  }
  // the app opens on the start screen; a paper opens from there
  render();
  PCHome.show(1);
  await loadEngines();
  pollAgyReconnect();
  // setup.js loads after this file; by now it is defined.
  Setup.wire();
  await Setup.maybeOpen();
  // a file Finder handed to the desktop app (Open With): ?open=<path>
  const opening = new URLSearchParams(location.search).get("open");
  if (opening) {
    history.replaceState(null, "", location.pathname);
    await PCOpen.path(opening);
  }
  PCOpen.watch();
  // A local model may still be starting in the background.
  setTimeout(loadEngines, 15000);
}

boot();
