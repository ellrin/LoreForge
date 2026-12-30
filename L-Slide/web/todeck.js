// 論文報告 (home tile 01 開始): an L-Paper paper or an L-Reader paper becomes a
// paper-report deck (POST /api/todeck, crates/server/src/todeck.rs), then opens here.
// L-Paper's 做成簡報 calls the same route from its side.
// The job view (progress, then the review window) is below the dialog code: the work runs
// on the server as a job (docs/paper-deck.md); this page only watches it, so closing never stops it.
"use strict";

// research: the research the deck is for (research-page.js); its record in L-Lab is a third source
const PD = { src: "pc", list: null, pick: null, busy: false, research: null };
const pdPref = (() => {
  let v = {};
  try { v = JSON.parse(localStorage.getItem("sc.todeck") ?? "{}") ?? {}; } catch {}
  return { get: (k, d) => v[k] ?? d, set: (k, x) => { v[k] = x; try { localStorage.setItem("sc.todeck", JSON.stringify(v)); } catch {} } };
})();

function pdSeg(el, key, def) {
  const cur = pdPref.get(key, def);
  el.querySelectorAll("button").forEach((b) => {
    b.setAttribute("aria-pressed", String(b.dataset.v === cur));
    b.onclick = () => { pdPref.set(key, b.dataset.v); el.querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(x === b))); };
  });
}

async function openPaperDeck(research = null) {
  if (PD.busy) { $("#dlgPaper").showModal(); return; }
  PD.research = research;
  const links = research?.stages.flatMap((s) => s.links.map((l) => ({ ...l, stage: s.stage }))) ?? [];
  const lab = links.some((l) => l.app === "lb"), written = research?.stages.find((s) => s.stage === "paper")?.pct > 0;
  const paper = links.filter((l) => l.app === "pc" && l.stage === "paper").pop();
  $("#pdSrc [data-src=lab]").hidden = !lab;
  $("#dlgPaper h2").textContent = research ? "做成簡報" : "論文報告";
  $("#pdSrcLabel").textContent = research ? "來源" : "論文";
  // a paper with nothing in it yet makes no deck; the experiments do
  PD.src = (paper && written) || !lab ? "pc" : "lab";
  // the link names the main file, the list the folder: unmatched, another paper's deck was made
  PD.pick = PD.linked = paper ? paper.key.replace(/\/[^/]*\.tex$/, "") : null;
  pdSeg($("#pdLen"), "length", "standard");
  pdSeg($("#pdLang"), "lang", "zh");
  pdSeg($("#pdNotes"), "notes", "zh");
  $$("#pdSrc button").forEach((b) => (b.onclick = () => { PD.src = b.dataset.src; PD.pick = PD.src === "pc" ? PD.linked : null; pdPapers(); }));
  // bases: the same thumbnails as 新簡報
  const box = $("#pdBases");
  box.textContent = "";
  const styles = S.info?.style_list ?? (S.info?.styles ?? []).map((id) => ({ id, name: id, previews: 0 }));
  const want = styles.some((s) => s.id === pdPref.get("style")) ? pdPref.get("style") : styles[0]?.id;
  const frames = [];
  for (const st of styles) {
    const l = document.createElement("label");
    l.className = "base-opt";
    l.title = st.name;
    l.innerHTML = `<input type="radio" name="pdbase"><div class="thumb16"></div><span></span>`;
    const r = l.querySelector("input");
    r.value = st.id;
    r.checked = st.id === want;
    r.onchange = () => pdPref.set("style", st.id);
    l.querySelector("span").textContent = st.name;
    box.append(l);
    frames.push([l.querySelector(".thumb16"), st.id]);
  }
  $("#dlgPaper").showModal();
  const scrollRoot = box.closest(".np-body");
  for (const [frame, id] of frames) {
    if (typeof observeStyleCover === "function") observeStyleCover(frame, id, scrollRoot);
    else drawStyleCover(frame, id).catch(() => frame.classList.add("blank"));
  }
  PD.list = null;
  pdPeople();
  await pdPapers();
}

/** 報告者／指導教授: L-Paper's people (id + name); the last choice comes back selected. */
async function pdPeople() {
  const row = $("#pdWho");
  let v = null;
  try { v = await api("/api/todeck/people"); } catch {}
  const list = v?.people ?? [];
  row.hidden = !list.length;
  for (const [sel, cur] of [[$("#pdPresenter"), v?.presenter], [$("#pdSupervisor"), v?.supervisor]]) {
    sel.textContent = "";
    sel.append(new Option("—", ""), ...list.map((p) => new Option(p.name, p.id)));
    sel.value = cur ?? "";
  }
}

async function pdPapers() {
  $$("#pdSrc button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.src === PD.src)));
  const box = $("#pdPapers");
  if (PD.src === "lab") {
    const d = document.createElement("div");
    d.className = "empty";
    d.textContent = "用實驗的設計和結果做，每個數字都和紀錄對過";
    box.replaceChildren(d);
    PD.pick = "lab";
    $("#pdGo").disabled = false;
    return;
  }
  if (!PD.list) {
    box.innerHTML = `<div class="empty">…</div>`;
    try { PD.list = await api("/api/todeck/papers"); } catch (e) { box.innerHTML = ""; toast(e.message, true); return; }
  }
  const items = (PD.src === "pc" ? PD.list.pc : PD.list.lr.filter((p) => p.pdf)) ?? [];
  box.textContent = "";
  if (!items.length) {
    const d = document.createElement("div");
    d.className = "empty";
    d.textContent = PD.src === "pc" ? "L-Paper 沒有論文" : "L-Reader 沒有論文";
    box.append(d);
  }
  const key = (p) => p.path ?? p.sha;
  if (!items.some((p) => key(p) === PD.pick)) PD.pick = items[0] && !(PD.src === "pc" && PD.linked) ? key(items[0]) : null;
  for (const p of items) {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "radio");
    b.setAttribute("aria-checked", String(key(p) === PD.pick));
    b.innerHTML = `<span class="t"></span><span class="w"></span>`;
    b.querySelector(".t").textContent = p.title;
    b.querySelector(".w").textContent = p.name ?? "";
    b.title = p.title;
    b.onclick = () => { PD.pick = key(p); box.querySelectorAll("button").forEach((x) => x.setAttribute("aria-checked", String(x === b))); };
    b.ondblclick = () => pdCreate();
    box.append(b);
  }
  $("#pdGo").disabled = !PD.pick;
}

/** Make the deck; `engine` = the other engine after a route could not run (改用本機／改用 Claude). */
async function pdCreate(engine, mode = "review") {
  if (PD.busy || !PD.pick) return;
  const style = $("#pdBases input:checked")?.value;
  PD.busy = true;
  $("#pdGo").disabled = true;
  $("#pdBar").hidden = false;
  try {
    const source = PD.src === "pc" ? { kind: "pc", path: PD.pick } : PD.src === "lr" ? { kind: "lr", sha: PD.pick } : { kind: "lab", bundle: await LoreResearch.lab(PD.research) };
    const r = await fetch("/api/todeck", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ source, research: PD.research?.id, style, length: pdPref.get("length", "standard"), lang: pdPref.get("lang", "zh"), notes: pdPref.get("notes", "zh"), engine, mode, ...($("#pdWho").hidden ? {} : { presenter: $("#pdPresenter").value, supervisor: $("#pdSupervisor").value }) }) });
    const v = await r.json().catch(() => ({}));
    if (!r.ok) {
      const alt = v.alternative;
      toast(humanError(v.error ?? `${r.status}`), { err: true, action: alt ? { label: alt.label, run: () => pdCreate(alt.engine, mode) } : null, ms: 9000 });
      return;
    }
    $("#dlgPaper").close();
    window.LoreResearch?.hide();
    if (v.job) TDJ.open(v.job); else openByName(v.name);
  } catch (e) {
    toast(e.message, true);
  } finally {
    PD.busy = false;
    $("#pdBar").hidden = true;
    $("#pdGo").disabled = !PD.pick;
  }
}

(() => {
  $("#tilePaper").onclick = () => openPaperDeck();
  // two ways in: 先看大綱 (the primary: the review window) and 直接產生 (defaults, no review)
  const go = $("#pdGo");
  go.firstChild.textContent = "先看大綱";
  const direct = document.createElement("button");
  direct.type = "button";
  direct.className = "btn small";
  direct.id = "pdDirect";
  direct.textContent = "直接產生";
  direct.onclick = () => pdCreate(undefined, "direct");
  go.before(direct);
  new MutationObserver(() => { direct.disabled = go.disabled; }).observe(go, { attributes: true, attributeFilter: ["disabled"] });
  $("#paperForm").onsubmit = (e) => { e.preventDefault(); pdCreate(); };
  $$("#dlgPaper .close").forEach((b) => (b.onclick = () => $("#dlgPaper").close()));
})();

// ───────────────────────── the job view ─────────────────────────
// Wire shapes (docs/paper-deck.md §API) are kept in `TDAPI` only; `TDMOCK` stands in with the same
// methods for ?job=mock (&at=run|model|review|rewrite|done|interrupted) so every state can be looked at;
// with at=review: &iv=0 = no candidates (the interview call failed), &brief=1 = 我想補充 lines already in the job.
const TD_STAGES = [
  ["source", "讀論文"], ["notation", "對照表"], ["terms", "名詞"], ["profile", "風格"],
  ["outline", "大綱"], ["review", "微調"], ["slides", "投影片"], ["polish", "排版"],
];
const TD_KINDS = { cover: "封面", title: "封面", section: "章節", divider: "章節", hero: "主視覺", showcase: "展示", cards: "卡片", background: "背景", challenge: "問題", overview: "總覽", method: "方法", loss: "損失", training: "訓練細節", results: "結果", ablation: "消融", visual: "視覺化", content: "內容", demo: "功能", case: "案例", opinion: "我的看法", summary: "總結", takeaway: "Take home", closing: "結尾", thanks: "致謝" };

const TDAPI = {
  async j(path, opt) {
    const r = await fetch(path, opt);
    const v = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(humanError(v.error ?? `${r.status}`));
    return v;
  },
  post(path, body) { return this.j(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body ?? {}) }); },
  get: (id, opt) => TDAPI.j(`/api/todeck/jobs/${encodeURIComponent(id)}`, opt),
  events: (id, after = 0, opt) => TDAPI.j(`/api/todeck/jobs/${encodeURIComponent(id)}/events?after=${encodeURIComponent(after)}`, opt),
  list: () => TDAPI.j("/api/todeck/jobs?unfinished=1").then((v) => v.jobs ?? v),
  stop: (id) => TDAPI.post(`/api/todeck/jobs/${encodeURIComponent(id)}/stop`),
  resume: (id) => TDAPI.post(`/api/todeck/jobs/${encodeURIComponent(id)}/resume`),
  discard: (id) => TDAPI.j(`/api/todeck/jobs/${encodeURIComponent(id)}`, { method: "DELETE" }),
  review: (id, body) => TDAPI.post(`/api/todeck/jobs/${encodeURIComponent(id)}/review`, body),
  params: (id, body) => TDAPI.post(`/api/todeck/jobs/${encodeURIComponent(id)}/params`, body),
};

// A synthetic job on a client clock: stages advance by time, the review stage waits for the author.
const TDMOCK = (() => {
  const q = new URL(location.href).searchParams;
  const at = q.get("at") ?? "run";
  let t0 = Date.now(), reviewed = null, stopped = false, redoAt = 0, seq = 1;
  const options = { length: "standard", lang: "zh", notes: "zh", style: null, brief: q.get("brief") === "1" ? ["提到我之前做的稀疏訊號去噪", "這個方法在小資料集上我試過，結果不穩"] : [] };
  const svg = (c, n) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' width='64' height='40'><rect width='64' height='40' fill='${c}'/><text x='32' y='25' font-size='14' text-anchor='middle' fill='#fff' font-family='sans-serif'>${n}</text></svg>`)}`;
  const figures = [1, 2, 3, 4, 5, 6, 7, 8].map((n) => ({
    id: `fig${n}`,
    label: `圖 ${n}`,
    caption: `Sparse signal alignment visualization for stage ${n} across noise regimes`,
    thumb: svg(["#4a7", "#58b", "#a65", "#86a"][n % 4], n),
  }));
  const outline = [
    ["title", "封面", [], "題目、作者、日期"], ["background", "研究背景", ["fig1"], "為什麼這個問題重要"],
    ["problem", "現有方法的缺口", [], "三個限制"], ["method", "整體架構", ["fig2"], "四個模組串成一條流程"],
    ["method", "模組一：編碼器", ["fig3"], "把輸入壓成固定長度的表示"], ["method", "模組二：對齊", ["fig4", "fig5"], "對齊損失的設計"],
    ["result", "主要結果", ["fig6"], "比基線高 4.2 個百分點"], ["result", "消融實驗", ["fig7"], "每個模組都有貢獻"],
    ["discussion", "限制與討論", [], "資料量小、只測一個領域"], ["conclusion", "Take home", [], "三句話帶走"],
  ].map(([kind, title, figs, point], i) => ({ id: `s${i + 1}`, kind, title, figs, point }));
  const unknown = ["contrastive loss", "InfoNCE", "ablation", "temperature τ", "hard negative", "MoCo", "projection head", "linear probe", "cosine schedule", "EMA teacher", "BYOL", "SimCLR"].map((term, i) => ({ term, n: 12 - i }));
  const title = "Contrastive Learning for Sparse Signals";
  let suggestions = [
    { op: "split", id: "s6", title: "模組二：對齊損失", point: "溫度 τ 決定負樣本的權重", reason: "兩張圖加公式，一頁放不下" },
    { op: "figure", id: "s3", fig: "fig8", reason: "缺口這頁沒有圖" },
    { op: "move", id: "s9", to: "s10", reason: "你的簡報習慣把討論放在 Take home 後" },
    { op: "retitle", id: "s7", title: "主要結果：比基線高 4.2 點", reason: "你的結果頁標題常用「：」句型" },
  ];
  // 預想選項: candidates for some pages' points and for 我想補充, each with the records it came from
  const interview = q.get("iv") === "0" ? null : {
    points: [
      ["s2", [["稀疏訊號的標註很貴，所以要靠沒有標註的資料", ["paper:sec1"]], ["現有方法在稀疏訊號上掉得最多", ["paper:fig1", "paper:tab1"]], ["這是我去噪研究遇到的同一個瓶頸", ["pc:sparse-denoising"]]]],
      ["s4", [["四個模組，只有對齊是新的", ["paper:fig2"]], ["編碼器沿用舊的，改的是怎麼配對", ["paper:fig2", "paper:sec3"]]]],
      ["s6", [["溫度 τ 決定難的負樣本有多重", ["paper:eq4", "card:infonce"]], ["對齊損失就是 InfoNCE 換了配對方式", ["card:infonce"]], ["τ 太小會不穩，這頁要講原因", ["paper:fig5"]]]],
      ["s7", [["比基線高 4.2 個百分點，稀疏的子集差最多", ["paper:tab2"]], ["贏在稀疏資料，密集資料打平", ["paper:tab2", "paper:fig6"]]]],
      ["s9", [["只測一個領域，我的資料上還要再驗證", ["paper:sec6", "pc:sparse-denoising"]]]],
    ].map(([id, cands]) => ({ id, cands: cands.map(([text, from]) => ({ text, from })) })),
    brief: [["提到我之前做的稀疏訊號去噪，這篇補上了對齊這一步", ["pc:sparse-denoising"]], ["上次組會講過 InfoNCE，這次只講它改了哪裡", ["deck:infonce-talk", "card:infonce"]], ["我的資料比論文的更稀疏，結果頁要提這個差別", ["pc:sparse-denoising", "paper:tab1"]]].map(([text, from]) => ({ text, from })),
    records: [["paper:sec1", "Introduction"], ["paper:sec3", "Method"], ["paper:sec6", "Limitations"], ["paper:fig1", "圖 1"], ["paper:fig2", "圖 2"], ["paper:fig5", "圖 5"], ["paper:fig6", "圖 6"], ["paper:tab1", "表 1"], ["paper:tab2", "表 2"], ["paper:eq4", "式 (4)"], ["pc:sparse-denoising", "Denoising Sparse Signals without Labels: A Contrastive View of Alignment across Scales"], ["deck:infonce-talk", "InfoNCE in one hour"], ["card:infonce", "InfoNCE"]].map(([id, label]) => ({ id, label })),
  };
  function snapshot() {
    if (at === "interrupted") return { id: "mock", title, state: "interrupted", step: 4, stages: TD_STAGES.map(([id], i) => ({ id, state: i < 3 ? "done" : "pending", ms: i < 3 ? 4000 : 0 })) };
    const dur = [6, 3, 5, 2, 14];
    const el = at === "review" || at === "rewrite" || at === "done" ? 1e6 : at === "model" ? 17 + (Date.now() - t0) / 1000 : (Date.now() - t0) / 1000;
    let acc = 0, cur = null;
    const st = dur.map((d, i) => {
      const s = { id: TD_STAGES[i][0], state: "pending", ms: 0, f: Math.min(1, Math.max(0, (el - acc) / d)) };
      if (el >= acc + d) { s.state = "done"; s.ms = d * 1000; }
      else if (cur == null) { cur = i; s.state = "running"; s.ms = (el - acc) * 1000; }
      acc += d;
      return s;
    });
    st[0].counts = { fig: Math.round(8 * st[0].f), figTotal: 8, table: Math.round(3 * st[0].f), eq: Math.round(5 * st[0].f) };
    st[1].counts = { entries: Math.round(17 * st[1].f) };
    st[2].counts = { terms: Math.round(42 * st[2].f), unknown: Math.round(12 * st[2].f) };
    if (st[4].state === "running") { st[4].chars = Math.round(1840 * st[4].f); st[4].agoMs = 700 + (Math.floor(el) % 3) * 900; }
    const reviewing = cur == null;
    const out = { id: "mock", title, state: reviewing ? "review" : "running", stage: reviewing ? "review" : TD_STAGES[cur][0] };
    out.stages = TD_STAGES.map(([id], i) => st[i] ?? { id, state: "pending", ms: 0 });
    if (reviewing) { out.stages[5] = { id: "review", state: "running", ms: 0 }; out.review = { outline, figures, unknown, suggestions, ...(interview ? { interview } : {}) }; }
    out.options = { ...options, brief: [...options.brief], style: options.style ?? S.info?.style_list?.[0]?.id ?? S.info?.styles?.[0] ?? null };
    // 語言／長度／補充 changed: the outline is written again for a few seconds (at=rewrite: stays there)
    if (at === "rewrite" && !redoAt) redoAt = Date.now();
    if (redoAt && (at === "rewrite" || Date.now() - redoAt < 3500) && !reviewed) {
      out.state = "running";
      out.stages = TD_STAGES.map(([id], i) => ({ id, state: i < 4 ? "done" : i === 4 ? "running" : "pending", ms: i === 4 ? Date.now() - redoAt : 4000 }));
      out.stages[4].chars = Math.round((Date.now() - redoAt) / 2); out.stages[4].agoMs = 300;
      delete out.review;
    }
    if (reviewed || at === "done") {
      out.state = "done";
      out.deck = "demo";
      out.stages = TD_STAGES.map(([id]) => ({ id, state: "done", ms: 5000, counts: id === "slides" ? { slide: 12, slides: 12 } : id === "polish" ? { checks: 23 } : undefined }));
    }
    if (stopped) out.state = "stopped";
    out.seq = seq;
    return out;
  }
  return {
    get: async () => snapshot(),
    events: async (_id, _after, opt) => {
      await new Promise((ok, rej) => {
        const t = setTimeout(ok, 1000);
        opt?.signal?.addEventListener("abort", () => {
          clearTimeout(t);
          rej(Object.assign(new Error("aborted"), { name: "AbortError" }));
        }, { once: true });
      });
      seq++;
      return snapshot();
    },
    list: async () => [],
    stop: async () => { stopped = true; seq++; },
    resume: async () => { stopped = false; t0 = Date.now(); seq++; },
    discard: async () => {},
    review: async (_id, body) => { reviewed = body; window.__tdReview = body; seq++; },
    params: async (_id, body) => {
      if ((body.lang && body.lang !== options.lang) || (body.length && body.length !== options.length) || (body.brief && JSON.stringify(body.brief) !== JSON.stringify(options.brief))) { redoAt = Date.now(); suggestions = []; seq++; }
      window.__tdParams = body;
      const { outline: _rows, ...rest } = body;
      Object.assign(options, rest);
    },
  };
})();
const tdApi = () => (new URL(location.href).searchParams.get("job") === "mock" || TDJ.id === "mock" ? TDMOCK : TDAPI);

/** The finished deck, with its 排版用字 report open in the right panel (in-place when possible). */
async function openReport(name) {
  if (typeof window.openDeck === "function") {
    try {
      TDJ.close(true);
      const u = new URL(location.href);
      u.search = `?deck=${encodeURIComponent(name)}`;
      try { history.replaceState(null, "", u); } catch {}
      await window.openDeck(name, { polish: true });
      return;
    } catch {}
  }
  location.search = `?deck=${encodeURIComponent(name)}&polish=1`;
}

const TDJ = (() => {
  const E = (tag, attrs = {}, ...kids) => {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (v == null || v === false) continue;
      if (k === "class") e.className = v;
      else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) e.append(c);
    return e;
  };
  const J = { id: null, snap: null, at: 0, seq: 0, timer: 0, ac: null, watchGen: 0, root: null, visible: false, mode: "", prog: null, busy: false, live: false, pill: null };
  const fmt = (ms) => { const s = Math.max(0, Math.round(ms / 1000)); return s < 60 ? `${s} 秒` : `${Math.floor(s / 60)} 分 ${String(s % 60).padStart(2, "0")} 秒`; };
  const ic = (name) => { const s = document.createElement("span"); s.dataset.icon = name; s.style.display = "inline-flex"; return s; };
  const paint = (el) => { try { paintIcons(el); } catch {} };

  function syncPill() {
    const active = !J.visible && J.id && (J.snap?.state === "running" || J.snap?.state === "review");
    if (!active) {
      if (J.pill) { J.pill.remove(); J.pill = null; }
      return;
    }
    const host = (typeof shell !== "undefined" && shell?.slots?.right) || $("header.top .slot-right");
    if (!host) return;
    if (!J.pill) {
      J.pill = E("button", { type: "button", id: "tdJobPill", class: "tdj-pill", onclick: () => J.id && open(J.id) }, E("i", { "aria-hidden": "true" }), E("span", { class: "lbl" }));
      host.prepend(J.pill);
    }
    const isReview = J.snap.state === "review";
    J.pill.className = `tdj-pill ${J.snap.state}`;
    J.pill.querySelector(".lbl").textContent = isReview ? "大綱待確認" : "論文報告進行中…";
    J.pill.title = J.snap.title ? `${J.snap.title}（點此檢視）` : "檢視論文報告進度";
  }

  function countText(st) {
    const c = st.counts;
    if (!c) return "";
    const p = [];
    if (c.figTotal != null) p.push(`圖 ${c.fig ?? 0}/${c.figTotal}`);
    if (c.table != null) p.push(`表 ${c.table}`);
    if (c.eq != null) p.push(`方程式 ${c.eq}`);
    if (c.entries != null) p.push(`條目 ${c.entries}`);
    if (c.terms != null) p.push(c.unknown != null ? `名詞 ${c.terms} → 不熟 ${c.unknown}` : `名詞 ${c.terms}`);
    if (c.slides != null) p.push(c.slide != null ? `第 ${c.slide}/${c.slides} 頁` : `${c.slides} 頁`);
    if (c.checks != null) p.push(`檢查 ${c.checks} 項`);
    return p.join(" · ");
  }

  function shellEl() {
    if (J.root) return J.root;
    J.root = E("section", { class: "tdj", id: "tdJob", "aria-label": "論文報告" });
    document.body.append(J.root);
    return J.root;
  }

  function head(snap, extra) {
    const h = E("header", { class: "tdj-head" },
      E("h2", {}, snap?.title ?? "論文報告"),
      E("span", { class: "grow", style: "flex:1" }),
      extra,
      E("button", { type: "button", class: "ico close", "aria-label": "關閉 Esc", onclick: () => close(false) }, ic("x")));
    paint(h);
    return h;
  }
  const spacer = () => E("span", { style: "flex:1" });
  const stepOf = (snap) => snap.stages.filter((s) => s.state === "done").length + 1;

  // ── progress (structural DOM built only on change; 1s ticker updates time spans in place) ──
  function progressKey(snap) {
    const warns = [...new Set([...(snap.warnings ?? []), ...(snap.result?.warnings ?? [])])];
    return JSON.stringify([
      snap.id, snap.title ?? "", snap.state, snap.error ?? "", snap.step ?? "", snap.deck ?? "",
      warns,
      TD_STAGES.map(([id]) => {
        const st = snap.stages.find((x) => x.id === id) ?? { id, state: "pending" };
        return [id, st.state, countText(st), st.chars ?? null];
      }),
    ]);
  }

  function tickProgress() {
    if (!J.id || !J.visible || J.mode !== "progress" || !J.prog || !J.snap) return;
    const snap = J.snap;
    const now = Date.now() - J.at;
    for (const [id, ref] of J.prog.rows) {
      const st = snap.stages.find((x) => x.id === id) ?? { id, state: "pending", ms: 0 };
      const run = st.state === "running" && snap.state === "running";
      const el = st.state === "done" ? st.ms : st.state === "running" ? st.ms + (run ? now : 0) : 0;
      const tmText = el > 0 ? fmt(el) : "";
      if (ref.tm.textContent !== tmText) ref.tm.textContent = tmText;
      if (ref.ago && run && st.chars != null) {
        const ago = (st.agoMs ?? 0) + now;
        const agoText = `${Math.max(1, Math.round(ago / 1000))} 秒前還在寫`;
        if (ref.ago.textContent !== agoText) ref.ago.textContent = agoText;
        ref.ago.classList.toggle("stale", ago > 30000);
      }
    }
  }

  function paintProgress() {
    const snap = J.snap;
    const key = progressKey(snap);
    if (J.mode === "progress" && J.prog?.key === key) {
      tickProgress();
      return;
    }
    const root = shellEl();
    const list = E("ol", { class: "tdj-stages" });
    const rows = new Map();
    for (const [id, name] of TD_STAGES) {
      const st = snap.stages.find((x) => x.id === id) ?? { id, state: "pending", ms: 0 };
      const run = st.state === "running" && snap.state === "running";
      const parts = [];
      const ct = countText(st);
      if (ct) parts.push(E("span", {}, ct));
      let agoEl = null;
      if (run && st.chars != null) {
        parts.push(E("span", {}, `${st.chars.toLocaleString()} 字`));
        agoEl = E("span", { class: "ago" }, "");
        parts.push(agoEl);
      }
      const tmEl = E("span", { class: "tm" }, "");
      rows.set(id, { tm: tmEl, ago: agoEl });
      list.append(E("li", { class: `tdj-st ${st.state}`, "aria-current": run ? "step" : null },
        E("span", { class: "mk", "aria-hidden": "true" }, st.state === "done" ? ic("check") : ""),
        E("span", { class: "nm" }, name),
        E("span", { class: "ct" }, ...parts.flatMap((x, i) => (i ? [E("i", {}, "·"), x] : [x]))),
        tmEl));
    }
    const foot = E("footer", { class: "tdj-foot" }, spacer());
    const msg = snap.state === "failed" ? snap.error ?? "沒有完成" : snap.state === "stopped" ? "已停止" : snap.state === "interrupted" ? `上次做到第 ${snap.step ?? stepOf(snap)} 步` : "";
    if (snap.state === "running") foot.append(E("button", { type: "button", class: "btn danger", onclick: stop }, "停止"));
    else if (snap.state === "done") foot.append(E("button", { type: "button", class: "btn primary", onclick: () => openReport(snap.deck) }, "打開簡報"));
    else foot.append(E("button", { type: "button", class: "btn", onclick: discard }, "捨棄"), E("button", { type: "button", class: "btn primary", onclick: resume }, "繼續"));
    // what the job could not do as asked (never dropped silently): one line each
    const warns = [...new Set([...(snap.warnings ?? []), ...(snap.result?.warnings ?? [])])];
    const wl = warns.length ? E("ul", { class: "tdj-warn", "aria-label": "注意" }, ...warns.map((w) => E("li", {}, w))) : null;
    root.replaceChildren(head(snap), E("div", { class: "tdj-body" }, list, msg ? E("p", { class: "tdj-msg" + (snap.state === "failed" ? " err" : "") }, msg) : null, wl), foot);
    paint(root);
    J.mode = "progress";
    J.prog = { key, rows };
    tickProgress();
  }

  async function stop() { try { await tdApi().stop(J.id); } catch (e) { toast(e.message, true); } watch(false); }
  async function resume() { try { await tdApi().resume(J.id); } catch (e) { toast(e.message, true); } J.live = true; watch(false); }
  async function discard() { try { await tdApi().discard(J.id); } catch (e) { toast(e.message, true); } close(true); }

  // ── review window ──
  function paintReview() {
    const snap = J.snap, rv = snap.review ?? { outline: [], figures: [], unknown: [] };
    const root = shellEl();
    const rows = rv.outline.map((r) => ({ ...r, figs: [...(r.figs ?? [])] }));
    const arrangements = Array.isArray(rv.arrangements) ? rv.arrangements : [];
    const hasLayouts = arrangements.length > 0 || rows.some((r) => typeof r.layout === "string" || typeof r.takeaway === "string");
    const outlineStruct = (l) => JSON.stringify(l.map((r) => [r.id, r.title, r.figs, r.layout ?? "", r.takeaway ?? ""]));
    const initOutlineStruct = outlineStruct(rows);
    const hasManualOutlineEdits = () => outlineStruct(rows) !== initOutlineStruct;
    const figs = new Map(rv.figures.map((f) => [f.id, f]));
    // answers, 我懂 and 記得 survive a redone outline (語言／長度)
    const keep = J.keep?.id === J.id ? J.keep : null;
    const ans = { audience: null, mainFig: null, modules: null, opinion: null, liveEq: null, ...(keep?.ans ?? {}) };
    const known = new Set(keep?.known ?? []);
    let remember = keep?.remember ?? false;
    const opts = { length: "standard", lang: "zh", notes: pdPref.get("notes", "zh"), style: null, ...(snap.options ?? {}) };
    let sugg = (rv.suggestions ?? []).map((x, i) => ({ ...x, k: i, state: "" }));
    let newId = 0;
    // 預想選項 (`review.interview`, may be absent): 2–3 candidates per page point and for 我想補充
    const iv = rv.interview ?? null;
    const recs = new Map((iv?.records ?? []).map((x) => [x.id, x.label]));
    // an evidence chip reads as its record's label (never a raw id; no label = no chip)
    const evTitle = (x) => x;
    const asCards = (l) => (l ?? []).filter((c) => c?.text).map((c) => ({ text: c.text, evidence: (c.from ?? []).map((id) => recs.get(id)).filter(Boolean) }));
    const ptCands = new Map((iv?.points ?? []).map((p) => [p.id, asCards(p.cands)]));
    const briefCands = asCards(iv?.brief);
    const anyCands = briefCands.length > 0 || [...ptCands.values()].some((l) => l.length);
    // 我想補充: the job's lines, or the unsent ones a 長度／語言 redo carried over
    const BRIEF_MAX = 8, BRIEF_LEN = 300;
    const rawBrief = snap.options?.brief ?? snap.params?.brief;
    const briefBase = (Array.isArray(rawBrief) ? rawBrief : rawBrief ? [rawBrief] : []).map(String);
    let lines = keep?.brief ? [...keep.brief] : [...briefBase];
    const cleanBrief = () => lines.map((x) => x.trim()).filter(Boolean);
    const briefDirty = () => JSON.stringify(cleanBrief()) !== JSON.stringify(briefBase);

    const body = E("div", { class: "tdj-body wide" });
    const hasS = sugg.length > 0;
    const nb = (i) => String(i + (hasS ? 2 : 1)).padStart(2, "0");
    const bB = LoreShell.block({ n: "01", title: "我想補充", count: String(lines.length), key: "tdj.brief" });
    const bS = hasS ? LoreShell.block({ n: "02", title: "建議", count: String(sugg.length), key: "tdj.sugg" }) : null;
    const bOut = LoreShell.block({ n: nb(1), title: "大綱", count: String(rows.length), key: "tdj.outline" });
    const bQ = LoreShell.block({ n: nb(2), title: "問題", key: "tdj.q" });
    const bT = LoreShell.block({ n: nb(3), title: `這 ${rv.unknown.length} 個詞不在你的知識庫`, key: "tdj.terms" });

    const list = E("ol", { class: "tdj-outline" });
    function paintRows() {
      list.textContent = "";
      bOut.setCount(String(rows.length));
      rows.forEach((r, i) => {
        const th = E("span", { class: "th" });
        for (const id of r.figs) {
          const f = figs.get(id);
          th.append(E("button", { type: "button", class: "fig", title: f?.caption ? `${f.label}：${f.caption}` : `${f?.label ?? id}`, "aria-label": `換圖 ${f?.label ?? id}`, onclick: (e) => swap(e.currentTarget, r, id) }, f?.thumb ? E("img", { src: f.thumb, alt: f.label ?? id }) : f?.label ?? id));
        }
        if (!r.figs.length && rv.figures.length) th.append(E("button", { type: "button", class: "fig add", "aria-label": "加圖", onclick: (e) => swap(e.currentTarget, r, null) }, ic("plus")));
        // 重點: its candidates open under it while it is focused; picking one is the same as typing it
        const pt = E("input", { class: "pt", value: r.point ?? "", "aria-label": "重點", oninput: () => { r.point = pt.value; mark(); }, onchange: () => { r.point = pt.value; mark(); } });
        const cs = ptCands.get(r.id) ?? [];
        const pc = cs.length ? LoreChoices.cards(cs, { numbered: false, evidenceTitle: evTitle, picked: (c) => c.text === r.point, onPick: (c) => { pt.value = c.text; r.point = c.text; mark(); } }) : null;
        const mark = () => pc?.querySelectorAll(".df-cand").forEach((b, k) => b.classList.toggle("on", cs[k].text === r.point));
        const pm = LoreChoices.mic(pt, () => { r.point = pt.value; mark(); }, { language: opts.lang === "en" ? "en-US" : "zh-TW" });
        pm.classList.add("tiny");
        let badge = null;
        if (pc) {
          pc.classList.add("pc");
          // a click on a card must not take the focus from the input (the cards would close before the click)
          for (const ev of ["pointerdown", "mousedown"]) pc.addEventListener(ev, (e) => e.preventDefault());
          pt.addEventListener("focus", () => pc.classList.add("open"));
          pt.addEventListener("blur", () => pc.classList.remove("open"));
          badge = E("button", {
            type: "button",
            class: "tdj-cands-badge",
            title: `檢視 ${cs.length} 個預想選項`,
            "aria-label": `${cs.length} 個預想選項`,
            onmousedown: (e) => e.preventDefault(),
            onclick: () => {
              if (document.activeElement === pt) pc.classList.toggle("open");
              else { pt.focus(); pc.classList.add("open"); }
            },
          }, `✦ ${cs.length} 個預想選項`);
        }
        let metaRow = null;
        if (hasLayouts) {
          const layoutOpts = [E("option", { value: "" }, "自動版型")];
          for (const a of arrangements) {
            layoutOpts.push(E("option", { value: a.id }, a.name || a.id));
          }
          if (r.layout && !arrangements.some((a) => a.id === r.layout)) {
            layoutOpts.push(E("option", { value: r.layout }, r.layout));
          }
          const layoutSel = E("select", {
            class: "tdj-sel tdj-layout",
            "aria-label": "版型",
            title: r.focal ? `視覺焦點：${r.focal}` : "選擇版型",
            style: "min-width:112px;max-width:180px;height:26px;font-size:12px;flex:none",
            onchange: (e) => { r.layout = e.target.value; },
          }, ...layoutOpts);
          layoutSel.value = r.layout ?? "";
          const tk = E("input", {
            class: "tk",
            value: r.takeaway ?? "",
            placeholder: "底部一句結論（留空則不顯示）",
            "aria-label": "底部結論",
            style: "flex:1 1 180px;font-size:12px;color:var(--muted)",
            oninput: (e) => { r.takeaway = e.target.value; },
            onchange: (e) => { r.takeaway = e.target.value; },
          });
          metaRow = E("div", {
            class: "tdj-row-meta",
            style: "grid-column:3 / -2;display:flex;flex-wrap:wrap;align-items:center;gap:6px;min-width:0",
          }, layoutSel, tk);
        }
        list.append(E("li", { class: "row" },
          E("span", { class: "mv" },
            E("button", { type: "button", class: "ico tiny", "aria-label": "上移", disabled: i === 0, onclick: () => { [rows[i - 1], rows[i]] = [rows[i], rows[i - 1]]; paintRows(); } }, ic("up")),
            E("button", { type: "button", class: "ico tiny down", "aria-label": "下移", disabled: i === rows.length - 1, onclick: () => { [rows[i + 1], rows[i]] = [rows[i], rows[i + 1]]; paintRows(); } }, ic("up"))),
          E("span", { class: "kd" }, TD_KINDS[r.kind] ?? r.kind),
          E("input", { class: "ti", value: r.title, "aria-label": "標題", oninput: (e) => (r.title = e.target.value), onchange: (e) => (r.title = e.target.value) }),
          th,
          E("span", { class: "pw" }, pt, badge, pm),
          E("button", { type: "button", class: "ico tiny", "aria-label": "刪除", onclick: () => { rows.splice(i, 1); paintRows(); } }, ic("trash")),
          metaRow,
          pc));
      });
      paint(list);
      paintSugg();
    }

    // 建議: one structured edit each, 套用 changes the rows above, 忽略 drops it
    const at = (id) => rows.findIndex((r) => r.id === id);
    const pg = (id) => `第 ${at(id) + 1} 頁`;
    const figName = (id) => (id ? figs.get(id)?.label ?? id : "不放圖");
    function describe(x) {
      switch (x.op) {
        case "add": return `${x.to ? `${pg(x.to)}後` : "最前面"}加一頁：${x.title}`;
        case "remove": return `刪掉${pg(x.id)}`;
        case "move": return `${pg(x.id)}移到${x.to ? `${pg(x.to)}後` : "最前面"}`;
        case "retitle": return `${pg(x.id)}標題 → ${x.title}`;
        case "point": return `${pg(x.id)}重點 → ${x.point}`;
        case "figure": return `${pg(x.id)} → ${figName(x.fig)}`;
        case "merge": return `${pg(x.with)}併入${pg(x.id)}`;
        case "split": return `${pg(x.id)}拆成兩頁：${x.title}`;
        default: return x.op;
      }
    }
    const usable = (x) => [x.id, x.with, x.to].every((id) => !id || at(id) >= 0);
    function applyS(x) {
      const i = at(x.id), fresh = () => `n${++newId}`;
      const row = (kind, title, point, fig, layout = "") => ({ id: fresh(), kind, title: title ?? "", point: point ?? "", figs: fig ? [fig] : [], ...(hasLayouts ? { layout, takeaway: "" } : {}) });
      switch (x.op) {
        case "add": rows.splice(x.to ? at(x.to) + 1 : 0, 0, row(x.kind, x.title, x.point, x.fig)); break;
        case "remove": rows.splice(i, 1); break;
        case "move": { const [r] = rows.splice(i, 1); rows.splice(x.to ? at(x.to) + 1 : 0, 0, r); break; }
        case "retitle": rows[i].title = x.title; break;
        case "point": rows[i].point = x.point; break;
        case "figure": {
          const isTab = (id) => id?.startsWith("tab");
          const r = rows[i];
          if (!x.fig) r.figs = [];
          else r.figs = [x.fig, ...r.figs.filter((f) => isTab(f) !== isTab(x.fig))];
          break;
        }
        case "merge": { const w = rows[at(x.with)]; if (x.title) rows[i].title = x.title; for (const f of w.figs) if (!rows[i].figs.includes(f)) rows[i].figs.push(f); rows.splice(at(x.with), 1); break; }
        case "split": rows.splice(i + 1, 0, row(rows[i].kind, x.title, x.point, null, rows[i].layout ?? "")); break;
      }
      x.state = "applied";
      paintRows();
    }
    const sl = E("ul", { class: "tdj-sugg" });
    function paintSugg() {
      if (!bS) return;
      sl.textContent = "";
      const open = sugg.filter((x) => x.state !== "ignored");
      bS.setCount(String(open.filter((x) => !x.state).length));
      for (const x of open) {
        const done = x.state === "applied", ok = usable(x);
        sl.append(E("li", { class: done ? "done" : "" },
          E("span", { class: "why" }, x.reason),
          E("span", { class: "what" }, describe(x)),
          done ? E("span", { class: "st" }, ic("check"), "已套用")
            : E("span", { class: "acts" },
              E("button", { type: "button", class: "btn small", onclick: () => { x.state = "ignored"; paintSugg(); } }, "忽略"),
              E("button", { type: "button", class: "btn small", disabled: !ok, title: ok ? null : "這一頁已刪除", onclick: () => applyS(x) }, "套用"))));
      }
      paint(sl);
    }
    if (bS) bS.body.append(sl);
    function swap(anchor, r, cur) {
      const items = rv.figures.map((f) => ({
        label: f.label,
        current: f.id === cur,
        title: f.caption ? `${f.label}：${f.caption}` : f.label,
        run: () => {
          if (cur == null) r.figs.push(f.id);
          else r.figs[r.figs.indexOf(cur)] = f.id;
          paintRows();
        },
      }));
      if (cur != null) items.push("-", { label: "移除", run: () => { r.figs = r.figs.filter((x) => x !== cur); paintRows(); } });
      const m = LoreShell.menu(anchor, items);
      if (!m) return;
      m.classList.add("tdj-fig-menu");
      const btns = m.querySelectorAll('button[role="menuitem"]');
      rv.figures.forEach((f, idx) => {
        const b = btns[idx];
        if (!b) return;
        const lbl = b.querySelector(".lbl");
        const cap = (f.caption ?? "").trim();
        const thumb = f.thumb
          ? E("img", { class: "tdj-fm-thumb", src: f.thumb, alt: "", loading: "lazy" })
          : E("span", { class: "tdj-fm-thumb empty", "aria-hidden": "true" }, f.label);
        const info = E("span", { class: "tdj-fm-info" },
          E("span", { class: "tdj-fm-lbl" }, f.label),
          cap ? E("span", { class: "tdj-fm-cap" }, cap) : null);
        if (lbl) lbl.replaceWith(thumb, info);
        else b.prepend(thumb, info);
      });
      const ar = anchor.getBoundingClientRect();
      const w = m.offsetWidth, hh = m.offsetHeight;
      const below = ar.bottom + 4 + hh < innerHeight - 8 || ar.top - 4 - hh < 8;
      m.style.top = `${Math.max(8, below ? ar.bottom + 4 : ar.top - 4 - hh)}px`;
      m.style.left = `${Math.max(8, Math.min(ar.left, innerWidth - w - 8))}px`;
    }
    bOut.body.append(list);
    paintRows();

    // five questions, every one skippable (tap the chosen one again to clear it)
    const q = (label, ctl) => E("div", { class: "tdj-q" }, E("span", { class: "ql" }, label), ctl);
    const seg = (opts, key) => {
      const s = E("div", { class: "seg", role: "radiogroup" });
      for (const [v, t] of opts) s.append(E("button", { type: "button", "aria-pressed": String(ans[key] === v), "data-v": String(v), onclick: () => {
        ans[key] = ans[key] === v ? null : v;
        s.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.v === String(ans[key]))));
      } }, t));
      return s;
    };
    const figSel = E("select", { class: "tdj-sel", "aria-label": "主架構圖", onchange: (e) => (ans.mainFig = e.target.value || null) }, E("option", { value: "" }, "—"), ...rv.figures.map((f) => E("option", { value: f.id, selected: f.id === ans.mainFig }, f.label)));
    bQ.body.append(
      q("聽眾", seg([["lab", "實驗室組會"], ["seminar", "研討會"], ["defense", "口試"]], "audience")),
      q("主架構圖", figSel),
      q("方法拆幾個模組", seg([[2, "2"], [3, "3"], [4, "4"], [5, "5"]], "modules")),
      q("我的看法頁", seg([[true, "要"], [false, "不要"]], "opinion")),
      // the main loss as an animated GIF beside it (one per deck; only when the paper says what it tunes)
      q("會動的方程式", seg([[true, "要"], [false, "不要"]], "liveEq")));

    const tl = E("ul", { class: "tdj-terms" });
    for (const t of rv.unknown) {
      tl.append(E("li", {}, E("label", {}, E("input", { type: "checkbox", checked: known.has(t.term), onchange: (e) => (e.target.checked ? known.add(t.term) : known.delete(t.term)) }), E("span", { class: "tm" }, t.term), t.n ? E("span", { class: "n" }, `×${t.n}`) : null, E("span", { class: "kn" }, "我懂"))));
    }
    bT.body.append(tl, E("label", { class: "tdj-rem" }, E("input", { type: "checkbox", checked: remember, onchange: (e) => (remember = e.target.checked) }), "同時存進知識庫（記得）"));
    if (!rv.unknown.length) bT.style.display = "none";

    // 語言／長度 redo the outline (the job runs again and comes back here); 備忘稿／底版 stay in place
    const stash = () => { J.keep = { id: J.id, ans: { ...ans }, known: [...known], remember, brief: briefDirty() ? cleanBrief() : null }; };
    const setOpt = async (key, v, anchorEl) => {
      if (J.busy || opts[key] === v) return;
      const redoesOutline = key === "length" || key === "lang";
      if (redoesOutline && hasManualOutlineEdits()) {
        const label = key === "length" ? "長度" : "語言";
        const ok = await LoreShell.ask(
          anchorEl ?? strip,
          [`切換${label}會重新產生大綱`, "手動調整的頁序、標題、配圖或刪除的頁不會保留（修改過的重點會盡量保留）。確定要繼續嗎？"],
          [{ label: "取消", value: false }, { label: "重新產生大綱", value: true, primary: true }],
        );
        if (!ok) { paintOpts(); return; }
      }
      J.busy = true;
      try {
        stash();
        // a new 長度／語言 rewrites the outline: the rows go along so the points edited are carried over
        await tdApi().params(J.id, redoesOutline ? { [key]: v, outline: rowsOut() } : { [key]: v });
        opts[key] = v;
        if (key === "notes") pdPref.set("notes", v);
        if (redoesOutline) { J.mode = ""; J.prog = null; J.live = true; watch(false); }
        else if (key === "style") box.querySelectorAll("input").forEach((r) => (r.checked = r.value === v));
        else paintOpts();
      } catch (e) { toast(e.message, true); paintOpts(); } finally { J.busy = false; }
    };
    const optSeg = (key, list) => {
      const g = E("div", { class: "seg", role: "radiogroup", "data-k": key });
      for (const [v, t] of list) g.append(E("button", { type: "button", "aria-pressed": String(opts[key] === v), "data-v": v, onclick: (e) => setOpt(key, v, e.currentTarget) }, t));
      return g;
    };
    const box = E("div", { class: "tdj-bases", role: "radiogroup", "aria-label": "底版" });
    const strip = E("div", { class: "tdj-opts" },
      E("div", { class: "tdj-opt-row" },
        E("span", { class: "tdj-opt-grp" }, E("span", { class: "ql" }, "長度"), optSeg("length", [["short", "短 5–10"], ["standard", "標準 10–15"], ["long", "長 16+"]])),
        E("span", { class: "tdj-opt-grp" }, E("span", { class: "ql" }, "語言"), optSeg("lang", [["zh", "中文"], ["en", "English"]])),
        E("span", { class: "tdj-opt-grp" }, E("span", { class: "ql" }, "備忘稿"), optSeg("notes", [["zh", "中文"], ["en", "English"]]))),
      E("div", { class: "tdj-opt-base" }, E("span", { class: "ql" }, "底版"), box));
    function paintOpts() { strip.querySelectorAll(".seg").forEach((g) => g.querySelectorAll("button").forEach((b) => b.setAttribute("aria-pressed", String(opts[g.dataset.k] === b.dataset.v)))); }
    (async () => {
      if (!S.info) { try { S.info = await api("/api/info"); } catch {} }
      const styles = S.info?.style_list ?? (S.info?.styles ?? []).map((id) => ({ id, name: id }));
      for (const st of styles) {
        const l = E("label", { class: "base-opt", title: st.name }, E("input", { type: "radio", name: "tdjbase", value: st.id }), E("div", { class: "thumb16" }), E("span", {}, st.name));
        const r = l.querySelector("input");
        r.checked = st.id === opts.style;
        r.onchange = () => setOpt("style", st.id, l);
        box.append(l);
        const thumb = l.querySelector(".thumb16");
        if (typeof observeStyleCover === "function") observeStyleCover(thumb, st.id, box);
        else drawStyleCover(thumb, st.id).catch(() => thumb.classList.add("blank"));
      }
    })();

    const wl = rv.warnings?.length ? E("ul", { class: "tdj-warn", "aria-label": "注意" }, ...rv.warnings.map((w) => E("li", {}, w))) : null;
    // 我想補充: what only the presenter can say. Candidates to pick, a field to type or dictate, the lines so far;
    // 重寫大綱 (only when the lines differ from the job's) sends them and the outline is written again.
    const okBtn = E("button", { type: "button", class: "btn primary", onclick: () => (briefDirty() ? rewrite() : submit(false)) }, "確定");
    const bCards = E("div", { class: "tdj-bc" });
    const bl = E("ul", { class: "tdj-brief" });
    const bIn = E("input", { class: "bi", placeholder: "補充一句", maxlength: String(BRIEF_LEN), "aria-label": "補充一句", onkeydown: (e) => { if (e.key === "Enter" && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); addLine(bIn.value); } } });
    const bAdd = E("button", { type: "button", class: "ico tiny", "aria-label": "加入", onclick: () => addLine(bIn.value) }, ic("plus"));
    const bGo = E("button", { type: "button", class: "btn small", onclick: () => rewrite() }, "重寫大綱");
    const bMic = LoreChoices.mic(bIn, null);
    bMic.classList.add("tiny");
    function syncBrief() {
      const d = briefDirty(), full = lines.length >= BRIEF_MAX;
      bGo.hidden = !d;
      // unsent lines would not reach the deck: the outline is written again first, so the primary button says so
      okBtn.textContent = d ? "重寫大綱" : "確定";
      bIn.disabled = bAdd.disabled = full;
      bB.setCount(String(cleanBrief().length));
      bCards.querySelectorAll(".df-cand").forEach((b, k) => { const on = lines.includes(briefCands[k].text); b.classList.toggle("on", on); b.disabled = full && !on; });
    }
    function addLine(text) {
      const t = String(text ?? "").trim().slice(0, BRIEF_LEN);
      if (!t || lines.length >= BRIEF_MAX || lines.includes(t)) return;
      lines.push(t);
      if (text === bIn.value) bIn.value = "";
      paintBrief();
    }
    function paintBrief() {
      bl.textContent = "";
      lines.forEach((t, i) => {
        bl.append(E("li", {},
          E("input", { value: t, maxlength: String(BRIEF_LEN), "aria-label": "補充", oninput: (e) => { lines[i] = e.target.value; syncBrief(); }, onchange: (e) => { if (!e.target.value.trim()) { lines.splice(i, 1); paintBrief(); } } }),
          E("button", { type: "button", class: "ico tiny", "aria-label": "刪除", onclick: () => { lines.splice(i, 1); paintBrief(); } }, ic("trash"))));
      });
      bl.hidden = !lines.length;
      paint(bl);
      syncBrief();
    }
    // a candidate adds its text as a line; the same card again takes it back
    if (briefCands.length) bCards.append(LoreChoices.cards(briefCands, { numbered: false, evidenceTitle: evTitle, onPick: (c) => { const i = lines.indexOf(c.text); if (i >= 0) { lines.splice(i, 1); paintBrief(); } else addLine(c.text); } }));
    const rewrite = async () => {
      if (J.busy || !briefDirty()) return;
      J.busy = true;
      try {
        const brief = cleanBrief();
        stash();
        J.keep.brief = null; // the lines come back from the job
        // the rows go with it, so the points already edited are carried onto the new outline
        await tdApi().params(J.id, { brief, outline: rowsOut() });
        J.mode = ""; J.prog = null; J.live = true; watch(false);
      } catch (e) { toast(e.message, true); } finally { J.busy = false; }
    };
    bB.body.append(bCards, bl, E("div", { class: "tdj-badd" }, bIn, bMic, bAdd, bGo));
    paint(bB);
    paintBrief();

    // 候選: the candidate cards as a layer that can be switched off (remembered)
    const candSw = anyCands ? E("button", { type: "button", class: "tdj-sw", role: "switch", onclick: () => setCands(candSw.getAttribute("aria-checked") !== "true") }, "候選", E("i")) : null;
    function setCands(on) {
      pdPref.set("cands", on);
      candSw?.setAttribute("aria-checked", String(on));
      body.classList.toggle("no-cands", !on);
    }
    body.classList.toggle("no-cands", !pdPref.get("cands", true));
    candSw?.setAttribute("aria-checked", String(pdPref.get("cands", true)));

    body.append(strip, ...(wl ? [wl] : []), bB, ...(bS ? [bS] : []), bOut, bQ, bT);
    const rowsOut = () => rows.map((r) => {
      const out = { id: r.id, kind: r.kind, title: r.title, figs: r.figs, point: r.point };
      if (r.layout !== undefined) out.layout = (r.layout ?? "").trim();
      if (r.takeaway !== undefined) out.takeaway = (r.takeaway ?? "").trim();
      if (r.focal) out.focal = r.focal;
      return out;
    });
    const submit = async (skip) => {
      if (J.busy) return;
      J.busy = true;
      try {
        await tdApi().review(J.id, skip ? { skip: true } : { outline: rowsOut(), answers: ans, known: [...known], remember });
        J.keep = null;
        J.mode = "";
        J.prog = null;
        J.live = true;
        watch(false);
      } catch (e) { toast(e.message, true); } finally { J.busy = false; }
    };
    root.replaceChildren(head(snap, candSw), body, E("footer", { class: "tdj-foot" }, spacer(), E("button", { type: "button", class: "btn", onclick: () => submit(true) }, "略過"), okBtn));
    paint(root);
    J.mode = "review";
    J.prog = null;
  }

  // ── long-polling (/events) with safe 2s fallback; stops completely during review ──
  function stopWatch() {
    clearTimeout(J.timer); J.timer = 0;
    if (J.ac) { try { J.ac.abort(); } catch {} J.ac = null; }
  }

  function applySnap(snap) {
    J.snap = snap;
    J.at = Date.now();
    if (snap.seq != null) J.seq = snap.seq;
    if (snap.state === "running") J.live = true;
    syncPill();
    if (J.visible) {
      if (snap.state === "review") {
        if (J.mode !== "review") paintReview();
      } else {
        paintProgress();
        if (snap.state === "done" && snap.deck && J.live) {
          J.live = false;
          const id = J.id;
          setTimeout(() => J.id === id && J.visible && openReport(snap.deck), 900);
        }
      }
    } else if (snap.state === "done" && snap.deck && J.live) {
      J.live = false;
      const deck = snap.deck;
      J.id = null;
      J.snap = null;
      syncPill();
      if (document.body.classList.contains("at-home")) showHome();   // the new deck under 最近
      LoreShell.toast("論文報告已完成", { action: { label: "打開簡報", run: () => openReport(deck) }, ms: 10000 });
    } else if (snap.state === "failed" && J.live) {
      J.live = false;
      const id = J.id;
      LoreShell.toast(snap.error ?? "論文報告沒有完成", { err: true, action: { label: "檢視", run: () => open(id) }, ms: 9000 });
    }
  }

  async function watch(useEvents = false) {
    const gen = ++J.watchGen;
    stopWatch();
    if (!J.id) return;
    const id = J.id;
    const ac = new AbortController();
    J.ac = ac;
    try {
      let snap;
      if (useEvents && typeof tdApi().events === "function") {
        try {
          snap = await tdApi().events(id, J.seq, { signal: ac.signal });
        } catch (err) {
          if (err?.name === "AbortError" || gen !== J.watchGen || J.id !== id) return;
          // Safe fallback to 2s polling when /events fails
          J.ac = null;
          J.timer = setTimeout(() => { if (gen === J.watchGen && J.id === id) watch(false); }, 2000);
          return;
        }
      } else {
        snap = await tdApi().get(id, { signal: ac.signal });
      }
      if (gen !== J.watchGen || J.id !== id) return;
      J.ac = null;
      applySnap(snap);
      if (snap.state === "running") watch(true);
    } catch (e) {
      if (e?.name === "AbortError" || gen !== J.watchGen || J.id !== id) return;
      J.ac = null;
      if (J.visible) {
        shellEl().replaceChildren(
          head(null),
          E("div", { class: "tdj-body" }, E("p", { class: "tdj-msg err" }, e.message)),
          E("footer", { class: "tdj-foot" }, spacer(), E("button", { type: "button", class: "btn primary", onclick: () => watch(false) }, "重試")),
        );
        J.mode = ""; J.prog = null;
      } else {
        J.timer = setTimeout(() => { if (gen === J.watchGen && J.id === id) watch(false); }, 4000);
      }
    }
  }
  // Lightweight 1s ticker: updates ONLY elapsed-time spans without rebuilding DOM
  setInterval(tickProgress, 1000);

  function open(id) {
    const same = J.id === id && J.snap;
    try { history.replaceState(null, "", `?job=${encodeURIComponent(id)}`); } catch {}
    shellEl().hidden = false;
    J.visible = true;
    document.addEventListener("keydown", esc, true);
    if (same) {
      syncPill();
      if (J.snap.state === "review") {
        if (J.mode !== "review") paintReview();
      } else if (J.snap.state === "running") {
        paintProgress();
        if (!J.ac && !J.timer) watch(true);
      } else {
        watch(false);
      }
      return;
    }
    stopWatch();
    J.id = id; J.snap = null; J.seq = 0; J.mode = ""; J.prog = null; J.live = false;
    syncPill();
    watch(false);
  }
  const esc = (e) => { if (e.key === "Escape" && J.root && !J.root.hidden && !document.querySelector("dialog[open], .ask, .menu")) { e.preventDefault(); close(false); } };
  function close(force = false) {
    document.removeEventListener("keydown", esc, true);
    if (J.root) J.root.hidden = true;
    J.visible = false;
    try { const u = new URL(location.href); u.searchParams.delete("job"); u.searchParams.delete("at"); history.replaceState(null, "", u); } catch {}
    if (!force && J.id && (J.snap?.state === "running" || J.snap?.state === "review")) {
      // Minimize to top-bar pill while keeping background job status (no polling during review)
      syncPill();
      return;
    }
    stopWatch();
    J.watchGen++;
    J.id = null; J.snap = null; J.seq = 0; J.mode = ""; J.prog = null; J.live = false;
    syncPill();
  }

  // ── start-up: ?job=<id>, else 「上次做到第 N 步，繼續？」 for a job a quit left unfinished ──
  async function boot() {
    const u = new URL(location.href);
    const id = u.searchParams.get("job");
    if (id) { open(id); return; }
    let all = [];
    try { all = await TDAPI.list(); } catch {}
    const active = all.find((j) => j.state === "running" || j.state === "review");
    if (active) {
      J.id = active.id; J.snap = active; J.seq = active.seq ?? 0; J.visible = false;
      syncPill();
      if (active.state === "running") { J.live = true; watch(true); }
    }
    let jobs = all.filter((j) => j.state === "interrupted");
    if (u.searchParams.get("at") === "interrupted") jobs = [{ id: "mock", step: 4 }];
    const j = jobs[0];
    if (!j) return;
    const pick = await LoreShell.form({
      title: "論文報告",
      build: (b) => b.append(E("p", {}, `上次做到第 ${j.step ?? "?"} 步，繼續？`)),
      actions: [{ id: "drop", label: "捨棄", run: async () => { try { await (j.id === "mock" ? TDMOCK : TDAPI).discard(j.id); } catch {} } }, { id: "go", label: "繼續", primary: true }],
    });
    if (pick === "go") { J.id = j.id; try { await tdApi().resume(j.id); } catch (e) { toast(e.message, true); } open(j.id); J.live = true; }
  }
  setTimeout(boot, 400);
  return { open, close, get id() { return J.id; } };
})();
