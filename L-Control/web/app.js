// L-Control: every page reads and writes what the apps use (/api/engines, /api/theme); it keeps nothing itself.
(() => {
  const { engines, modelMenu, refShort, toast } = LoreShell;
  const h = (tag, attrs = {}, ...kids) => {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (k.startsWith("on")) e[k] = v; else if (v != null && v !== false) e.setAttribute(k === "className" ? "class" : k, v === true ? "" : v);
    }
    e.append(...kids.flat().filter((x) => x != null && x !== false));
    return e;
  };
  const fail = (e) => toast(e.message, { err: true });
  async function api(method, url, body) {
    const r = await fetch(url, { method, cache: "no-store", headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
    const v = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(v.error ?? `${r.status}`);
    return v;
  }
  const main = document.querySelector(".ct-main"), nav = document.querySelector(".ct-nav");
  const LEVELS = { fast: "省時", balanced: "日常", strong: "困難", deep: "最深" };
  const PAGES = [["ai", "AI 服務"], ["models", "模型"], ["backup", "備份"], ["look", "外觀"], ["echo", "Echo"], ["apps", "各 app"]];
  let apps = null;
  const head = (title, act) => h("div", { class: "ct-head" }, h("h1", {}, title), act);
  const lv = (id, n) => h("span", { class: `ct-lv ${id}` }, (LEVELS[id] ?? { local: "本機", own: "自己選" }[id] ?? "指定") + (n ? ` ${n}` : ""));

  // what a step follows: its level, the local model, a named model, or a choice kept in its app
  const taskOf = (d, id) => d.tasks.find((t) => t.id === id);
  const chosen = (d, id) => { const v = d.overrides?.[id]; return v && v !== "auto" ? v : ""; };
  const kindOf = (d, s) => { const t = taskOf(d, s.id); return s.own ? "own" : LEVELS[t.tier] ? t.tier : /^local/.test(t.default) ? "local" : "named"; };
  function counts(d, steps) {
    const n = {};
    for (const s of steps) { const k = kindOf(d, s); n[k] = (n[k] ?? 0) + 1; }
    return h("span", { class: "ct-lvs" }, [...Object.keys(LEVELS), "local", "named", "own"].filter((k) => n[k]).map((k) => lv(k, n[k])));
  }
  const labelOf = (d, id) => taskOf(d, id).label.replace(/^(L-[A-Z][a-z]+|寫書：|修稿精靈：|歸位：|流程圖：)\s*/, "") || id;

  function stepMenu(app, s) {
    const d = engines.data, t = taskOf(d, s.id);
    // these keep their model in the app, and it wins: a menu here would change nothing
    if (s.own) return h("button", { type: "button", class: "btn small", onclick: () => LoreLinks.open(app.id) }, `到 ${app.name} 選`);
    const auto = d.tiers.find((x) => x.id === t.tier)?.effective || t.resolved_default || t.default;
    const chip = modelMenu({
      label: t.label, value: () => { const v = chosen(engines.data, s.id); return v.includes(":") ? v : ""; }, google: () => !!t.agy,
      kinds: () => (s.image ? ["agy"] : t.agy ? ["claude", "agy", "local"] : ["claude", "local"]),
      onChange: async (ref) => { await engines.put({ overrides: { [s.id]: ref || "auto" } }).catch(fail); show(); },
    });
    const v = chosen(d, s.id), word = { cloud: "雲端", local: "本機" }[v];
    return h("span", { class: "rest" + (v ? " set" : ""), style: "display:flex;align-items:center;gap:10px;flex-wrap:wrap" }, chip,
      !v ? h("span", { class: "dim" }, refShort(auto, d)) : word && h("span", { class: "dim" }, word));
  }

  const draw = {
    async ai(el) {
      const box = h("div", { class: "ct-card ct-conn lore-settings" });
      el.append(head("AI 服務"), box);
      await LoreShell.connections(box);
    },
    async models(el) {
      const d = await engines.get(true);
      const cards = h("div", { class: "ct-levels" });
      for (const t of d.tiers.filter((x) => LEVELS[x.id])) {
        const chip = modelMenu({ label: LEVELS[t.id], value: () => engines.data.tiers.find((x) => x.id === t.id)?.model || "", google: () => true, kinds: () => ["claude", "agy", "local"],
          onChange: async (ref) => { await engines.put({ tiers: { [t.id]: ref || "auto" } }).catch(fail); show(); } });
        cards.append(h("section", { class: "ct-card", "aria-label": LEVELS[t.id] }, lv(t.id), chip, !t.model && h("span", { class: "dim" }, refShort(t.effective, d))));
      }
      const list = h("div", { class: "ct-card ct-list" });
      for (const a of apps) {
        const own = a.steps.filter((s) => !s.own && chosen(d, s.id)).map((s) => labelOf(d, s.id));
        list.append(h("button", { type: "button", class: "ct-row go", onclick: () => go("apps", a.id) }, icon(a), h("span", { class: "name", style: "width:96px" }, a.name), counts(d, a.steps),
          own.length > 0 && h("span", { class: "dim" }, `${own.slice(0, 2).join("、")}${own.length > 2 ? ` 等 ${own.length} 步` : ""} 另外指定`)));
      }
      el.append(head("模型"), cards, list);
    },
    async apps(el, id) {
      const d = await engines.get(true), a = apps.find((x) => x.id === id) ?? apps[0];
      const changed = a.steps.filter((s) => !s.own && chosen(d, s.id));
      const page = el; el = h("div", { class: "ct-one" });
      page.classList.add("ct-split");
      page.append(h("div", { class: "ct-tabs", role: "group", "aria-label": "app" }, apps.map((x) => h("button", { type: "button", "aria-pressed": String(x === a), onclick: () => go("apps", x.id) }, icon(x), x.name))), el);
      el.append(head(a.name, h("span", { style: "display:flex;gap:8px" },
        changed.length > 0 && h("button", { type: "button", class: "btn small", onclick: async () => { await engines.put({ overrides: Object.fromEntries(changed.map((s) => [s.id, "auto"])) }).catch(fail); show(); } }, "全部跟等級"),
        a.id !== "shared" && h("button", { type: "button", class: "btn small", onclick: () => LoreLinks.open(a.id) }, "打開"))));
      const flow = a.steps.filter((s) => s.order), groups = new Map();
      for (const s of a.steps) if (!s.order) groups.set(s.group ?? "", [...(groups.get(s.group ?? "") ?? []), s]);
      if (flow.length) el.append(h("h2", {}, flow[0].group), h("ol", { class: "ct-flow" }, flow.map((s) => h("li", { class: "ct-card" }, h("b", {}, labelOf(d, s.id)), lv(kindOf(d, s)), stepMenu(a, s)))));
      const row = (s) => h("div", { class: "ct-row" }, h("span", { class: "name step" }, labelOf(d, s.id)), lv(kindOf(d, s)), stepMenu(a, s));
      const list = h("div", { class: "ct-card ct-list", style: flow.length ? "margin-top:20px" : null });
      for (const [g, steps] of groups) {
        if (!g) { list.append(...steps.map(row)); continue; }
        const box = h("details", { class: "ct-group", ontoggle: () => { box.open ? open.add(g) : open.delete(g); } }, h("summary", { class: "ct-row" }, h("span", { class: "name" }, g), h("span", { class: "dim" }, `${steps.length} 步`), counts(d, steps)), steps.map(row));
        box.open = open.has(g);
        list.append(box);
      }
      el.append(list);
    },
    async backup(el) {
      const b = await api("GET", "/api/backup");
      const ready = b.repos.filter((r) => r.repo && r.remote), waiting = (r) => r.waiting || r.ahead;
      const run = async (list, btn) => {
        btn.disabled = true; btn.textContent = "備份中…";
        for (const r of list) { try { await api("POST", `/api/backup/${r.id}`); } catch (e) { toast(`${r.name}：${e.message}`, { err: true }); } }
        show();
      };
      const todo = ready.filter(waiting);
      const all = h("button", { type: "button", class: "btn primary", disabled: !todo.length, onclick: () => run(todo, all) }, "全部備份");
      el.append(head("備份", all));
      el.append(h("div", { class: "ct-card ct-list", style: "margin-bottom:16px" }, h("div", { class: "ct-row" }, h("i", { class: "dot" + (b.account ? " ok" : "") }), h("span", { class: "name" }, "GitHub"), h("span", { class: "rest" }, b.account ?? "未登入", " ", h("span", { class: "dim" }, "只用私人 repo")))));
      el.append(h("div", { class: "ct-card ct-list" }, b.repos.map((r) => {
        const on = r.repo && r.remote, n = waiting(r);
        const btn = on && n ? h("button", { type: "button", class: "btn small", onclick: () => run([r], btn) }, "備份") : null;
        return h("div", { class: "ct-row" }, h("i", { class: "dot" + (!on ? "" : n ? " wait" : " ok") }), h("span", { class: "name" }, r.name),
          h("span", { class: "rest" }, !on ? "只在這台電腦" : r.waiting ? `${r.waiting} 個檔案還沒備份` : r.ahead ? "還沒上傳" : "已備份", " ", on && r.last && h("span", { class: "dim" }, when(r.last))), btn);
      })));
    },
    async look(el) {
      const box = h("div", { class: "ct-card", style: "padding:16px" });
      el.append(head("外觀"), box);
      LoreTheme.picker(box);
    },
    async echo(el) {
      const e = await api("GET", "/api/echo");
      const openEcho = (t) => h("button", { type: "button", class: "btn small", onclick: () => LoreLinks.open("le") }, t);
      const card = h("div", { class: "ct-card ct-list lore-settings" });
      el.append(head("Echo"), card);
      if (!e.running) { card.append(h("div", { class: "ct-empty" }, "L-Echo 沒有開", openEcho("打開"))); return; }
      const put = (b) => api("PUT", "/api/echo", b).catch(fail).then(show);
      const who = h("select", { class: "set-input", "aria-label": "人物", onchange: () => put({ character: who.value }) }, e.characters.map((c) => h("option", { value: c.id, selected: c.id === e.current }, c.name)));
      card.append(h("div", { class: "ct-row" }, h("span", { class: "name" }, "人物"), h("span", { class: "rest" }, who), openEcho("編輯…")),
        h("div", { class: "ct-row" }, h("span", { class: "name" }, "朗讀回答"), h("button", { type: "button", class: "sw", role: "switch", "aria-checked": String(!!e.read_aloud), "aria-label": "朗讀回答", onclick: () => put({ read_aloud: !e.read_aloud }) }, h("i"))));
    },
  };
  const icon = (a) => (a.id === "shared" ? h("span", { class: "noicon" }) : h("img", { src: `icons/${a.id}.svg`, alt: "" }));
  const when = (t) => new Date(t * 1000).toLocaleString("zh-TW", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
  const open = new Set();

  const go = (page, sub) => { const to = `#${page}${sub ? `/${sub}` : ""}`; if (location.hash === to) show(); else location.hash = to; };
  let turn = 0, last = "";
  async function show() {
    const [page, sub] = location.hash.slice(1).split("/"), id = draw[page] ? page : "ai", mine = ++turn;
    nav.querySelectorAll("button").forEach((b) => (b.dataset.page === id ? b.setAttribute("aria-current", "page") : b.removeAttribute("aria-current")));
    const el = h("div", { class: "ct-page" }), here = `${id}/${sub ?? ""}`, y = here === last ? main.scrollTop : 0;
    // the old page stays until the new one is ready; a page left meanwhile is not drawn over the next one
    if (here !== last) { main.textContent = ""; }
    try { apps ??= await api("GET", "/api/apps"); await draw[id](el, sub); }
    catch (e) { el.replaceChildren(head(PAGES.find((p) => p[0] === id)[1]), h("div", { class: "ct-card ct-empty" }, e.message, h("button", { type: "button", class: "btn small", onclick: show }, "再試一次"))); }
    if (mine !== turn) return;
    main.replaceChildren(el);
    main.scrollTop = y;
    last = here;
  }
  LoreShell.mount({ host: "header.top", brand: "L/CONTROL", home: () => go("models") });
  // the gear would open these same settings again in a small window
  document.querySelector("#actSettings")?.remove();
  for (const [id, label] of PAGES) { const b = h("button", { type: "button", onclick: () => go(id) }, label); b.dataset.page = id; nav.append(b); }
  addEventListener("hashchange", show);
  show();
})();
