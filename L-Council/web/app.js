// L-Council's page: the shared shell, the home screen (home.js) and the meeting room (room.js) fed
// by the room's state (state.js) and the server (api.js). `?meeting=<id>` opens a meeting; `?mock`
// runs on the fixtures alone (web/tests/fixtures, the generated street-tree sample) with no server
// call of the meeting, `?mock=play` also plays the sample's events.
(() => {
  "use strict";
  const $ = (s) => document.querySelector(s);
  const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
  const params = new URLSearchParams(location.search);
  const MOCK = params.has("mock");
  const api = MOCK ? mockApi() : LC.api(fetch.bind(window), "");
  const pictureUrl = (role) => `/api/roles/${encodeURIComponent(role)}/picture`;
  const seatPictureUrl = (mid, sid) => `/api/meetings/${encodeURIComponent(mid)}/seats/${encodeURIComponent(sid)}/picture?v=${avatarVer[sid] || 0}`;
  const avatarVer = {};
  const minutesUrl = (id) => `/api/meetings/${encodeURIComponent(id)}/minutes.md`;
  const source = MOCK ? api.source : (url) => new EventSource(url);
  const fail = (e) => LoreShell.toast(e.message || String(e), { err: true });
  const run = (p) => Promise.resolve(p).catch(fail);

  let S = null;            // the room's state (LC.initial / LC.apply), null on the home screen
  let stop = null;         // closes the event stream
  let aloud = null;        // the 「出聲」 switch; null = this machine has no voice
  let quiet = 0;           // the seq of the notice the meeting has moved past
  let link = "";           // a line about the connection, shown in the box while it lasts
  let open = "";           // the open drawer: "" | "minutes" | "parked" | "models" | "refs"
  let engineModels = null; // cached { claude: [], all: [] } from LoreShell.engines.get()
  let refsData = null;     // cached { references: [], bibtex: "" } for the current meeting
  let reading = null;      // a file of the meeting he opened on the second screen: { title, text }
  let paper = null;        // the paper on the projection: null while it is read, { key, sections } or { error }
  let goto = null;         // where the projection goes once: { n, file, index, tell }
  let reads = 0;           // how many times the paper was read (a new key each time it changed)
  let prep = "";           // 會前閱讀's stage, shown in the box while it runs
  let prepLines = [];      // what the reading left out or could not do (the drawer's 警告)
  let prepStopped = null;  // a reading that did not finish: { job, why }
  let put = "";            // the written rewrite the author closed (a proposal id)
  let asked = false;       // the author spoke to the table and nobody has the turn yet (hands are being asked)
  let deciding = "";       // the rewrite whose 同意／不要／復原 is on its way (a proposal id): its buttons wait
  let drawn = false;

  const shell = LoreShell.mount({
    app: "lc", brand: "L/COUNCIL", host: "#top",
    home: () => go(null),
    primary: [
      { id: "refs", icon: "book", label: "文獻", run: () => drawer("refs") },
      { id: "models", icon: "spark", label: "模型", run: () => drawer("models") },
      { id: "parked", icon: "tag", label: "暫存區", run: () => drawer("parked") },
    ],
  });

  const stage = $("#stage"), homeEl = $("#home");
  const room = Room.mount(stage, {
    pick: (seat) => {
      const s = S.meeting.seats.find((x) => x.id === seat);
      const hand = (S.hands || []).some((h) => h.seat === seat);
      if (s?.role.kind === "scribe" && !hand) { drawer("minutes"); return; }
      if (s?.role.kind === "echo" && !hand && put) { put = ""; reading = null; render(); return; }
      run(api.pick(S.meeting.id, seat));
    },
    say: (text) => run(api.say(S.meeting.id, text)),
    search: (q) => run(api.search(S.meeting.id, q)),
    echoChat: (body) => api.echoChat({ ...body, ...(S ? { meeting_id: S.meeting.id } : {}) }),
    shareFile: () => shareFileFlow(),
    shareText: (t, text) => shareTextFlow(t, text),
    // the voice may still be reading a speech whose turn is over, so 出聲 alone is a reason to stop
    typing: () => { if (S && (S.turn || aloud)) run(api.interrupt(S.meeting.id)); },
    aloud: (on) => run(api.setAloud(on).then((r) => { aloud = !!(r && r.on); render(); })),
    // 滑到哪邊討論到哪邊: what he sees now; a place the paper no longer has means it changed in L-Paper
    look: (v) => { const id = S.meeting.id; api.look(id, v).catch((e) => { fail(e); if (S && S.meeting.id === id && e.status === 400) readPaper(); }); },
  });
  const side = el("aside", "drawer"); side.hidden = true; stage.append(side);
  const home = Home.mount(homeEl, api, { open: (id) => go(id) });

  if (window.LoreFocus) LoreFocus.set({
    doc: () => (S ? { doc: S.meeting.id, title: title(), state: "" } : {}),
    area: () => (S ? room.areas() : null),
    acts: { "add-file": () => shareFileFlow() },
  });

  // ── Echo / file share with local security confirmation ─────────
  function confirmShareModal(info) {
    return new Promise((resolve) => {
      const backdrop = el("div", "share-backdrop");
      const card = el("section", "share-modal");
      card.setAttribute("role", "dialog");
      card.setAttribute("aria-modal", "true");
      const head = el("header");
      head.append(el("b", "", "確認分享給雲端席位"), el("span", "grow"));
      const meta = el("div", "share-meta", `${info.title || "未命名"}${info.pages ? ` · ${info.pages} 頁` : ""}${info.chars ? ` · 約 ${info.chars} 字` : ""}`);
      const warnBox = el("div", "share-warns");
      const warns = info.warnings || [];
      if (warns.length) {
        for (const w of warns) warnBox.append(el("div", "share-warn", w));
      } else {
        warnBox.append(el("div", "share-ok", "本機預檢未發現常見敏感檔名、身分證或金鑰特徵。"));
      }
      const prev = el("pre", "share-preview", info.preview || "");
      const foot = el("footer");
      const cancel = el("button", "btn", "取消（不上雲）");
      cancel.type = "button";
      const ok = el("button", "btn primary", warns.length ? "我已確認，仍要分享" : "確認分享給全場");
      ok.type = "button";
      const done = (v) => { backdrop.remove(); resolve(v); };
      cancel.onclick = () => done(false);
      ok.onclick = () => done(true);
      backdrop.onclick = (e) => { if (e.target === backdrop) done(false); };
      foot.append(cancel, ok);
      card.append(head, meta, warnBox, prev, foot);
      backdrop.append(card);
      stage.append(backdrop);
      ok.focus();
    });
  }

  async function shareFileFlow() {
    if (!S) return;
    const id = S.meeting.id;
    let picked;
    try { picked = await api.pickFiles(); } catch (e) { fail(e); return; }
    const paths = picked?.paths || [];
    if (!paths.length) return;
    let added = 0;
    for (const path of paths) {
      let pre;
      try { pre = await api.share(id, { path, confirm: false }); } catch (e) { fail(e); continue; }
      const agreed = await confirmShareModal(pre);
      if (!agreed) continue;
      try {
        const res = await api.share(id, { path, confirm: true });
        if (res?.content && S && S.meeting.id === id && !S.meeting.contents.some((x) => x.id === res.content.id)) {
          S.meeting.contents.push(res.content);
        }
        added++;
      } catch (e) { fail(e); }
    }
    if (added > 0) {
      LoreShell.toast(`已分享 ${added} 份檔案給全場席位，背後靈正在吸收…`);
      render();
    }
  }

  async function shareTextFlow(shareTitle, text) {
    if (!S || !String(text || "").trim()) return;
    const id = S.meeting.id;
    try {
      const res = await api.share(id, { title: shareTitle, text, confirm: false });
      if (res?.needs_confirm) {
        const agreed = await confirmShareModal(res);
        if (!agreed) return;
        await api.share(id, { title: shareTitle, text, confirm: true });
      }
      LoreShell.toast("已分享給全場席位，背後靈正在吸收…");
    } catch (e) { fail(e); }
  }

  // ── what the room draws ─────────────────────────────────────────
  const title = () => (S ? S.meeting.topic.title || S.meeting.topic.doc : "");
  // a meeting without a document: the projection is its 議題 and the record, not a paper
  const talk = () => S.meeting.topic.app === "lc";
  function readFile(f) {
    const id = S.meeting.id;
    reading = { title: f.title, text: "…" }; render();
    api.content(id, f.id).then((r) => {
      if (!S || S.meeting.id !== id || !reading || reading.title !== f.title) return;
      reading = { title: f.title, text: r.text || r.content?.note || "讀不到文字" }; render();
    }, (e) => { reading = null; fail(e); render(); });
  }
  const seatName = (id) => (id === "author" ? "作者" : S.meeting.seats.find((x) => x.id === id)?.role.name || id);
  const PROPOSAL = { applied: "已寫入", rejected: "不要了", undone: "已復原", stale: "段落已經變了" };
  const PARKED = { waiting: "待處理", drafted: "有草稿", saved: "待 L-Brain 確認" };
  // one decision at a time: a second click while L-Paper is written does nothing
  const decide = (id, action) => () => {
    if (deciding) return;
    deciding = id; render();
    run(api.decideProposal(S.meeting.id, id, action)).finally(() => { deciding = ""; render(); });
  };
  const card = (term, action) => () => run(api.parked(S.meeting.id, term, action));

  function shown(x) {
    if (!x) return null;
    if (x.kind === "answer") return { head: ["搜尋"], text: x.text, plain: true, sources: x.sources };
    if (x.kind === "proposal") {
      const p = x.proposal;
      if (!p) return null;
      const wait = deciding === p.id;
      const actions = p.state === "open" ? [{ label: "不要", disabled: wait, run: decide(p.id, "reject") }, { label: "同意", primary: true, disabled: wait || !p.ok, run: decide(p.id, "agree") }]
        : p.state === "applied" ? [{ label: "復原", disabled: wait, run: decide(p.id, "undo") }] : [];
      if (p.id === put) return null;
      const close = p.state === "open" ? null : () => { put = p.id; render(); };
      return { head: [seatName(p.seat), "改寫", PROPOSAL[p.state]], text: p.after, why: p.ok ? "" : p.problems[0] || "檢查沒過", actions, close };
    }
    if (x.kind === "card") {
      if (!x.parked) return null;   // the term was dropped
      const st = x.parked.state;
      const actions = st === "waiting" ? [{ label: "不要", run: card(x.term, "drop") }, { label: "查資料", primary: true, run: card(x.term, "draft") }]
        : st === "drafted" ? [{ label: "不要", run: card(x.term, "drop") }, { label: "存到 L-Brain", primary: true, run: card(x.term, "save") }] : [];
      return { head: [x.term, PARKED[st]], text: x.draft ? x.draft.body.replace(/^#+ /gm, "") : x.parked.context || "", plain: true, actions };
    }
    return null;
  }

  function roomView() {
    const roles = new Map(S.meeting.seats.map((s) => [s.id, s.role]));
    const seats = LC.seats(S, Date.now()).map((s) => {
      const role = roles.get(s.id);
      return {
        id: s.id, name: s.name, kind: s.kind, speaking: s.speaking,
        picture: !MOCK ? seatPictureUrl(S.meeting.id, s.id) : (role.picture || s.kind === "echo" ? pictureUrl(role.id) : null),
        hand: s.line == null ? null : s.line || "舉手",
        status: s.link ? { link: s.link, label: s.updated, asking: s.asking } : null,
      };
    });
    if (!seats.some((s) => s.kind === "echo")) {
      seats.push({ id: "echo", name: "echo", kind: "echo", speaking: false, picture: MOCK ? pictureUrl("echo") : seatPictureUrl(S.meeting.id, "echo"), hand: null, status: null });
    }
    const sp = LC.speech(S), n = S.notice && S.notice.seq > quiet ? S.notice : null;
    const idle = !sp || (!sp.text && !sp.speaking);
    const speech = link ? { notice: link } : n ?  { notice: [n.message, n.action].filter(Boolean).join("　") } : asked ? { notice: "…" } : prep && idle ? { notice: prep } : sp ? { name: sp.name, text: sp.text } : { name: "", text: "" };
    const sc = LC.screens(S);
    // the projection is the paper, whole; while it cannot be read, why and the one thing to do
    const items = () => S.minutes.items.map((i) => ({ at: hhmm(i.at), text: i.text }));
    const main = talk() ? { record: { topic: S.meeting.purpose, items: items(), files: (S.meeting.contents || []).map((c) => ({ id: c.id, title: c.title })), read: readFile } }
      : !paper ? null : paper.error ? { head: [], text: paper.error, ask: { label: "重新整理", run: readPaper } } : { paper, goto };
    // a file he opened to read lies on the second screen until he closes it or the meeting shows something there
    const second = reading ? { head: [reading.title], text: reading.text, plain: true, close: () => { reading = null; render(); } } : shown(sc.second);
    return { seats, speech, main, second, aloud };
  }

  function render() {
    drawn = false;
    if (!S) return;
    room.render(roomView());
    if (open) fillDrawer();
  }
  const later = () => { if (!drawn) { drawn = true; requestAnimationFrame(render); } };

  // ── 會議記錄, 暫存區, 段落 ───────────────────────────────────────
  const hhmm = (iso) => { const d = new Date(iso); return Number.isNaN(+d) ? "" : d.toLocaleTimeString("zh-TW", { hour: "2-digit", minute: "2-digit", hour12: false }); };
  const iconBtn = (name, label, onclick) => { const b = el("button", "ico small"); b.type = "button"; b.dataset.icon = name; b.title = label; b.setAttribute("aria-label", label); b.onclick = onclick; return b; };

  function drawer(which) {
    if (!S) return;
    open = open === which ? "" : which;
    side.hidden = !open;
    if (open === "minutes") readWarnings();
    if (open === "refs") {
      refsData = null;
      api.references(S.meeting.id).then((d) => { refsData = d; if (open === "refs") fillDrawer(); }).catch(fail);
    }
    if (open) fillDrawer();
    room.redraw();   // the screens and the box leave the drawer its room
  }

  // A warning of the meeting comes with no event: the list is read again each time it is opened.
  function readWarnings() {
    const id = S.meeting.id;
    api.view(id).then((v) => {
      if (!S || S.meeting.id !== id) return;
      S = { ...S, warnings: v.warnings || [] };
      if (open === "minutes") fillDrawer();
    }, () => {});
  }

  // The paper as L-Paper has it now: read when the meeting opens and after a rewrite was written or
  // undone. The place is the one the meeting remembers; a meeting with none starts at the top and says so.
  function readPaper() {
    const id = S.meeting.id, first = !paper || !!paper.error;
    api.paper(id).then((r) => ({ key: `${id}/${++reads}`, sections: (r.sections || []).filter((x) => x.blocks.length) }), (e) => ({ error: e.message || String(e) })).then((r) => {
      if (!S || S.meeting.id !== id) return;
      if (!r.error && !r.sections.length) r = { error: "這篇論文還沒有段落" };
      paper = r;
      if (!r.error && first) {
        const v = S.view, sec = r.sections[0];
        goto = v ? { n: reads, file: v.file, index: v.current, tell: false } : { n: reads, file: sec.file, index: 0, tell: true };
      }
      render();
    window.LoreFocus?.now?.();
    });
  }

  function loadEngineModels() {
    if (engineModels) return Promise.resolve(engineModels);
    return Promise.resolve(window.LoreShell?.engines?.get()).then((d) => {
      const claude = (d?.claude?.models || []).map((x) => ({ id: x.id, label: x.label || x.id }));
      engineModels = { claude, all: [...claude, ...Home.others(d)] };
      if (open === "models") fillDrawer();
      return engineModels;
    }).catch(() => ({ claude: [], all: [] }));
  }

  // 帶進研究: the settled items he leaves ticked become entries of the research (L-Chron)
  const KIND = { conclusion: "結論", decision: "決定", todo: "待辦", question: "未解" };
  async function intoResearch() {
    const id = S.meeting.id, [{ items, research }, { research: all }] = await Promise.all([api.decisions(id), api.research()]);
    if (!items.length) return LoreShell.toast("還沒有結論，先按「整理」");
    if (!all.length) return LoreShell.toast("還沒有研究", { action: { label: "到 L-Chron 建立", run: () => LoreLinks.open("ch") } });
    const boxes = items.map((it) => { const b = el("input"); b.type = "checkbox"; b.checked = true; b.value = it.id; return b; });
    const pick = el("select", "set-input");
    for (const r of all) { const o = el("option", "", r.name); o.value = r.id; o.selected = r.id === research[0]?.id; pick.append(o); }
    pick.setAttribute("aria-label", "研究");
    const done = await LoreShell.form({
      title: "帶進研究",
      build: (b) => {
        if (all.length > 1) b.append(pick);
        const list = el("div", "settled");
        items.forEach((it, i) => { const l = el("label"); l.append(boxes[i], el("span", "tag", KIND[it.kind] || ""), el("span", "", it.text)); list.append(l); });
        b.append(list);
      },
      actions: [{ label: "取消" }, { id: "go", label: "帶進去", primary: true, run: async () => {
        try { await api.toResearch(id, pick.value, boxes.filter((b) => b.checked).map((b) => b.value)); } catch (e) { fail(e); return false; }
      } }],
    });
    if (done === "go") LoreShell.toast(`已記到「${pick.selectedOptions[0].textContent}」`, { action: { label: "打開研究", run: () => LoreLinks.open("ch", { research: pick.value }) } });
  }

  const MODEL_EFFORT = [["low", "簡短"], ["medium", "中等"], ["high", "深思"]];

  const refsUrl = (id) => `/api/meetings/${encodeURIComponent(id)}/references.bib`;

  function fillDrawer() {
    const head = el("header"), list = el("div", "list");
    const was = side.dataset.kind === open ? side.querySelector(".list")?.scrollTop || 0 : 0;   // a refill keeps the place
    side.dataset.kind = open;
    head.append(el("span", "", { minutes: "會議記錄", parked: "暫存區", models: "席位模型", refs: "文獻庫" }[open]), el("span", "grow"));
    if (open === "minutes") {
      const tidy = el("button", "btn", "整理");
      tidy.type = "button";
      tidy.title = "請書記整理結論、決定與待辦";
      tidy.onclick = () => {
        tidy.disabled = true;
        LoreShell.toast("已請書記整理結論與待辦…");
        run(api.say(S.meeting.id, "先到這裡，把結論和待辦整理出來。")).finally(() => { tidy.disabled = false; });
      };
      const into = el("button", "btn", "帶進研究");
      into.type = "button";
      into.onclick = () => intoResearch().catch(fail);
      head.append(tidy, into);
      const a = el("a", "ico small"); a.href = minutesUrl(S.meeting.id); a.download = ""; a.dataset.icon = "download"; a.title = "下載"; a.setAttribute("aria-label", "下載");
      head.append(a);
      for (const it of S.minutes.items) { const row = el("div", "item"); row.append(el("time", "", hhmm(it.at)), el("span", "grow", it.text)); list.append(row); }
      for (const c of S.minutes.contradictions) { const row = el("div", "item clash"); row.append(el("span", "tag", "矛盾"), el("span", "grow", c.note)); list.append(row); }
      if (prepStopped) {
        const row = el("div", "item"); row.append(el("span", "tag", "警告"), el("span", "grow", `會前閱讀沒有完成${prepStopped.why ? "：" + prepStopped.why : ""}`), iconBtn("refresh", "繼續", resumePrep));
        list.append(row);
      }
      for (const w of [...S.warnings, ...prepLines]) { const row = el("div", "item"); row.append(el("span", "tag", "警告"), el("span", "grow", w)); list.append(row); }
      if (!list.children.length) list.append(el("div", "empty", "還沒有記錄"));
    } else if (open === "refs") {
      const bibA = el("a", "btn", "匯出 Zotero (.bib)");
      bibA.href = refsUrl(S.meeting.id);
      bibA.download = "";
      bibA.title = "下載 BibTeX，直接匯入 Zotero";
      const copyBtn = el("button", "btn", "複製 BibTeX");
      copyBtn.type = "button";
      copyBtn.onclick = () => {
        const bib = refsData?.bibtex || "";
        if (!bib.trim()) { LoreShell.toast("目前還沒有可匯出的文獻"); return; }
        navigator.clipboard?.writeText(bib).then(() => LoreShell.toast("已複製 BibTeX（可在 Zotero 用「從剪貼簿匯入」）"), () => LoreShell.toast("複製失敗", { err: true }));
      };
      head.append(copyBtn, bibA);
      if (!refsData) {
        list.append(el("div", "empty", "正在整理文獻…"));
      } else if (!(refsData.references || []).length) {
        list.append(el("div", "empty", "這場會議還沒有查到文獻。按 W 請搜尋人員查資料，找到的論文都會自動整理在這裡。"));
      } else {
        for (const r of refsData.references) {
          const card = el("div", "ref-card");
          const top = el("div", "ref-top");
          const link = el("a", "ref-title", r.title);
          link.href = r.url; link.target = "_blank"; link.rel = "noopener noreferrer";
          top.append(el("span", "tag", r.source || "來源"), el("span", "ref-who", r.asked_by || ""));
          card.append(top, link);
          if (r.doi || r.pmid || r.arxiv) {
            const ids = [r.pmid ? `PMID:${r.pmid}` : "", r.doi ? `DOI:${r.doi}` : "", r.arxiv ? `arXiv:${r.arxiv}` : ""].filter(Boolean).join(" · ");
            card.append(el("div", "ref-ids", ids));
          }
          if (r.summary) card.append(el("div", "ref-sum", r.summary));
          list.append(card);
        }
      }
    } else if (open === "models") {
      if (!engineModels) loadEngineModels();
      const pools = engineModels || { claude: [], all: [] };
      const cloudSeats = (S.meeting?.seats || []).filter((s) => ["expert", "user", "scribe", "search"].includes(s.role?.kind));
      for (const s of cloudSeats) {
        const cur = s.role.cloud || { model: "agy:gemini-4-hydrogen-medium", effort: "medium" };
        const pool = pools.all;
        const opts = pool.some((x) => x.id === cur.model) ? pool : [{ id: cur.model, label: Home.away(cur.model) }, ...pool];
        const row = el("div", "model-row");
        const top = el("div", "model-head");
        const roleTag = s.role.kind === "expert" ? "背後靈" : s.role.kind === "user" ? "背後靈" : s.role.kind === "search" ? "搜尋" : "書記";
        const avatarBtn = el("button", "avatar-pick-btn", "換頭像");
        avatarBtn.type = "button";
        avatarBtn.onclick = () => {
          const inp = document.createElement("input");
          inp.type = "file";
          inp.accept = "image/png,image/jpeg,image/webp";
          inp.onchange = () => {
            const file = inp.files?.[0];
            if (!file) return;
            const reader = new FileReader();
            reader.onload = () => {
              const dataUrl = String(reader.result || "");
              api.setSeatPicture(S.meeting.id, s.id, dataUrl).then(() => {
                avatarVer[s.id] = (avatarVer[s.id] || 0) + 1;
                LoreShell.toast(`已更新「${s.role.name}」的頭像`);
                render();
              }).catch(fail);
            };
            reader.readAsDataURL(file);
          };
          inp.click();
        };
        top.append(el("span", "model-name", s.role.name), el("span", "grow"), avatarBtn, el("span", "tag", roleTag));
        const ctrls = el("div", "model-ctrls");
        const mSel = el("select", "pick"), eSel = el("select", "pick");
        mSel.setAttribute("aria-label", `${s.role.name}的模型`);
        eSel.setAttribute("aria-label", `${s.role.name}的思考程度`);
        for (const x of opts) { const o = el("option", "", x.label || x.id); o.value = x.id; o.selected = x.id === cur.model; mSel.append(o); }
        for (const [v, label] of MODEL_EFFORT) { const o = el("option", "", label); o.value = v; o.selected = v === (cur.effort || "high"); eSel.append(o); }
        const save = () => {
          const next = { model: mSel.value, effort: eSel.value };
          mSel.disabled = true; eSel.disabled = true;
          api.setSeatCloud(S.meeting.id, s.id, next).then(() => {
            s.role.cloud = next;
            LoreShell.toast(`已切換「${s.role.name}」的模型`);
          }).catch((e) => {
            mSel.value = cur.model; eSel.value = cur.effort || "high";
            fail(e);
          }).finally(() => { mSel.disabled = false; eSel.disabled = false; });
        };
        mSel.onchange = save;
        eSel.onchange = save;
        ctrls.append(mSel, eSel);
        row.append(top, ctrls);
        list.append(row);
      }
      if (!list.children.length) list.append(el("div", "empty", "沒有可切換模型的席位"));
    } else {
      for (const p of S.parked) {
        const row = el("div", "item");
        row.append(el("span", "grow", p.term), el("span", "tag", PARKED[p.state] || ""));
        if (p.state === "waiting") row.append(iconBtn("search", "查資料", card(p.term, "draft")));
        if (p.state === "drafted") row.append(iconBtn("check", "存到 L-Brain", card(p.term, "save")));
        if (p.state !== "saved") row.append(iconBtn("x", "不要", card(p.term, "drop")));
        list.append(row);
      }
      if (!list.children.length) list.append(el("div", "empty", "沒有暫存的名詞"));
    }
    head.append(iconBtn("x", "關閉", () => drawer(open)));
    side.replaceChildren(head, list);
    list.scrollTop = was;
    window.paintIcons?.();
  }

  // ── opening a meeting, going home ──────────────────────────────
  async function enter(id) {
    leave();
    let view;
    try { view = await api.view(id); } catch (e) { fail(e); return go(null, true); }
    S = LC.initial(view); quiet = 0; link = "";
    homeEl.hidden = true; stage.hidden = false;
    shell.home(false); shell.setName(title());
    try { aloud = !!(await api.aloud()).on; } catch { aloud = null; }
    render();
    window.LoreFocus?.now?.();
    // a meeting without a document has no place to report: the 議題 is in view, whole
    if (!talk()) readPaper();
    if (S.meeting.prep) watchPrep(id, S.meeting.prep);
    let broke = false;
    stop = LC.events(source, "", id, S.lastSeq, (env) => {
      const reload = env.type === "error" && !env.seq;   // the stream's own notice: the page and the meeting no longer match
      const spoke = S.turn;   // who had the turn before this event
      if (!reload) S = LC.apply(S, env);
      if (env.type === "screen") reading = null;
      // a rewrite was written into the paper, taken out again, or no longer fits (the paragraph
      // was changed in L-Paper): the projection shows the paper as it is now
      if (env.type === "proposal" && ["applied", "undone", "stale"].includes(env.proposal?.state)) readPaper();
      if (env.type === "delta" || env.type === "said" || (env.type === "turn" && env.seat)) quiet = S.lastSeq;
      // the first wait after the author speaks can be long (every seat reads before it answers)
      if (env.type === "said" && env.utterance?.seat === "author" && env.utterance.kind === "say" && !env.utterance.to) asked = true;
      // over when a seat starts or the round ends with nobody; a seat the author's words cut off
      // also gives the turn back (a turn to nobody right after), and that is not the end of it
      else if (env.type === "error" || (env.type === "turn" && (env.seat || !spoke))) asked = false;
      if (reload || S.needsReload) return enter(id);
      later();
    }, (state) => {
      // back after a break: the server may have started again, so the meeting is read again
      if (state === "open" && broke) return enter(id);
      if (state === "reconnecting") broke = true;
      link = state === "reconnecting" ? "連線中斷，正在重新連線…" : "";
      later();
    });
    window.LoreFocus?.now();
  }

  function leave() {
    if (stop) stop();
    stop = null; S = null; open = ""; side.hidden = true; prep = ""; prepLines = []; prepStopped = null; paper = null; goto = null; put = ""; asked = false; reading = null;
  }

  // 會前閱讀 goes on while the meeting is open: its stage shows in the box while nobody speaks, a
  // reading that stopped can be continued, and what it left out is listed in the drawer.
  async function watchPrep(meeting, job) {
    const here = () => S && S.meeting.id === meeting;
    let after = null;
    while (here()) {
      let v;
      try { v = await api.job(job, after == null ? {} : { wait: 25, after }); } catch { return; }
      if (!here() || !v) return;
      after = v.seq;
      prepLines = (v.result && v.result.lines) || [];
      const running = v.state === "running";
      prep = running ? `會前閱讀 ${v.step}/${v.total}：${(v.stages || [])[v.step - 1]?.label || ""}` : "";
      later();
      if (running) continue;
      if (v.state !== "done") {
        // one line here; why it stopped is in 會議記錄, with 繼續 again
        prepStopped = { job, why: v.error || "" };
        LoreShell.toast("會前閱讀沒有完成", { err: true, action: { label: "繼續", run: resumePrep } });
        later();
      }
      return;
    }
  }
  function resumePrep() {
    if (!S || !prepStopped) return;
    const meeting = S.meeting.id, job = prepStopped.job;
    prepStopped = null; later();
    run(api.resumeJob(job).then(() => watchPrep(meeting, job)));
  }

  function showHome() {
    leave();
    stage.hidden = true; homeEl.hidden = false;
    document.documentElement.style.removeProperty("--toast-bottom");   // the room put the shared messages above its box
    shell.home(true); shell.setName("");
    home.show();
    window.LoreFocus?.now();
  }

  function go(id, replace) {
    const q = new URLSearchParams(location.search);
    if (id) q.set("meeting", id); else q.delete("meeting");
    const url = location.pathname + (q.toString() ? "?" + q : "");
    if (replace) history.replaceState(null, "", url); else history.pushState(null, "", url);
    route();
  }
  function route() {
    const id = new URLSearchParams(location.search).get("meeting");
    if (id) enter(id); else showHome();
  }
  addEventListener("popstate", route);
  setInterval(() => { if (S) later(); }, 30000);   // 「上次更新 3 分」 goes on counting
  route();

  // ── ?mock: the fixtures in place of the server ──────────────────
  // A paper of ordinary size in the shape of `GET …/paper`: eight sections, sixty blocks, with LaTeX
  // as L-Paper keeps it, two figures (drawn here: the mock has no figure route), a table, an equation.
  function mockPaper() {
    const P = [
      "行道樹的樹冠在夏季午後讓人行道的氣溫比沒有遮蔭的路段低，這個差距在窄街最明顯。我們在三種街道各選四個街段，於七月與八月的晴天午後量測氣溫、黑球溫度與風速，量測高度統一為離地 1.5~m。結果顯示樹冠覆蓋率每增加 10\\%，午後氣溫平均下降 0.4~$^\\circ$C \\cite{street2019,canopy2021}。",
      "量測點設在樹冠正下方與相鄰的無遮蔭路段，每十分鐘記錄一次氣溫與相對溼度。為了避免車流廢熱的影響，量測點距離車道邊緣至少 2~m，並以 \\textit{paired design} 比較同一街段的兩個點（見圖~\\ref{fig:canopy} 與表~\\ref{tab:streets}）。",
      "Street trees lower the afternoon air temperature of a sidewalk by shading the pavement and by transpiration. The size of the effect depends on canopy cover $c$, street width $w$ and the sky view factor $\\psi_{\\mathrm{sky}}$, as earlier studies of narrow streets have shown \\citep{oke1988}.",
      "樹種之間的差異比預期小：在相同路寬與相同覆蓋率下，三種常見樹種的降溫幅度差距不到 0.2~$^\\circ$C，落在儀器誤差範圍內。這表示決定降溫效果的是樹冠的密度與連續性，而不是樹種本身。",
    ];
    const fig = (label, caption, k) => ({ kind: "figure", label, caption, image: `figures/${label.slice(4)}.pdf`, picture: mockPlot(k), text: `\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/${label.slice(4)}.pdf}\n\\caption{${caption}}\n\\label{${label}}\n\\end{figure}` });
    const special = {
      "method.tex/3": { kind: "equation", label: "eq:cool", caption: "", text: "\\begin{equation}\n\\Delta T = T_{\\mathrm{open}} - T_{\\mathrm{shade}} = \\alpha\\, c + \\beta\\, \\psi_{\\mathrm{sky}} + \\varepsilon\n\\label{eq:cool}\n\\end{equation}" },
      "data.tex/2": fig("fig:sites", "十二個量測街段的位置與樹冠覆蓋率。", 1),
      "results.tex/2": fig("fig:canopy", "樹冠覆蓋率與午後街道氣溫的關係，每一點是一個街段。", 0),
      "results.tex/4": { kind: "table", label: "tab:streets", caption: "三種街道的午後平均氣溫與黑球溫度。", text: "\\begin{table}[t]\n\\caption{三種街道的午後平均氣溫與黑球溫度。}\n\\label{tab:streets}\n\\begin{tabular}{lrrrr}\n\\toprule\n街道 & 樹冠覆蓋率 & 氣溫 ($^\\circ$C) & 黑球溫度 ($^\\circ$C) & 風速 (m/s) \\\\\n\\midrule\n窄街 & 62\\% & 30.1 & 33.5 & 0.8 \\\\\n大路 & 18\\% & 33.4 & 41.2 & 1.9 \\\\\n廣場 & 5\\% & 34.8 & 45.0 & 2.3 \\\\\n\\bottomrule\n\\end{tabular}\n\\end{table}" },
    };
    return { title: "行道樹對街道氣溫的影響", sections: [["intro.tex", "緒論", 6], ["related.tex", "相關研究", 9], ["method.tex", "方法", 12], ["data.tex", "資料", 8], ["results.tex", "結果", 10], ["discussion.tex", "討論", 7], ["limits.tex", "限制", 5], ["conclusion.tex", "結論", 3]]
      .map(([file, title, n]) => ({ file, title, blocks: Array.from({ length: n }, (_, i) => special[`${file}/${i}`] || { kind: "text", caption: "", label: "", text: P[(i + title.length) % 4] }) })) };
  }
  // a scatter plot as a picture (synthetic points), in the proportion of a paper's figure
  function mockPlot(k) {
    let seed = 7 + k * 13; const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
    const dots = Array.from({ length: 36 }, () => { const x = rnd(); return `<circle cx="${70 + x * 500}" cy="${60 + (k ? rnd() : 0.15 + 0.6 * x + 0.2 * (rnd() - 0.5)) * 250}" r="5" fill="${k ? "#2a7" : "#c33"}" fill-opacity=".7"/>`; }).join("");
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400"><rect width="640" height="400" fill="#fff"/><path d="M60 40V340H600" fill="none" stroke="#222" stroke-width="1.5"/>${dots}<text x="330" y="380" text-anchor="middle" font-size="16" font-family="serif">canopy cover (%)</text><text x="24" y="190" text-anchor="middle" font-size="16" font-family="serif" transform="rotate(-90 24 190)">air temperature</text></svg>`;
    return "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
  }
  function mockApi() {
    const json = (name) => fetch(`tests/fixtures/${name}.json`).then((r) => r.json());
    const ok = () => Promise.resolve({});
    // `?mock&second=0`: the projection alone; `?mock&fresh`: a meeting nobody has looked at yet
    const view = json("view").then((v) => ({ ...v, view: params.has("fresh") ? null : v.view, screen: params.get("second") === "0" ? { ...v.screen, second: null } : v.screen }));
    const looks = (window.__looks = []);
    // the meeting without a document (`m0talk`); `?mock&talk` opens the page's first meeting as one
    // `?mock&closing`: the author asked to wrap up, the scribe wrote its closing list
    const wrapped = (v) => ({ ...v, minutes: { ...v.minutes, items: [...v.minutes.items, ...["結論：題目往「修剪前後的樹冠變化與同一街段的路面溫度」做；十份裡沒有人用多年修剪紀錄對街段溫度。", "結論：街道走向要控制，東西向與南北向分開比。", "待辦（作者）：確認修剪紀錄有沒有日期與修剪量；確認哪些街段有溫度資料。", "待辦（搜尋人員）：找固定測站的公開資料涵蓋哪幾個行政區。", "未解：溫度用手持量還是固定測站。"].map((text) => ({ at: "2026-12-06T09:20:00Z", text: "【整理】" + text, refs: [] }))] } });
    const talk = json("talk").then((v) => (params.has("closing") ? wrapped(v) : v));
    const of = (id) => (id === "m0talk" || params.has("talk") ? talk : view);
    const line = (v) => ({ id: v.meeting.id, topic: v.meeting.topic, purpose: v.meeting.purpose, created: v.meeting.created, seats: v.meeting.seats.length, scene: v.meeting.scene || "revise", contents: (v.meeting.contents || []).length });
    // twenty meetings held, as many as the list shows: the two of the sample, then older ones
    const older = (a, b) => Array.from({ length: 18 }, (_, i) => {
      const from = i % 3 ? b : a, day = new Date(Date.parse("2026-12-04T09:00:00Z") - i * 3 * 864e5).toISOString();
      const said = ["候車亭的遮蔭要不要分上午和下午來量，還是只看午後最熱的兩小時", "通學步道的寬度", "計畫書的方法一節：樹冠影像怎麼標、誰來標、標幾張才夠", "把上週量的十二個街段先對一遍，看哪幾個要重量"][i % 4];
      return { ...line(from), id: `m${i + 1}old`, purpose: said, created: day, contents: i % 3 ? (i * 7) % 11 : 0 };
    });
    return {
      topics: () => view.then((v) => ({ topics: [v.meeting.topic, { app: "pc", doc: "bus-shelters", title: "候車亭遮蔭與等車時間的感受" }, { app: "pc", doc: "school-routes", title: "通學步道的寬度與行人流量" }] })),
      suggest: (_t, _p, _c, opts) => Promise.resolve({
        ...(opts?.readContents ? { summary: `針對 ${opts.project || "本專案"} 的架構設計、核心文件與協作風險進行跨領域評估。` } : {}),
        experts: [["系統架構", "分散式系統與架構設計"], ["產品體驗", "使用者體驗與互動流程"], ["安全稽核", "資安與可靠性工程"]].map(([name, field]) => ({ name, field, why: "", cloud: { model: "sonnet", effort: "high" } })),
      }),
      roles: () => Promise.resolve({ roles: [["scribe", "書記"], ["search", "搜尋人員"]].map(([id, name]) => ({ id, kind: id, name, cloud: { model: "sonnet", effort: "high" } })), warnings: [] }),
      createMeeting: (m) => (m.topic ? view : talk).then((v) => ({ meeting: v.meeting, job: "" })),
      meetings: () => Promise.all([view, talk]).then(([a, b]) => ({ meetings: [line(b), line(a), ...older(a, b)] })),
      view: (id) => of(id),
      deleteMeeting: ok,
      // the native dialog answers with the sample's ten files; a file added twice is one file
      pickFiles: () => talk.then((v) => ({ paths: v.meeting.contents.map((c) => c.path) })),
      pickFolder: () => Promise.resolve({ paths: ["/tmp/ellrin/street-trees-repo"] }),
      scanFolder: (path) => talk.then((v) => ({ root: path, name: path.split("/").filter(Boolean).pop() || "project", total: v.meeting.contents.length, truncated: false, contents: v.meeting.contents })),
      addContents: (paths) => talk.then((v) => ({ contents: paths.map((p) => v.meeting.contents.find((c) => c.path === p) || { id: "c" + p.length, path: p, title: p.split("/").pop(), kind: "pdf", pages: 0, chars: 0, note: "讀不到文字" }) })),
      content: (id, cid) => talk.then((v) => { const c = v.meeting.contents.find((x) => x.id === cid) || v.meeting.contents[0]; return { content: c, text: Array.from({ length: 30 }, (_, i) => `（${c.title}，第 ${i + 1} 段）行道樹的樹冠覆蓋率與午後路面溫度的關係，量測在十二個街段進行，每個街段沿人行道每十公尺一個點。`).join("\n\n") }; }),
      say: ok, pick: ok, interrupt: ok, look: (id, v) => { looks.push(v); return ok(); }, search: ok, decideProposal: ok, parked: ok, setSeatCloud: ok, setSeatPicture: ok, share: ok, references: () => Promise.resolve({ references: [], bibtex: "" }),
      echoChat: (b) => {
        const last = (b?.messages || []).slice(-1)[0]?.text || "";
        if (/時間軸|時程|chron/i.test(last)) return Promise.resolve({ reply: "好的，我幫你整理這段重點並開啟 L-Chron 建立時程，要現在打開 L-Chron 嗎？", open: { app: "L-Chron", ask: "要現在打開 L-Chron 嗎？" } });
        if (/知識庫|卡|brain/i.test(last)) return Promise.resolve({ reply: "收到！我會上網查證後幫你起草這張知識卡，確認後再存入 L-Brain。" });
        return Promise.resolve({ reply: `收到「${last.slice(0, 28)}」——可以直接叫我存知識庫、查／開 L-Chron 時程，或幫你找檔案。` });
      },
      paper: () => Promise.resolve(mockPaper()),
      aloud: () => Promise.resolve({ on: true }), setAloud: (on) => Promise.resolve({ on }),
      job: () => Promise.resolve({ state: "done", seq: 1, step: 8, total: 8, stages: [], result: { lines: [] } }), resumeJob: ok,
      // `?mock=play`: the sample's events, one a second
      source() {
        const src = { close() { clearInterval(src.t); }, addEventListener(type, f) { (src.on[type] ||= []).push(f); }, on: {} };
        setTimeout(() => { for (const f of src.on.open || []) f({}); }, 0);
        if (params.get("mock") === "play") json("events").then((all) => {
          let k = 0;
          src.t = setInterval(() => {
            const env = all[k++];
            if (!env) return clearInterval(src.t);
            const ev = { data: JSON.stringify(env), lastEventId: String(env.seq) };
            for (const f of src.on[env.type] || []) f(ev);
          }, 1000);
        });
        return src;
      },
    };
  }
})();
