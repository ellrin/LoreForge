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
  const minutesUrl = (id) => `/api/meetings/${encodeURIComponent(id)}/minutes.md`;
  const source = MOCK ? api.source : (url) => new EventSource(url);
  const fail = (e) => LoreShell.toast(e.message || String(e), { err: true });
  const run = (p) => Promise.resolve(p).catch(fail);

  let S = null;            // the room's state (LC.initial / LC.apply), null on the home screen
  let stop = null;         // closes the event stream
  let aloud = null;        // the 「出聲」 switch; null = this machine has no voice
  let quiet = 0;           // the seq of the notice the meeting has moved past
  let link = "";           // a line about the connection, shown in the box while it lasts
  let open = "";           // the open drawer: "" | "minutes" | "parked" | "paper"
  let outline = null;      // 段落: null while it is read, { sections } or { error }
  let unfolded = new Set();   // the sections open in 段落
  let prep = "";           // 會前閱讀's stage, shown in the box while it runs
  let prepLines = [];      // what the reading left out or could not do (the drawer's 警告)
  let prepStopped = null;  // a reading that did not finish: { job, why }
  let put = "";            // the written rewrite the author closed (a proposal id)
  let asked = false;       // the author spoke to the table and nobody has the turn yet (hands are being asked)
  let drawn = false;

  const shell = LoreShell.mount({
    app: "lc", brand: "L/COUNCIL", host: "#top",
    home: () => go(null),
    primary: [
      { id: "minutes", icon: "notebook", label: "會議記錄", run: () => drawer("minutes") },
      { id: "parked", icon: "tag", label: "暫存區", run: () => drawer("parked") },
    ],
  });

  const stage = $("#stage"), homeEl = $("#home");
  const room = Room.mount(stage, {
    pick: (seat) => run(api.pick(S.meeting.id, seat)),
    say: (text) => run(api.say(S.meeting.id, text)),
    // the voice may still be reading a speech whose turn is over, so 出聲 alone is a reason to stop
    typing: () => { if (S && (S.turn || aloud)) run(api.interrupt(S.meeting.id)); },
    aloud: (on) => run(api.setAloud(on).then((r) => { aloud = !!(r && r.on); render(); })),
  });
  const side = el("aside", "drawer"); side.hidden = true; stage.append(side);
  const home = Home.mount(homeEl, api, { open: (id) => go(id) });

  if (window.LoreFocus) LoreFocus.set({
    doc: () => (S ? { doc: S.meeting.id, title: title(), state: "" } : {}),
    area: () => (S ? room.areas() : null),
  });

  // ── what the room draws ─────────────────────────────────────────
  const title = () => (S ? S.meeting.topic.title || S.meeting.topic.doc : "");
  const seatName = (id) => (id === "author" ? "作者" : S.meeting.seats.find((x) => x.id === id)?.role.name || id);
  const PROPOSAL = { applied: "已寫入", rejected: "不要了", undone: "已復原", stale: "段落已經變了" };
  const PARKED = { waiting: "待處理", drafted: "有草稿", saved: "已存到 L-Brain" };
  const decide = (id, action) => () => run(api.decideProposal(S.meeting.id, id, action));
  const card = (term, action) => () => run(api.parked(S.meeting.id, term, action));

  // A paragraph's screen names its section; some events carry only the file name, so the title
  // seen for a file is kept and used again.
  const titles = new Map();
  function sectionTitle(x) {
    if (x.title && x.title !== x.anchor.file) titles.set(x.anchor.file, x.title);
    return titles.get(x.anchor.file) || x.title || x.anchor.file;
  }

  function shown(x) {
    if (!x) return null;
    if (x.kind === "paragraph") return { head: [sectionTitle(x), `第 ${x.anchor.index + 1} 段`], text: x.text, open: () => drawer("paper") };
    if (x.kind === "answer") return { head: ["搜尋"], text: x.text, plain: true, sources: x.sources };
    if (x.kind === "proposal") {
      const p = x.proposal;
      if (!p) return null;
      const actions = p.state === "open" ? [{ label: "不要", run: decide(p.id, "reject") }, { label: "同意", primary: true, disabled: !p.ok, run: decide(p.id, "agree") }]
        : p.state === "applied" ? [{ label: "復原", run: decide(p.id, "undo") }] : [];
      if (p.id === put) return null;
      const close = p.state === "open" ? null : () => { put = p.id; render(); };
      return { head: [seatName(p.seat), "改寫", PROPOSAL[p.state]], text: p.after, why: p.ok ? "" : p.problems[0] || "檢查沒過", actions, close };
    }
    if (x.kind === "card") {
      if (!x.parked) return null;   // the term was dropped
      const st = x.parked.state;
      const actions = st === "waiting" ? [{ label: "不要", run: card(x.term, "drop") }, { label: "查資料", primary: true, run: card(x.term, "draft") }]
        : st === "drafted" ? [{ label: "不要", run: card(x.term, "drop") }, { label: "存到 L-Brain", primary: true, run: card(x.term, "save") }] : [];
      return { head: [x.term, PARKED[st]], text: x.draft ? x.draft.body : x.parked.context || "", plain: true, actions };
    }
    return null;
  }

  function roomView() {
    const roles = new Map(S.meeting.seats.map((s) => [s.id, s.role]));
    const seats = LC.seats(S, Date.now()).map((s) => ({
      id: s.id, name: s.name, kind: s.kind, speaking: s.speaking,
      picture: roles.get(s.id).picture ? pictureUrl(roles.get(s.id).id) : null,
      hand: s.line == null ? null : s.line || "舉手",
      status: s.link ? { link: s.link, label: s.updated, asking: s.asking } : null,
    }));
    const sp = LC.speech(S), n = S.notice && S.notice.seq > quiet ? S.notice : null;
    const idle = !sp || (!sp.text && !sp.speaking);
    const speech = link ? { notice: link } : n ?  { notice: [n.message, n.action].filter(Boolean).join("　") } : asked ? { notice: "…" } : prep && idle ? { notice: prep } : sp ? { name: sp.name, text: sp.text } : { name: "", text: "" };
    const sc = LC.screens(S);
    // nothing on the projector yet: its one action is to pick the paragraph to discuss
    const second = shown(sc.second), main = shown(sc.main) || (second ? null : { head: [], ask: { label: "選一段", run: () => drawer("paper") } });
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
    if (open === "paper") readPaper();
    if (open === "minutes") readWarnings();
    if (open) fillDrawer();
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

  // 段落: the paper as L-Paper has it now, read each time the list is opened
  const onScreen = () => { const m = S && LC.screens(S).main; return m && m.kind === "paragraph" ? m.anchor : null; };
  function readPaper() {
    const id = S.meeting.id;
    outline = null;
    api.paper(id).then((r) => ({ sections: (r.sections || []).filter((x) => x.paragraphs.length) }), (e) => ({ error: e.message || String(e) })).then((r) => {
      if (!S || S.meeting.id !== id || open !== "paper") return;
      outline = r;
      for (const x of r.sections || []) titles.set(x.file, x.title || x.file);
      const at = onScreen();
      unfolded = new Set([at ? at.file : r.sections?.[0]?.file].filter(Boolean));
      fillDrawer();
    });
  }
  function paperList(list) {
    if (!outline) return;
    if (outline.error) {
      const again = el("button", "btn", "重新整理"); again.type = "button"; again.onclick = () => { readPaper(); fillDrawer(); };
      return list.append(el("div", "empty", outline.error), again);
    }
    const at = onScreen();
    for (const sec of outline.sections) {
      const on = unfolded.has(sec.file);
      const head = el("button", "sec"); head.type = "button"; head.setAttribute("aria-expanded", String(on));
      head.append(el("span", "grow", sec.title || sec.file), el("span", "tag", String(sec.paragraphs.length)));
      head.onclick = () => { if (on) unfolded.delete(sec.file); else unfolded.add(sec.file); fillDrawer(); };
      list.append(head);
      if (on) sec.paragraphs.forEach((line, i) => {
        const row = el("button", "para"); row.type = "button";
        row.setAttribute("aria-current", String(!!at && at.file === sec.file && at.index === i));
        row.append(el("span", "tag", String(i + 1)), el("span", "grow", line));
        row.onclick = () => run(api.focus(S.meeting.id, sec.file, i));
        list.append(row);
      });
    }
    if (!list.children.length) list.append(el("div", "empty", "這篇論文還沒有段落"));
  }

  function fillDrawer() {
    const head = el("header"), list = el("div", "list");
    const was = side.dataset.kind === open ? side.querySelector(".list")?.scrollTop || 0 : 0;   // a refill keeps the place
    side.dataset.kind = open;
    head.append(el("span", "", { minutes: "會議記錄", parked: "暫存區", paper: "段落" }[open]), el("span", "grow"));
    if (open === "minutes") {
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
    } else if (open === "paper") paperList(list);
    else {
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
    if (S.meeting.prep) watchPrep(id, S.meeting.prep);
    let broke = false;
    stop = LC.events(source, "", id, S.lastSeq, (env) => {
      const reload = env.type === "error" && !env.seq;   // the stream's own notice: the page and the meeting no longer match
      const spoke = S.turn;   // who had the turn before this event
      if (!reload) S = LC.apply(S, env);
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
    stop = null; S = null; open = ""; side.hidden = true; prep = ""; prepLines = []; prepStopped = null; outline = null; put = ""; asked = false;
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
  function mockApi() {
    const json = (name) => fetch(`tests/fixtures/${name}.json`).then((r) => r.json());
    const ok = () => Promise.resolve({});
    const view = json("view");
    const line = (v) => ({ id: v.meeting.id, topic: v.meeting.topic, purpose: v.meeting.purpose, created: v.meeting.created, seats: v.meeting.seats.length });
    return {
      topics: () => view.then((v) => ({ topics: [v.meeting.topic, { app: "pc", doc: "bus-shelters", title: "候車亭遮蔭與等車時間的感受" }, { app: "pc", doc: "school-routes", title: "通學步道的寬度與行人流量" }] })),
      suggest: () => Promise.resolve({ experts: [{ name: "微氣候", field: "都市微氣候", why: "" }, { name: "樹木", field: "都市林業", why: "" }, { name: "統計", field: "實驗設計與統計", why: "" }] }),
      roles: () => Promise.resolve({ roles: [], warnings: [] }),
      createMeeting: () => view.then((v) => ({ meeting: v.meeting, job: "" })),
      meetings: () => view.then((v) => ({ meetings: [line(v)] })),
      view: () => view,
      say: ok, pick: ok, interrupt: ok, focus: ok, search: ok, decideProposal: ok, parked: ok,
      // a paper of ordinary size: eight sections, sixty paragraphs
      paper: () => Promise.resolve({ sections: [["intro.tex", "緒論", 6], ["related.tex", "相關研究", 9], ["method.tex", "方法", 12], ["data.tex", "資料", 8], ["results.tex", "結果", 10], ["discussion.tex", "討論", 7], ["limits.tex", "限制", 5], ["conclusion.tex", "結論", 3]]
        .map(([file, title, n]) => ({ file, title, paragraphs: Array.from({ length: n }, (_, i) => ["行道樹的樹冠在夏季午後讓人行道的氣溫比沒有遮蔭的路段低，這個差距…", "量測點設在樹冠正下方與相鄰的無遮蔭路段，每十分鐘記錄一次氣溫與…", "Street trees lower the afternoon air temperature of a sidewalk by…", "圖 2 比較了三種樹種在相同路寬下的降溫幅度。"][(i + title.length) % 4]) })) }),
      aloud: () => Promise.resolve({ on: true }), setAloud: (on) => Promise.resolve({ on }),
      job: () => Promise.resolve({ state: "done", seq: 1, step: 7, total: 7, stages: [], result: { lines: [] } }), resumeJob: ok,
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
