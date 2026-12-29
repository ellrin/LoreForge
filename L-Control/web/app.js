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
  const PAGES = [["apps", "各 app"], ["ai", "AI 服務"], ["backup", "備份"], ["look", "外觀"]];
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
      el.append(title("AI 服務"), box);
      await LoreShell.connections(box);
    },
    async apps(el, id) {
      const d = await engines.get(true), a = apps.find((x) => x.id === id);
      if (!a) {
        el.classList.add("wide");
        const levels = Object.keys(LEVELS).map((id) => {
          const t = d.tiers.find((x) => x.id === id), [name, ...effort] = nameOf(t.effective || t.model, d).split(" · ");
          const chip = modelMenu({ label: LEVELS[id], value: () => engines.data.tiers.find((x) => x.id === id)?.model || "", google: () => true, kinds: () => ["claude", "agy", "local"],
            onChange: async (ref) => { await engines.put({ tiers: { [id]: ref || "auto" } }).catch(fail); show(); } });
          return h("div", { class: `ct-level over ${id}` }, lamp(id), h("div", {}, h("div", { class: "lab" }, LEVELS[id]), h("div", { class: "mod" }, name, effort.length > 0 && h("small", {}, effort.join(" ")))), chip);
        });
        el.append(title("各 app"), h("div", { class: "ct-levels" }, levels),
          h("div", { class: "ct-rings" }, apps.map((x) => h("button", { type: "button", onclick: () => go("apps", x.id) }, ring(d, x), x.name.slice(2)))));
        return;
      }
      const changed = a.steps.filter((s) => !s.own && chosen(d, s.id));
      const openApp = (id) => api("POST", `/api/apps/${id}/open`).then((r) => { if (r.url) window.open(r.url, "_blank", "noopener"); }).catch(fail);
      const side = h("aside", { class: "ct-side" }, h("button", { type: "button", class: "ct-back", "aria-label": "各 app", title: "各 app", onclick: () => go("apps") }), ring(d, a), h("h1", {}, a.name.slice(2)),
        h("button", { type: "button", class: "btn", onclick: () => openApp(a.id) }, "打開"),
        changed.length > 0 && h("button", { type: "button", class: "btn ghost", onclick: async () => { await engines.put({ overrides: Object.fromEntries(changed.map((s) => [s.id, "auto"])) }).catch(fail); show(); } }, "全部跟等級"));
      const body = h("div", { class: "ct-body" });
      el.classList.add("ct-app");
      el.append(side, body);
      const flow = a.steps.filter((s) => s.order), groups = new Map([["", []]]);
      for (const s of a.steps) if (!s.order) groups.set(s.group ?? "", [...(groups.get(s.group ?? "") ?? []), s]);
      const mark = (s) => (!s.own && chosen(d, s.id) ? " set" : "");
      if (flow.length) body.append(h("ol", { class: "ct-flow", "aria-label": flow[0].group }, flow.map((s) => h("li", { class: `over ${kindOf(d, s)}${mark(s)}` }, h("b", {}, labelOf(d, s.id)), stepModel(s)))));
      const tile = (s) => h("div", { class: `ct-tile over${mark(s)}` }, lamp(kindOf(d, s), WORD[kindOf(d, s)]), h("div", {}, h("div", { class: "name" }, labelOf(d, s.id)),
        // these keep their model in the app, and it wins: a menu here would change nothing
        s.own ? h("button", { type: "button", class: "mod own", onclick: () => openApp(a.id) }, "在 app 裡選") : stepModel(s)));
      const tiles = (steps) => h("div", { class: "ct-tiles" }, steps.map(tile));
      if (a.id === "le") await echo(body);
      for (const [g, steps] of groups) {
        if (!steps.length) continue;
        if (!g) { body.append(tiles(steps)); continue; }
        const box = h("details", { class: "ct-group", ontoggle: () => { box.open ? open.add(g) : open.delete(g); } }, h("summary", { class: "ct-row" }, h("span", { class: "name" }, g),
          h("span", { class: "ct-lamps" }, steps.map((s) => kindOf(d, s)).sort((x, y) => KINDS.indexOf(x) - KINDS.indexOf(y)).map((k) => lamp(k, WORD[k])))), tiles(steps));
        box.open = open.has(g);
        body.append(box);
      }
    },
    async backup(el) {
      const b = await api("GET", "/api/backup");
      const waiting = (r) => r.waiting || r.ahead, bound = b.repos.filter((r) => r.remote), todo = bound.filter(waiting);
      const who = (r) => r.account ?? r.remote.split("/")[0];
      // a folder's old account may have been signed out: only a signed-in account can be the default
      const boundWho = bound[0] ? who(bound[0]) : null;
      const me = account && b.accounts.includes(account) ? account : (boundWho && b.accounts.includes(boundWho) ? boundWho : b.accounts[0]);
      const run = async (list, btn) => {
        btn.disabled = true; btn.textContent = "備份中…";
        for (const r of list) { try { await api("POST", `/api/backup/${r.id}`); } catch (e) { toast(`${r.name}：${e.message}`, { err: true }); } }
        show();
      };
      const btn = (label, onclick, cls = "") => h("button", { type: "button", class: `btn ${cls}`, onclick }, label);
      const all = btn("全部備份", () => run(todo, all), "primary");
      all.disabled = !todo.length;
      const other = btn(b.accounts.length ? "更換…" : "登入…", () => {
        if (!b.accounts.length) return signIn(b, bound);
        LoreShell.menu(other, [...b.accounts.map((a) => ({ label: a, current: a === me, run: () => a !== me && move(a, bound) })), "-", { label: "登入別的帳號…", run: () => signIn(b, bound) }]);
      });
      el.append(title("備份"), h("div", { class: "ct-table" },
        h("div", { class: "ct-line head" }, lamp(b.accounts.length ? "ok" : "none"), h("span", { class: "name" }, "GitHub"), h("span", { class: "to" }, me ?? "未登入"), h("span"), h("span"), other),
        b.repos.map((r) => {
          const go1 = btn("備份", () => run([r], go1));
          return h("div", { class: "ct-line" }, lamp(!r.remote ? "none" : waiting(r) ? "wait" : "ok"), h("span", { class: "name" }, r.name),
            r.remote ? h("button", { type: "button", class: "to link", title: "換 repo", onclick: () => bind(b, r, me) }, r.remote) : h("span", { class: "to dim" }, "只在這台電腦"),
            h("span", { class: "num" }, ...(r.remote && r.waiting ? [r.waiting, h("small", {}, "個檔案")] : [])), h("span", { class: "dim time" }, r.remote && r.last && when(r.last)),
            r.remote ? (waiting(r) ? go1 : h("span")) : btn("開始備份", () => bind(b, r, me)));
        })), h("div", { class: "ct-act" }, all));
    },
    async look(el) {
      const box = h("div", { class: "ct-look" });
      el.append(title("外觀"), box);
      LoreTheme.picker(box);
    },
  };
  const icon = (a) => h("img", { class: "pic", src: `icons/${a.id}.svg`, alt: "" });
  const when = (t) => new Date(t * 1000).toLocaleString("zh-TW", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
  const open = new Set();

  // L-Echo's own two settings, shown while it runs: they are kept in L-Echo
  async function echo(el) {
    const e = await api("GET", "/api/echo").catch(() => ({}));
    if (!e.running) return;
    const put = (b) => api("PUT", "/api/echo", b).catch(fail).then(show);
    const who = h("select", { class: "set-input", "aria-label": "人物", onchange: () => put({ character: who.value }) }, e.characters.map((c) => h("option", { value: c.id, selected: c.id === e.current }, c.name)));
    el.append(h("div", { class: "ct-echo lore-settings" }, h("label", {}, "人物", who),
      h("button", { type: "button", class: "sw", role: "switch", "aria-checked": String(!!e.read_aloud), onclick: () => put({ read_aloud: !e.read_aloud }) }, "朗讀回答", h("i"))));
  }

  // ── where the backups go ──
  let account = null;   // chosen here before any folder uses it
  const field = (label, el) => h("label", { class: "field" }, h("span", {}, label), el);
  const nameFor = (r) => r.remote?.split("/")[1] ?? `${r.id}-private`;
  function bind(b, r, me) {
    if (!b.accounts.length) return signIn(b, []);
    const who = h("select", { class: "set-input" }, b.accounts.map((a) => h("option", { value: a, selected: a === me }, a)));
    const to = h("input", { class: "set-input", value: r.remote ?? `${who.value}/${nameFor(r)}`, spellcheck: "false", autocomplete: "off" });
    who.onchange = () => { to.value = `${who.value}/${to.value.split("/").pop()}`; };
    const err = h("p", { class: "set-err", role: "alert" });
    return LoreShell.form({
      title: r.name,
      build: (el) => el.append(...[b.accounts.length > 1 && field("帳號", who), field("私人 repo", to), h("p", { class: "set-note" }, "沒有的話會幫你建立"), err].filter(Boolean)),
      actions: [{ label: "取消" }, { label: r.remote ? "換過去" : "開始備份", primary: true, run: async () => {
        err.textContent = "";
        try { await api("PUT", `/api/backup/${r.id}`, { account: who.value, repo: to.value.trim() }); toast(`${r.name} 已備份到 ${to.value.trim()}`); show(); }
        catch (e) { err.textContent = e.message; return false; }
      } }],
    });
  }
  /** Every folder that has a backup goes to the other account; what is on the old one stays there. */
  function move(to, bound) {
    account = to;
    if (!bound.length) return show();
    const from = [...new Set(bound.map((r) => r.remote.split("/")[0]))].join("、"), err = h("p", { class: "set-err", role: "alert" });
    const rows = bound.map((r) => h("div", { class: "ct-move" }, h("span", {}, r.name), h("span", { class: "dim" }, `${to}/${nameFor(r)}`)));
    return LoreShell.form({
      title: `改備份到 ${to}`,
      build: (el) => el.append(...rows, h("p", { class: "set-note" }, `${from} 上的舊備份會留著`), err),
      actions: [{ label: "取消", run: () => { account = null; } }, { label: "換過去", primary: true, run: async () => {
        err.textContent = "";
        for (const [i, r] of bound.entries()) {
          if (r.moved) continue;
          try { await api("PUT", `/api/backup/${r.id}`, { account: to, repo: `${to}/${nameFor(r)}` }); r.moved = true; rows[i].classList.add("done"); }
          catch (e) { err.textContent = `${r.name}：${e.message}`; show(); return false; }
        }
        show();
      } }],
    });
  }
  async function signIn(b, bound) {
    let r;
    try { r = await api("POST", "/api/backup/login"); } catch (e) { return fail(e); }
    navigator.clipboard?.writeText(r.code).catch(() => {});
    let live = true;
    const wait = async (dlg) => {
      while (live && dlg.isConnected) {
        await new Promise((ok) => setTimeout(ok, 3000));
        const now = await api("GET", "/api/backup").catch(() => null), fresh = now?.accounts.find((a) => !b.accounts.includes(a));
        if (!live || !fresh) continue;
        live = false; dlg.close();
        return move(fresh, bound);
      }
    };
    await LoreShell.form({
      title: "登入 GitHub",
      build: (el, dlg) => { el.append(h("div", { class: "ct-code" }, r.code), h("p", { class: "set-note" }, "在 GitHub 頁面輸入這組代碼（已複製）")); wait(dlg); },
      actions: [{ label: "取消" }, { label: "打開 GitHub", primary: true, run: () => { api("POST", "/api/backup/login/page").catch(() => window.open(r.url, "_blank", "noopener")); return false; } }],
    });
    live = false;
  }

  const go = (page, sub) => { const to = `#${page}${sub ? `/${sub}` : ""}`; if (location.hash === to) show(); else location.hash = to; };
  const pageTitle = (id, sub) => {
    const label = PAGES.find(([k]) => k === id)?.[1] ?? "各 app";
    if (id === "apps" && sub) {
      const a = apps?.find((x) => x.id === sub);
      return a ? `${a.name} 設定` : label;
    }
    return label;
  };
  let active = { page: "apps", sub: "" };
  LoreShell.focus({
    doc: () => ({
      doc: active.sub ? `${active.page}/${active.sub}` : active.page,
      title: pageTitle(active.page, active.sub),
      state: { page: active.page, app: active.page === "apps" && active.sub ? active.sub : null },
    }),
  });
  let turn = 0, last = "";
  async function show() {
    const [page, sub] = location.hash.slice(1).split("/"), id = draw[page] ? page : "apps", mine = ++turn;
    nav.querySelectorAll("button").forEach((b) => (b.dataset.page === id ? b.setAttribute("aria-current", "page") : b.removeAttribute("aria-current")));
    const el = h("div", { class: "ct-page" }), here = `${id}/${sub ?? ""}`, y = here === last ? main.scrollTop : 0;
    // the old page stays until the new one is ready; a page left meanwhile is not drawn over the next one
    if (here !== last) { main.textContent = ""; }
    try { apps ??= await api("GET", "/api/apps"); await draw[id](el, sub); }
    catch (e) { el.replaceChildren(h("div", { class: "ct-empty" }, e.message, h("button", { type: "button", class: "btn", onclick: show }, "再試一次"))); }
    if (mine !== turn) return;
    main.replaceChildren(el);
    main.scrollTop = y;
    last = here;
    active = { page: id, sub: id === "apps" && apps?.some((x) => x.id === sub) ? sub : "" };
    LoreShell.focus.now();
  }
  LoreShell.mount({ app: "ct", host: "header.top", brand: "L/CONTROL", home: () => go("apps") });
  // the gear would open these same settings again in a small window
  document.querySelector("#actSettings")?.remove();
  const SIGN = {
    ai: '<circle cx="12" cy="12" r="4"/><path d="M12 3v4M12 17v4M3 12h4M17 12h4"/>',
    backup: '<path d="M7 18a4 4 0 0 1 0-8 5 5 0 0 1 9.600-1A4.500 4.500 0 0 1 17 18"/><path d="M12 20v-7M9.500 15.500 12 13l2.500 2.500"/>',
    look: '<circle cx="12" cy="12" r="8.500"/><path d="M12 3.500v17"/>',
    apps: '<rect x="4" y="4" width="6.500" height="6.500" rx="1.500"/><rect x="13.500" y="4" width="6.500" height="6.500" rx="1.500"/><rect x="4" y="13.500" width="6.500" height="6.500" rx="1.500"/><rect x="13.500" y="13.500" width="6.500" height="6.500" rx="1.500"/>',
  };
  nav.append(h("img", { src: "icons/ct.svg", alt: "L-Control" }));
  for (const [id, label] of PAGES) { const b = h("button", { type: "button", "aria-label": label, onclick: () => go(id) }, svg("", SIGN[id]), h("span", {}, label)); b.dataset.page = id; nav.append(b); }
  addEventListener("hashchange", show);
  show();
})();
