// The study page around the views of app.js: the blocks of 總覽, the file tree in the rail, the code on the
// right, and the dock (agent, terminals) below. app.js calls LabStudy(L) once with what it shares.
"use strict";
window.LabStudy = (L) => {
  const { state, api, esc, ic, toast, $ } = L;
  const T = (h) => { const t = document.createElement("template"); t.innerHTML = h.trim(); return t.content.firstElementChild; };
  const study = () => state.studyDetail?.bundle?.study || null;
  const bundle = () => state.studyDetail?.bundle || null;
  const reload = async () => { if (state.activeStudyId) state.studyDetail = await api.study(state.activeStudyId); };
  const say = (e) => toast(e.message || String(e), true);
  const keep = (k, v) => { try { v === undefined ? 0 : localStorage.setItem("lab." + k, JSON.stringify(v)); return JSON.parse(localStorage.getItem("lab." + k)); } catch { return null; } };
  const BY = { author: "手動", claude: "Claude Code", codex: "Codex", agy: "agy" };
  const DRAWN = ["experiments", "timeline", "notes"];

  // ── blocks ──────────────────────────────
  const math = (tex) => { try { return window.katex.renderToString(tex, { throwOnError: true, displayMode: false }); } catch { return `<code class="mono">${esc(tex)}</code>`; } };
  const fieldHtml = (f) => `<span>${esc(f.label)}</span><div class="${f.form === "path" ? "mono" : ""}">${f.value ? (f.form === "equation" ? math(f.value) : esc(f.value)) : `<span class="faint">—</span>`}</div>`;
  const empty = (b) => !(b.fields || []).some((f) => (f.value || "").trim());

  function fieldsBlock(b) {
    if (b.state === "asked") return `<div class="muted">agent 正在整理…</div><div class="sk"></div><div class="sk s2"></div>`;
    return `<div class="kv">${(b.fields || []).map(fieldHtml).join("")}</div>
      ${b.state === "draft" ? `<div class="blk-foot"><button type="button" class="btn small" data-drop="${esc(b.id)}">捨棄</button><button type="button" class="btn small accent2" data-keep="${esc(b.id)}">${ic("check")}<span>確認</span></button></div>` : ""}
      ${!b.state && empty(b) ? `<div class="blk-foot"><button type="button" class="btn small" data-edit="${esc(b.id)}">${ic("pen")}<span>自己填</span></button><button type="button" class="btn small" data-ask="${esc(b.id)}">${ic("spark")}<span>請 agent 補</span></button></div>` : ""}`;
  }

  function expsBlock() {
    const { bundle: b, stats } = state.studyDetail;
    if (!stats.experiments.length) return `<div class="blk-empty"><div class="blk-empty-sub">還沒有實驗</div><button type="button" class="btn" data-new-exp>${ic("plus")}<span>第一組實驗</span></button></div>`;
    const m = L.resolveStudyMetrics(b, stats), keys = [m.primaryMetric, ...m.secondaryMetrics].filter(Boolean);
    return `<div class="table-scroll"><table class="lab-table"><thead><tr><th>#</th><th>實驗</th><th>次數</th>${keys.map((k) => `<th>${esc(k)}</th>`).join("")}<th>Δ 基準</th></tr></thead><tbody>${stats.experiments.map((es) => {
      const x = b.experiments.find((e) => e.id === es.exp_id), live = x?.runs.some((r) => r.status === "running"), last = x?.runs.at(-1), none = es.done_run_count === 0;
      const tag = live ? `<span class="pill ok">執行中</span>` : none ? `<span class="pill warn">${last?.status === "failed" ? "失敗" : last?.status === "interrupted" ? "中斷" : "待執行"}</span>` : "";
      return `<tr class="clickable" data-exp="${esc(es.exp_id)}"><td><strong class="mono">${esc(es.exp_id)}</strong></td><td class="exp-name"><strong>${esc(es.title)}</strong> ${tag}<div class="muted">${esc(x?.change || "")}</div></td><td class="mono">${es.done_run_count}</td>${keys.map((k, i) => `<td class="mono nowrap">${es.metrics?.[k] ? (i ? esc(L.formatMetricValue(es.metrics[k].mean, k, m.primaryMetric, m.primaryUnit)) : `<strong>${esc(es.primary_display)}</strong>`) : `<span class="faint">—</span>`}</td>`).join("")}<td class="mono nowrap">${es.exp_id === stats.baseline_exp_id ? `<span class="faint">基準</span>` : es.vs_baseline ? `<strong>${esc(es.vs_baseline.formatted_delta)}</strong>` : `<span class="faint">—</span>`}</td></tr>`;
    }).join("")}</tbody></table></div>`;
  }

  function timeBlock() {
    const b = bundle(), names = Object.fromEntries((b.blocks || []).map((x) => [x.kind === "custom" ? x.id : x.kind, x.title]));
    const all = [...(b.timeline || [])].sort((x, y) => (y.at || "").localeCompare(x.at || "") || y.step - x.step);
    const used = [...new Set(all.map((t) => t.about).filter((a) => names[a]))];
    if (state.timeAbout && !used.includes(state.timeAbout)) state.timeAbout = "";
    const list = all.filter((t) => !state.timeAbout || t.about === state.timeAbout), shown = state.timeAll ? list : list.slice(0, 8);
    if (!all.length) return `<div class="blk-empty-sub">agent 處理資料或改設定時，會連同理由記在這裡</div>`;
    let year = "";
    return `${used.length > 1 ? `<div class="chips"><button type="button" class="ctx-chip${state.timeAbout ? "" : " on"}" data-about="">全部</button>${used.map((a) => `<button type="button" class="ctx-chip${state.timeAbout === a ? " on" : ""}" data-about="${esc(a)}">${esc(names[a])}</button>`).join("")}</div>` : ""}
      <div class="tl">${shown.map((t) => {
        const d = t.at ? new Date(t.at) : null, y = d && !isNaN(d) ? String(d.getFullYear()) : "", head = y && y !== year ? ((year = y), `<div class="tl-year mono">${y}</div>`) : "";
        return `${head}<div class="tl-d mono">${y ? `${d.getMonth() + 1}/${d.getDate()}` : ""}</div><div class="tl-r"></div><div class="tl-w"><strong>${esc(t.what)}</strong><div class="${t.why ? "muted" : "tl-no"}">${esc(t.why || "沒寫理由")}${t.why ? "" : ` <button type="button" class="ghost" data-why="${t.step}">補上</button>`}</div></div><div class="tl-by">${esc(BY[t.by] || t.by || "")}</div>`;
      }).join("")}</div>${list.length > shown.length ? `<button type="button" class="ghost" data-time-all>其餘 ${list.length - shown.length} 筆</button>` : ""}`;
  }

  function blockHtml(b, i) {
    const acts = { experiments: `<button type="button" class="ghost" data-go="experiments">明細 ›</button><button type="button" class="btn small" data-export>${ic("download")}<span>匯出論文</span></button><button type="button" class="btn small primary" data-new-exp>${ic("plus")}<span>新實驗</span></button>`, timeline: `<button type="button" class="btn small" data-step>${ic("plus")}<span>記一筆</span></button>`, notes: state.editingNotes ? "" : `<button type="button" class="btn small" id="stEditNotes">${ic("pen")}<span>編輯</span></button>`, data: `<button type="button" class="ghost" data-go="datasets">明細 ›</button>` }[b.kind] || "";
    const body = b.kind === "experiments" ? expsBlock() : b.kind === "timeline" ? timeBlock() : b.kind === "notes" ? L.notesHtml() : fieldsBlock(b);
    return `<section class="blk${b.wide ? " wide" : ""}${b.state === "asked" ? " asked" : ""}${b.kind === "experiments" ? " accent-top" : ""}" data-block="${esc(b.id)}"><div class="blk-head"><span class="blk-label"><span class="n">${String(i + 1).padStart(2, "0")}</span><span>${esc(b.title)}</span>${b.state === "draft" ? `<span class="pill warn">${b.beside ? "新版待確認" : "待確認"}</span>` : ""}</span><div class="blk-acts">${acts}<button type="button" class="ico tiny" data-more="${esc(b.id)}" aria-label="${esc(b.title)}的選項">${ic("more")}</button></div></div>${body}</section>`;
  }

  // fn gets the blocks as they are stored now: an agent may have added or filled one since this page read them
  async function saveBlocks(fn) {
    const sid = state.activeStudyId;
    await api.putBlocks(sid, fn((await api.study(sid)).bundle.blocks));
    await reload();
    L.renderMain();
  }
  const change = (id, fn) => saveBlocks((l) => l.map((b) => (b.id === id ? fn({ ...b }) : b))).catch(say);
  // a new version of a confirmed block takes that one's place, never a second one of the same name; what it left empty stays
  const settle = (l, x) => {
    const was = l.find((y) => y.id === x.beside), done = { ...x, state: "" };
    delete done.beside;
    if (!was) return l.some((y) => y.id === x.id) ? l.map((y) => (y.id === x.id ? done : y)) : [...l, done];
    const news = x.fields.filter((f) => (f.value || "").trim());
    return l.filter((y) => y.id !== x.id).map((y) => (y === was ? { ...was, title: x.title, fields: [...was.fields.map((f) => news.find((n) => n.label === f.label) || f), ...news.filter((n) => !was.fields.some((f) => f.label === n.label))] } : y));
  };

  function editBlock(b) {
    const isNew = !b;
    const own = b ? structuredClone(b) : { id: `b${Date.now().toString(36)}`, kind: "custom", title: "", wide: false, fields: [{ label: "", value: "" }] };
    const row = (f) => `<div class="fld"><input class="f-in" data-l value="${esc(f.label)}" placeholder="項目" aria-label="項目"><textarea class="f-in" data-v rows="1" placeholder="${f.form === "equation" ? "LaTeX" : "內容"}" aria-label="內容">${esc(f.value || "")}</textarea><select class="f-in" data-f aria-label="類型">${[["", "文字"], ["equation", "方程式"], ["path", "路徑"]].map(([v, t]) => `<option value="${v}"${(f.form || "") === v ? " selected" : ""}>${t}</option>`).join("")}</select><button type="button" class="ico small" data-x aria-label="刪掉這一項">${ic("x")}</button></div>`;
    const read = (body) => {
      own.title = $("#bkTitle", body).value.trim();
      own.fields = [...body.querySelectorAll(".fld")].map((r) => ({ ...(r._f || {}), label: $("[data-l]", r).value.trim(), value: $("[data-v]", r).value.trim(), form: $("[data-f]", r).value })).filter((f) => f.label || f.value);
      if (!own.title) { toast("請輸入區塊名稱", true); return false; }
      own.state = "";
      return true;
    };
    const store = () => saveBlocks((l) => settle(l, own));
    L.form({
      title: isNew ? "新增區塊" : own.title,
      build(body) {
        body.innerHTML = `<div class="f-row"><label for="bkTitle">名稱</label><input class="f-in" id="bkTitle" value="${esc(own.title)}" placeholder="例如：失敗案例"></div><div id="bkFields"></div><button type="button" class="btn small" id="bkAdd">${ic("plus")}<span>加一項</span></button>`;
        const put = (f) => { const r = T(row(f)); r._f = f; $("[data-x]", r).onclick = () => r.remove(); $("#bkFields", body).append(r); };
        (own.fields || []).forEach(put);
        $("#bkAdd", body).onclick = () => put({ label: "", value: "" });
      },
      actions: [
        { label: "取消" },
        { label: "存檔並請 agent 補", icon: "spark", run: async (_d, body) => { if (!read(body)) return false; try { await store(); askAgent(own); } catch (e) { say(e); return false; } } },
        { label: "存檔", primary: true, run: async (_d, body) => { if (!read(body)) return false; try { await store(); } catch (e) { say(e); return false; } } },
      ],
    });
  }

  function askAgent(b) {
    dock.open = true;
    dock.tab = "agent";
    dock.ask = b.id;
    paintDock();
    const box = $("#chatIn");
    if (box) { box.value = dock.texts[study().id] = `把「${b.title}」補齊`; box.focus(); box.select(); }
  }

  function stepDialog(step) {
    const kinds = (bundle().blocks || []).filter((b) => !["timeline", "notes"].includes(b.kind)).map((b) => [b.kind === "custom" ? b.id : b.kind, b.title]);
    L.form({
      title: step ? "補上理由" : "記一筆",
      build(body) {
        body.innerHTML = step ? `<div class="f-row"><label for="tsWhy">${esc(step.what)}</label><textarea class="f-in" id="tsWhy" rows="2" placeholder="為什麼"></textarea></div>`
          : `<div class="f-row"><label for="tsWhat">做了什麼</label><input class="f-in" id="tsWhat"></div><div class="f-row"><label for="tsWhy">為什麼</label><textarea class="f-in" id="tsWhy" rows="2"></textarea></div><div class="f-row"><label for="tsAbout">關於</label><select class="f-in" id="tsAbout">${kinds.map(([v, t]) => `<option value="${esc(v)}">${esc(t)}</option>`).join("")}</select></div>`;
      },
      actions: [{ label: "取消" }, { label: "存檔", primary: true, run: async (_d, body) => {
        try {
          const why = $("#tsWhy", body).value.trim();
          if (step) { if (!why) return false; await api.stepWhy(state.activeStudyId, step.step, why); }
          else { const what = $("#tsWhat", body).value.trim(); if (!what) { toast("請寫做了什麼", true); return false; } await api.addStep(state.activeStudyId, { step: 0, what, why, about: $("#tsAbout", body).value }); }
          await reload(); L.renderMain();
        } catch (e) { say(e); return false; }
      } }],
    });
  }

  function blockMenu(ev, id) {
    const list = bundle().blocks, i = list.findIndex((b) => b.id === id), b = list[i], drawn = DRAWN.includes(b.kind);
    const move = (d) => saveBlocks((l) => { const k = l.findIndex((x) => x.id === id); if (k >= 0) l.splice(k + d, 0, l.splice(k, 1)[0]); return l; }).catch(say);
    LoreShell.menu(ev.currentTarget, [
      ...(drawn ? [] : [{ icon: "pen", label: "編輯", run: () => editBlock(b) }, { icon: "spark", label: "請 agent 補", run: () => askAgent(b) }, "-"]),
      { label: "往前移", disabled: i === 0, run: () => move(-1) },
      { label: "往後移", disabled: i === list.length - 1, run: () => move(1) },
      { label: b.wide ? "改成半排" : "佔整排", run: () => change(id, (x) => ({ ...x, wide: !x.wide })) },
      ...(drawn ? [] : ["-", { icon: "trash", label: "移除", run: async () => { const at = $(`[data-more="${CSS.escape(id)}"]`); if (await LoreShell.ask(at, [`移除「${b.title}」？`], [{ label: "取消", value: false }, { label: "移除", value: true, primary: true }])) saveBlocks((l) => l.filter((x) => x.id !== id)).catch(say); } }]),
    ]);
  }

  // The author asked for it: drag a block by its head onto another one and the two change places.
  function dragBlocks(main) {
    const boxes = [...main.querySelectorAll("[data-block]")];
    boxes.forEach((box) => {
      const head = $(".blk-head", box);
      head.onpointerdown = (e) => {
        // a finger on the head scrolls the page; on the name it drags
        if (e.button || e.target.closest("button") || (e.pointerType === "touch" && !e.target.closest(".blk-label"))) return;
        const x = e.clientX, y = e.clientY, top = main.scrollTop;
        let over = null, on = false, edge = 0;
        const move = (m) => {
          if (!on) {
            if (Math.hypot(m.clientX - x, m.clientY - y) < 6) return;
            on = true;
            box.classList.add("dragging");
          }
          const view = main.getBoundingClientRect();
          edge = m.clientY < view.top + 60 ? -12 : m.clientY > view.bottom - 60 ? 12 : 0;
          box.style.translate = `${m.clientX - x}px ${m.clientY - y + main.scrollTop - top}px`;
          const hit = document.elementsFromPoint(m.clientX, m.clientY).map((el) => el.closest("[data-block]")).find((b) => b && b !== box) || null;
          if (hit !== over) { over?.classList.remove("drop-here"); hit?.classList.add("drop-here"); over = hit; }
        };
        const roll = setInterval(() => on && edge && main.scrollBy(0, edge), 16);
        const end = (ok) => {
          clearInterval(roll);
          removeEventListener("pointermove", move);
          removeEventListener("pointerup", up);
          removeEventListener("pointercancel", cancel);
          removeEventListener("keydown", esc2, true);
          box.classList.remove("dragging");
          box.style.translate = "";
          over?.classList.remove("drop-here");
          if (!ok || !on || !over) return;
          const one = box.dataset.block, two = over.dataset.block;
          saveBlocks((l) => { const a = l.findIndex((b) => b.id === one), b = l.findIndex((q) => q.id === two); if (a >= 0 && b >= 0) [l[a], l[b]] = [l[b], l[a]]; return l; }).catch(say);
        };
        const up = () => end(true), cancel = () => end(false), esc2 = (k) => k.key === "Escape" && end(false);
        addEventListener("pointermove", move);
        addEventListener("pointerup", up);
        addEventListener("pointercancel", cancel);
        addEventListener("keydown", esc2, true);
      };
    });
  }

  function renderOverview(main) {
    const b = bundle();
    main.innerHTML = `${L.header()}<div id="liveRuns" hidden></div><div class="blocks">${b.blocks.map(blockHtml).join("")}</div><button type="button" class="addb" id="addBlock">${ic("plus")}<span>新增區塊</span></button>`;
    L.wireHeader(main);
    L.paintLive($("#liveRuns", main));
    const on = (sel, fn) => main.querySelectorAll(sel).forEach((el) => (el.onclick = (e) => fn(el, e)));
    on("[data-go]", (el) => L.switchView(el.dataset.go));
    on("[data-new-exp]", () => L.newExperiment());
    on("[data-export]", () => L.exportPaper(study().id));
    on("[data-exp]", (el) => { state.inspectExpId = el.dataset.exp; state.view = "experiments"; L.renderAll(); });
    on("[data-step]", () => stepDialog());
    on("[data-why]", (el) => stepDialog(b.timeline.find((t) => t.step === Number(el.dataset.why))));
    on("[data-about]", (el) => { state.timeAbout = el.dataset.about; L.renderMain(); });
    on("[data-time-all]", () => { state.timeAll = true; L.renderMain(); });
    on("[data-more]", (el, e) => blockMenu(e, el.dataset.more));
    on("[data-edit]", (el) => editBlock(b.blocks.find((x) => x.id === el.dataset.edit)));
    on("[data-ask]", (el) => askAgent(b.blocks.find((x) => x.id === el.dataset.ask)));
    on("[data-keep]", (el) => {
      const x = b.blocks.find((y) => y.id === el.dataset.keep);
      saveBlocks((l) => settle(l, x)).catch(say);
    });
    on("[data-drop]", (el) => {
      const x = b.blocks.find((y) => y.id === el.dataset.drop);
      // a built-in block goes back to empty; one an agent added goes away
      if (x.kind !== "custom" && !x.beside) change(x.id, (y) => ({ ...y, state: "", fields: y.fields.map((f) => ({ ...f, value: "" })) }));
      else saveBlocks((l) => l.filter((y) => y.id !== x.id)).catch(say);
    });
    $("#addBlock", main).onclick = () => editBlock(null);
    L.wireNotes(main);
    dragBlocks(main);
  }

  // ── files (rail) and code (right) ──────────────────────────────
  const tree = { key: "", open: {}, kids: {}, err: "", tab: "files" };
  const where = () => ({ host: state.activeHostId, dir: L.workDir(), set: Boolean(study()?.default_host_id && study()?.work_dir?.trim()) });

  async function loadDir(path) {
    const w = where();
    try { tree.kids[path] = await api.ideTree(w.host, path); tree.err = ""; } catch (e) { tree.kids[path] = []; tree.err = e.message; }
  }

  async function paintTree() {
    const rail = $("#rail"), s = study();
    rail?.querySelector(".tree")?.remove();
    if (!rail || !s || state.view === "lobby" || state.railCollapsed) return;
    const w = where(), box = T(`<div class="tree"></div>`);
    rail.insertBefore(box, $(".up-queue", rail) || $(".rail-foot", rail));
    if (!w.set) { box.innerHTML = `<button type="button" class="btn small" data-ws>${ic("folder")}<span>選資料夾</span></button>`; $("[data-ws]", box).onclick = () => L.workspace(s); return; }
    const key = `${w.host}|${w.dir}`;
    if (tree.key !== key) { Object.assign(tree, { key, open: {}, kids: {} }); state.gitStatus = tree.tab === "git" ? await api.ideGitStatus(w.host, w.dir).catch(() => null) : null; }
    if (!tree.kids[w.dir]) await loadDir(w.dir);
    if (!box.isConnected) return;
    const rows = (dir, depth) => (tree.kids[dir] || []).map((f) => `<button type="button" class="file-row${f.path === state.openFilePath && state.codeOpen && state.openHost === w.host ? " on" : ""}" style="padding-left:${8 + depth * 14}px" data-p="${esc(f.path)}" data-d="${f.is_dir ? 1 : ""}" title="${esc(f.path)}">${ic(f.is_dir ? "folder" : "file")}<span>${esc(f.name)}</span></button>${f.is_dir && tree.open[f.path] ? rows(f.path, depth + 1) : ""}`).join("");
    const git = state.gitStatus;
    box.innerHTML = `<div class="tree-top"><button type="button" class="wb-path" data-ws title="${esc(w.dir)}"><span>${esc(w.dir)}</span>${ic("chevron")}</button><button type="button" class="ico tiny" data-up aria-label="上傳檔案">${ic("upload")}</button><button type="button" class="ico tiny" data-re aria-label="重新整理">${ic("refresh")}</button><button type="button" class="ico tiny" data-new aria-label="新增檔案">${ic("plus")}</button></div>
      <div class="pane-tabs">${[["files", "檔案"], ["git", "版本"], ["data", "變數"]].map(([k, t]) => `<button type="button" class="pane-tab${tree.tab === k ? " on" : ""}" data-tt="${k}">${t}</button>`).join("")}</div>
      <div class="tree-body">${tree.tab === "files" ? (tree.err ? `<div class="muted">${esc(tree.err)}</div>` : rows(w.dir, 0) || `<div class="muted">空的</div>`) : tree.tab === "git" ? L.gitTab() : L.dataTab()}</div>`;
    $("[data-ws]", box).onclick = () => L.workspace(s);
    $("[data-up]", box).onclick = (e) => LoreShell.menu(e.currentTarget, [
      { icon: "file", label: "選擇檔案…", run: () => pickAndUpload("files", w.dir) },
      { icon: "folder", label: "選擇資料夾…", run: () => pickAndUpload("folder", w.dir) },
    ]);
    $("[data-re]", box).onclick = async () => { tree.kids = {}; if (tree.tab === "git") state.gitStatus = await api.ideGitStatus(w.host, w.dir).catch(() => null); paintTree(); };
    $("[data-new]", box).onclick = () => L.newFile(async () => { tree.kids = {}; });
    box.querySelectorAll("[data-tt]").forEach((b) => (b.onclick = async () => { tree.tab = b.dataset.tt; if (tree.tab === "git") state.gitStatus = await api.ideGitStatus(w.host, w.dir).catch(() => null); paintTree(); }));
    box.querySelectorAll("[data-p]").forEach((b) => (b.onclick = async () => {
      const p = b.dataset.p;
      if (!b.dataset.d) return openCode(p);
      tree.open[p] = !tree.open[p];
      if (tree.open[p] && !tree.kids[p]) await loadDir(p);
      const top = $(".tree-body")?.scrollTop || 0;
      await paintTree();
      const t = $(".tree-body"); if (t) t.scrollTop = top;
    }));
    if (tree.tab === "git") L.wireGit(box, w.dir);
  }

  // ── uploads: drag-and-drop, confirmation dialog, and compact queue ───────
  const up = { data: { paused_hosts: {}, jobs: [] }, loaded: false, poll: 0, expanded: true, prevRunning: new Set() };

  const fmtBytes = (b) => {
    if (b == null || !Number.isFinite(b)) return "—";
    if (b >= 1e12) return `${(b / 1e12).toFixed(1)} TB`;
    if (b >= 1e9) return `${(b / 1e9).toFixed(1)} GB`;
    if (b >= 1e6) return `${(b / 1e6).toFixed(1)} MB`;
    if (b >= 1e3) return `${(b / 1e3).toFixed(0)} KB`;
    return `${b} B`;
  };
  const fmtSpeed = (bps) => {
    if (!bps || bps <= 0) return "";
    if (bps >= 1e9) return `${(bps / 1e9).toFixed(1)} GB/s`;
    if (bps >= 1e6) return `${(bps / 1e6).toFixed(1)} MB/s`;
    if (bps >= 1e3) return `${(bps / 1e3).toFixed(0)} KB/s`;
    return `${bps} B/s`;
  };
  const fmtHHMM = (iso) => {
    if (!iso) return "";
    const d = new Date(iso);
    if (isNaN(d.getTime())) return "";
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  };
  const baseName = (p) => String(p || "").replace(/\/+$/, "").split("/").pop() || String(p || "");
  const sourceLabel = (paths) => {
    if (!Array.isArray(paths) || !paths.length) return "未命名項目";
    const first = baseName(paths[0]);
    return paths.length > 1 ? `${first} 等 ${paths.length} 項` : first;
  };
  const modeChip = (m) => (m === "tar_stream" ? "打包" : "續傳");
  const modeDesc = (mode, chosen) => {
    const eff = mode === "auto" ? chosen : mode;
    if (mode === "auto") return eff === "tar_stream" ? "自動（打包串流）" : "自動（續傳 rsync）";
    return eff === "tar_stream" ? "打包串流" : "續傳 rsync";
  };
  const defaultScheduleInput = () => {
    const d = new Date(Date.now() + 3600000);
    d.setMinutes(Math.ceil(d.getMinutes() / 5) * 5, 0, 0);
    const pad = (n) => String(n).padStart(2, "0");
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
  };
  const hostNameOf = (hid) => state.overview?.hosts?.find((h) => h.id === hid)?.name || hid;

  function shouldPollUploads(data) {
    const jobs = data?.jobs || [];
    const paused = data?.paused_hosts || {};
    return jobs.some((j) => j.status === "running" || ((j.status === "queued" || j.status === "scheduled") && !paused[j.host_id]));
  }

  function applyUploads(next) {
    const jobs = Array.isArray(next?.jobs) ? next.jobs : [];
    const paused = next?.paused_hosts && typeof next.paused_hosts === "object" ? next.paused_hosts : {};
    const doneNow = jobs.some((j) => up.prevRunning.has(j.id) && j.status === "done" && j.host_id === state.activeHostId);
    up.prevRunning = new Set(jobs.filter((j) => j.status === "running").map((j) => j.id));
    up.data = { paused_hosts: paused, jobs };
    up.loaded = true;
    paintQueue();
    scheduleUploadPoll();
    if (doneNow) { tree.kids = {}; paintTree(); }
  }

  async function fetchUploads() {
    try {
      applyUploads(await api.uploads());
    } catch {
      // keep existing queue view; stop polling if server is unreachable
    }
  }

  function scheduleUploadPoll() {
    clearTimeout(up.poll);
    up.poll = 0;
    if (!shouldPollUploads(up.data)) return;
    up.poll = setTimeout(async () => {
      up.poll = 0;
      await fetchUploads();
    }, 2000);
  }

  function paintQueue() {
    const rail = $("#rail");
    rail?.querySelector(".up-queue")?.remove();
    if (!rail || state.railCollapsed) return;
    const jobs = up.data.jobs || [];
    const paused = up.data.paused_hosts || {};
    const pausedIds = Object.keys(paused);
    if (!jobs.length && !pausedIds.length) return;

    const foot = $(".rail-foot", rail);
    const box = T(`<section class="up-queue" aria-label="上傳佇列"></section>`);
    if (foot) rail.insertBefore(box, foot); else rail.append(box);

    const activeCount = jobs.filter((j) => j.status === "running" || j.status === "queued" || j.status === "scheduled").length;
    const orderedPaused = pausedIds.sort((a, b) => (a === state.activeHostId ? -1 : b === state.activeHostId ? 1 : 0));
    const pauseHtml = orderedPaused.map((hid) => {
      const prefix = hid === state.activeHostId ? "" : `${hostNameOf(hid)} `;
      return `<div class="up-q-pause" title="${esc(paused[hid] || "")}"><span class="up-q-pmsg">${esc(prefix)}上傳失敗已暫停，避免重複連線</span><button type="button" class="btn small" data-up-resume="${esc(hid)}">繼續佇列</button></div>`;
    }).join("");

    const running = jobs.filter((j) => j.status === "running");
    const waiting = jobs.filter((j) => j.status === "queued" || j.status === "scheduled" || j.status === "paused");
    const finished = jobs.filter((j) => j.status === "failed" || j.status === "done" || j.status === "cancelled").reverse();
    const ordered = [...running, ...waiting, ...finished];

    const jobRow = (j) => {
      const pct = Math.max(0, Math.min(100, Math.round(j.progress?.pct || 0)));
      const sp = fmtSpeed(j.progress?.speed_bps);
      const chip = modeChip(j.resolved_mode || j.mode);
      const title = sourceLabel(j.local_paths);
      const otherHost = j.host_id !== state.activeHostId ? ` · ${hostNameOf(j.host_id)}` : "";
      let meta = "";
      let act = "";
      if (j.status === "running") {
        meta = `<span class="mono">${pct}%${sp ? ` · ${esc(sp)}` : ""}</span>`;
        act = `<button type="button" class="up-act" data-up-cancel="${esc(j.id)}">取消</button>`;
      } else if (j.status === "queued") {
        meta = `<span>排隊中</span>`;
        act = `<button type="button" class="up-act" data-up-cancel="${esc(j.id)}">取消</button>`;
      } else if (j.status === "scheduled") {
        meta = `<span class="mono">排程 ${esc(fmtHHMM(j.scheduled_at))}</span>`;
        act = `<button type="button" class="up-act" data-up-cancel="${esc(j.id)}">取消</button>`;
      } else if (j.status === "paused") {
        meta = `<span>已暫停</span>`;
        act = `<button type="button" class="up-act" data-up-cancel="${esc(j.id)}">取消</button>`;
      } else if (j.status === "done") {
        meta = `<span class="up-st ok">完成</span>${j.progress?.bytes_total ? `<span class="mono">${esc(fmtBytes(j.progress.bytes_total))}</span>` : ""}`;
        act = `<button type="button" class="up-act" data-up-del="${esc(j.id)}">清除</button>`;
      } else if (j.status === "failed") {
        meta = `<span class="up-st err">失敗</span>`;
        act = `<button type="button" class="up-act" data-up-del="${esc(j.id)}">清除</button>`;
      } else {
        meta = `<span class="up-st">已取消</span>`;
        act = `<button type="button" class="up-act" data-up-del="${esc(j.id)}">清除</button>`;
      }
      return `<div class="up-job${j.status === "running" ? " is-run" : ""}" title="${esc(j.remote_dest)}">
        <div class="up-j-top"><span class="up-j-name">${esc(title + otherHost)}</span><span class="up-chip">${chip}</span></div>
        ${j.status === "running" ? `<div class="up-bar"><i class="up-bar-fill" style="width:${pct}%"></i></div>` : ""}
        <div class="up-j-meta"><span class="up-j-info">${meta}</span>${act}</div>
        ${j.status === "failed" && j.error ? `<div class="up-j-err" title="${esc(j.error)}">${esc(j.error)}</div>` : ""}
      </div>`;
    };

    box.innerHTML = `<button type="button" class="up-q-head" data-up-toggle aria-expanded="${up.expanded}">
        ${ic("upload")}<span>上傳佇列</span><span class="up-q-cnt mono">${activeCount ? `${activeCount}/${jobs.length}` : jobs.length}</span>${ic(up.expanded ? "chevron" : "chevronUp")}
      </button>
      ${pauseHtml}
      ${up.expanded && ordered.length ? `<div class="up-q-list">${ordered.map(jobRow).join("")}</div>` : ""}`;

    $("[data-up-toggle]", box).onclick = () => { up.expanded = !up.expanded; paintQueue(); };
    box.querySelectorAll("[data-up-resume]").forEach((b) => (b.onclick = async () => {
      b.disabled = true;
      try { applyUploads(await api.resumeUploads(b.dataset.upResume)); toast("已繼續上傳佇列"); } catch (e) { say(e); b.disabled = false; }
    }));
    box.querySelectorAll("[data-up-cancel]").forEach((b) => (b.onclick = async () => {
      b.disabled = true;
      try { await api.cancelUpload(b.dataset.upCancel); await fetchUploads(); } catch (e) { say(e); b.disabled = false; }
    }));
    box.querySelectorAll("[data-up-del]").forEach((b) => (b.onclick = async () => {
      b.disabled = true;
      try { await api.deleteUpload(b.dataset.upDel); await fetchUploads(); } catch (e) { say(e); b.disabled = false; }
    }));
  }

  async function pickAndUpload(kind, destDir) {
    try {
      const res = await api.pickLocalUpload(kind);
      const paths = Array.isArray(res?.paths) ? res.paths.filter(Boolean) : [];
      if (!paths.length) return;
      openUploadDialog(paths, destDir || where().dir || L.workDir());
    } catch (e) { say(e); }
  }

  function openUploadDialog(localPaths, initialDest) {
    const hostId = state.activeHostId;
    if (!hostId) { toast("請先選擇目標主機", true); return; }
    const hostName = hostNameOf(hostId);
    let remoteDest = (initialDest || where().dir || L.workDir() || "~").trim();
    let mode = "auto";
    let bwlimit = "";
    let overwrite = "skip";
    let schedKind = "now";
    let pf = null;
    let pfErr = "";
    let loading = true;
    let lastCheckedDest = "";
    let reqSeq = 0;

    L.form({
      title: "上傳檔案",
      build(body, dlg) {
        dlg.classList.add("up-dlg");
        body.innerHTML = `
          <div class="up-summary" id="upSum"></div>
          <div class="f-row">
            <label for="upDest">目標路徑</label>
            <input class="f-in mono" id="upDest" value="${esc(remoteDest)}" placeholder="~/workspace">
          </div>
          <div class="f-row">
            <label>傳輸模式</label>
            <div class="up-opt-row">
              <div class="seg" id="upModeSeg" role="group" aria-label="傳輸模式">
                <button type="button" data-m="auto" aria-pressed="true">自動</button>
                <button type="button" data-m="tar_stream" aria-pressed="false">打包</button>
                <button type="button" data-m="rsync" aria-pressed="false">續傳</button>
              </div>
              <span class="up-mode-readout" id="upModeTxt">檢查中…</span>
            </div>
          </div>
          <div class="f-grid2">
            <div class="f-row">
              <label for="upBw">限速</label>
              <select class="f-in" id="upBw">
                <option value="">不限速</option>
                <option value="5120">5 MB/s</option>
                <option value="10240">10 MB/s</option>
                <option value="20480">20 MB/s</option>
              </select>
            </div>
            <div class="f-row">
              <label>同名處理</label>
              <div class="seg up-seg-full" id="upOvSeg" role="group" aria-label="同名處理">
                <button type="button" data-ov="skip" aria-pressed="true">略過同名</button>
                <button type="button" data-ov="overwrite" aria-pressed="false">覆蓋</button>
              </div>
            </div>
          </div>
          <div class="f-row">
            <label>排程</label>
            <div class="up-opt-row">
              <div class="seg" id="upSchSeg" role="group" aria-label="排程">
                <button type="button" data-sc="now" aria-pressed="true">立即</button>
                <button type="button" data-sc="later" aria-pressed="false">指定時間</button>
              </div>
              <input type="datetime-local" class="f-in mono up-when" id="upWhen" value="${esc(defaultScheduleInput())}" hidden>
            </div>
          </div>
          <div class="up-status" id="upStatus"></div>`;

        const sumEl = $("#upSum", body);
        const destEl = $("#upDest", body);
        const modeTxtEl = $("#upModeTxt", body);
        const bwEl = $("#upBw", body);
        const whenEl = $("#upWhen", body);
        const statusEl = $("#upStatus", body);
        const goBtn = () => dlg.querySelector(".dlg-foot .btn.primary");

        const syncPrimary = () => {
          const btn = goBtn();
          if (!btn) return;
          const isLater = schedKind === "later";
          btn.innerHTML = `${ic(isLater ? "clock" : "upload")}<span>${isLater ? "加入排程" : "開始上傳"}</span>`;
          btn.disabled = loading || !pf || !pf.fits || !destEl.value.trim();
        };

        const renderPreflight = () => {
          const srcName = sourceLabel(localPaths);
          if (loading) {
            sumEl.innerHTML = `<div class="up-sum-l"><strong class="up-sum-main">正在檢查檔案與遠端空間…</strong><span class="up-sum-sub mono" title="${esc(localPaths.join("\n"))}">${esc(srcName)}</span></div><span class="pill">${esc(hostName)}</span>`;
            modeTxtEl.textContent = "檢查中…";
            statusEl.innerHTML = `<div class="muted">檢查遠端可用空間與同名項目…</div>`;
            syncPrimary();
            return;
          }
          if (pfErr || !pf) {
            sumEl.innerHTML = `<div class="up-sum-l"><strong class="up-sum-main">${esc(srcName)}</strong><span class="up-sum-sub">無法完成上傳前檢查</span></div><span class="pill">${esc(hostName)}</span>`;
            modeTxtEl.textContent = mode === "auto" ? "自動" : modeDesc(mode, mode);
            statusEl.innerHTML = `<div class="up-alert err"><span>${esc(pfErr || "檢查失敗")}</span><button type="button" class="btn small" id="upRetryPf">重試檢查</button></div>`;
            const retry = $("#upRetryPf", statusEl);
            if (retry) retry.onclick = () => runPreflight(destEl.value.trim());
            syncPrimary();
            return;
          }
          sumEl.innerHTML = `<div class="up-sum-l"><strong class="up-sum-main">${pf.total_files} 個檔案 · ${esc(fmtBytes(pf.total_bytes))}</strong><span class="up-sum-sub mono" title="${esc(localPaths.join("\n"))}">${esc(srcName)}</span></div><span class="pill">${esc(hostName)}</span>`;
          modeTxtEl.textContent = modeDesc(mode, pf.chosen_mode);

          const lines = [];
          if (pf.remote_free_bytes != null) {
            lines.push(`<div class="up-free"><span>遠端可用空間</span><strong class="mono">${esc(fmtBytes(pf.remote_free_bytes))}</strong></div>`);
          }
          if (!pf.fits) {
            lines.push(`<div class="up-alert err">遠端空間不足，無法上傳</div>`);
          }
          if (Array.isArray(pf.conflicts) && pf.conflicts.length) {
            const shown = pf.conflicts.slice(0, 3).join("、");
            const more = pf.conflicts.length > 3 ? ` 等 ${pf.conflicts.length} 項` : "";
            lines.push(`<div class="up-alert warn">遠端已有同名項目：${esc(shown)}${more}（將${overwrite === "overwrite" ? "覆蓋" : "略過"}）</div>`);
          }
          for (const w of pf.warnings || []) {
            lines.push(`<div class="up-alert warn">${esc(w)}</div>`);
          }
          statusEl.innerHTML = lines.join("") || `<div class="up-free"><span>遠端檢查正常</span><strong class="up-st ok">可上傳</strong></div>`;
          syncPrimary();
        };

        const runPreflight = async (dest) => {
          const d = (dest || "").trim();
          remoteDest = d;
          if (!d) { pf = null; pfErr = "請輸入目標路徑"; loading = false; renderPreflight(); return null; }
          const seq = ++reqSeq;
          loading = true;
          pfErr = "";
          renderPreflight();
          try {
            const res = await api.uploadPreflight({
              host_id: hostId,
              local_paths: localPaths,
              remote_dest: d,
              mode,
              bwlimit_kbps: bwlimit ? Number(bwlimit) : null,
              overwrite,
            });
            if (seq !== reqSeq || !body.isConnected) return null;
            pf = res;
            lastCheckedDest = d;
            loading = false;
            renderPreflight();
            return res;
          } catch (e) {
            if (seq !== reqSeq || !body.isConnected) return null;
            pf = null;
            pfErr = e.message || String(e);
            loading = false;
            renderPreflight();
            return null;
          }
        };

        body._ensurePreflight = async () => {
          const d = destEl.value.trim();
          if (d !== lastCheckedDest || !pf) return runPreflight(d);
          return pf;
        };
        body._syncPrimary = syncPrimary;

        destEl.onchange = () => {
          const d = destEl.value.trim();
          if (d !== lastCheckedDest) runPreflight(d);
        };
        destEl.oninput = () => {
          remoteDest = destEl.value.trim();
          syncPrimary();
        };

        $("#upModeSeg", body).querySelectorAll("button").forEach((b) => (b.onclick = () => {
          mode = b.dataset.m;
          $("#upModeSeg", body).querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
          renderPreflight();
        }));

        bwEl.onchange = () => { bwlimit = bwEl.value; };

        $("#upOvSeg", body).querySelectorAll("button").forEach((b) => (b.onclick = () => {
          overwrite = b.dataset.ov;
          $("#upOvSeg", body).querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
          renderPreflight();
        }));

        $("#upSchSeg", body).querySelectorAll("button").forEach((b) => (b.onclick = () => {
          schedKind = b.dataset.sc;
          $("#upSchSeg", body).querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b)));
          whenEl.hidden = schedKind !== "later";
          if (schedKind === "later" && !whenEl.value) whenEl.value = defaultScheduleInput();
          syncPrimary();
        }));

        runPreflight(remoteDest);
      },
      actions: [
        { label: "取消" },
        {
          label: "開始上傳",
          icon: "upload",
          primary: true,
          run: async (_dlg, body) => {
            const dest = $("#upDest", body).value.trim();
            if (!dest) { toast("請輸入目標路徑", true); return false; }
            const checked = await body._ensurePreflight();
            if (!checked || !checked.fits) { queueMicrotask(() => body._syncPrimary?.()); return false; }
            let scheduled_at = null;
            if (schedKind === "later") {
              const raw = $("#upWhen", body).value;
              const dt = raw ? new Date(raw) : null;
              if (!dt || isNaN(dt.getTime())) { toast("請選擇有效的排程時間", true); return false; }
              scheduled_at = dt.toISOString();
            }
            try {
              await api.enqueueUpload({
                host_id: hostId,
                local_paths: localPaths,
                remote_dest: dest,
                mode,
                bwlimit_kbps: bwlimit ? Number(bwlimit) : null,
                scheduled_at,
                overwrite,
              });
              up.expanded = true;
              await fetchUploads();
              toast(scheduled_at ? "已加入上傳排程" : "已開始上傳");
            } catch (e) {
              say(e);
              return false;
            }
          },
        },
      ],
    });
  }

  // Native Tauri Finder drag-and-drop onto the file tree
  let dragHot = null;
  let dragPaths = [];
  const clearDropHot = () => { dragHot?.classList.remove("drop-hot"); dragHot = null; };
  function resolveDropTarget(x, y) {
    const treeEl = $(".tree", $("#rail"));
    if (!treeEl) return null;
    const hit = Number.isFinite(x) && Number.isFinite(y) ? document.elementFromPoint(x, y) : null;
    const inTree = hit?.closest?.(".tree");
    if (!inTree) return null;
    const folderRow = hit.closest?.('.file-row[data-d="1"]');
    if (folderRow && inTree.contains(folderRow)) return { el: folderRow, dest: folderRow.dataset.p };
    return { el: treeEl, dest: where().dir || L.workDir() };
  }
  window.addEventListener("lorelab-file-drag", (e) => {
    const d = e?.detail || {};
    const phase = d.phase;
    if (phase === "leave") { clearDropHot(); dragPaths = []; return; }
    if (!study() || state.view === "lobby" || document.querySelector("dialog[open]")) {
      clearDropHot();
      if (phase === "drop") dragPaths = [];
      return;
    }
    if (phase === "enter" || phase === "over") {
      if (Array.isArray(d.paths) && d.paths.length) dragPaths = d.paths.filter(Boolean);
      const target = resolveDropTarget(d.x, d.y);
      if (target?.el !== dragHot) {
        clearDropHot();
        dragHot = target?.el || null;
        dragHot?.classList.add("drop-hot");
      }
      return;
    }
    if (phase === "drop") {
      const target = resolveDropTarget(d.x, d.y);
      const paths = (Array.isArray(d.paths) && d.paths.length ? d.paths : dragPaths).filter(Boolean);
      clearDropHot();
      dragPaths = [];
      if (!paths.length || !target) return;
      openUploadDialog(paths, target.dest);
    }
  });

  async function openCode(path) {
    const host = state.activeHostId;
    if (state.fileDirty && state.openFilePath === path && state.openHost === host) return;
    if (state.fileDirty && !(await LoreShell.ask($("#code"), ["還沒存檔，要丟掉修改？"], [{ label: "回去存檔", value: false }, { label: "丟掉", value: true, primary: true }]))) return;
    try {
      const f = await api.ideRead(host, path);
      Object.assign(state, { openFilePath: f.path, openFileContent: f.content, openHost: host, savedText: f.content, fileDirty: false, openStudy: state.activeStudyId, codeOpen: true, diff: "" });
      paintCode(); paintTree();
    } catch (e) { say(e); }
  }

  // what changed in one file since the last snapshot; a new file has nothing to compare with, so it opens
  async function openDiff(path, code) {
    const w = where();
    if (code === "??" || code === "?") return openCode(`${w.dir.replace(/\/$/, "")}/${path}`);
    try {
      const all = (await api.ideGitDiff(w.host, w.dir)).diff.split(/^(?=diff --git )/m);
      const one = all.find((d) => d.split("\n", 1)[0].endsWith(` b/${path}`));
      if (!one) return toast("這個檔案沒有可以比的差異");
      if (state.fileDirty) return toast("先存檔再看差異", true);
      Object.assign(state, { openFilePath: path, openHost: w.host, openStudy: state.activeStudyId, codeOpen: true, diff: one });
      paintCode();
    } catch (e) { say(e); }
  }
  const diffHtml = (d) => d.split("\n").filter((l) => !/^(diff --git|index |--- |\+\+\+ )/.test(l)).map((l) => (l[0] === "+" ? `<span class="diff-add">${esc(l)}</span>` : l[0] === "-" ? `<span class="diff-del">${esc(l)}</span>` : l.startsWith("@@") ? `<span class="faint">${esc(l)}</span>` : esc(l))).join("\n");

  function paintCode() {
    const el = $("#code"), on = Boolean(state.codeOpen && state.openFilePath && study() && state.view !== "lobby");
    el.hidden = !on;
    $("#lab").classList.toggle("with-code", on);
    if (!on) { el.innerHTML = ""; return; }
    // a file of another host says so
    const from = state.openHost === state.activeHostId ? "" : `${state.overview.hosts.find((h) => h.id === state.openHost)?.name || state.openHost} · `;
    if (state.diff) {
      el.innerHTML = `<div class="bar-hd"><span class="bar-title mono" title="${esc(state.openFilePath)}">${ic("branch")}<span>${esc(state.openFilePath.split("/").pop())}</span></span><button type="button" class="ico small" id="codeX" aria-label="關閉">${ic("x")}</button></div><pre class="diff-box">${diffHtml(state.diff)}</pre>`;
      $("#codeX", el).onclick = () => { Object.assign(state, { codeOpen: false, openFilePath: null, diff: "" }); paintCode(); };
      return;
    }
    el.innerHTML = `<div class="bar-hd"><span class="bar-title mono" title="${esc(state.openFilePath)}">${ic("file")}<span>${esc(from + state.openFilePath.split("/").pop())}</span></span><span class="code-acts"><button type="button" class="btn small" id="codeSave" hidden>${ic("save")}<span>存檔</span></button><button type="button" class="ico small" id="codeX" aria-label="關閉">${ic("x")}</button></span></div><div class="editor-body"><pre class="line-gutter" aria-hidden="true"></pre><div class="code-stage"><pre class="code-hl" aria-hidden="true"></pre><textarea class="code-area" spellcheck="false" aria-label="程式碼"></textarea></div></div>`;
    const ed = $(".code-area", el), hl = $(".code-hl", el), gut = $(".line-gutter", el);
    const draw = () => { hl.innerHTML = L.highlight(ed.value, state.openFilePath) + "\n"; gut.textContent = ed.value.split("\n").map((_, i) => i + 1).join("\n"); $("#codeSave", el).hidden = !state.fileDirty; };
    ed.value = state.openFileContent;
    ed.oninput = () => { state.openFileContent = ed.value; state.fileDirty = true; draw(); };
    ed.onscroll = () => { hl.scrollTop = gut.scrollTop = ed.scrollTop; hl.scrollLeft = ed.scrollLeft; };
    $("#codeSave", el).onclick = saveCode;
    $("#codeX", el).onclick = async () => { if (state.fileDirty && !(await LoreShell.ask($("#codeX", el), ["還沒存檔，要丟掉修改？"], [{ label: "回去存檔", value: false }, { label: "丟掉", value: true, primary: true }]))) return; Object.assign(state, { codeOpen: false, fileDirty: false }); paintCode(); paintTree(); };
    draw();
  }

  async function saveCode() {
    if (!state.fileDirty || !state.openFilePath) return;
    // the host the file was opened on, whatever host is chosen by now: it once went to the same path on another one
    const host = state.openHost, path = state.openFilePath, text = state.openFileContent;
    try {
      const there = await api.ideRead(host, path).then((f) => f.content, () => null);
      if (there !== null && there !== state.savedText && there !== text && !(await LoreShell.ask($("#codeSave"), ["這個檔案在主機上被改過了，要蓋掉嗎？"], [{ label: "先不要", value: false }, { label: "蓋掉", value: true, primary: true }]))) return;
      await api.ideWrite(host, path, text);
      state.savedText = text;
      state.fileDirty = state.openFileContent !== text;
      if ($("#codeSave")) $("#codeSave").hidden = !state.fileDirty;
      toast("已存檔");
    } catch (e) { say(e); }
  }

  // an agent has worked: the open file is read again, unless the author is in the middle of changing it
  async function rereadCode() {
    if (!state.codeOpen || state.diff || state.fileDirty) return;
    const path = state.openFilePath, f = await api.ideRead(state.openHost, path).catch(() => null);
    if (!f || state.fileDirty || state.openFilePath !== path || f.content === state.openFileContent) return;
    state.openFileContent = state.savedText = f.content;
    paintCode();
  }

  // the study as it is stored now; a repaint of the middle would throw away what is being typed in the notes
  async function refresh() {
    const sid = state.activeStudyId;
    const detail = await api.study(sid);
    if (sid !== state.activeStudyId) return;
    state.studyDetail = detail;
    tree.kids = {};
    if (!state.editingNotes) return L.renderAll();
    paintTree(); paintDock();
  }

  // ── dock: agent and terminals ──────────────────────────────
  const dock = { open: keep("dock") !== false, h: keep("dockH") || 260, tab: "agent", ask: "", texts: {}, chat: null, chatOf: "", clis: null, clisOf: "", models: {}, usage: {}, terms: [], xt: {}, pick: keep("pick") || {}, poll: 0 };
  const KIND = { claude: "Claude Code", codex: "Codex", agy: "agy" }, EFF = { none: "無", minimal: "最低", low: "低", medium: "中", high: "高", xhigh: "很高", max: "最高" }, SAFE = { plan_read_only: "只看不改", workspace_edit: "可改檔案", full_with_confirm: "可執行指令" };
  const pick = () => { const all = dock.clis || [], ok = all.filter((c) => c.there && KIND[c.id]); const t = last(), p = dock.pick[state.activeHostId] || (t ? { kind: t.kind, model: t.host_id === state.activeHostId ? t.model : "", safety: t.safety } : {}); return { kind: ok.some((c) => c.id === p.kind) ? p.kind : ok[0]?.id || "", model: p.model || "", effort: p.effort || "", safety: p.safety || "workspace_edit" }; };
  const setPick = (x) => { dock.pick[state.activeHostId] = { ...pick(), ...x }; keep("pick", dock.pick); paintDock(); };
  const last = () => dock.chat?.turns?.at(-1);

  async function loadDock() {
    const s = study(), h = state.activeHostId;
    if (!s) return;
    if (dock.chatOf !== s.id) { dock.chatOf = s.id; dock.chat = null; dock.ask = ""; api.chat(s.id).then((c) => { if (dock.chatOf !== s.id) return; dock.chat = c; paintDock(); watchChat(); /* asking may have ended a turn, and its notes are in the study now */ if (c.turns.length && last().state !== "running") return refresh(); }).catch((e) => { if (dock.chatOf !== s.id) return; dock.chat = { turns: [], err: e.message }; paintDock(); }); }
    if (dock.clisOf !== h) { dock.clisOf = h; dock.clis = null; dock.clisErr = ""; api.clis(h).then((c) => { if (dock.clisOf === h) { dock.clis = c; paintDock(); } }).catch((e) => { dock.clis = []; dock.clisErr = e.message; paintDock(); }); api.terms2().then((t) => { dock.terms = t; paintDock(); }).catch(() => {}); }
  }
  function need(kind) {
    const k = `${state.activeHostId}|${kind}`;
    if (!kind || dock.models[k]) return;
    dock.models[k] = []; dock.usage[k] = null;
    api.agentModels(state.activeHostId, kind).then((m) => { dock.models[k] = m; paintBar(); }).catch(() => {});
    api.agentUsage(state.activeHostId, kind).then((u) => { dock.usage[k] = u; paintBar(); }).catch(() => {});
  }
  function watchChat() {
    clearTimeout(dock.poll);
    if (last()?.state !== "running") return;
    dock.poll = setTimeout(async () => {
      const sid = dock.chatOf;
      try { const c = await api.chat(sid); if (sid !== dock.chatOf) return; dock.chat = c; paintFeed(); if (last()?.state !== "running") { dock.models = {}; paintDock(); await refresh(); rereadCode(); } } catch { /* the next look tells */ }
      watchChat();
    }, 1500);
  }

  function turnHtml(t) {
    const run = t.state === "running";
    return `<div class="turn"><div class="turn-me">${esc(t.prompt)}</div><div class="turn-by">${esc(KIND[t.kind] || t.kind)}${t.model ? ` · ${esc(t.model)}` : ""}</div>${t.doing?.length ? `<div class="turn-do">${esc(run ? t.doing.at(-1) : t.doing.slice(-3).join("　"))}</div>` : run ? `<div class="turn-do">處理中…</div>` : ""}${t.text ? `<div class="turn-ag notes-md">${L.markdown(t.text)}</div>` : ""}${t.error ? `<div class="turn-err">${esc(t.error)}</div>` : ""}${t.state === "stopped" ? `<div class="turn-do">已停止</div>` : ""}${t.note?.steps?.length ? `<div class="turn-do">${ic("check")} 時間軸記了 ${t.note.steps.length} 筆</div>` : ""}</div>`;
  }
  function paintFeed() {
    const f = $("#chatFeed"); if (!f) return;
    const down = f.scrollHeight - f.scrollTop - f.clientHeight < 40 || !f.childElementCount, c = dock.chat;
    f.innerHTML = !c ? "" : c.err ? `<div class="turn-err">${esc(c.err)}</div>` : c.turns.map(turnHtml).join("");
    if (down) f.scrollTop = f.scrollHeight;
  }
  function paintBar() {
    const bar = $("#dockPick"); if (!bar) return;
    const p = pick(), k = `${state.activeHostId}|${p.kind}`, ms = dock.models[k] || [], m = ms.find((x) => x.id === p.model), u = dock.usage[k], win = u?.windows?.length ? u.windows.reduce((a, b) => (b.used_percent > a.used_percent ? b : a)) : null;
    need(p.kind);
    if (!dock.clis) { bar.innerHTML = `<span class="faint">檢查主機上的 CLI…</span>`; return; }
    bar.innerHTML = `${p.kind ? `${win ? `<span class="use${win.used_percent >= 80 ? " hot" : ""}" title="${esc(u.windows.map((w) => `${w.label} ${Math.round(w.used_percent)}%`).join("、"))}">${esc(win.label)}已用 ${Math.round(win.used_percent)}%</span>` : ""}<button type="button" class="btn small" data-b="kind">${esc(KIND[p.kind])}${ic("chevron")}</button>${ms.length ? `<button type="button" class="btn small" data-b="model">${esc(m?.label || "模型")}${ic("chevron")}</button>` : ""}${(m || ms[0])?.efforts?.length ? `<button type="button" class="btn small" data-b="effort">${esc(EFF[p.effort] ? `思考：${EFF[p.effort]}` : "思考")}${ic("chevron")}</button>` : ""}<button type="button" class="btn small" data-b="safety">${SAFE[p.safety]}${ic("chevron")}</button>` : `<button type="button" class="btn small accent2" data-b="clis">${ic("download")}<span>安裝 CLI</span></button>`}`;
    const menu = { kind: () => [...dock.clis.filter((c) => c.there && KIND[c.id]).map((c) => ({ label: `${KIND[c.id]} ${c.there}`, current: c.id === p.kind, run: () => setPick({ kind: c.id, model: "", effort: "" }) })), "-", ...(u && !u.windows?.length ? [{ label: "看用量", run: () => { openTerm({ run: dock.clis.find((c) => c.id === p.kind)?.id || "" }); toast(u.note || "請在終端機裡看用量"); } }] : []), { label: "這台主機的 CLI…", run: () => clisDialog() }], model: () => [{ label: "預設模型", current: !p.model, run: () => setPick({ model: "", effort: "" }) }, ...ms.map((x) => ({ label: x.label, current: x.id === p.model, run: () => setPick({ model: x.id, effort: "" }) }))], effort: () => ["", ...(m || ms[0]).efforts].map((e) => ({ label: e ? EFF[e] || e : "預設", current: e === p.effort, run: () => setPick({ effort: e }) })), safety: () => Object.entries(SAFE).map(([v, t]) => ({ label: t, current: v === p.safety, run: () => setPick({ safety: v }) })) };
    bar.querySelectorAll("[data-b]").forEach((b) => (b.onclick = (e) => (b.dataset.b === "clis" ? clisDialog() : LoreShell.menu(e.currentTarget, menu[b.dataset.b]()))));
  }

  async function send() {
    const box = $("#chatIn"), text = box.value.trim(), p = pick(), s = study();
    if (!text || !p.kind) { if (!p.kind) clisDialog(); return; }
    if (!where().set) { L.workspace(s); return; }
    const block = dock.ask && bundle().blocks.some((b) => b.id === dock.ask) ? dock.ask : "";
    $("#chatGo").disabled = true;
    try {
      const t = await api.chatSend(s.id, { host_id: state.activeHostId, ...p, prompt: text, block_id: block });
      dock.chat = dock.chat && !dock.chat.err ? dock.chat : { turns: [] };
      if (dock.chatOf !== s.id) return;
      dock.chat.turns.push(t); dock.ask = ""; dock.texts[s.id] = ""; box.value = "";
      if (block) { await reload(); L.renderMain(); } // the server marks the block as asked
      paintDock(); watchChat();
    } catch (e) { say(e); $("#chatGo") && ($("#chatGo").disabled = false); }
  }

  function clisDialog(h = state.activeHostId) {
    const name = state.overview.hosts.find((x) => x.id === h)?.name || h, WORD = { same: "已對齊", differs: "版本不同", missing: "沒安裝", not_here: "這台 Mac 沒有", unknown: "查不到" };
    L.form({
      title: `${name} 的 CLI`,
      build(body) {
        const draw = (rows, inst) => {
          const todo = rows.filter((c) => ["missing", "differs"].includes(c.matches));
          body.innerHTML = `<table class="lab-table"><tbody>${rows.map((c) => `<tr><td><strong>${esc(c.name)}</strong><div class="muted mono" style="font-size:12.5px">${esc(c.there || "—")}${c.matches === "differs" ? ` → ${esc(c.here)}` : ""}</div>${(inst?.rows?.[c.id] && inst.rows[c.id] !== "ok" ? inst.rows[c.id] : c.note) ? `<div class="muted" style="font-size:13px">${esc(inst?.rows?.[c.id] && inst.rows[c.id] !== "ok" ? inst.rows[c.id] : c.note)}</div>` : ""}</td><td class="nowrap"><span class="pill ${c.matches === "same" ? "ok" : c.matches === "differs" || c.matches === "missing" ? "warn" : ""}">${inst?.running && inst.rows?.[c.id] === "" ? "安裝中…" : WORD[c.matches]}</span></td><td class="nowrap" style="text-align:right">${c.there && c.login && c.signed_in !== true ? `<button type="button" class="btn small" data-in="${esc(c.id)}">登入</button>` : c.signed_in ? `<span class="muted">已登入</span>` : ""}</td></tr>`).join("")}</tbody></table>${todo.length && !inst?.running ? `<div class="blk-foot"><button type="button" class="btn primary" id="cliGo">${ic("download")}<span>${todo.some((c) => c.matches === "missing") ? "一鍵安裝" : "對齊版本"}</span></button></div>` : ""}`;
          body.querySelectorAll("[data-in]").forEach((b) => (b.onclick = () => { body.closest("dialog")?.close(); openTerm({ host_id: h, run: rows.find((c) => c.id === b.dataset.in).login }); }));
          const go = $("#cliGo", body);
          if (go) go.onclick = async () => {
            go.disabled = true;
            try {
              let i = await api.clisInstall(h, []);
              while (i.running && body.isConnected) { draw(rows, i); await new Promise((r) => setTimeout(r, 2000)); i = await api.clisInstalled(h, i.job); }
              if (body.isConnected) draw((dock.clis = await api.clis(h)), i);
              paintDock();
            } catch (e) { say(e); if (body.isConnected) draw(rows); }
          };
        };
        body.innerHTML = `<div class="muted">檢查中…</div>`;
        api.clis(h).then((rows) => { dock.clis = rows; draw(rows); paintBar(); }).catch((e) => (body.innerHTML = `<div class="turn-err">${esc(e.message)}</div>`));
      },
      actions: [{ label: "關閉" }],
    });
  }

  // a terminal keeps its element: painting the dock again must not end what is on its screen
  async function openTerm(o = {}) {
    dock.open = true;
    try {
      const t = await api.termOpen({ host_id: state.activeHostId, cwd: where().set ? where().dir : "", session: "", run: "", cols: 100, rows: 24, ...o });
      dock.terms.push(t); dock.tab = dock.focus = t.id; paintDock();
    } catch (e) { say(e); }
  }
  function attach(id) {
    if (dock.xt[id]) return dock.xt[id];
    const css = getComputedStyle(document.documentElement), v = (n) => css.getPropertyValue(n).trim();
    const el = T(`<div class="xt"></div>`), term = new window.Terminal({ fontFamily: v("--mono") || "Menlo", fontSize: 13, cursorBlink: true, allowProposedApi: true, macOptionClickForcesSelection: true, theme: { background: v("--panel"), foreground: v("--text"), cursor: v("--accent-text"), selectionBackground: v("--accent-soft") } }), fit = new window.FitAddon.FitAddon();
    term.loadAddon(fit);
    const x = (dock.xt[id] = { el, term, fit, ws: null, open: false });
    const link = () => {
      const ws = (x.ws = new WebSocket(`ws://${location.host}/api/terms/${encodeURIComponent(id)}/ws`)); ws.binaryType = "arraybuffer";
      ws.onopen = () => { term.reset(); ws.send(JSON.stringify({ cols: term.cols, rows: term.rows })); };
      ws.onmessage = (m) => term.write(typeof m.data === "string" ? m.data : new Uint8Array(m.data));
      ws.onclose = async () => { if (!dock.xt[id]) return; const t = (await api.terms2().catch(() => null))?.find((y) => y.id === id); if (t?.alive) setTimeout(link, 1000); else { term.write("\r\n\x1b[2m已結束\x1b[0m\r\n"); } };
    };
    // text selected in tmux arrives as OSC 52: onto this Mac's clipboard. A request to read it is not answered.
    term.parser.registerOscHandler(52, (d) => { const b = d.split(";")[1]; if (b && b !== "?") try { navigator.clipboard.writeText(new TextDecoder().decode(Uint8Array.from(atob(b), (c) => c.charCodeAt(0)))).catch(() => {}); } catch { /* not base64 */ } return true; });
    const enc = new TextEncoder();
    term.onData((d) => x.ws?.readyState === 1 && x.ws.send(enc.encode(d)));
    term.onResize(({ cols, rows }) => x.ws?.readyState === 1 && x.ws.send(JSON.stringify({ cols, rows })));
    x.start = (focus) => { if (!x.open) { term.open(el); x.open = true; fit.fit(); link(); } else fit.fit(); if (focus) term.focus(); };
    new ResizeObserver(() => el.clientWidth && x.open && fit.fit()).observe(el);
    return x;
  }

  function paintDock() {
    const el = $("#dock"), s = study(), on = Boolean(s && state.view !== "lobby");
    el.hidden = !on;
    if (!on) return;
    if (dock.tab !== "agent" && !dock.terms.some((t) => t.id === dock.tab)) dock.tab = "agent";
    const draft = dock.texts[s.id] || "", focused = document.activeElement?.id === "chatIn", n = (t) => { const same = dock.terms.filter((x) => x.host_id === t.host_id); return (state.overview.hosts.find((h) => h.id === t.host_id)?.name || t.title) + (same.length > 1 ? ` ${same.indexOf(t) + 1}` : ""); };
    el.classList.toggle("shut", !dock.open);
    el.style.height = dock.open ? `${dock.h}px` : "";
    el.innerHTML = `<div class="dock-grip" aria-hidden="true"></div><div class="dock-hd"><button type="button" class="dock-t${dock.tab === "agent" ? " on" : ""}" data-t="agent">${ic("spark")}<span>Agent</span></button><div class="dock-tabs">${dock.terms.map((t) => `<span class="dock-tw"><button type="button" class="dock-t${dock.tab === t.id ? " on" : ""}" data-t="${esc(t.id)}">${ic("term")}<span>${esc(n(t))}</span></button><button type="button" class="ico tiny" data-tx="${esc(t.id)}" aria-label="關閉終端機">${ic("x")}</button></span>`).join("")}</div><button type="button" class="ico small" id="termNew" aria-label="新終端機" title="新終端機">${dock.terms.length ? ic("plus") : ic("term")}</button><span class="sp"></span><span id="dockPick"></span><button type="button" class="ico small" id="dockShut" aria-label="${dock.open ? "收起" : "展開"}">${ic(dock.open ? "chevron" : "chevronUp")}</button></div>${dock.open ? `<div class="dock-body">${dock.tab === "agent" ? `<div id="chatFeed"></div><form id="chatForm">${dock.ask ? `<span class="pill">${esc(bundle().blocks.find((b) => b.id === dock.ask)?.title || "")} <button type="button" class="ghost" id="askX" aria-label="不指定區塊">✕</button></span>` : ""}<textarea id="chatIn" rows="1" placeholder="跟 agent 說…"></textarea>${last()?.state === "running" ? `<button type="button" class="btn" id="chatStop">停止</button>` : `<button type="submit" class="btn accent2" id="chatGo">${ic("send")}<span>送出</span></button>`}</form>` : ""}</div>` : ""}`;
    // also when the code panel opens and leaves less room
    new ResizeObserver(() => $(".dock-tabs .on", el)?.scrollIntoView({ block: "nearest", inline: "nearest" })).observe($(".dock-tabs", el));
    const body = $(".dock-body", el);
    if (body && dock.tab === "agent") {
      paintFeed(); paintBar();
      const box = $("#chatIn"), grow = () => { box.style.height = "auto"; box.style.height = `${Math.min(box.scrollHeight + 2, 130)}px`; };
      if ($("#askX")) $("#askX").onclick = () => { dock.ask = ""; paintDock(); };
      box.value = draft; box.oninput = () => { dock.texts[s.id] = box.value; grow(); }; grow(); if (focused) box.focus();
      // Enter while a Chinese input method is choosing a word is not a send
      box.onkeydown = (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); if ($("#chatGo")) send(); } };
      $("#chatForm").onsubmit = (e) => { e.preventDefault(); send(); };
      if ($("#chatStop")) $("#chatStop").onclick = async () => { const id = last().id; try { await api.chatStop(s.id, id); } catch (e) { say(e); if (!(await LoreShell.ask($("#chatStop"), ["不等這一句了？它可能還在主機上跑。"], [{ label: "繼續等", value: false }, { label: "不等了", value: true, primary: true }]))) return; try { await api.chatStop(s.id, id, true); } catch (x) { return say(x); } } dock.chat = await api.chat(s.id).catch(() => dock.chat); paintDock(); };
    } else if (body) { const x = attach(dock.tab); body.append(x.el); requestAnimationFrame(() => x.start(dock.focus === dock.tab)); dock.focus = ""; const g = L.gpu(); if (g) $("#dockPick").innerHTML = g; }
    el.querySelectorAll("[data-t]").forEach((b) => (b.onclick = () => { dock.tab = dock.focus = b.dataset.t; dock.open = true; keep("dock", true); paintDock(); }));
    el.querySelectorAll("[data-tx]").forEach((b) => (b.onclick = async () => { const id = b.dataset.tx; try { await api.termClose(id); } catch (e) { return say(e); } const x = dock.xt[id]; delete dock.xt[id]; x?.ws?.close(); x?.term.dispose(); dock.terms = dock.terms.filter((t) => t.id !== id); paintDock(); }));
    $("#termNew").onclick = async (e) => { const at = e.currentTarget, live = await api.termSessions(state.activeHostId).catch(() => []), open = dock.terms.map((t) => t.session), more = live.filter((x) => !open.includes(x)); if (!more.length) return openTerm(); LoreShell.menu(at, [{ icon: "plus", label: "新終端機", run: () => openTerm() }, "-", ...more.map((x) => ({ label: `接回 ${x}`, run: () => openTerm({ session: x }) }))]); };
    $("#dockShut").onclick = () => { dock.open = !dock.open; keep("dock", dock.open); paintDock(); };
    const grip = $(".dock-grip", el);
    grip.onpointerdown = (e) => { if (!dock.open) return; e.preventDefault(); grip.setPointerCapture(e.pointerId); const y = e.clientY, h = dock.h; grip.onpointermove = (m) => { dock.h = Math.round(Math.max(150, Math.min(innerHeight * 0.7, h + y - m.clientY))); el.style.height = `${dock.h}px`; }; const end = () => { grip.onpointermove = null; keep("dockH", dock.h); }; grip.onpointerup = end; grip.onpointercancel = end; };
  }

  // the results of the study's hosts, once each time it is opened
  let synced = "";
  async function syncResults() {
    const s = study();
    if (!s || synced === s.id) return;
    synced = s.id;
    try { const r = await api.resultsSync(s.id); if (r.runs?.length) { if (state.activeStudyId === s.id) await refresh(); toast(`收回 ${r.runs.length} 次執行的結果`); } if (r.problems?.length) toast(r.problems[0], true); } catch (e) { say(e); }
  }

  return {
    agentOf: (h) => dock.pick[h]?.kind || "",
    useAgent(h, kind) { dock.pick[h] = { ...dock.pick[h], kind, model: "", effort: "" }; keep("pick", dock.pick); paintDock(); },
    openDiff, renderOverview, paintTree, paintQueue, paintCode, paintDock, openCode, saveCode, clisDialog,
    around() {
      // another host or study: a file without changes closes; one with changes stays, and saves to where it came from
      if (state.codeOpen && !state.fileDirty && (state.openHost !== state.activeHostId || state.openStudy !== state.activeStudyId)) Object.assign(state, { codeOpen: false, openFilePath: null, diff: "" });
      paintTree();
      if (!up.loaded) fetchUploads(); else paintQueue();
      paintCode(); loadDock(); paintDock(); syncResults(); },
  };
};
