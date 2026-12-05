// 設定會議 (docs/l-council.md §6): the home screen. 01 開始 asks one thing at a time: which paper,
// what to discuss, who sits down (the model suggests 2–4 experts, the author edits them; every role
// that has a cloud model behind it — an expert's 背後靈, 書記, 搜尋人員 — has its model and effort
// to choose, Sonnet and 高 unless its role file says otherwise); 02 最近
// lists the meetings held. `Home.mount(el, api, { open })` → { show() }; `open(id)` enters a meeting.
(function () {
  "use strict";
  const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
  const day = (iso) => { const d = new Date(iso); return Number.isNaN(+d) ? "" : `${d.getMonth() + 1}/${d.getDate()}`; };

  function mount(root, api, { open }) {
    const start = LoreShell.block({ n: "01", title: "開始", count: "選一篇論文" });
    const recent = LoreShell.block({ n: "02", title: "最近" });
    root.replaceChildren(start, recent);

    const papers = el("div", "rows"), say = el("div", "say");
    const what = el("div", "step"), who = el("div", "step");
    start.body.append(papers, say, what, who);
    const list = el("div", "rows");
    recent.body.append(list);

    let topic = null, experts = [];
    let fixed = [];      // the seats every meeting has that ask a cloud model: [{ id, name, cloud }]
    let models = [];     // the Claude models of 設定 → 模型: [{ id, label }]
    const EFFORT = [["low", "低"], ["medium", "中"], ["high", "高"]];
    const DEFAULT = { model: "sonnet", effort: "high" };

    // The model and effort of one role, as two small menus; `c` is changed in place.
    function cloudPick(c, who) {
      const m = el("select", "pick"), e = el("select", "pick");
      m.setAttribute("aria-label", `${who}的雲端模型`); m.title = "雲端模型";
      e.setAttribute("aria-label", `${who}的思考程度`); e.title = "思考程度";
      const list = models.some((x) => x.id === c.model) ? models : [{ id: c.model, label: c.model }, ...models];
      for (const x of list) { const o = el("option", "", x.label || x.id); o.value = x.id; o.selected = x.id === c.model; m.append(o); }
      for (const [v, label] of EFFORT) { const o = el("option", "", label); o.value = v; o.selected = v === c.effort; e.append(o); }
      m.onchange = () => { c.model = m.value; };
      e.onchange = () => { c.effort = e.value; };
      return [m, e];
    }
    const tell = (text, err) => { say.textContent = text || ""; say.classList.toggle("err", !!err); say.hidden = !text; };

    // what to discuss
    const purpose = el("input", "grow"); purpose.placeholder = "這次要討論什麼"; purpose.setAttribute("aria-label", "這次要討論什麼");
    const find = el("button", "btn primary", "找專家"); find.type = "button";
    const l1 = el("div", "line"); l1.append(purpose, find); what.append(l1);
    purpose.addEventListener("keydown", (e) => { if (e.key === "Enter") find.click(); });

    // who sits down
    const seats = el("div", "rows"), add = el("button", "btn", "加一位"), go = el("button", "btn primary", "開會");
    add.type = go.type = "button";
    const l2 = el("div", "line end"); l2.append(add, go); who.append(seats, l2);

    function drawExperts() {
      seats.replaceChildren(...experts.map((x, i) => {
        const line = el("div", "line");
        const name = el("input", "nm"); name.value = x.name; name.maxLength = 4; name.placeholder = "名字"; name.setAttribute("aria-label", "名字");
        const field = el("input", "grow"); field.value = x.field; field.placeholder = "領域"; field.setAttribute("aria-label", "領域"); field.title = x.why || "";
        name.oninput = () => { x.name = name.value; check(); };
        field.oninput = () => { x.field = field.value; };
        const out = el("button", "ico small"); out.type = "button"; out.dataset.icon = "x"; out.setAttribute("aria-label", "拿掉"); out.title = "拿掉";
        out.onclick = () => { experts.splice(i, 1); drawExperts(); };
        line.append(name, field, ...cloudPick(x.cloud, x.name || "專家"), out);
        return line;
      }), ...fixed.map((x) => {
        const line = el("div", "line fixed");
        line.append(el("span", "nm", x.name), el("span", "grow"), ...cloudPick(x.cloud, x.name), el("span", "gap"));
        return line;
      }));
      window.paintIcons?.();
      check();
    }
    function check() {
      add.hidden = experts.length >= 4;
      const named = experts.filter((x) => x.name.trim()).length;
      go.disabled = experts.length < 2 || experts.length > 4 || named !== experts.length;
    }
    add.onclick = () => { experts.push({ name: "", field: "", cloud: { ...(experts[0]?.cloud || DEFAULT) } }); drawExperts(); seats.children[experts.length - 1]?.querySelector("input")?.focus(); };

    find.onclick = async () => {
      if (!topic) return;
      find.disabled = true; tell("");
      try { experts = ((await api.suggest(topic, purpose.value.trim())).experts || []).map((x) => ({ name: x.name || "", field: x.field || "", why: x.why || "", cloud: { ...DEFAULT, ...x.cloud } })); }
      catch (e) { tell(e.message, true); if (experts.length < 2) experts = [{ name: "", field: "", cloud: { ...DEFAULT } }, { name: "", field: "", cloud: { ...DEFAULT } }]; }
      find.disabled = false; who.hidden = false; drawExperts();
      find.classList.remove("primary");   // 開會 is the one main action now
    };

    go.onclick = async () => {
      go.disabled = true; tell("");
      try {
        const made = await api.createMeeting({ scene: "revise", topic, purpose: purpose.value.trim(), experts: experts.map((x) => ({ name: x.name.trim(), field: x.field.trim(), cloud: x.cloud })), clouds: Object.fromEntries(fixed.map((x) => [x.id, x.cloud])) });
        open(made.meeting.id);
      } catch (e) { tell(e.message, true); check(); }
    };

    function pick(t, row) {
      topic = t;
      for (const r of papers.children) r.setAttribute("aria-current", String(r === row));
      what.hidden = false; purpose.focus();
    }

    async function show() {
      topic = null; experts = []; what.hidden = who.hidden = true; purpose.value = ""; tell(""); find.classList.add("primary");
      papers.replaceChildren(); list.replaceChildren(); recent.hidden = true;
      // L-Paper is started in the background when it is not running: that takes a few seconds
      const WAIT = "正在打開 L-Paper…";
      const slow = setTimeout(() => { if (say.hidden) tell(WAIT); }, 800);
      const waited = () => { clearTimeout(slow); if (say.textContent === WAIT) tell(""); };
      api.topics().then((r) => {
        waited();
        const all = r.topics || [];
        if (!all.length) return tell("L-Paper 裡還沒有論文。");
        papers.replaceChildren(...all.map((t) => {
          const row = el("button", "row"); row.type = "button";
          row.append(el("span", "t", t.title || t.doc));
          if (t.title && t.title !== t.doc) row.append(el("span", "m", t.doc));
          row.onclick = () => pick(t, row);
          return row;
        }));
      }).catch((e) => {
        waited();
        tell(e.message, true);
        const again = el("button", "btn", "重新整理"); again.type = "button"; again.onclick = show;
        papers.replaceChildren(again);
      });
      // a role file that could not be read is said here, where a meeting is set up
      api.roles().then((r) => {
        if (r.warnings?.length && say.hidden) tell(r.warnings.join(" "), true);
        // one seat per role of these kinds, the seat's id is the role's
        fixed = (r.roles || []).filter((x) => x.kind === "scribe" || x.kind === "search").map((x) => ({ id: x.id, name: x.name, cloud: { ...DEFAULT, ...x.cloud } }));
        if (!who.hidden) drawExperts();
      }).catch(() => {});
      Promise.resolve(window.LoreShell?.engines?.get()).then((d) => { models = (d?.claude?.models || []).map((x) => ({ id: x.id, label: x.label })); if (!who.hidden) drawExperts(); }).catch(() => {});
      api.meetings().then((r) => {
        const all = r.meetings || [];
        recent.hidden = !all.length;
        recent.setCount(all.length || "");
        list.replaceChildren(...all.map((m) => {
          const row = el("button", "row"); row.type = "button";
          row.append(el("span", "t", m.topic.title || m.topic.doc));
          if (m.purpose) row.append(el("span", "m", m.purpose));
          row.append(el("time", "", day(m.created)));
          row.onclick = () => open(m.id);
          return row;
        }));
      }).catch(() => { recent.hidden = true; });
    }

    return { show };
  }

  window.Home = { mount };
})();
