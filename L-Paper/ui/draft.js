// 討論草稿: build a paper draft through a conversation.
//   1 主題      key value, the "interesting" hypothesis, the lens
//   2 實驗記錄  upload records → experiments and a timeline (the plan starts when it is read)
//   3 對話      one question at a time. The plan (question groups and their items) is the
//               list on the left: progress, jump, delete, add. The record's own answers are
//               confirmed with one click; the likely next answers are asked ahead (server)
//   4 主張      claim register: every claim once, with its home section
//   5 校正      narrative chain and suggestions (accept / reject)
//   ★ 版型      the journal template, up to 3 suggested; 稍後 keeps the plain
//               article. Changing it re-lays main.tex; the sections keep every word
//   6 大綱      paragraph-level outline, revised section by section
//   7 草稿      drafted through the phrase bank, section by section
//   8 審稿      reviewer pass; questions go back to the conversation
// Every step runs on Claude when it is available, else on the local model;
// the engine that ran shows next to the step's button (engineTag). Each
// step's explanation sits behind a 「?」 next to its heading (hq).
// Everything is saved in the paper folder (draft/), so it can be resumed.
// 重新開始 moves draft/ to draft/archive/<time>/; 從這步重來 (on a finished
// step) clears what the later steps produced, after a copy in the archive.
const PCDraft = (() => {
  // The one path: topic and record feed the skeleton, where the paper is laid out, asked about and
  // written; the abstract comes from the written text, then the audit and later revisions. (The
  // interview, claim register, order check, outline and section drafts it replaced are not steps.)
  // IME: WebKit (the desktop app) ends the composition before the Enter that picks a candidate, so that
  // keydown has isComposing false; keyCode 229 or a composition that ended a moment ago still mark it
  let imeEnd = 0;
  document.addEventListener("compositionend", () => (imeEnd = performance.now()), true);
  const composing = (e) => e.isComposing || e.keyCode === 229 || performance.now() - imeEnd < 80;
  const STEPS = [
    ["topic", "1", "主題"],
    ["record", "2", "實驗記錄"],
    ["skeleton", "3", "骨架"],
    ["abstract", "4", "摘要"],
    ["audit", "5", "審稿"],
    ["revise", "6", "修訂"],
  ];
  const SECTIONS = ["Introduction", "Methods", "Results", "Discussion", "Conclusion"];
  const SEC_ZH = { Introduction: "前言", Methods: "方法", Results: "結果", Discussion: "討論", Conclusion: "結論", Abstract: "摘要" };
  const REV_ZH = { open: "討論中", planned: "有修改方案", done: "完成", dropped: "放棄" };
  const DIR_ZH = { matches: "符合預期", contradicts: "與預期相反", unsure: "不確定" };
  const ACT_ZH = { "replace-text": "改摘要", "insert-after": "插在這段之後", "insert-before": "插在這段之前", replace: "取代這段", append: "加在章節最後" };
  const STATUS_ZH = { pending: "未開始", active: "進行中", done: "完成", skipped: "略過" };
  let D = null;
  /** The step a session phase shows (題組 is part of 對話). */
  const stepOf = (phase) => Math.max(0, STEPS.findIndex(([k]) => k === phase));
  const hasSkeleton = () => (sess().skeleton?.sections?.length ?? 0) > 0;
  const written = () => (sess().skeleton?.sections ?? []).some((s) => s.blocks.some((b) => b.paras.some((p) => (p.text ?? "").trim())));
  const structured = () => sess().records.some((r) => /\.lore\.json$/i.test(r.file));
  const recordRead = () => sess().experiments.length > 0 || !!sess().record_summary;
  // 公版紀錄 built (or being built) but not confirmed: nothing is planned in words or written yet
  const cardWaits = () => { const rc = sess().record_card; return !!rc && (rc.running || ((rc.cards?.length || rc.entries?.length) && !rc.confirmed)); };
  const cardActions = () => ({
    again: () => run("整理公版紀錄", () => call("/card", modelBody("record")), true),
    accept: (body) => run("確認公版紀錄", () => call("/card/confirm", body?.force ? { force: true } : undefined), true),
    save: (body) => run("儲存公版紀錄", () => call("/card", body, "PUT"), true),
  });
  /** Where a session opens: audit and revision where they were, everything between at the skeleton
   *  once the record is read (a session from the replaced flow lands there too). */
  function landing() {
    const ph = sess().phase;
    if (ph === "audit" || ph === "revise") return stepIdx(ph);
    if (hasSkeleton() || recordRead()) return stepIdx("skeleton");
    return ph === "topic" && !sess().records.length ? 0 : stepIdx("record");
  }
  const doneStep = (k) => ({ topic: !!(D.data.key_value ?? "").trim(), record: recordRead(), skeleton: written(), abstract: sess().drafts.some((d) => d.section === "Abstract"), audit: sess().audit.length > 0 })[k] ?? false;
  const stepIdx = (k) => STEPS.findIndex(([x]) => x === k);

  const base = () => `/api/papers/${encodeURIComponent(D.name)}/draft`;
  const withChapter = (url) => {
    if (!D?.chapter) return url;
    return `${url}${url.includes("?") ? "&" : "?"}chapter=${encodeURIComponent(D.chapter)}`;
  };
  const sess = () => D.data.session;
  const lens = () => D.data.lens;

  function renderChapterBadge() {
    const hd = document.querySelector("#dlgDraft .dlg-head");
    if (!hd) return;
    let badge = hd.querySelector("#dfChapterBadge");
    if (!badge) {
      badge = el("span", "df-chapter-badge");
      badge.id = "dfChapterBadge";
      const h2 = hd.querySelector("h2");
      if (h2) h2.after(badge);
      else hd.prepend(badge);
    }
    if (!D?.chapter) {
      badge.hidden = true;
      badge.textContent = "";
      return;
    }
    const info = D.data?.chapter_info ?? D.chapterMeta ?? {};
    const idx = info.index ?? D.chapterMeta?.chapterIndex;
    const title = info.title ?? D.chapterMeta?.chapterTitle ?? D.chapter;
    badge.textContent = idx ? `第 ${idx} 章：${title}` : `章節：${title}`;
    badge.title = info.goal ? `${title} — ${info.goal}` : title;
    badge.hidden = false;
  }

  const STEP_META = {
    record:   { label: "整理實驗記錄", task: "pc-draft-record",      def: "Gemini 4 Neon (Medium) → Opus" },
    figures:  { label: "圖表規劃",     task: "pc-draft-figures",     def: "Gemini 4 Hydrogen (Medium) → Sonnet" },
    skeleton: { label: "排骨架",       task: "pc-draft-skeleton",    def: "Gemini 4 Hydrogen (High) → Sonnet" },
    fill:     { label: "要點回填",     task: "pc-draft-fill",        def: "Gemini 4 Hydrogen (Low) → Haiku" },
    write:    { label: "寫文字",       task: "pc-compose-paragraph", def: "Sonnet → Gemini 4 Hydrogen (Medium)" },
    abstract: { label: "生成摘要",     task: "pc-compose-paragraph", def: "Sonnet → Gemini 4 Hydrogen (Medium)" },
    audit:    { label: "審稿檢查",     task: "pc-draft-audit",       def: "Gemini 4 Neon (Medium) → Opus" },
    revise:   { label: "修訂方案",     task: "pc-draft-revise",      def: "Gemini 4 Hydrogen (High) → Sonnet" },
  };
  let enginesCatalog = null;
  function abstractDefault() {
    const active = typeof activeWriteInfo === "function" ? activeWriteInfo().activeRef : "";
    if (active?.startsWith("local:") || active?.startsWith("agy:gemini-")) return active;
    return "agy:gemini-4-hydrogen-medium";
  }
  function stepModel(step) {
    if (!step) return "";
    if (D?.data?.local_models_only) return "local:managed";
    const v = store.get(`pc.draftModel.${step}`, step === "abstract" ? abstractDefault() : "");
    return typeof v === "string" && v && v !== "auto" ? v : "";
  }
  const modelBody = (step) => { const m = stepModel(step); return m ? { model: m } : {}; };
  function formatEngineRef(ref, d) {
    if (!ref) return "";
    if (typeof formatModelRef === "function") return formatModelRef(ref, d);
    const i = ref.indexOf(":");
    if (i < 0) return ref;
    const kind = ref.slice(0, i), id = ref.slice(i + 1);
    if (kind === "agy") return window.LoreShell?.refShort?.(ref, d) ?? ((d?.google?.models ?? []).find((m) => m.id === id)?.label ?? id);
    if (kind.startsWith("claude")) {
      const lbl = (d?.claude?.models ?? []).find((m) => m.id === id)?.label ?? (id === "selected" ? "Claude" : id);
      return lbl.startsWith("Claude") ? lbl : `Claude ${lbl}`;
    }
    if (kind === "local") return d?.local?.label ? `本機 ${d.local.label}` : "本機模型";
    return ref;
  }
  function activeModelStep() {
    if (!D || D.step == null) return null;
    const key = STEPS[D.step]?.[0];
    if (!key || key === "topic") return null;
    if (key === "skeleton") return $("#dfModelSub")?.value || D.modelSub || "skeleton";
    return key;
  }
  function syncModelPicker() {
    const sel = $("#dfModel"), sub = $("#dfModelSub"), box = $("#dfModelBox"), lbl = $("#dfModelLabel");
    if (!sel || !box) return;
    const key = D && D.step != null ? STEPS[D.step]?.[0] : null;
    if (sub) {
      sub.hidden = key !== "skeleton";
      if (key === "skeleton" && D?.modelSub && sub.value !== D.modelSub) sub.value = D.modelSub;
    }
    const step = activeModelStep();
    sel.hidden = key === "record" && !!D.data && structured();
    if (!step) {
      sel.disabled = true;
      sel.value = "";
      if (lbl) lbl.textContent = "模型";
      box.dataset.tip = "主題步驟不使用模型";
      box.title = "主題步驟不使用模型";
      return;
    }
    if (sel.hidden) {
      sel.disabled = true;
      if (lbl) lbl.textContent = "本機驗證 · 不呼叫模型";
      box.dataset.tip = box.title = sel.title = "這份記錄不使用模型";
      return;
    }
    if (D?.data?.local_models_only) {
      sel.hidden = sel.disabled = true;
      if (lbl) lbl.textContent = "僅限本機模型";
      box.dataset.tip = box.title = "這個伺服器的寫作任務只使用受管理本機模型";
      return;
    }
    sel.disabled = false;
    const meta = STEP_META[step] ?? { label: step, task: "", def: "" };
    const tSpec = (enginesCatalog?.tasks ?? []).find((t) => t.id === meta.task);
    const defText = tSpec
      ? [tSpec.default, tSpec.fallback].filter(Boolean).map((r) => formatEngineRef(r, enginesCatalog)).filter(Boolean).join(" → ")
      : meta.def;
    const tip = `${meta.label}｜預設：${defText || "自動"}`;
    if (lbl) lbl.textContent = key === "skeleton" ? "步驟模型" : `${meta.label}模型`;
    box.dataset.tip = tip;
    box.title = tip;
    sel.title = tip;
    const saved = stepModel(step);
    if (saved && ![...sel.options].some((o) => o.value === saved)) {
      const opt = document.createElement("option");
      opt.value = saved;
      opt.textContent = formatEngineRef(saved, enginesCatalog) || saved;
      sel.append(opt);
    }
    sel.value = saved;
  }
  function renderModelOptions(d) {
    enginesCatalog = d || enginesCatalog;
    const sel = $("#dfModel");
    if (!sel) return;
    const prev = sel.value;
    sel.replaceChildren();
    const defOpt = document.createElement("option");
    defOpt.value = "";
    defOpt.textContent = "預設（自動依步驟）";
    sel.append(defOpt);
    const data = enginesCatalog;
    const agyModels = (data?.google?.available !== false ? data?.google?.models ?? [] : []).filter((m) => !/^claude/i.test(m.id));
    if (agyModels.length) {
      const grp = document.createElement("optgroup");
      grp.label = "Antigravity";
      for (const m of agyModels) {
        const o = document.createElement("option");
        o.value = `agy:${m.id}`;
        o.textContent = formatEngineRef(o.value, data);
        grp.append(o);
      }
      sel.append(grp);
    }
    const claudeModels = data?.claude?.models?.length
      ? data.claude.models
      : [{ id: "opus", label: "Opus" }, { id: "sonnet", label: "Sonnet" }, { id: "haiku", label: "Haiku" }];
    const cGrp = document.createElement("optgroup");
    cGrp.label = "Claude";
    for (const m of claudeModels) {
      const o = document.createElement("option");
      o.value = `claude:${m.id}`;
      o.textContent = `Claude ${m.label ?? m.id}`;
      cGrp.append(o);
    }
    sel.append(cGrp);
    if (data?.local?.state && data.local.state !== "missing") {
      const lGrp = document.createElement("optgroup");
      lGrp.label = "本機";
      const o = document.createElement("option");
      o.value = "local:current";
      o.textContent = data.local.label ? `本機 ${data.local.label}` : "本機模型";
      lGrp.append(o);
      sel.append(lGrp);
    }
    if (prev && [...sel.options].some((o) => o.value === prev)) sel.value = prev;
    syncModelPicker();
  }
  async function loadModelOptions() {
    let d = null;
    try {
      if (window.LoreShell?.engines?.get) d = await LoreShell.engines.get(true);
      else { const r = await fetch("/api/engines", { cache: "no-store" }); if (r.ok) d = await r.json(); }
    } catch { /* fallback to defaults */ }
    renderModelOptions(d);
  }
  document.addEventListener("lore-engines", (e) => { if ($("#dlgDraft")?.open) renderModelOptions(e.detail); });

  async function open(opts = null) {
    if (!state.paper?.name) { LoreShell.toast("先開啟一篇論文"); return; }
    const chapter = opts?.chapter ? String(opts.chapter) : null;
    const d = $("#dlgDraft");
    if (!d.open) d.showModal();
    if (!D || D.name !== state.paper.name || (D.chapter ?? null) !== chapter) {
      PCSkeleton.stop();
      D = { name: state.paper.name, chapter, chapterMeta: opts ?? null, data: null, step: null, group: null, busy: null, err: null, skShown: false, abort: null, modelSub: "skeleton" };
    } else if (opts) {
      D.chapterMeta = opts;
    }
    renderChapterBadge();
    if (!D.tableStyles) { try { D.tableStyles = await api("/api/textable/styles"); } catch { D.tableStyles = []; } }
    renderModelOptions(enginesCatalog);
    loadModelOptions();
    $("#dfModel").onchange = (e) => {
      const step = activeModelStep();
      if (step) store.set(`pc.draftModel.${step}`, e.target.value);
    };
    $("#dfModelSub").onchange = (e) => {
      if (D) D.modelSub = e.target.value;
      syncModelPicker();
    };
    d.onclose = () => {
      PCSkeleton.stop();
      const wasChapter = !!D?.chapter;
      const paperName = D?.name;
      if (D) D.skShown = false;
      if (wasChapter) {
        window.PCBookOutline?.refresh?.();
        if (paperName && state.paper?.name === paperName) openPaper(paperName);
      }
    };
    $("#dfRestart").onclick = async (e) => {
      if (!D?.data || D.busy) return;
      if (!(await LoreShell.ask(e.currentTarget, ["重新開始？", "目前的討論會移到 draft/archive/。"], [{ label: "取消", value: null }, { label: "重新開始", value: true, danger: true, primary: true }]))) return;
      run("重新開始", async () => { const v = await call("/restart"); D.step = 0; D.group = null; D.comments = null; D.draftAnswer = null; return v; });
    };
    if ((opts?.step === "record" || opts?.step === "revise") && !D.busy) D.step = stepIdx(opts.step);
    await reload();
  }

  async function reload() {
    try {
      D.data = await api(withChapter(base()));
      renderChapterBadge();
      schedulePrep();
      if (D.step == null) D.step = landing();
      D.err = null;
    } catch (e) { D.err = e.message; }
    draw();
  }

  /** Run a call that returns the new view; keep the window responsive. */
  // the button just pressed (WebKit does not focus buttons on click, so focus alone can't tell)
  let pressed = null;
  document.addEventListener("pointerdown", (e) => { pressed = { el: e.target, t: Date.now() }; }, true);
  function consumedField() {
    const byClick = pressed && Date.now() - pressed.t < 1500 ? pressed.el.closest?.("button") : null;
    const a = byClick ?? document.activeElement;
    if (!a?.closest?.("#dlgDraft")) return null;
    if (!byClick && a.matches("input, textarea") && a.dataset.typed) return a;
    const r = a.closest(".df-row");
    if (!r) return null;
    const inRow = r.querySelector("input[data-typed], textarea[data-typed]");
    if (inRow) return inRow;
    const prev = r.previousElementSibling;
    return prev?.matches?.("input[data-typed], textarea[data-typed]") ? prev : null;
  }
  // a waiting line counts its seconds, so waiting never looks like being stuck
  setInterval(() => {
    if (!D?.busy || !D.busySince) return;
    const s = Math.round((Date.now() - D.busySince) / 1000);
    if (s >= 3) document.querySelectorAll("#dlgDraft .df-busy-txt").forEach((x) => (x.dataset.t = `${s} 秒`));
  }, 1000);
  async function cancelRun() {
    if (!D) return;
    D.cancelled = true;
    D.abort?.abort();
    D.abort = null;
    D.busy = null;
    D.busySince = null;
    D.dropConsumed = false;
    document.querySelectorAll("#dlgDraft [data-consumed]").forEach((x) => delete x.dataset.consumed);
    if (D.data?.session?.figures) D.data.session.figures.running = false;
    draw();
    try { await api(withChapter(`${base()}/cancel`), {}); } catch { /* best effort */ }
    try {
      if (D && $("#dlgDraft")?.open) {
        D.data = await api(withChapter(base()));
        draw();
      }
    } catch { /* next draw */ }
  }
  async function run(label, fn, auto = false) {
    if (D.busy) return;
    // the field this action sends (the focused one, or the one in / just above the button's row) is
    // cleared after a success, kept after a failure; an automatic run (the first question asked by
    // itself after a poll) sends none
    const c = auto ? null : consumedField();
    if (c) c.dataset.consumed = "1";
    const ac = new AbortController();
    D.abort = ac;
    D.cancelled = false;
    D.busy = label; D.busySince = Date.now(); D.err = null; draw();
    let ok = false;
    try { const v = await fn(ac.signal); if (v && !ac.signal.aborted) D.data = v; ok = !ac.signal.aborted; }
    catch (e) { D.err = (e?.name === "AbortError" || ac.signal.aborted) ? null : e.message; }
    if (D.abort === ac) D.abort = null;
    D.dropConsumed = ok;
    if (!ok) document.querySelectorAll("#dlgDraft [data-consumed]").forEach((x) => delete x.dataset.consumed);
    D.busy = null; draw();
    if (!ok && D.err) $("#dfMain .df-note.bad")?.scrollIntoView({ block: "nearest" });
    schedulePrep();
  }

  /** 預想選項 are prepared in the background: look again until every group has them. */
  function schedulePrep() {
    clearTimeout(D.prepTimer);
    if (!D.data || !(sess().groups.some((g) => g.prep === "running" || g.grade === "running") || sess().figures?.running || sess().record_card?.running || D.data.planning)) return;
    D.prepTimer = setTimeout(async () => {
      if (!$("#dlgDraft").open || D.busy) { schedulePrep(); return; }
      try { D.data = await api(withChapter(base())); draw(); } catch { /* next time */ }
      schedulePrep();
    }, D.data.planning ? 1500 : 3000);
  }
  const call = (path, body, method, extra) => {
    const ex = extra?.signal ? extra : D?.abort ? { ...(extra ?? {}), signal: D.abort.signal } : extra;
    return api(withChapter(base() + path), body ?? {}, method, ex);
  };
  // what was done in the skeleton (text written, placed) is read again when its page is left
  const go = (i) => { const left = STEPS[D.step]?.[0] === "skeleton" && i !== D.step; D.step = i; D.err = null; if (left) reload(); else draw(); };

  // ── names from the lens ──────────────────────────────
  const levelName = (d) => { const l = lens().scale.levels[d]; return l ? `${l.id} ${l.label}` : `${d}`; };
  const modeName = (m) => lens().modes.find((x) => x.id === m)?.label ?? m;
  const flagName = (f) => lens().flags.find((x) => x.id === f)?.label ?? f;
  function missingText(m) {
    if (m.kind === "mode") return "待分類";
    if (m.kind === "depth") return `需到 ${levelName(m.what)}`;
    if (m.kind === "flag") return `需要「${flagName(m.what)}」`;
    if (m.kind === "number") return "需要數字";
    if (m.kind === "explain") return "待說明";
    return m.kind;
  }

  // ── references ───────────────────────────────────────
  const refOf = (key) => D.data.material?.refs.find((r) => r.key === key);
  function openDoi(doi) { api("/api/open-link", { doi }).catch((e) => LoreShell.toast(e.message, { err: true })); }
  /** A reference as a chip: key, short title, DOI link when there is one. */
  function refChip(key) {
    const r = refOf(key);
    const c = el("span", "df-ref");
    c.append(el("b", "", key));
    if (r?.title) c.append(el("span", "", ` ${r.title.length > 60 ? r.title.slice(0, 58) + "…" : r.title}${r.year ? ` (${r.year})` : ""}`));
    if (r?.doi) { const a = el("button", "df-doi", "DOI"); a.title = `https://doi.org/${r.doi}`; a.onclick = () => openDoi(r.doi); c.append(a); }
    return c;
  }
  /** This paper's importer. It keeps reading after the author leaves the step: the head shows how far
   *  it is, and the steps that cite (大綱 onward) wait for it. */
  function refImporter() {
    const d = D;
    return (d.refImporter ??= PCRefs.importer({
      paper: () => d.name,
      onChange: () => { if (D === d) refsProgress(); },
      // a run in flight brings its own view; typed fields survive the redraw
      onDone: () => { if (D === d && !d.busy) reload(); },
    }));
  }
  const refsLeft = () => D?.refImporter?.progress() ?? null;
  const CITING = ["skeleton", "abstract", "audit", "revise"];
  function progressBar(p) {
    const bar = el("div", "progress");
    const fill = el("i");
    fill.style.width = p.total ? `${Math.round((p.done / p.total) * 100)}%` : "0";
    bar.append(fill);
    return bar;
  }
  const refsCount = (p) => (p.total ? `文獻 ${p.done} / ${p.total}` : "文獻…");
  /** The head's chip while papers are being read; the waiting step follows along. */
  function refsChip() {
    const chip = $("#dfRefs"), p = refsLeft();
    chip.hidden = !p;
    if (!p) return;
    chip.replaceChildren(el("span", "", refsCount(p)), progressBar(p));
    chip.onclick = () => { D.refsOpen = true; go(0); };
  }
  function refsProgress() {
    refsChip();
    if (!D.data || D.step == null) return;
    const p = refsLeft();
    const gate = $("#dfMain .df-gate");
    if (gate && p) gate.replaceChildren(el("b", "", refsCount(p)), progressBar(p));
    else if (!!gate !== (!!p && CITING.includes(STEPS[D.step]?.[0]))) draw();
  }
  function refsPanel(main) {
    const refs = D.data.material?.refs ?? [];
    main.append(h(`本篇文獻（${refs.length}）`));
    const r = row(btn("本篇文獻", () => openWindow("dlgPaperRefs"), "ghost"), btn(D.refsOpen ? "收起貼上" : "貼上要引用的文章", () => { D.refsOpen = !D.refsOpen; draw(); }, "ghost"), btn("重新讀取", () => reload(), "ghost"));
    main.append(r);
    if (D.refsOpen) {
      // the old new-paper wizard's 文獻 step: each paper checked and filed,
      // the note on it kept as its purpose in this paper
      main.append(refImporter().el);
    }
    if (!refs.length) return;
    const ul = el("ul", "df-reflist");
    refs.forEach((x) => {
      const li = el("li");
      li.append(refChip(x.key));
      const meta = [x.tags.join("、"), x.purpose].filter(Boolean).join("　");
      if (meta) li.append(el("div", "df-note", meta));
      ul.append(li);
    });
    main.append(ul);
  }

  // ── frame ────────────────────────────────────────────
  /** What the author typed (and not yet saved) and which folds are open survive a redraw (a poll,
   * another save). Only fields he typed in are kept, only back into the same field (same label,
   * same order, same value as when it was drawn), and the field a successful action consumed is
   * left as the new draw has it. */
  const FIELDS = "input:not([type=file]):not([type=checkbox]):not([type=radio]), textarea, details";
  document.addEventListener("input", (e) => {
    if (!e.isTrusted || !e.target.closest?.("#dlgDraft")) return;
    e.target.dataset.typed = "1";
    if (D) D.lastTypedEl = e.target;
  }, true);
  function fieldKeys(root) {
    const seen = {};
    return [...root.querySelectorAll(FIELDS)].map((x) => {
      const label = x.tagName === "DETAILS" ? `d:${x.querySelector("summary")?.textContent.replace(/（[^）]*）.*$/, "") ?? ""}` : `${x.tagName}:${x.getAttribute("aria-label") || x.placeholder || x.closest("label")?.textContent || ""}`;
      const k = `${D.step}|${label}`;
      seen[k] = (seen[k] ?? 0) + 1;
      return [`${k}#${seen[k]}`, x];
    });
  }
  function keepTyping(main, side) {
    const snap = new Map();
    let focus = null;
    for (const root of [main, side]) for (const [k, x] of fieldKeys(root)) {
      if (x.tagName === "DETAILS") snap.set(k, { open: x.open });
      else if (x.dataset.typed && !(D.dropConsumed && x.dataset.consumed)) snap.set(k, { value: x.value, orig: x.dataset.orig ?? "", consumed: !!x.dataset.consumed });
      if (x === document.activeElement && !(D.dropConsumed && x.dataset.consumed)) focus = { k, start: x.selectionStart, end: x.selectionEnd };
    }
    return () => {
      for (const root of [main, side]) for (const [k, x] of fieldKeys(root)) {
        const s = snap.get(k);
        if (s && "open" in s) x.open = s.open;
        else if (s && "value" in s && (x.dataset.orig ?? "") === s.orig) {
          x.value = s.value; x.dataset.typed = "1";
          if (s.consumed && D.busy) x.dataset.consumed = "1";
          x.dispatchEvent(new Event("input"));
        }
        if (focus?.k === k && x.focus) { x.focus(); try { x.setSelectionRange(focus.start, focus.end); } catch { /* not a text field */ } }
      }
    };
  }
  /** Each field remembers the value it was drawn with. */
  function markDrawn(main, side) {
    for (const root of [main, side]) for (const x of root.querySelectorAll(FIELDS)) if (x.tagName !== "DETAILS") x.dataset.orig = x.value;
  }

  function busyBar(text) {
    const box = el("div", "df-busy");
    box.append(el("span", "df-busy-txt", text));
    const stopBtn = el("button", "ghost small df-stop", "停止");
    stopBtn.type = "button";
    stopBtn.onclick = () => cancelRun();
    box.append(stopBtn);
    return box;
  }
  function draw() {
    if (!D) return;
    syncModelPicker();
    const main = $("#dfMain"), side = $("#dfSide"), steps = $("#dfSteps");
    const restore = D.drawnStep === D.step ? keepTyping(main, side) : null;
    D.drawnStep = D.step;
    try { drawInner(main, side, steps); markDrawn(main, side); } finally { restore?.(); D.dropConsumed = false; }
  }
  function drawInner(main, side, steps) {
    main.innerHTML = ""; side.innerHTML = ""; steps.innerHTML = "";
    if (!D.data) { $("#dfSk").hidden = true; main.hidden = false; main.append(el("p", "df-note bad", D.err ?? "載入中…")); return; }
    STEPS.forEach(([k, n, label], i) => {
      const li = el("li");
      const b = el("button");
      b.append(el("span", "c", n), el("span", "", label));
      b.setAttribute("aria-current", String(i === D.step));
      if (doneStep(k)) b.classList.add("done");
      b.onclick = () => go(i);
      li.append(b);
      steps.append(li);
    });
    const key = STEPS[D.step][0];
    // the skeleton is the step's page itself: it lives beside #dfMain (which every draw empties) and is
    // shown in its place, unless something has to happen first (the notice then takes the page)
    const sk = $("#dfSk");
    const showSk = (on) => {
      sk.hidden = !on; main.hidden = on;
      if (on && !D.skShown) PCSkeleton.mount(sk, { call: (path, body, extra) => api(withChapter(`${base()}/skeleton${path}`), body, undefined, extra) });
      if (!on && D.skShown) PCSkeleton.stop();
      D.skShown = on;
    };
    const gated = !!refsLeft() && CITING.includes(key);
    // the skeleton needs the record read (or to exist already); until then its page says what to do
    // a record read before the figure plan was tied to it: plan the figures once, here
    if (key === "skeleton" && recordRead() && !structured() && !sess().defer_record_jobs && !hasSkeleton() && !sess().figures && !D.figAsked && !D.busy && !D.err && !D.cancelled) {
      D.figAsked = true;
      queueMicrotask(() => run("規劃圖表", () => call("/figures", modelBody("figures")), true));
    }
    // then the record card, once, from the record and that plan
    const figs = sess().figures;
    if ((key === "record" || key === "skeleton") && recordRead() && !structured() && !sess().defer_record_jobs && !hasSkeleton() && figs && !figs.running && !figs.failed && !sess().record_card && !D.cardAsked && !D.busy && !D.err && !D.cancelled) {
      D.cardAsked = true;
      queueMicrotask(cardActions().again);
    }
    const figuring = !!sess().figures?.running && !hasSkeleton();
    const skReady = key === "skeleton" && !gated && !D.busy && !D.err && !figuring && !cardWaits() && (hasSkeleton() || recordRead());
    refsChip();
    showSk(skReady);
    if (skReady) { $("#dlgDraft").classList.remove("with-side"); return; }
    if (D.busy) main.append(busyBar(`${D.busy}…`));
    if (D.err) main.append(el("div", "df-note bad", D.err));
    if (gated) {
      const p = refsLeft(), gate = el("div", "df-gate");
      gate.append(el("b", "", refsCount(p)), progressBar(p));
      main.append(gate);
      return;
    }
    // records that were added but never read: every later step would work from nothing, so it says so
    if (D.step > stepIdx("record") && sess().records.length && !recordRead() && !D.busy)
      main.append(row(note(`${sess().records.length} 份實驗記錄還沒整理`, "warn"), btn("整理實驗記錄", () => run("整理實驗記錄", () => call("/record", modelBody("record"))))));
    if (key === "skeleton") {
      // 素材 lists the figure plan: wait for it, so the first list is the whole one
      if (figuring) { main.append(busyBar("規劃圖表…")); schedulePrep(); return; }
      if (cardWaits() && !D.busy) { main.append(row(note("公版紀錄還沒確認"), btn("看公版紀錄", () => go(stepIdx("record"))))); schedulePrep(); return; }
      if (!sess().records.length && !D.busy) main.append(row(note("骨架從實驗記錄排出來"), btn("上傳實驗記錄", () => go(stepIdx("record")))));
      return;
    }
    ({ topic, record, abstract: abstractStep, audit, revise })[key](main, side);
    $("#dlgDraft").classList.toggle("with-side", side.childElementCount > 0);
  }

  const h = (text) => el("h3", "df-h", text);
  /** A heading with its explanation behind a 「?」 (the app's help tip). */
  function hq(text, help) {
    const t = h(text);
    const q = el("button", "help", "?");
    q.dataset.tip = help;
    q.setAttribute("aria-label", "說明");
    t.append(q);
    return t;
  }
  /** Which engine produced a result, in a few characters (why, on hover). */
  function engineTag(label, why) {
    if (!label) return document.createTextNode("");
    const t = el("span", `df-engine${label.startsWith("本機") ? " local" : ""}`, label);
    t.title = label === "本機匯入" ? why : why ? `改用${label}：${why}` : `由 ${label} 產生`;
    return t;
  }
  const stepTag = (k) => engineTag(sess().engines?.[k]?.label, sess().engines?.[k]?.note);
  const note = (text, cls = "") => el("p", `df-note ${cls}`, text);
  function btn(label, onclick, cls = "primary small") {
    const b = el("button", cls, label);
    b.onclick = onclick;
    b.disabled = !!D.busy;
    return b;
  }
  function row(...kids) { const r = el("div", "df-row"); r.append(...kids); return r; }
  function input(value, placeholder, tag = "input") {
    const i = el(tag, "np-input");
    i.value = value ?? "";
    if (placeholder) i.placeholder = placeholder;
    if (tag === "textarea") i.rows = 2;
    return i;
  }
  const avail0 = () => lens().available.length > 0;
  const nextBtn = (label) => btn(label ?? "下一步", () => go(D.step + 1), "ghost");

  // ── 1 主題 ───────────────────────────────────────────
  function topic(main) {
    const kvHead = el("div", "np-label");
    kvHead.append(el("span", "", "Key value"));
    const count = el("span", "np-count");
    kvHead.append(count);
    const kv = input(D.data.key_value, "這篇論文通篇要強調的一件事，例如：提升髖部骨折判讀的可解釋性");
    kv.classList.add("kv");
    const recount = () => { const [n, max, unit] = PCNew.kvLength(kv.value); count.textContent = `${n} / ${max} ${unit}`; count.classList.toggle("bad", n > max); };
    kv.oninput = recount;
    recount();
    main.append(kvHead, kv);
    PCNew.kvCheck(kv);
    // the journal first: plan, 預想選項, outline and 審稿 follow its habits (期刊寫法)
    const jHead = hq("投稿期刊", "骨架、文字與審稿都照這本期刊的寫法與投稿要求。按「儲存，下一步」才套用。");
    main.append(jHead);
    const current = D.data.journal ?? "";
    D.pickJournal ??= current;
    const jbox = el("div", "df-journal");
    const showList = () => {
      // a pick folds the list to one line with the journal's 期刊寫法 under it
      jbox.replaceChildren(PCNew.templateList({ tpls: D.tpls ?? [], selected: D.pickJournal, suggested: [], journalsOnly: true, paper: D.name, onPick: (v) => { D.pickJournal = v; D.journalOpen = false; setTimeout(showChosen); } }));
    };
    const showChosen = () => {
      const t = (D.tpls ?? []).find((x) => x.id === D.pickJournal);
      const r = row(el("b", "", t ? t.name : D.pickJournal), btn("換期刊", () => { D.journalOpen = true; showList(); }, "ghost"));
      jbox.replaceChildren(r);
      if (typeof PCVenue !== "undefined" && t) jbox.append(PCVenue.panel({ template: t.id, paper: D.name }));
    };
    (async () => {
      if (!D.tpls) { try { D.tpls = (await (window.PCTemplates?.get ? window.PCTemplates.get() : api("/api/templates"))).filter((j) => j.kind !== "book"); } catch { D.tpls = []; } }
      if (D.pickJournal && !D.journalOpen) showChosen(); else showList();
    })();
    main.append(jbox);
    main.append(h("有意思的地方（假說，之後對話會再確認）"));
    const acc = input(sess().hook.reader_accepts, "同行已經承認的事實是什麼？例如：標註不確定的影像通常直接排除", "textarea");
    const tw = input(sess().hook.twist, "你加了什麼讓人意外的東西？例如：不排除，而是依品質與面積降權", "textarea");
    main.append(el("label", "np-label", "讀者已經承認"), acc, el("label", "np-label", "你的轉折"), tw);
    // the lens is still what the audit reads; choosing one belonged to the interview this flow replaced
    const sel = { value: sess().lens || lens().name };
    refsPanel(main);
    // the button is at the foot of the page: what stops the save is shown where it is
    const kvFits = () => {
      const [n, max] = PCNew.kvLength(kv.value);
      if (n <= max) return true;
      kv.scrollIntoView({ block: "center" });
      kv.focus();
      return false;
    };
    main.append(row(btn("儲存，下一步", () => kvFits() && run("儲存", async () => {
      const pick = D.pickJournal ?? "";
      if (pick !== (D.data.journal ?? "")) {
        if (sess().outline.length && !(await LoreShell.ask($("#dfMain"), ["換投稿期刊？", "章節照新期刊排，大綱要重新產生。"], [{ label: "取消", value: null }, { label: "換期刊", value: true, primary: true }]))) return null;
        await call("/template", { template: pick || null, stay: true }, "PUT");
        if (state.paper?.name === D.name) openPaper(D.name);
      }
      D.journalOpen = false;
      const v = await call("/topic", { key_value: kv.value, reader_accepts: acc.value, twist: tw.value, lens: sel.value }, "PUT");
      if (state.paper?.name === D.name && state.paper.meta) { state.paper.meta.key_value = v.key_value; renderKeyValue(); }
      D.step = 1;
      return v;
    }))));
    setTimeout(() => { if (!kv.value) kv.focus(); });
  }

  // ── 2 實驗記錄 ───────────────────────────────────────
  // A single review turn, entirely assembled from the current record. Only the
  // author's explicit confirmation writes anything. The editor never rewrites a claim here.
  function reviewRound(main, rows) {
    const experiments = sess().experiments;
    const shell = el("section", "df-round");
    const head = el("div", "df-round-head"), tabs = el("div", "df-round-tabs");
    const body = el("div", "df-round-body");
    const pick = experiments.find(x => x.id === D.reviewId) ?? experiments[0];
    const memo = D.reviewText ??= new Map();
    head.append(el("b", "", "證據走讀"), tabs);
    shell.append(head, body);
    main.append(shell);
    function select(e) {
      D.reviewId = e.id;
      const info = PCAuthorReview.evidence(sess(), e);
      const result = info.unknown ? "尚無結果" : e.result;
      experiments.forEach((item, i) => {
        rows[i].classList.toggle("df-selected", item === e);
        tabs.children[i].setAttribute("aria-pressed", String(item === e));
      });
      const path = el("div", "df-round-path");
      for (const [role, value] of [["實驗", e.title], ["變因", e.change || "未記錄"], [e.metrics || "結果", result]]) {
        const part = el("div", "");
        part.append(el("small", "", role), el("strong", "", value));
        path.append(part);
      }
      const linked = [...info.tables.map(t => t.caption), ...info.figures.map(f => f.title)];
      const prompt = info.unknown ? "結果還沒出來，現在可以先寫到哪裡？"
        : !e.purpose_sure ? "這組實驗原本想回答什麼問題？"
        : "換一組條件，這個結論還成立嗎？";
      const question = el("p", "df-round-q", prompt);
      const controls = el("div", "df-round-act"), edit = el("div", "df-round-edit");
      body.replaceChildren(path);
      if (linked.length) body.append(note("對應圖表　" + linked.join(" · ")));
      if (D.data.key_value?.trim()) body.append(note("研究主張　" + D.data.key_value.trim()));
      body.append(question, controls, edit);
      const change = (act, suggestion) => {
        const key = JSON.stringify([e, act]);
        const t = input(memo.get(key) ?? suggestion, act === "measure" ? "要補測的項目與條件" : "給這份草稿的寫法", "textarea");
        t.rows = 2;
        t.maxLength = 800;
        t.setAttribute("aria-label", "編輯決定 " + e.id);
        const save = btn(act === "measure" ? "加入待補" : "存為寫法筆記", () => {
          const decision = PCAuthorReview.decision(act, e, t.value);
          if (!decision) return;
          run("儲存決定", async () => {
            const data = await call("/decision", decision);
            memo.delete(key);
            return data;
          });
        });
        t.oninput = () => { memo.set(key, t.value); save.disabled = !t.value.trim(); };
        save.disabled ||= !t.value.trim();
        edit.replaceChildren(t, row(btn("取消", () => { memo.delete(key); edit.replaceChildren(); }, "ghost small"), save));
        t.focus();
      };
      controls.append(btn("限縮結論", () => change("note", info.unknown ? "暫時只寫測試條件，取得結果前保留結論。" : "只描述本次測試觀察到的結果，暫不推論到其他條件。"), "ghost small"),
        btn("補一組實驗", () => change("measure", ""), "ghost small"),
        btn("自己寫", () => change("note", ""), "ghost small"));
      for (const n of info.notes) body.append(note("已記下　" + n.text));
      for (const p of info.pending) body.append(note(`待補 ${p.id}　${p.what}`, "warn"));
      const owner = D;
      const compare = el("select", "np-input");
      compare.setAttribute("aria-label", "一起試寫的實驗");
      compare.append(new Option("只寫 " + e.id, ""));
      for (const other of experiments) {
        if (other !== e) compare.append(new Option("搭配 " + other.id + " · " + other.title, other.id));
      }
      const resultBox = el("div", "df-round-preview");
      resultBox.setAttribute("aria-live", "polite");
      const preview = btn("本機試寫 Results", async () => {
        const other = experiments.find(x => x.id === compare.value);
        const inputs = other ? [e, other] : [e];
        if (inputs.every(x => PCAuthorReview.evidence(sess(), x).unknown)) {
          resultBox.replaceChildren(note("請選一組已有量測值的實驗。", "warn")); return;
        }
        preview.disabled = compare.disabled = true;
        resultBox.replaceChildren(note("本機撰寫中…"));
        try {
          const data = await call("/local-preview", { experiments: inputs });
          if (D !== owner || !resultBox.isConnected) return;
          resultBox.replaceChildren(el("p", "df-text", data.text));
          for (const warning of data.warnings ?? []) resultBox.append(note(warning, "warn"));
          const copy = btn("複製段落", async () => {
            try { await navigator.clipboard.writeText(data.text); copy.textContent = "已複製"; }
            catch { LoreShell.toast("請選取文字後複製"); }
          }, "ghost small");
          resultBox.append(row(copy, note("尚未寫入，請核對數值歸屬、單位與結論。")));
        } catch (err) { resultBox.replaceChildren(note(err.message, "warn")); }
        finally { preview.disabled = compare.disabled = false; }
      }, "ghost small");
      compare.onchange = () => resultBox.replaceChildren();
      const draft = el("div", "df-round-flow");
      draft.append(compare, preview);
      body.append(draft, resultBox);
      const flow = el("div", "df-round-flow");
      const vars = el("select", "np-input");
      vars.setAttribute("aria-label", "對應文章變數");
      vars.append(new Option("使用量測名稱", ""));
      (D.reviewVars ??= api("/flow/api/notation", { doc: D.name }).then(x => x.entries ?? []).catch(() => null))
        .then(entries => {
          if (D !== owner) return;
          if (entries === null) { vars.disabled = true; flow.append(note("無法讀取符號表", "warn")); return; }
          for (const v of entries) {
            if (/^[a-zA-Z][a-zA-Z0-9_]*$/.test(v.id))
              vars.append(new Option(`${v.latex || v.id} · ${v.meaning || v.id}`, v.id));
          }
          vars.hidden = !entries.length;
        });
      const style = el("select", "np-input");
      style.setAttribute("aria-label", "流程圖外觀來源");
      style.append(new Option("預設外觀", ""));
      for (const f of D.data.material?.floats ?? []) {
        if (f.kind === "figure" && f.file) style.append(new Option("沿用外觀 · " + f.id, f.file));
      }
      style.hidden = style.options.length === 1;
      const open = btn("用這組資料畫流程圖", async () => {
        if (D !== owner || state.paper?.name !== owner.name) return;
        open.disabled = true;
        try {
          const dsl = PCAuthorReview.graph(e, vars.value, info.unknown);
          let look = {};
          if (style.value) {
            const saved = await api("/api/papers/" + encodeURIComponent(owner.name) + "/flow?file=" + encodeURIComponent(style.value));
            look = PCAuthorReview.appearance(saved.spec);
          }
          if (D !== owner || state.paper?.name !== owner.name) return;
          const out = await PCFlow.create({ dsl, look, localOnly: owner.data.local_models_only });
          if (out?.file) LoreShell.toast("已儲存 " + out.file);
        } catch (err) { LoreShell.toast(err.message, { err: true }); }
        finally { open.disabled = false; D && (D.reviewVars = null); }
      }, "ghost small");
      flow.append(vars, style, open);
      body.append(flow);
    }
    for (const e of experiments) tabs.append(btn(e.id, () => select(e), "ghost small"));
    select(pick);
  }

  function record(main) {
    main.append(hq("實驗記錄", "接受文字、CSV、JSON 或 PDF。單獨上傳 .lore.json 可直接在本機驗證，不呼叫模型。"));
    const file = el("input");
    file.type = "file"; file.multiple = true;
    file.onchange = () => run("上傳", async () => {
      let v = null;
      for (const f of file.files) {
        const r = await fetch(withChapter(`${base()}/records?file=${encodeURIComponent(f.name)}`), { method: "POST", body: f });
        if (!r.ok) throw new Error(`${f.name}：${await r.text()}`);
        v = await r.json();
      }
      return v;
    });
    // typed or pasted record text: stored as a record file like an upload
    const txt = el("textarea", "np-input df-rectext");
    txt.rows = sess().records.length ? 2 : 5;
    txt.placeholder = "直接輸入或貼上實驗紀錄";
    txt.setAttribute("aria-label", "實驗紀錄文字");
    const addText = () => {
      const v = txt.value;
      if (!v.trim()) return;
      run("加入", async () => {
        const r = await fetch(withChapter(`${base()}/records/text`), { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ text: v }) });
        if (!r.ok) throw new Error(await r.text());
        return r.json();
      });
    };
    txt.onkeydown = (e) => { if ((e.key === "Enter" && !composing(e)) && (e.metaKey || e.ctrlKey)) { e.preventDefault(); addText(); } };
    // 搜尋檔案: L-Echo finds it (through L-Shelf), each file chosen there arrives as a record
    const find = LoreFindFile.button({ purpose: "實驗紀錄", exts: ["md", "txt", "csv", "tsv", "json", "log", "pdf"], context: { paper: D.name }, onAdded: () => { if (!D.busy && $("#dlgDraft").open) reload(); } });
    const inputBox = el("section", "df-record-input");
    const schema = el("a", "df-schema", "下載筆記格式");
    schema.href = "/api/draft/record-schema";
    schema.download = "record-schema.json";
    schema.title = "給 Codex 等工具使用的 JSON Schema，輸出檔名請用 *.lore.json";
    inputBox.append(row(file, find, el("span", "df-grow"), schema), txt, row(btn("加入", addText, "ghost")));
    if (sess().records.length) {
      const more = el("details", "df-fold");
      more.append(el("summary", "", "再加入記錄"), inputBox);
      main.append(more);
    } else main.append(inputBox);
    const list = el("ul", "df-list");
    sess().records.forEach((r) => {
      const li = el("li", "", `${r.file}（${Math.ceil(r.bytes / 1024)} KB）`);
      li.append(iconButton("trash", "移除", () => run("移除", async () => {
        const x = await fetch(withChapter(`${base()}/records/${encodeURIComponent(r.file)}`), { method: "DELETE" });
        if (!x.ok) throw new Error(await x.text());
        return x.json();
      })));
      list.append(li);
    });
    if (sess().records.length) main.append(list);
    if (structured() && (!recordRead() || sess().records.length > 1)) main.append(note(sess().records.length === 1
      ? "本機驗證格式，不呼叫模型。匯入後請核對數據。"
      : "請只保留一份 .lore.json，其他記錄先移除。", sess().records.length === 1 ? "" : "warn"));
    if (recordRead()) {
      const stats = el("div", "df-record-stats");
      for (const [title, n] of [["實驗", sess().experiments.length], ["表格", sess().tables.length],
        ["待補", (sess().pending ?? []).filter(p => p.status === "waiting").length], ["衝突", sess().conflicts.length]]) {
        const value = el("span", n && (title === "衝突" || title === "待補") ? "warn" : "");
        value.append(el("b", "", String(n)), document.createTextNode(title));
        stats.append(value);
      }
      main.append(stats);
    }
    // what the record step found: folded; the conflicts stay in view
    const fold = (title, n) => { const d = el("details", "df-fold"); d.append(el("summary", "", n ? `${title}（${n}）` : title)); main.append(d); return d; };
    if (sess().record_summary) fold("摘要").append(el("p", "df-text", sess().record_summary));
    if (sess().experiments.length) {
      const expBox = fold("實驗", sess().experiments.length);
      expBox.open = sess().experiments.length <= 6;
      const t = el("table", "df-table");
      t.innerHTML = "<tr><th>#</th><th>實驗</th><th>改了什麼</th><th>結果</th><th>目的</th><th>模式</th></tr>";
      const expRows = [];
      sess().experiments.forEach((e) => {
        const tr = el("tr");
        expRows.push(tr);
        [e.id, e.title, e.change, `${e.metrics} ${e.result}`.trim(), e.purpose, e.mode ? modeName(e.mode) : "?"].forEach((x, i) => {
          const td = el("td", "", x);
          if (i === 4 && !e.purpose_sure) td.append(el("span", "df-badge warn", "待確認"));
          tr.append(td);
        });
        t.append(tr);
      });
      const wrap = el("div", "df-table-wrap");
      wrap.append(t);
      expBox.append(wrap);
      reviewRound(main, expRows);
    }
    const plans = (D.data.metric_plan ?? []).filter(p => [p.observed, p.pending, p.fields, p.auxiliary, p.review, p.suggestions].some(v => v.length));
    if (plans.length) {
      const box = fold("建議測度", plans.length);
      box.append(note("依實驗記錄整理。候選測度只供選用，加入待補後才追蹤。"));
      for (const plan of plans) {
        const { id, role, observed, pending, fields, auxiliary, review, suggestions } = plan;
        const caption = sess().tables.find(t => t.id === id)?.caption ?? sess().experiments.find(e => e.id === id)?.title;
        const title = el("strong", "", id + " · " + role);
        const line = row(title);
        if (caption) line.append(note(caption));
        box.append(line);
        for (const [label, values] of [["已有數值", observed], ["尚無數值", pending], ["待補欄位", fields], ["另列分析", auxiliary], ["請確認用途", review]]) {
          if (values.length) box.append(note(label + "　" + values.join("、")));
        }
        const choices = suggestions.filter(m => !(sess().pending ?? []).some(x => x.what === id + " · " + m));
        if (choices.length) {
          const select = el("select", "np-input");
          select.setAttribute("aria-label", id + " 候選測度");
          for (const m of choices) select.append(new Option(m, m));
          box.append(row(el("span", "df-note", "候選"), select, btn("加入待補", () => {
            const what = id + " · " + select.value;
            const items = sess().pending ?? [];
            if (!D.busy && !items.some(x => x.what === what)) savePending([...items, { id: "", what }]);
          }, "ghost")));
        }
      }
    }
    // 待補 and 加入圖表 fold away; 待補 opens when it holds something
    const pendBox = el("details", "df-fold");
    pendBox.append(el("summary", "", `待補${(sess().pending ?? []).length ? `（${sess().pending.length}）` : ""}`));
    pendingBlock(pendBox, true);
    main.append(pendBox);
    if (sess().conflicts.length) {
      main.append(h("記錄與論文對不上的數字"));
      const ul = el("ul", "df-list warn");
      sess().conflicts.forEach((c) => ul.append(el("li", "", c)));
      main.append(ul);
    }
    if (sess().thoughts.length) {
      const thBox = fold("記錄裡你的想法", sess().thoughts.length);
      const ul = el("ul", "df-thoughts");
      sess().thoughts.forEach((t) => { const li = el("li"); li.append(el("span", "df-gid", t.id), document.createTextNode(` ${t.text}`)); if (t.about.length) li.append(el("span", "df-role", t.about.join(" "))); ul.append(li); });
      thBox.append(ul);
    }
    const floatBox = el("details", "df-fold");
    floatBox.append(el("summary", "", "加入圖表"));
    main.append(floatBox);
    D.floats ??= PCNew.floats({
      paper: D.name,
      sections: (state.paper?.sections ?? []).map((x) => x.title),
      styles: D.tableStyles ?? [],
      keyValue: D.data.key_value,
      title: "",
      figuresBefore: (D.data.material?.floats ?? []).filter((f) => f.kind !== "table").length,
      onSaved: (v) => { D.data = v; D.floats = null; if (state.paper?.name) openPaper(state.paper.name); draw(); },
    });
    floatBox.append(D.floats.el);
    if (sess().tables.length) {
      const tbBox = fold("從記錄整理出的表格", sess().tables.length);
      const secs = (state.paper?.sections ?? []).map((x) => x.title);
      sess().tables.forEach((t) => {
        const card = el("div", "df-card");
        card.append(row(el("span", "df-gid", t.id), el("b", "", t.caption), t.inserted ? el("span", "df-badge flag", "已放進論文") : el("span")));
        if (t.note) card.append(note(t.note));
        card.append(holeTable(t));
        if (!t.inserted) {
          const pick = el("select", "np-input df-home");
          (secs.length ? secs : ["Results"]).forEach((x) => { const o = el("option", "", `放進 ${x}`); o.value = x; pick.append(o); });
          const res = secs.find((x) => /result/i.test(x)); if (res) pick.value = res;
          card.append(row(pick, btn("插入論文", () => run("插入表格", async () => { const v = await call(`/tables/${t.id}/insert`, { section: pick.value }); if (state.paper?.name) openPaper(state.paper.name); return v; }), "ghost")));
        }
        tbBox.append(card);
      });
    }
    const floats = D.data.material?.floats ?? [];
    if (floats.length) {
      const flBox = fold("論文裡已有的圖表", floats.length);
      const ul = el("ul", "df-list");
      floats.forEach((f) => ul.append(el("li", "", `${f.kind === "table" ? "表" : "圖"} ${f.id}（${f.section}）：${f.caption || "（沒有標題）"}`)));
      flBox.append(ul);
    }
    if (sess().timeline.length) {
      const tlBox = fold("時間線", sess().timeline.length);
      const ol = el("ol", "df-timeline");
      sess().timeline.forEach((s) => {
        const li = el("li");
        li.append(el("b", "", `T${s.step} ${s.what}`));
        if (s.observed) li.append(el("div", "", `看到：${s.observed}`));
        if (s.changed) li.append(el("div", "", `接著：${s.changed}`));
        ol.append(li);
      });
      tlBox.append(ol);
    }
    // the step's one main action, at the end: 整理 until it has run, then 下一步
    const done = sess().experiments.length > 0;
    const tidy = btn(structured() ? (done ? "重新匯入" : "本機匯入") : done ? "重新整理" : "整理實驗記錄", () => run(structured() ? "驗證格式" : "整理實驗記錄", () => call("/record", structured() ? {} : modelBody("record"))), done ? "ghost small" : "primary small");
    tidy.disabled ||= !sess().records.length || (structured() && sess().records.length !== 1);
    main.append(row(tidy, stepTag("record"), el("span", "df-grow"), ...(done ? [btn("檢視骨架素材", () => go(stepIdx("skeleton")), cardWaits() ? "ghost small" : "primary small")] : [])));
    if (done && sess().defer_record_jobs) {
      const f = sess().figures;
      const plan = btn(f?.running ? "規劃中…" : "用本機模型規劃圖表", () => run("規劃圖表", () => call("/figures", { model: "local:managed" })), "ghost small");
      plan.disabled ||= !!f?.running;
      main.append(row(plan, note("後續排骨架與撰寫會依各步驟的模型設定執行。")));
      if (f?.failed) main.append(note(f.failed, "warn"));
    }
    const rc = sess().record_card;
    if (rc || (done && !hasSkeleton() && !structured() && sess().figures && !sess().figures.running)) {
      main.append(PCRecordCard.node(rc ?? {}, cardActions()));
    } else if (sess().figures?.items?.length) {
      const items = sess().figures.items.filter(i => i.status !== "removed");
      const panel = fold("圖表與證據", items.length);
      for (const [what, kind, range] of [["圖", "figure", sess().figures.figures], ["表", "table", sess().figures.tables]]) {
        if (!range) continue;
        const count = items.filter(x => x.kind === kind).length;
        panel.append(note(`計畫 ${count} ${what}　期刊範例常見 ${range[0]}–${range[1]} ${what}`, count < range[0] || count > range[1] ? "warn" : ""));
      }
      for (const item of items) {
        const card = el("article", "df-evidence");
        card.append(el("b", "", item.title), el("p", "", item.supports));
        const links = [...new Set([...item.evidence, ...(item.pending ?? [])])];
        if (links.length) card.append(el("code", "", links.join(" · ")));
        for (const w of item.warnings ?? []) card.append(note(w, "warn"));
        panel.append(card);
      }
    }
  }


  const figKey = () => (D?.name ? `pc.draftFigs.${D.name}` : null);
  const getSavedFigs = () => { const k = figKey(); return k ? store.get(k, {}) : {}; };
  function setSavedFig(label, info) {
    const k = figKey();
    if (!k || !label) return;
    const all = getSavedFigs();
    all[label] = { ...info, v: Date.now() };
    store.set(k, all);
  }
  function floatInfo(label) {
    if (!label) return null;
    const mat = (D?.data?.material?.floats ?? []).find((f) => f.id === label);
    const plan = (D?.data?.session?.figures?.items ?? []).find((f) => f.label === label);
    const si = (D?.data?.stand_ins ?? []).find((s) => s.label === label);
    const saved = getSavedFigs()[label];
    const file = mat?.file || si?.file || saved?.file || "";
    const caption = plan?.caption || mat?.caption || si?.caption || saved?.caption || "";
    const title = plan?.title || "";
    const supports = plan?.supports || "";
    const tool = plan?.tool || "";
    if (!mat && !plan && !si && !saved) return null;
    return { label, file, caption, title, supports, tool, v: saved?.v || 0 };
  }
  async function syncPlacedFloats() {
    const saved = getSavedFigs();
    const entries = Object.entries(saved);
    if (!entries.length || !window.PCStandIn) return;
    try {
      const standIns = await PCStandIn.list();
      let replaced = 0;
      for (const s of standIns) {
        const hit = saved[s.label];
        if (!hit?.file) continue;
        await PCStandIn.replace(s.label, hit);
        replaced++;
      }
      if (replaced > 0) {
        if (state.paper?.name) openPaper(state.paper.name);
        D.data = await api(withChapter(base()));
        draw();
      }
    } catch { /* best effort */ }
  }
  async function makeFromStandIn(label, tool, existingFile) {
    try {
      if (existingFile) {
        const edited = tool === "flow" ? await window.PCFlow?.reedit?.(existingFile) : await window.PCPlot?.reedit?.(existingFile);
        if (edited) {
          setSavedFig(label, { file: existingFile, caption: floatInfo(label)?.caption ?? "" });
          if (state.paper?.name) openPaper(state.paper.name);
          if (D) D.data = await api(withChapter(base()));
          draw();
          window.PCSkeleton?.redraw?.();
          return { file: existingFile };
        }
      }
      const r = tool === "flow" ? await PCFlow.create() : await PCPlot.create();
      if (!r) return null;
      setSavedFig(label, { file: r.file, caption: r.caption ?? "" });
      const standIns = window.PCStandIn ? await PCStandIn.list() : [];
      if (standIns.some((s) => s.label === label)) {
        await PCStandIn.replace(label, r);
        LoreShell.toast(`已取代預留的 ${label}`);
        if (state.paper?.name) openPaper(state.paper.name);
      } else {
        LoreShell.toast(`已儲存圖檔 ${r.file}（${label}）`);
      }
      if (D) D.data = await api(withChapter(base()));
      draw();
      window.PCSkeleton?.redraw?.();
      return r;
    } catch (e) {
      LoreShell.toast(e.message, { err: true, ms: 6000 });
      return null;
    }
  }

  // ── 寫法筆記: how he said to write, in his words; the drafts follow them ──
  const SCOPE_ZH = [["paragraph", "這段"], ["section", "這節"], ["paper", "整篇"]];
  function writingNotes(side, end = false) {
    const ns = sess().writing_notes ?? [];
    const edit = ns.map((n) => ({ ...n }));
    const save = () => run("儲存寫法筆記", () => call("/notes", { notes: edit }, "PUT"));
    const box = el("div", "df-sidebox");
    const head = el("div", "df-dhead");
    head.append(el("h4", "", "寫法筆記"));
    if (!end) head.append(iconButton("x", "收起", () => { D.sidePanel = null; draw(); }));
    box.append(head);
    const ul = el("ul", "df-notes");
    edit.forEach((n, k) => {
      const li = el("li");
      const t = input(n.text, "", "textarea");
      t.rows = 2;
      t.setAttribute("aria-label", `寫法筆記 ${n.id}`);
      const keepT = () => { if (t.value === n.text) return; n.text = t.value; save(); };
      t.onchange = keepT;
      const sc = el("select", "np-input df-scope");
      SCOPE_ZH.forEach(([v, z]) => { const o = el("option", "", z); o.value = v; sc.append(o); });
      sc.value = n.scope;
      sc.style.cssText = "width:auto;flex:none";
      sc.onchange = () => { n.scope = sc.value; save(); };
      const keep = el("label", "df-keep");
      const cb = el("input");
      cb.type = "checkbox";
      cb.checked = !!n.keep;
      cb.disabled = !!n.kept;
      cb.onchange = () => { n.keep = cb.checked; save(); };
      keep.append(cb, document.createTextNode(n.kept ? "已存進我的寫法" : "以後也用"));
      const r = row(sc, keep);
      const mic = LoreChoices.mic(t, keepT);
      if (mic) r.append(mic);
      r.append(iconButton("trash", "刪除", () => { edit.splice(k, 1); save(); }));
      li.append(t, r);
      if (n.conflict) li.append(note("和標點規則衝突：以標點規則為準", "warn"));
      ul.append(li);
    });
    box.append(ul);
    const add = input("", "加一條寫法");
    add.setAttribute("aria-label", "加一條寫法");
    const addIt = () => { const v = add.value.trim(); if (!v) return; edit.push({ id: "", text: v, scope: "paper", group: D.group ?? "" }); save(); };
    add.onkeydown = (e) => { if (e.key === "Enter" && !composing(e)) { e.preventDefault(); addIt(); } };
    const r = row(add);
    const mic = LoreChoices.mic(add);
    if (mic) r.append(mic);
    r.append(btn("加入", addIt, "ghost small"));
    box.append(r);
    if (end || edit.some((n) => n.keep && !n.kept)) {
      const b = btn("存進我的寫法", () => run("存進我的寫法", () => call("/notes/keep")), "ghost small");
      b.disabled = !!D.busy || !edit.some((n) => n.keep && !n.kept);
      box.append(b);
    }
    side.append(box);
  }

  // ── 4 摘要 ───────────────────────────────────────────
  /** Written last, from what the skeleton's paragraphs say: one action, the text, into the paper. */
  function abstractStep(main) {
    main.append(hq("摘要", "沿用已儲存摘要的寫法，依正文更新結果與結論。按「放進論文」才會替換原文並備份。"));
    if (!written()) { main.append(row(note("先在骨架寫出文字"), btn("回到骨架", () => go(stepIdx("skeleton")), "ghost"))); return; }
    const d = sess().drafts.find((x) => x.section === "Abstract");
    const r = row(btn(d ? "重新生成" : "生成摘要", () => run("生成摘要", () => call("/compose", { section: "Abstract", engine: chosenEngine(), ...modelBody("abstract") })), d ? "ghost" : "primary small"));
    if (d?.engine) r.append(engineTag(d.engine));
    if (d) r.append(el("span", "df-note", `${d.paras.map((p) => p.text).join(" ").split(/\s+/).filter(Boolean).length} 字`), el("span", "df-grow"), d.placed ? el("span", "df-badge flag", "已放進論文") : btn("放進論文", () => putIn("Abstract")));
    main.append(r);
    (d?.paras ?? []).forEach((p) => {
      const card = el("div", "df-card");
      card.append(el("p", "df-draft", p.text));
      if (p.problems.length) card.append(note(p.problems.join("；"), "warn"));
      main.append(card);
    });
    if (d) main.append(row(nextBtn("下一步：審稿")));
  }

  /** 放進論文: one drafted section (or all) into the paper; the editor reloads. */
  function putIn(sec) {
    run("放進論文", async () => {
      const v = await call("/insert", sec ? { section: sec } : {});
      if (state.paper?.name === D.name) openPaper(D.name);
      LoreShell.toast(sec ? `${sec} 已放進論文` : "已放進論文");
      return v;
    });
  }

  // ── 8 審稿 ───────────────────────────────────────────
  const KIND_ZH = { venue: "期刊要求", citation: "引用", contradiction: "矛盾", overclaim: "宣稱過度", "missing-number": "缺數字", impossible: "數字不可能", generic: "空泛", repeat: "重複", "buried-origin": "發想埋太晚", "missing-why": "缺理由", punctuation: "標點句長" };
  function audit(main, side) {
    writingNotes(side, true);
    main.append(hq("審稿檢查", "檢查矛盾、宣稱強度、缺數字、空泛句、重複與埋掉的發想。要補的在骨架那一段的邊欄補。沒有 Claude 時由本機模型逐章審。"));
    main.append(row(btn(sess().audit.length ? "重新審稿" : "審稿", () => run("審稿中", () => call("/audit", modelBody("audit")))), stepTag("audit")));
    pendingList(main);
    sess().audit.forEach((f) => {
      const card = el("div", `df-card ${f.resolved ? "no" : ""}`);
      card.append(row(el("span", "df-badge warn", KIND_ZH[f.kind] ?? f.kind), el("span", "df-gid", f.para)));
      if (f.quote) card.append(el("blockquote", "df-quote", f.quote));
      card.append(el("p", "df-text", f.why));
      if (f.ask) card.append(note(`要問你：${f.ask}`));
      const r = row(btn(f.resolved ? "標為未處理" : "已處理", () => run("儲存", () => call("/audit", { resolved: { [f.id]: !f.resolved } }, "PUT")), "ghost"));
      if (!f.resolved && (f.para || f.ask)) {
        r.append(btn("到骨架補", () => {
          if (hasSkeleton()) {
            run("送到骨架", async () => {
              const v = await call(`/audit/${encodeURIComponent(f.id)}/ask`);
              D.step = stepIdx("skeleton");
              return v;
            });
          } else {
            go(stepIdx("skeleton"));
          }
        }, "ghost"));
      }
      card.append(r);
      main.append(card);
    });
  }

  /** Symbols the generated text uses that the notation registry lacks. */
  function newSymbols(list) {
    const box = el("div", "df-card");
    box.append(note(`對照表裡沒有這些符號：${list.join("、")}。登記後到對照表補上意思（標為「待確認」）。`, "warn"));
    box.append(row(btn("登記到對照表", () => run("登記符號", async () => {
      const v = await call("/notation/register", { symbols: list });
      if (window.PCNotation) PCNotation.open(list[0] ?? "");
      return v;
    }), "ghost")));
    return box;
  }

  // ── 待補 ─────────────────────────────────────────────
  // Results still waiting for data: marked in the record step (an experiment,
  // table cells / rows / columns), explained in the 待補項目 group, written in
  // the expected direction with marks, listed first in 審稿, filled in by 修訂.
  const pendOf = (id) => (sess().pending ?? []).find((x) => x.id === id);
  const reportOf = (id) => (D.data.pending_report ?? []).find((x) => x.id === id);
  /** A sentence of LaTeX as plain words: marks as 「…」, commands dropped, their text kept. */
  function plainTex(t) {
    return (t ?? "")
      .replace(/\\pendingdep\s*\{[^}]*\}/g, "")
      .replace(/\\pending(?:para)?\s*\{[^}]*\}\s*\{((?:[^{}]|\{[^{}]*\})*)\}/g, "［待補：$1］")
      .replace(/\\pendingcell\s*\{[^}]*\}\s*\{[^}]*\}/g, "［待補］")
      .replace(/\\(?:eq)?ref\s*\{([^}]*)\}/g, "$1")
      .replace(/\\cite[a-z]*\s*(\[[^\]]*\])?\{[^}]*\}/g, "")
      .replace(/\\[a-zA-Z]+\*?\s*/g, "").replace(/[{}]/g, "").replace(/~/g, " ").replace(/\s+/g, " ").trim();
  }
  function pendChips(ids) {
    const r = el("span", "df-pchips");
    ids.forEach((id) => { const c = el("span", "df-pchip", id); c.title = pendOf(id)?.what ?? ""; r.append(c); });
    return r;
  }
  function savePending(items, tables) {
    return run("儲存待補", () => call("/pending", { items, ...(tables ? { tables } : {}) }, "PUT"));
  }
  function pendingBlock(main, noHead) {
    const items = (sess().pending ?? []).map((x) => ({ ...x, cells: [...(x.cells ?? [])], note: { ...x.note } }));
    if (!noHead) main.append(hq("待補", "還在等資料、但論文一定要有的結果。對話會問你為什麼需要、預期什麼；草稿照預期方向寫並標出來；結果出來後在這裡「填結果」。"));
    items.forEach((it) => main.append(pendingCard(it, false, items)));
    const add = input("", "還在等的結果（例如：外部醫院的 Dice）");
    const addP = () => {
      const v = add.value.trim();
      if (!v) return;
      run("新增待補", async () => { const r = await call("/pending", { items: [...items, { id: "", what: v }] }, "PUT"); return r; });
    };
    add.onkeydown = (e) => { if (e.key === "Enter" && !composing(e)) { e.preventDefault(); addP(); } };
    main.append(row(add, btn("＋ 待補", addP, "ghost")));
  }
  /** One pending item: its fields (record step) or only its fill-in (修訂). */
  function pendingCard(it, fillOnly, all) {
    const card = el("div", `df-card df-pend ${it.status}`);
    const rep = reportOf(it.id);
    const where = rep && (rep.places.length || rep.dependents.length) ? `${rep.places.length} 處・依賴 ${rep.dependents.length} 句` : "";
    card.append(row(el("span", "df-gid", it.id), ...(fillOnly || it.status !== "waiting" ? [el("b", "", it.what)] : []), el("span", `df-badge ${it.status === "waiting" ? "warn" : "flag"}`, it.status === "waiting" ? "等資料" : `已回填${it.direction ? `・${DIR_ZH[it.direction]}` : ""}`), el("span", "df-note", where)));
    if (!fillOnly && it.status === "waiting") {
      const f = (k, ph) => { const i = input(it[k], ""); i.setAttribute("aria-label", ph); i.oninput = () => (it[k] = i.value); i.onchange = () => savePending(all); const l = el("label", "df-field"); l.append(el("span", "", ph), i); return l; };
      const exp = el("select", "np-input df-home");
      exp.append(el("option", "", "實驗：—"));
      sess().experiments.forEach((e) => { const o = el("option", "", `${e.id} ${e.title}`); o.value = e.id; exp.append(o); });
      exp.value = it.experiment ?? ""; if (!it.experiment) exp.selectedIndex = 0;
      exp.onchange = () => { it.experiment = exp.selectedIndex ? exp.value : null; savePending(all); };
      const ex = el("label", "df-field"); ex.append(el("span", "", "實驗"), exp);
      exp.options[0].textContent = "—";
      const grid = el("div", "df-pfields");
      grid.append(f("what", "量什麼"), f("waits_for", "等什麼資料"), f("expected", "預期方向"), f("due", "預計何時"), ex);
      card.append(grid);
      const tb = it.table && sess().tables.find((x) => x.id === it.table);
      const hole = (hh) => hh.row == null ? `${tb.columns[hh.col] ?? "?"} 欄` : hh.col == null ? `${tb.rows[hh.row]?.[0] ?? "?"} 列` : `${tb.rows[hh.row]?.[0] ?? "?"} / ${tb.columns[hh.col] ?? "?"}`;
      const foot = row();
      if (tb && it.cells.length) foot.append(el("span", "df-note", `${it.table}：${it.cells.map(hole).join("、")}`));
      foot.append(el("span", "df-grow"), iconButton("trash", "刪除", () => savePending(all.filter((x) => x !== it))));
      card.append(foot);
    }
    const left = rep && (rep.places.length || rep.dependents.length);
    if (it.result) card.append(note(`結果：${it.result}`));
    if (it.status === "waiting" || left) card.append(fillForm(it, rep));
    return card;
  }
  function fillForm(it, rep) {
    const box = el("details", "df-fill");
    box.append(el("summary", "", "填結果"));
    // what goes into the paper, as typed: each number mark and each table cell
    const named = [...new Set((rep?.places ?? []).filter((p) => p.kind === "number" || p.kind === "cell").map((p) => p.arg).filter(Boolean))];
    const vals = { ...(it.values ?? {}) };
    const grid = el("div", "df-fill-cells");
    // each mark gets its own value; without named marks, one result
    const res = input(it.result ?? "", "0.74");
    if (!named.length) grid.append(el("label", "", "結果"), res);
    named.forEach((c) => { const i = input(it.values?.[c] ?? ""); i.oninput = () => (vals[c] = i.value); grid.append(el("label", "", c), i); });
    box.append(grid);
    let direction = it.direction ?? null;
    const dirs = el("div", "df-seg");
    const go1 = btn("回填", () => go(direction));
    const paint = () => { dirs.querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x.dataset.v === direction))); go1.disabled = !!D.busy || !direction; };
    Object.entries(DIR_ZH).forEach(([v, label]) => { const x = el("button", "ghost", label); x.dataset.v = v; x.onclick = () => { direction = v; paint(); }; dirs.append(x); });
    paint();
    box.append(row(dirs, go1));
    const go = (direction) => run("回填", async () => {
      // with named marks each takes its own value; a blank one keeps its mark (never another field's number)
      const result = named.length ? "" : res.value;
      const v = await call(`/pending/${encodeURIComponent(it.id)}/fill`, { result, values: vals, direction });
      const r = v.session.revisions.find((x) => x.pending === it.id);
      D.step = stepIdx("revise");
      return v;
    });
    return box;
  }
  /** 待補清單: each item, where it is and what depends on it. */
  function pendingList(main) {
    const rep = (D.data.pending_report ?? []).filter((e) => e.places.length || e.dependents.length || e.status === "waiting");
    if (!rep.length) return;
    main.append(h(`待補清單（${rep.length}）`));
    rep.forEach((e) => {
      const card = el("div", "df-card df-pend");
      card.append(row(el("span", "df-gid", e.id), el("b", "", e.what || "—"), e.unknown ? el("span", "df-badge warn", "對話沒有這一項") : el("span", "df-badge", e.status === "waiting" ? "等資料" : "已回填")));
      const ul = el("ul", "df-plist");
      const at = (p) => p.file.startsWith("draft:") ? `草稿 ${p.file.slice(6)}` : `${p.section || p.file}${p.para != null ? ` ¶${p.para + 1}` : ""}`;
      // one line per paragraph: the cells of a table together, a sentence once
      const lines = [];
      [...e.places.map((p) => [p, false]), ...e.dependents.map((p) => [p, true])].forEach(([p, dep]) => {
        const key = `${at(p)}|${p.kind === "cell" ? "cell" : plainTex(p.sentence)}`;
        const was = lines.find((x) => x.key === key);
        if (was) { if (p.kind === "cell") was.cells.push(p.arg); return; }
        lines.push({ key, where: at(p), dep: dep && !e.places.some((q) => at(q) === at(p) && q.sentence === p.sentence), cells: p.kind === "cell" ? [p.arg] : [], text: plainTex(p.sentence) });
      });
      lines.forEach((x) => { const li = el("li", x.dep ? "dep" : ""); li.append(el("span", `df-badge${x.dep ? " soft" : ""}`, x.where), el("span", "", x.cells.length ? `表格：${x.cells.join("、")}` : x.text)); ul.append(li); });
      if (ul.childElementCount) card.append(ul);
      main.append(card);
    });
  }
  /** A results table; with 待補 on, a click marks a cell, a header a column, a row's label the row. */
  function holeTable(t) {
    const items = (sess().pending ?? []).filter((x) => x.status === "waiting");
    const wrap = el("div", "df-holes");
    const pick = el("select", "np-input df-home");
    pick.append(el("option", "", "標待補…"));
    items.forEach((x) => { const o = el("option", "", `${x.id} ${x.what}`); o.value = x.id; pick.append(o); });
    pick.value = D.holeItem?.[t.id] ?? ""; if (!D.holeItem?.[t.id]) pick.selectedIndex = 0;
    pick.onchange = () => { (D.holeItem ??= {})[t.id] = pick.selectedIndex ? pick.value : null; draw(); };
    const cur = D.holeItem?.[t.id];
    const itemAt = (r, c) => items.find((x) => x.table === t.id && x.cells.some((hh) => (hh.row == null || hh.row === r) && (hh.col == null || hh.col === c) && !(hh.col == null && c === 0)));
    const toggle = (hole) => {
      const all = (sess().pending ?? []).map((x) => ({ ...x, cells: [...(x.cells ?? [])] }));
      const it = all.find((x) => x.id === cur); if (!it) return;
      if (it.table !== t.id) { it.table = t.id; it.cells = []; }
      const k = it.cells.findIndex((hh) => hh.row === hole.row && hh.col === hole.col);
      if (k >= 0) it.cells.splice(k, 1); else it.cells.push(hole);
      savePending(all);
    };
    const tb = el("table", `df-table${cur ? " picking" : ""}`);
    const hr = el("tr");
    t.columns.forEach((c, ci) => { const th = el("th", "", c); if (cur && ci > 0) { th.onclick = () => toggle({ row: null, col: ci }); th.title = "整欄待補"; } hr.append(th); });
    tb.append(hr);
    t.rows.forEach((r, ri) => {
      const tr = el("tr");
      t.columns.forEach((_, ci) => {
        const x = itemAt(ri, ci);
        const td = el("td", x ? "hole" : "", x ? x.id : (r[ci] ?? ""));
        if (cur) { td.onclick = () => toggle(ci === 0 ? { row: ri, col: null } : { row: ri, col: ci }); td.title = ci === 0 ? "整列待補" : "這格待補"; }
        tr.append(td);
      });
      tb.append(tr);
    });
    const tbWrap = el("div", "df-table-wrap");
    tbWrap.append(tb);
    wrap.append(tbWrap);
    if (items.length && !t.inserted) {
      const nr = input("", "新的一列（等資料）");
      const addRow = () => {
        if (!cur || !nr.value.trim()) return;
        const tables = sess().tables.map((x) => x.id === t.id ? { ...x, rows: [...x.rows, [nr.value.trim(), ...x.columns.slice(1).map(() => "")]] } : x);
        const all = (sess().pending ?? []).map((x) => ({ ...x, cells: [...(x.cells ?? [])] }));
        const it = all.find((x) => x.id === cur);
        if (it.table !== t.id) { it.table = t.id; it.cells = []; }
        it.cells.push({ row: t.rows.length, col: null });
        savePending(all, tables);
      };
      const nc = input("", "新的一欄（等資料）");
      const addCol = () => {
        if (!cur || !nc.value.trim()) return;
        const tables = sess().tables.map((x) => x.id === t.id ? { ...x, columns: [...x.columns, nc.value.trim()], rows: x.rows.map((r) => [...r, ""]) } : x);
        const all = (sess().pending ?? []).map((x) => ({ ...x, cells: [...(x.cells ?? [])] }));
        const it = all.find((x) => x.id === cur);
        if (it.table !== t.id) { it.table = t.id; it.cells = []; }
        it.cells.push({ row: null, col: t.columns.length });
        savePending(all, tables);
      };
      wrap.prepend(row(pick, ...(cur ? [nr, btn("＋ 列", addRow, "ghost"), nc, btn("＋ 欄", addCol, "ghost")] : [])));
    }
    return wrap;
  }

  // ── 9 修訂 ───────────────────────────────────────────
  // Something has to go into the finished paper: new data after a review, a
  // figure, more citations. Each request is discussed in its own group, then
  // the model proposes paragraph-level changes the author applies one by one.
  async function libraryKeys() {
    if (D.library) return D.library;
    try { D.library = (await api("/api/refs"))?.refs ?? []; } catch { D.library = []; }
    return D.library;
  }

  function revise(main) {
    const waiting = (sess().pending ?? []).filter((x) => x.status === "waiting" || (reportOf(x.id)?.places.length ?? 0) + (reportOf(x.id)?.dependents.length ?? 0) > 0);
    if (waiting.length) {
      main.append(h(`回填（${waiting.length}）`));
      waiting.forEach((it) => main.append(pendingCard(it, true)));
    }
    main.append(hq("新增修訂", "老師或審稿人要你補什麼？補了什麼實驗、數據、圖、文獻？寫下來（放在哪裡、想怎麼寫都可以寫進去），再按「產生修改方案」。新的實驗記錄請在第 2 步上傳並重新整理；新文獻先在文獻視窗加入文獻庫。"));
    const req = input(D.revDraft ?? "", "例：審稿人要求外部驗證。我補了另一家醫院 120 張影格，Dice 0.71；想放在 Results 主表之後，並在 Discussion 提一句。", "textarea");
    req.rows = 4;
    req.oninput = () => (D.revDraft = req.value);
    const sec = el("select", "np-input df-home");
    SECTIONS.forEach((x) => { const o = el("option", "", `大概在 ${x}`); o.value = x; sec.append(o); });
    sec.value = "Results";
    const fig = el("input"); fig.type = "file"; fig.accept = ".png,.jpg,.jpeg,.pdf,.eps";
    const refBox = el("div", "df-refpick");
    const chosen = new Set();
    libraryKeys().then((lib) => {
      const inPaper = new Set((D.data.material?.refs ?? []).map((r) => r.key));
      const sel = el("select", "np-input");
      sel.append(el("option", "", "＋ 從文獻庫加入要引用的文獻…"));
      lib.filter((r) => !inPaper.has(r.key)).forEach((r) => { const o = el("option", "", `${r.key} — ${r.title}`); o.value = r.key; sel.append(o); });
      const tags = el("div", "df-refs");
      sel.onchange = () => { if (sel.value && sel.selectedIndex > 0) { chosen.add(sel.value); const c = el("span", "df-ref"); c.append(el("b", "", sel.value)); tags.append(c); } sel.selectedIndex = 0; };
      refBox.append(sel, tags);
    });
    main.append(req, row(sec, el("span", "df-note", "新圖檔："), fig), refBox);
    main.append(row(btn("加入修訂", () => run("建立修訂", async () => {
      let figure = null;
      const f = fig.files?.[0];
      if (f) {
        const name = f.name.replace(/[^A-Za-z0-9._-]/g, "-");
        const r = await fetch(`/api/papers/${encodeURIComponent(D.name)}/figures?file=${encodeURIComponent(name)}`, { method: "POST", body: f });
        if (!r.ok) throw new Error(await r.text());
        figure = name;
      }
      const v = await call("/revisions", { request: req.value, section: sec.value, refs: [...chosen], figure });
      D.revDraft = "";
      return v;
    }))));

    const revs = sess().revisions ?? [];
    if (!revs.length) return;
    main.append(h("修訂清單"));
    revs.slice().reverse().forEach((r) => {
      const card = el("div", `df-card ${r.status === "dropped" ? "no" : ""}`);
      card.append(row(el("span", "df-gid", r.id), el("span", "df-badge", REV_ZH[r.status] ?? r.status), el("b", "", r.request.length > 80 ? r.request.slice(0, 78) + "…" : r.request)));
      const meta = row();
      if (r.figure) meta.append(el("span", "df-badge", `圖：${r.figure}`));
      r.refs.forEach((k) => meta.append(refChip(k)));
      if (meta.childElementCount) card.append(meta);
      const g = sess().groups.find((x) => x.id === r.group);
      if (g?.summary.conclusion) card.append(note(`討論結論：${g.summary.conclusion}`));
      const acts = row();
      if (r.status !== "dropped") acts.append(btn(r.plan ? "重新產生修改方案" : "產生修改方案", () => run("產生修改方案", () => call(`/revisions/${r.id}/plan`)), r.plan ? "ghost" : "primary small"));
      acts.append(btn(r.status === "dropped" ? "恢復" : "放棄", () => run("更新", () => call(`/revisions/${r.id}/status`, { status: r.status === "dropped" ? "open" : "dropped" })), "ghost"));
      card.append(acts);
      if (r.plan) {
        card.append(row(el("p", "df-text", r.plan.summary), engineTag(r.plan.engine)));
        if (r.plan.new_symbols?.length) card.append(newSymbols(r.plan.new_symbols));
        if (r.plan.effects.length) {
          const ul = el("ul", "df-list warn");
          r.plan.effects.forEach((e) => ul.append(el("li", "", `還要注意：${e}`)));
          card.append(ul);
        }
        r.plan.changes.forEach((c) => {
          const cc = el("div", `df-change ${c.applied === true ? "yes" : c.applied === false ? "no" : ""}`);
          cc.append(row(el("span", "df-gid", c.id), el("span", "df-badge", ACT_ZH[c.action] ?? c.action), el("span", "df-plan", `${c.file}${c.index != null ? ` ¶${c.index}` : ""}`), ...(c.rewrite ? [el("span", "df-badge warn", "要改寫")] : [])));
          if (c.rewrite) cc.classList.add("rewrite");
          if (c.before) { const d = el("details"); d.append(el("summary", "", "原段落"), el("p", "df-old", c.before)); cc.append(d); }
          cc.append(el("p", "df-draft", c.text));
          if (c.reason) cc.append(note(c.reason));
          if (c.applied == null) cc.append(row(
            btn("套用", () => run("套用修改", async () => { const v = await call(`/revisions/${r.id}/changes/${c.id}`, { apply: true }); if (state.paper?.name) openPaper(state.paper.name); return v; })),
            btn("不採用", () => run("更新", () => call(`/revisions/${r.id}/changes/${c.id}`, { apply: false })), "ghost")));
          else cc.append(el("span", "df-note", c.applied ? "已套用到論文" : "不採用"));
          card.append(cc);
        });
      }
      main.append(card);
    });
  }

  // makeFloat, floatInfo, syncPlacedFloats and stepModel are shared with 骨架 (skeleton.js)
  return { open, reload, makeFloat: makeFromStandIn, floatInfo, syncPlacedFloats, stepModel };
})();
