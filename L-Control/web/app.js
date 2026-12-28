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
  const title = (t) => h("h1", { class: "sr" }, t);
 const KINDS = [...Object.keys(LEVELS), "other"], WORD = { ...LEVELS, other: "本機、指定" };
  const lamp = (k, t) => h("i", { class: `lamp ${k}`, title: t });
  const svg = (cls, inner, box = 24) => { const t = document.createElement("template"); t.innerHTML = `<svg class="${cls}" viewBox="0 0 ${box} ${box}" aria-hidden="true">${inner}</svg>`; return t.content.firstChild; };

  // what a step follows: its level, the local model, a named model, or a choice kept in its app
  const taskOf = (d, id) => d.tasks.find((t) => t.id === id);
  const chosen = (d, id) => { const v = d.overrides?.[id]; return v && v !== "auto" ? v : ""; };
  // a step with its own model no longer follows its level, so it is not drawn on that level's line
  const kindOf = (d, s) => { const t = taskOf(d, s.id); return !s.own && !chosen(d, s.id) && LEVELS[t.tier] ? t.tier : "other"; };
  const count = (d, a) => { const n = {}; for (const s of a.steps) { const k = kindOf(d, s); n[k] = (n[k] ?? 0) + 1; } return n; };
  const say = (a, n) => `${a.name}：${KINDS.filter((k) => n[k]).map((k) => `${WORD[k]} ${n[k]}`).join("，")}`;
  // a very small share still shows as a dot
  function ring(d, a) {
    const n = count(d, a), C = 2 * Math.PI * 70, ks = KINDS.filter((k) => n[k]), all = a.steps.length, gap = ks.length > 1 ? 13 : 0;
    let at = 0;
    const arcs = ks.map((k) => { const len = (n[k] / all) * C, r = `<circle class="${k}" cx="73" cy="73" r="70" stroke-dasharray="${Math.max(len - gap, .1)} ${C}" stroke-dashoffset="${-(at + gap / 2)}"/>`; at += len; return r; });
    return h("span", { class: "ring", title: say(a, n) }, svg("", arcs.join(""), 146), icon(a));
  }
  const labelOf = (d, id) => taskOf(d, id).label.replace(/^(L-[A-Z][a-z]+|寫書：|修稿精靈：|歸位：|流程圖：)\s*/, "") || id;

  // "current" and "selected" are the words of the file, not a model's name
  const nameOf = (ref, d) => (ref === "local:current" ? "本機" : ref === "claude:selected" ? "Claude" : ref === "agy:selected" ? "Antigravity" : refShort(ref, d).replace(/^Gemini /, ""));
  // the model a step uses, and the button to change it lying over the whole row
  function stepModel(s) {
    const d = engines.data, t = taskOf(d, s.id);
    const auto = d.tiers.find((x) => x.id === t.tier)?.effective || t.resolved_default || t.default;
    const v = chosen(d, s.id), word = { cloud: "雲端", local: "本機" }[v];
    const chip = modelMenu({
      label: t.label, value: () => { const v = chosen(engines.data, s.id); return v.includes(":") ? v : ""; }, google: () => !!t.agy,
      kinds: () => (s.image ? ["agy"] : t.agy ? ["claude", "agy", "local"] : ["claude", "local"]),
      onChange: async (ref) => { await engines.put({ overrides: { [s.id]: ref || "auto" } }).catch(fail); show(); },
    });
    return [h("span", { class: "mod" }, word ?? nameOf(v || auto, d)), chip];
  }

  const draw = {
    async ai(el) {
      const box = h("div", { class: "ct-conn lore-settings" });
      el.classList.add("mid");
      el.append(title("AI 服務"), box);
      await LoreShell.connections(box);
    },
    async models(el) {
      const d = await engines.get(true);
      el.classList.add("wide");
      const grid = h("div", { class: "ct-grid", style: `--n:${apps.length}` });
      const rows = [...Object.keys(LEVELS)].reverse();
      rows.forEach((id, i) => {
        const t = d.tiers.find((x) => x.id === id), [name, ...effort] = nameOf(t.effective || t.model, d).split(" · ");
        const chip = modelMenu({ label: LEVELS[id], value: () => engines.data.tiers.find((x) => x.id === id)?.model || "", google: () => true, kinds: () => ["claude", "agy", "local"],
          onChange: async (ref) => { await engines.put({ tiers: { [id]: ref || "auto" } }).catch(fail); show(); } });
        grid.append(h("div", { class: `ct-level over ${id}`, style: `grid-row:${i + 1}` }, h("div", { class: "lab" }, LEVELS[id]), h("div", { class: "mod" }, name, effort.length > 0 && h("small", {}, effort.join(" "))), chip));
      });
      grid.append(h("div", { class: "ct-level over other", style: "grid-row:5" }, h("div", { class: "lab" }, WORD.other)));
      apps.forEach((a, i) => {
        const n = count(d, a);
        grid.append(h("button", { type: "button", class: "ct-col", style: `grid-column:${i + 2}`, title: say(a, n), "aria-label": say(a, n), onclick: () => go("apps", a.id) },
          [...rows, "other"].map((k) => h("i", { class: k + (n[k] ? " on" : ""), style: n[k] ? `--s:calc(${k === "other" ? Math.min(8 + Math.sqrt(n[k]) * 4, 26) : Math.min(12 + Math.sqrt(n[k]) * 8.5, 62)}px * var(--k, 1))` : null })),
          h("span", {}, icon(a), short(a))));
      });
      el.append(title("模型"), grid);
    },
    async apps(el, id) {
      const d = await engines.get(true), a = apps.find((x) => x.id === id);
      if (!a) {
        el.classList.add("wide");
        el.append(title("各 app"), h("div", { class: "ct-key" }, KINDS.map((k) => h("span", {}, lamp(k), WORD[k]))),
          h("div", { class: "ct-rings" }, apps.map((x) => h("button", { type: "button", onclick: () => go("apps", x.id) }, ring(d, x), short(x)))));
        return;
      }
      const changed = a.steps.filter((s) => !s.own && chosen(d, s.id));
      el.append(h("div", { class: "ct-app" }, h("button", { type: "button", class: "ct-back", "aria-label": "各 app", title: "各 app", onclick: () => go("apps") }), ring(d, a), h("h1", {}, a.name), h("div", { class: "btns" },
        changed.length > 0 && h("button", { type: "button", class: "btn", onclick: async () => { await engines.put({ overrides: Object.fromEntries(changed.map((s) => [s.id, "auto"])) }).catch(fail); show(); } }, "全部跟等級"),
        a.id !== "shared" && h("button", { type: "button", class: "btn", onclick: () => LoreLinks.open(a.id) }, "打開"))));
      const flow = a.steps.filter((s) => s.order), groups = new Map();
      for (const s of a.steps) if (!s.order) groups.set(s.group ?? "", [...(groups.get(s.group ?? "") ?? []), s]);
      const mark = (s) => (chosen(d, s.id) ? " set" : "");
      if (flow.length) el.append(h("ol", { class: "ct-flow", "aria-label": flow[0].group }, flow.map((s) => h("li", { class: `over ${kindOf(d, s)}${mark(s)}` }, h("b", {}, labelOf(d, s.id)), stepModel(s)))));
      const row = (s) => (s.own
        // these keep their model in the app, and it wins: a menu here would change nothing
        ? h("div", { class: "ct-row" }, lamp("other"), h("span", { class: "name" }, labelOf(d, s.id)), h("button", { type: "button", class: "btn", onclick: () => LoreLinks.open(a.id) }, `到 ${a.name} 選`))
        : h("div", { class: `ct-row over${mark(s)}` }, lamp(kindOf(d, s), WORD[kindOf(d, s)]), h("span", { class: "name" }, labelOf(d, s.id)), stepModel(s)));
      const list = h("div", { class: "ct-list" });
      for (const [g, steps] of groups) {
        if (!g) { list.append(...steps.map(row)); continue; }
        const box = h("details", { class: "ct-group", ontoggle: () => { box.open ? open.add(g) : open.delete(g); } }, h("summary", { class: "ct-row" }, h("span", { class: "name" }, g),
          h("span", { class: "ct-lamps" }, steps.map((s) => kindOf(d, s)).sort((x, y) => KINDS.indexOf(x) - KINDS.indexOf(y)).map((k) => lamp(k, WORD[k])))), steps.map(row));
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
      el.classList.add("mid");
      el.append(title("備份"), h("div", { class: "ct-act" }, all));
      el.append(h("div", { class: "ct-list" }, h("div", { class: "ct-row big" }, h("i", { class: `lamp ${b.account ? "ok" : "none"}` }), h("span", { class: "name" }, "GitHub"), h("span", { class: "rest" }, b.account ?? "未登入")), b.repos.map((r) => {
        const on = r.repo && r.remote, n = waiting(r);
        const btn = on && n ? h("button", { type: "button", class: "btn", onclick: () => run([r], btn) }, "備份") : null;
        return h("div", { class: "ct-row big" }, h("i", { class: `lamp ${!on ? "none" : n ? "wait" : "ok"}` }), h("span", { class: "name" }, r.name),
          h("span", { class: "rest" }, !on ? h("span", { class: "dim" }, "只在這台電腦") : r.waiting ? [h("span", { class: "num" }, r.waiting), h("span", { class: "dim" }, " 個檔案未備份")] : r.ahead ? "還沒上傳" : ""), on && r.last && h("span", { class: "dim" }, when(r.last)), btn);
      })));
    },
    async look(el) {
      const box = h("div", { class: "ct-look" });
      el.classList.add("mid");
      el.append(title("外觀"), box);
      LoreTheme.picker(box);
    },
    async echo(el) {
      const e = await api("GET", "/api/echo");
      const openEcho = (t) => h("button", { type: "button", class: "btn", onclick: () => LoreLinks.open("le") }, t);
      const card = h("div", { class: "ct-list lore-settings" });
      el.classList.add("mid");
      el.append(title("Echo"), card);
      if (!e.running) { card.append(h("div", { class: "ct-empty" }, icon({ id: "le" }), "L-Echo 沒有開", openEcho("打開"))); return; }
      const put = (b) => api("PUT", "/api/echo", b).catch(fail).then(show);
      const who = h("select", { class: "set-input", "aria-label": "人物", onchange: () => put({ character: who.value }) }, e.characters.map((c) => h("option", { value: c.id, selected: c.id === e.current }, c.name)));
      card.append(h("div", { class: "ct-row" }, h("span", { class: "name" }, "人物"), h("span", { class: "rest" }, who), openEcho("編輯…")),
        h("div", { class: "ct-row" }, h("span", { class: "name" }, "朗讀回答"), h("button", { type: "button", class: "sw", role: "switch", "aria-checked": String(!!e.read_aloud), "aria-label": "朗讀回答", onclick: () => put({ read_aloud: !e.read_aloud }) }, h("i"))));
    },
  };
  const icon = (a) => (a.id === "shared" ? svg("pic", '<circle cx="7" cy="7" r="3"/><circle cx="17" cy="7" r="3"/><circle cx="12" cy="17" r="3"/><path d="M10 7h4M8.500 9.600l2 4.800M15.500 9.600l-2 4.800"/>') : h("img", { class: "pic", src: `icons/${a.id}.svg`, alt: "" }));
  const short = (a) => (a.id === "shared" ? "共用" : a.name.slice(2));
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
    catch (e) { el.classList.add("mid"); el.replaceChildren(h("div", { class: "ct-empty" }, e.message, h("button", { type: "button", class: "btn", onclick: show }, "再試一次"))); }
    if (mine !== turn) return;
    main.replaceChildren(el);
    main.scrollTop = y;
    last = here;
  }
  LoreShell.mount({ host: "header.top", brand: "L/CONTROL", home: () => go("models") });
  // the gear would open these same settings again in a small window
  document.querySelector("#actSettings")?.remove();
  const SIGN = {
    ai: '<circle cx="12" cy="12" r="4"/><path d="M12 3v4M12 17v4M3 12h4M17 12h4"/>',
    models: '<path d="M6 4v16M12 4v16M18 4v16"/><circle cx="6" cy="9" r="2.200"/><circle cx="12" cy="15" r="2.200"/><circle cx="18" cy="7" r="2.200"/>',
    backup: '<path d="M7 18a4 4 0 0 1 0-8 5 5 0 0 1 9.600-1A4.500 4.500 0 0 1 17 18"/><path d="M12 20v-7M9.500 15.500 12 13l2.500 2.500"/>',
    look: '<circle cx="12" cy="12" r="8.500"/><path d="M12 3.500v17"/>',
    echo: '<path d="M8 8v8M12 5v14M16 8v8M4 11.500v1M20 11.500v1"/>',
    apps: '<rect x="4" y="4" width="6.500" height="6.500" rx="1.500"/><rect x="13.500" y="4" width="6.500" height="6.500" rx="1.500"/><rect x="4" y="13.500" width="6.500" height="6.500" rx="1.500"/><rect x="13.500" y="13.500" width="6.500" height="6.500" rx="1.500"/>',
  };
  nav.append(h("img", { src: "icons/ct.svg", alt: "L-Control" }));
  for (const [id, label] of PAGES) { const b = h("button", { type: "button", "aria-label": label, onclick: () => go(id) }, svg("", SIGN[id]), h("span", {}, label)); b.dataset.page = id; nav.append(b); }
  addEventListener("hashchange", show);
  show();
})();
