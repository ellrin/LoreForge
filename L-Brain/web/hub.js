// The hub's screens (docs/brain-hub.md §8): the cover and a family's page, over /api/hub/*.
//   #/hub                 the cover: a dashboard, every part opens what it measures
//   #/hub/<family id>     a family: tags | one row per item (or a wall of drawings) | the detail
// app.js owns the routes and the left navigation's frame; this file draws inside
// <section data-view="hub"> and fills <ol id="hubNav">.
const Hub = (() => {
  const LV = { figure: "流程圖", module: "模塊", component: "元件" };
  const OP = { add: "新增", update: "修改", remove: "移除" };
  const TREE_FORMATS = new Set(["pattern", "expression", "exemplar"]);
  const NEWEST = new Set(["created", "updated", "used", "used_at"]);
  const S = { root: null, stats: null, cards: null, meta: null, fam: null, items: [], total: 0, tags: {}, sel: null, f: null, host: {} };
  const el = (tag, attrs = {}, ...kids) => {
    const e = document.createElementNS(tag === "svg" || attrs?.ns ? "http://www.w3.org/2000/svg" : "http://www.w3.org/1999/xhtml", tag);
    for (const [k, v] of Object.entries(attrs ?? {})) {
      if (v == null || v === false || k === "ns") continue;
      if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else if (k === "class") e.setAttribute("class", v);
      else if (k === "html") e.innerHTML = v;
      else e.setAttribute(k, v === true ? "" : v);
    }
    for (const c of kids.flat(Infinity)) if (c != null && c !== false) e.append(c instanceof Node ? c : document.createTextNode(String(c)));
    return e;
  };
  const sv = (tag, attrs, ...kids) => el(tag, { ...attrs, ns: 1 }, ...kids);
  const fmt = (n) => Number(n ?? 0).toLocaleString("en-US");
  const enc = encodeURIComponent;
  async function api(method, path, body) {
    const r = await fetch(path, { method, headers: body ? { "content-type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) throw Object.assign(new Error(j.error ?? `${r.status}`), { status: r.status, body: j });
    return j;
  }
  const colour = (i) => (i < 8 ? `var(--hf${i + 1})` : "var(--faint)");
  const famHash = (f) => (f.app === "kb" ? "#/cards" : `#/hub/${enc(f.id)}`);

  // one tooltip for every mark that carries data-tip
  let tip = null;
  function tips(node) {
    node.addEventListener("mousemove", (e) => {
      const t = e.target.closest?.("[data-tip]");
      if (!t) { if (tip) tip.hidden = true; return; }
      tip ??= document.body.appendChild(el("div", { class: "h-tip" }));
      tip.textContent = t.dataset.tip; tip.hidden = false;
      tip.style.left = `${Math.min(e.clientX + 12, innerWidth - tip.offsetWidth - 8)}px`; tip.style.top = `${e.clientY + 14}px`;
    });
    node.addEventListener("mouseleave", () => { if (tip) tip.hidden = true; });
  }

  async function loadStats() {
    const r = await api("GET", "/api/hub/stats");
    S.stats = r.stats; S.cards = r.cards ?? {}; S.inbox = r.inbox ?? {}; S.review = r.review ?? {};
    nav();
    return r;
  }
  async function loadMeta() { S.meta ??= await api("GET", "/api/hub/categories"); return S.meta; }

  /** The families under the app's own views in the left column. */
  function nav() {
    const ol = document.getElementById("hubNav");
    if (!ol || !S.stats) return;
    const cur = S.fam?.id;
    ol.replaceChildren(...S.stats.families.filter((f) => f.app !== "kb").map((f) =>
      el("li", {}, el("button", { type: "button", "aria-current": f.id === cur ? "page" : null, onclick: () => { location.hash = famHash(f); } },
        el("span", {}, f.label), el("span", { class: "count" }, f.count || "")))),
      el("li", {}, el("button", { type: "button", class: "h-newsrc", "aria-current": S.view === "source" ? "page" : null, onclick: () => { location.hash = "#/hub/source"; } }, "＋ 外部來源")));
  }

  // ── the cover ──
  const ym = (iso) => iso.slice(0, 7).replace("-", "/");
  const weekTip = (iso) => `${iso.replaceAll("-", "/")} 那一週`;
  function cover(sources) {
    const st = S.stats, fams = st.families, total = st.total || fams.reduce((n, f) => n + f.count, 0);
    const ws = st.week_starts ?? [], nW = ws.length || 12;
    // a month is named once, where it begins
    const marks = []; ws.forEach((d, i) => { const m = ym(d); if (!marks.length || marks.at(-1)[1] !== m) marks.push([i, m]); });
    const R = 138, C = 2 * Math.PI * R, GAP = 5; let acc = 0;
    const ring = sv("svg", { viewBox: "0 0 350 350" },
      Array.from({ length: 60 }, (_, i) => { const a = (i / 60) * 2 * Math.PI, r1 = 158, r2 = i % 5 ? 162 : 167; return sv("line", { x1: 175 + r1 * Math.cos(a), y1: 175 + r1 * Math.sin(a), x2: 175 + r2 * Math.cos(a), y2: 175 + r2 * Math.sin(a), stroke: "var(--line-strong)", "stroke-width": 1 }); }),
      total ? fams.map((f, i) => { const len = (f.count / total) * C; const c = sv("circle", { "data-segment": i, onclick: () => { location.hash = famHash(f); }, cx: 175, cy: 175, r: R, fill: "none", stroke: colour(i), "stroke-width": 20, "stroke-dasharray": `${Math.max(len - GAP, 1)} ${C}`, "stroke-dashoffset": -acc, transform: "rotate(-90 175 175)", "data-tip": `${f.label} ${fmt(f.count)}（${Math.round((f.count / total) * 100)}%）` }); acc += len; return f.count ? c : null; })
        : sv("circle", { cx: 175, cy: 175, r: R, fill: "none", stroke: "var(--surface)", "stroke-width": 20 }));
    // additions per week, the outside sets left out (one import would flatten everything else)
    const wk = Array.from({ length: nW }, (_, i) => fams.filter((f) => !f.independent).reduce((n, f) => n + (f.weeks?.[i] ?? 0), 0));
    const mx = Math.max(...wk, 1), X = (i) => (nW > 1 ? i * (312 / (nW - 1)) : 0), Y = (v) => 70 - (v / mx) * 60;
    const pts = wk.map((v, i) => `${X(i)},${Y(v)}`).join(" ");
    const line = sv("svg", { viewBox: "-4 0 320 94", style: "width:100%;display:block;overflow:visible" },
      sv("line", { x1: 0, x2: 312, y1: 70, y2: 70, stroke: "var(--line)" }),
      sv("polyline", { points: `0,70 ${pts} 312,70`, fill: "var(--accent-2-soft)", stroke: "none" }),
      sv("polyline", { points: pts, fill: "none", stroke: "var(--accent-2)", "stroke-width": 2, "stroke-linejoin": "round" }),
      marks.map(([i, m]) => [sv("line", { x1: X(i), x2: X(i), y1: 70, y2: 75, stroke: "var(--line-strong)" }), sv("text", { class: "h-ym", x: X(i), y: 89, "text-anchor": i === 0 ? "start" : "middle" }, m)]),
      wk.map((v, i) => sv("circle", { cx: X(i), cy: Y(v), r: 7, fill: "transparent", "data-tip": `${weekTip(ws[i] ?? "")} +${v}` })));
    const spark = (f, i) => { const v = f.weeks ?? [], m2 = Math.max(...v, 1); return sv("svg", { class: "h-sp", viewBox: "0 0 150 30" }, v.map((x, k) => { const hh = Math.max((x / m2) * 28, x ? 2 : 1); return sv("rect", { x: k * 12.5, y: 30 - hh, width: 9, height: hh, rx: 1.5, fill: x ? colour(i) : "var(--line)", "data-tip": `${weekTip(ws[k] ?? "")} +${x}` }); })); };
    const big = Math.max(...fams.map((f) => f.count), 1);
    const row = (f, i) => el("tr", { class: "r", tabindex: 0, "data-family": i, onclick: () => { location.hash = famHash(f); },
      onkeydown: e => { if (e.key === "Enter") location.hash = famHash(f); } },
      el("td", { class: "nm" }, el("i", { style: `background:${colour(i)}` }), f.label),
      el("td", { class: "n" }, fmt(f.count)),
      el("td", { class: "c3" }, el("div", { class: "sb", style: `width:${Math.max((f.count / big) * 100, 1.5)}%;background:${colour(i)}`, "data-tip": total ? `${Math.round((f.count / total) * 100)}%` : null }),
        ((t) => el("div", { class: "sub", "data-tip": t || null }, t))((f.parts ?? []).filter((p) => p.count).map((p) => `${p.label} ${fmt(p.count)}`).join(" · "))),
      el("td", {}, spark(f, i)),
      el("td", { class: "use num" }, f.used_30d ? fmt(f.used_30d) : "—"),
      el("td", { class: `gap ${f.gap ? "" : "ok"}`, title: f.gap || null }, f.gap || "—"));
    const node = el("div", { class: "h-cover" },
      el("div", { class: "h-col" },
        S.review?.open ? el("a", { class: "h-box h-cta", href: "#/hub/review" }, el("div", {}, el("div", { class: "h-cap" }, "等你決定"), el("b", {}, fmt(S.review.open)), el("span", {}, "個說法")), el("span", { class: "go" }, "開始看")) : null,
        el("div", { class: "h-box" }, el("div", { class: "h-cap" }, "組成", el("span", {}, `${fams.length} 類`)),
          el("div", { class: "h-ring" }, ring, el("div", { class: "mid" }, el("div", {}, el("b", {}, fmt(total)), el("span", {}, "條知識"))))),
        el("div", { class: "h-box" }, el("div", { class: "h-cap" }, "每週新增"), line),
        el("div", { class: "h-two" },
          el("a", { class: `h-box h-stat ${st.proposals ? "hot" : ""}`, href: "#/hub/proposals" }, el("div", { class: "h-cap" }, "待你同意"), el("b", {}, st.proposals ?? 0), el("span", {}, "批")),
          el("a", { class: `h-box h-stat ${S.inbox?.ready ? "hot" : ""}`, href: "#/hub/inbox" }, el("div", { class: "h-cap" }, "收件", (S.inbox?.waiting ?? 0) + (S.inbox?.working ?? 0) ? el("span", {}, `處理中 ${(S.inbox.waiting ?? 0) + (S.inbox.working ?? 0)}`) : null), el("b", {}, S.inbox?.ready ?? 0), el("span", {}, "句")),
          el("a", { class: "h-box h-stat", href: "#/review" }, el("div", { class: "h-cap" }, "卡到期"), el("b", {}, S.cards.due ?? 0), el("span", {}, "張")))),
      el("div", { class: "h-col" }, el("div", { class: "h-box", style: "padding:16px 18px 6px" },
        el("table", { class: "h-table" },
          el("tr", {}, el("th", {}, "類別"), el("th", { style: "text-align:right;padding-right:22px" }, "數量"), el("th", { class: "c3" }, "佔比與細項"),
            el("th", {}, "新增", marks.length ? el("span", { class: "h-ym" }, marks.length > 1 ? `${marks[0][1]} – ${marks.at(-1)[1]}` : marks[0][1]) : null),
            el("th", { style: "text-align:right" }, "30 天用到"), el("th", { style: "text-align:right;padding-right:6px" }, "缺口")),
          fams.map(row))), sourcesBox(sources)));
    const center = node.querySelector(".h-ring .mid");
    const focusFamily = i => {
      const family = fams[i];
      center.querySelector("b").textContent = fmt(family ? family.count : total);
      center.querySelector("span").textContent = family ? family.label : "條知識";
      ring.classList.toggle("has-focus", !!family?.count);
      ring.querySelectorAll("[data-segment]").forEach(c => c.classList.toggle("lit", c.dataset.segment === i));
      node.querySelectorAll("[data-family]").forEach(r => r.classList.toggle("lit", r.dataset.family === i));
    };
    node.querySelectorAll("[data-family], [data-segment]").forEach(item => {
      const highlight = () => focusFamily(item.dataset.family ?? item.dataset.segment);
      const restore = () => focusFamily(node.contains(document.activeElement) ? document.activeElement.dataset.family : undefined);
      item.onpointerenter = item.onfocus = highlight;
      item.onpointerleave = item.onblur = restore;
    });
    tips(node);
    return node;
  }

  // ── a family's page ──
  const isFigure = (f) => (f.parts ?? []).some((p) => Object.values(LV).includes(p.label) || p.label === "待製作");
  const prefKey = (f) => `kb.hub.mode.${f.id}`;
  function defaults(f) {
    let mode = null; try { mode = localStorage.getItem(prefKey(f)); } catch {}
    return { q: "", sort: "updated", level: "", entity: "", section: "", place: "", inPlace: false, openPlaces: new Set(), more: new Set(), tags: new Set(), source: "", mode: mode ?? (isFigure(f) ? "wall" : "list") };
  }
  // ── 知識卡: the same page over L-Brain's own cards (/api/nodes), which carry a learning state ──
  const STATE = { known: "記得", learning: "學習中", stale: "久未複習", none: "尚無紀錄" };
  const isCards = () => S.fam?.app === "kb";
  // Bookmarks last only for this window. Store the reading position, never
  // copies of items or forms. Re-open a selection only if it still exists.
  const bookmarks = new Map();
  let routeId = 0, listId = 0;
  function remember() {
    if (!S.fam || !S.f) return;
    bookmarks.set(S.fam.id, {
      filters: S.f, id: S.sel,
      top: S.root.querySelector(".h-mid")?.scrollTop ?? 0,
      tags: S.root.querySelector(".h-tags")?.scrollTop ?? 0,
    });
  }
  async function loadCards(request) {
    const f = S.f;
    const reg = S.reg ?? await api("GET", "/api/registry");
    if (request !== listId) return;
    S.reg = reg;
    const sort = { updated: "updated", created: "created", title: "title", todo: "score" }[f.sort] ?? "updated";
    const p = new URLSearchParams({ limit: "5000", sort });
    if (f.q) p.set("q", f.q);
    const nodes = (await api("GET", `/api/nodes?${p}`)).nodes ?? [];
    if (request !== listId) return;
    const dl = (d) => S.reg.domains?.[d]?.label ?? d, kl = (k) => S.reg.kinds?.find((x) => x.id === k)?.label ?? k;
    const all = nodes.map((n) => ({ id: n.id, card: true, title: n.title, line: n.summary ?? "", category: n.domains?.[0] ? dl(n.domains[0]) : "未分類", format: "card", entity: true, state: n.state ?? "none", node: n,
      tags: { domain: (n.domains ?? []).map(dl), state: [STATE[n.state ?? "none"] ?? n.state], ckind: [kl(n.kind)] } }));
    S.tags = {};
    for (const it of all) for (const [facet, ts] of Object.entries(it.tags)) for (const t of ts) { S.tags[facet] ??= {}; S.tags[facet][t] = (S.tags[facet][t] ?? 0) + 1; }
    S.sections = {};
    S.items = all.filter((it) => { const by = {}; for (const k of f.tags) { const [facet, ...r] = k.split(":"); (by[facet] ??= []).push(r.join(":")); } return Object.entries(by).every(([facet, ts]) => ts.some((t) => it.tags[facet]?.includes(t))); });
    S.total = S.items.length;
  }
  async function loadItems() {
    const request = ++listId;
    if (isCards()) return loadCards(request);
    const f = S.f;
    // the left column lists the whole family's tags, whatever is filtered: a tag never disappears
    if (S.allFor !== S.fam.id || S.allDirty) {
      const all = (await api("GET", `/api/hub/items?${new URLSearchParams({ family: S.fam.id, limit: "1000" })}`)).items ?? [];
      if (request !== listId) return;
      const tree = (await api("GET", `/api/hub/tree?family=${enc(S.fam.id)}`).catch(() => ({}))).tree ?? null;
      if (request !== listId) return;
      S.tags = {}; S.sections = {}; S.allItems = all;
      // a reference a figure was made from (reference id → the figure): no longer something to make
      S.made = new Map(all.filter((it) => it.fields?.made_from).map((it) => [it.fields.made_from, it]));
      S.tree = tree;
      for (const it of all) {
        for (const [facet, ts] of Object.entries(it.tags ?? {})) for (const t of ts) { S.tags[facet] ??= {}; S.tags[facet][t] = (S.tags[facet][t] ?? 0) + 1; }
        const sec = it.fields?.section; if (typeof sec === "string" && sec) S.sections[sec] = (S.sections[sec] ?? 0) + 1;
      }
      S.allFor = S.fam.id; S.allDirty = false;
    }
    // on a tree the middle shows one place, never the list of sections again: the first one to begin with
    // (the first that holds something: an empty Abstract hid the 44 behind it)
    if (onTree() && !f.place && !f.q) {
      const has = (l) => S.allItems.some((it) => (it.tags?.place ?? []).some((p) => p === l || p.startsWith(`${l}/`)));
      const loose = S.allItems.some((it) => TREE_FORMATS.has(it.format) && !(it.tags?.place ?? []).length);
      f.place = S.tree.tree.map((x) => x.label).find(has) ?? (loose ? "?" : S.tree.tree[0].label);
      f.openPlaces.add(f.place);
    }
    const p = new URLSearchParams({ family: S.fam.id, sort: f.sort, limit: "1000" });
    const shortcut = placeShortcut(f.q);
    if (f.q && !shortcut) p.set("q", f.q);
    if (f.level) p.set("level", f.level);
    if (f.entity) p.set("entity", f.entity);
    if (f.source) p.set("source", f.source);
    for (const t of f.tags) p.append("tag", t);
    const r = await api("GET", `/api/hub/items?${p}`);
    if (request !== listId) return;
    S.items = r.items ?? []; S.total = r.total ?? S.items.length;
    if (f.section) S.items = S.items.filter((it) => it.fields?.section === f.section);
    // what was made from a reference stands for it: the reference itself leaves the lists
    if (S.made?.size) { S.items = S.items.filter((it) => !S.made.has(it.id)); S.total = S.items.length; }
    // a place on the family's tree: everything at or under that path; "?" = not placed yet
    if (shortcut) {
      S.items = S.items.filter(it => it.tags?.place?.some(p => p === shortcut || p.startsWith(shortcut + "/")));
      S.total = S.items.length;
      return;
    }
    if (acrossPlaces()) {
      if (f.section) S.total = S.items.length;
      return;
    }
    if (f.place === "?") S.items = S.items.filter((it) => TREE_FORMATS.has(it.format) && !(it.tags?.place ?? []).length);
    else if (f.place?.startsWith("=")) S.items = S.items.filter((it) => it.category === f.place.slice(1));
    else if (f.place) S.items = S.items.filter((it) => (it.tags?.place ?? []).some((p) => p === f.place || p.startsWith(`${f.place}/`)));
    if (f.place || f.section) S.total = S.items.length;
  }
  const thumb = (it, cls = "") => (it.thumb ? el("span", { class: `h-paper ${cls}` }, el("img", { src: it.thumb, alt: "", loading: "lazy" })) : it.format === "figure" || it.format === "layout" ? el("span", { class: `h-paper none ${cls}` }, it.entity === false ? "待製作" : "") : null);
  const catLabel = (id) => S.meta?.categories.find((c) => c.id === id)?.label ?? id;
  const chips = (it) => [it.card && it.state !== "known" ? el("span", { class: `h-tag st-${it.state}` }, STATE[it.state] ?? "") : null,
    it.entity === false ? el("span", { class: "h-tag todo" }, "待製作") : null,
    it.source?.kind === "external" ? el("span", { class: "h-tag src" }, it.source.name) : null];
  const onTree = () => !!S.tree?.tree?.length && !isFigure(S.fam) && !isCards();
  const acrossPlaces = () => onTree() && !!S.f.q && !S.f.inPlace;
  const treePlace = () => (onTree() && !acrossPlaces() && S.f.place && !"?=".includes(S.f.place[0]) ? S.f.place : "");
  function visitPlace(path) {
    S.f.place = path;
    S.f.inPlace = !!path && !!S.f.q;
    refresh();
  }
  function placeTrail() {
    if (!onTree()) return null;
    const shortcut = placeShortcut(S.f.q);
    if (shortcut) return el("div", { class: "h-trail" }, el("button", { type: "button", onclick: () => { S.f.q = ""; visitPlace(shortcut); } }, `前往 ${shortcut.split("/").join(" › ")}  ↵`));
    if (acrossPlaces()) return null;
    const f = S.f, path = treePlace();
    if (!path && !f.inPlace) return null;
    const parts = path ? path.split("/") : [f.place === "?" ? "還沒歸位" : catLabel(f.place.slice(1))];
    if (parts.length === 1 && !f.inPlace) return null;
    return el("nav", { class: "h-trail", "aria-label": "使用時機路徑" },
      f.inPlace ? el("button", { type: "button", onclick: () => { f.inPlace = false; refresh(); } }, "← 全部搜尋結果") : null,
      parts.map((part, i) => [i ? el("span", {}, "›") : null,
        i + 1 === parts.length ? el("strong", {}, part)
          : el("button", { type: "button", onclick: () => visitPlace(parts.slice(0,i+1).join("/")) }, part)]));
  }
  // A complete, known path is a shortcut. Slashes in ordinary search terms
  // (for example A/B) do not change scope.
  function placeShortcut(q) {
    if (!onTree() || !q.includes("/")) return "";
    const path = q.split("/").map(p => p.trim()).join("/").replace(/\/$/, "");
    return S.allItems.some(it => it.tags?.place?.some(p => p === path || p.startsWith(path + "/"))) ? path : "";
  }
  function groups() {
    const fig = isFigure(S.fam), out = new Map();
    for (const it of S.items) {
      const k = fig ? (it.entity === false ? "todo" : it.level || "other") : it.category;
      (out.get(k) ?? out.set(k, []).get(k)).push(it);
    }
    const name = (k) => (fig ? (k === "todo" ? "待製作" : LV[k] ?? "其他") : catLabel(k));
    if (treePlace()) return [{ key: S.f.place, label: S.f.place.split("/").join(" › "), items: S.items, base: S.f.place, plain: true }];
    if (acrossPlaces()) {
      // a search: what was found, under the section it sits in
      const by = new Map();
      for (const it of S.items) { const p = it.tags?.place?.[0]; const k = p ? p.split("/")[0] : TREE_FORMATS.has(it.format) ? "?" : `=${it.category}`; (by.get(k) ?? by.set(k, []).get(k)).push(it); }
      const order = [...S.tree.tree.map((n) => n.label), "?"];
      return [...by.entries()].sort((a, b) => (order.indexOf(a[0]) < 0 ? 99 : order.indexOf(a[0])) - (order.indexOf(b[0]) < 0 ? 99 : order.indexOf(b[0])))
        .map(([k, v]) => ({ key: k, label: k === "?" ? "還沒歸位" : k.startsWith("=") ? catLabel(k.slice(1)) : k, items: v, base: k.startsWith("=") || k === "?" ? null : k }));
    }
    if (isCards()) return [...out.entries()].sort((a, b) => (a[0] === "未分類") - (b[0] === "未分類") || b[1].length - a[1].length).map(([k, v]) => ({ key: k, label: k, items: v }));
    const order = fig ? ["figure", "module", "component", "other", "todo"] : S.fam.categories;
    return [...out.entries()].sort((a, b) => order.indexOf(a[0]) - order.indexOf(b[0])).map(([k, v]) => ({ key: k, label: name(k), items: v }));
  }
  function listBody() {
    const g = groups();
    if (!S.items.length) return el("div", { class: "h-empty" }, S.f.q || S.f.tags.size || S.f.level || S.f.entity ? "沒有符合條件的知識" : "這一類還沒有知識");
    if (S.f.mode === "wall") return el("div", {}, g.map((x) => [el("div", { class: "h-wh" }, x.label, el("small", {}, x.items.length)),
      el("div", { class: `h-wall ${x.key === "figure" ? "lg" : ""}` }, x.items.map((it) => el("button", { type: "button", class: "h-pc", "aria-selected": String(S.sel === it.id), onclick: () => open(it.id) }, thumb(it) ?? el("span", { class: "h-paper none" }), el("div", { class: "cap" }, el("b", {}, `${x.label}｜`), it.title))))]));
    // on the tree a group is cut by where its sentences sit below it (小節 › 使用時機), in the tree's
    // order: the headings say what each run of sentences is for, so a row needs no word beside it
    const paths = []; for (const a of S.tree?.tree ?? []) { paths.push(a.label); for (const b of a.children ?? []) { paths.push(`${a.label}/${b.label}`); for (const c of b.children ?? []) paths.push(`${a.label}/${b.label}/${c.label ?? c}`); } }
    const order = S.fam.categories ?? [];
    const cut = (x) => {
      if (x.base == null || !onTree()) return null;
      const depth = x.base.split("/").length;
      // a sentence filed at two occasions is listed under both, as the tree counts it
      const rows = x.items.flatMap((it) => { const ps = (it.tags?.place ?? []).filter((q) => q === x.base || q.startsWith(`${x.base}/`)); return (ps.length ? ps : [x.base]).map((p) => ({ it, p, rem: p.split("/").slice(depth) })); });
      const lone = rows.every((r) => !r.rem.length || r.rem[0] === rows.find((q) => q.rem.length)?.rem[0]) && rows.some((r) => r.rem.length > 1);
      const idx = (p) => { const i = p === x.base ? -1 : paths.indexOf(p); return i < 0 ? 9999 : i; };
      rows.sort((a, b) => idx(a.p) - idx(b.p) || order.indexOf(a.it.category) - order.indexOf(b.it.category));
      const mixed = new Set(x.items.map((it) => it.category)).size > 1, out = [];
      let last = null;
      for (const r of rows) {
        const h = (lone ? r.rem.slice(1) : r.rem).join(" › ") || (rows.some((q) => q.rem.length) ? "不分時機" : "");
        if (h !== last) { if (h) out.push({ kindHead: h, n: rows.filter((q) => ((lone ? q.rem.slice(1) : q.rem).join(" › ") || "不分時機") === h).length }); last = h; }
        out.push({ ...r.it, side: mixed ? catLabel(r.it.category) : "" });
      }
      return out;
    };
    const side = (it) => it.side ?? (onTree() && TREE_FORMATS.has(it.format) ? "" : it.line ?? "");
    const row = (it) => { if (it.kindHead) return el("div", { class: "h-kind" }, it.kindHead, el("small", {}, it.n)); const th = thumb(it); return el("button", { type: "button", class: `h-row ${th ? "" : "text"}`, "data-id": it.id, "aria-selected": String(S.sel === it.id), onclick: () => open(it.id) }, th, el("span", { class: "t" }, it.title), el("span", { class: "d" }, side(it)), el("span", { class: "g" }, chips(it))); };
    // each run under its heading is one line until opened (remembered while the family is the page)
    const runs = (x, list) => {
      const out = []; let cur = null;
      for (const it of list) { if (it.kindHead) { cur = { head: it, rows: [] }; out.push(cur); } else if (cur) cur.rows.push(it); else out.push(it); }
      const many = out.filter((r) => r.head).length > 1;
      let cap = null;
      return out.flatMap((r) => { if (!r.head) return [row(r)]; const key = `${x.base}|${r.head.kindHead}`, parts = r.head.kindHead.split(" › "), sub = parts.length > 1 ? parts[0] : "";
        const lead = sub !== cap && (sub || cap != null) ? el("div", { class: "h-sub" }, sub) : null; cap = sub; r.head.kindHead = parts.at(-1);
        return [lead, el("details", { class: "h-run", open: !many || S.f.more.has(key) || r.rows.some((it) => it.id === S.sel) || null, ontoggle: (e) => { e.target.open ? S.f.more.add(key) : S.f.more.delete(key); } },
          el("summary", {}, r.head.kindHead, el("small", {}, r.head.n)), r.rows.map(row))]; });
    };
    return el("div", {}, g.map((x, i) => { const c = cut(x), rows = c ? runs(x, c) : x.items.map(row);
      return x.plain ? el("div", { class: "h-grp plain" }, rows)
        : el("details", { class: "h-grp", open: !!x.base || x.items.some((it) => it.id === S.sel) || g.length === 1 || i === 0 }, el("summary", {}, x.label, el("small", {}, x.items.length)), rows); }));
  }
  /** The family's tree (段落 → 小節 → 使用時機) with how many items sit at or under each node. */
  function treePane() {
    const f = S.f, all = S.allItems ?? [];
    const count = (path) => all.filter((it) => (it.tags?.place ?? []).some((p) => p === path || p.startsWith(`${path}/`))).length;
    const node = (label, path, depth, kids) => {
      const n = count(path), open = f.openPlaces.has(path) || (f.place && f.place.startsWith(`${path}/`));
      const b = el("button", { type: "button", class: `tr d${depth} ${n ? "" : "zero"}`, "aria-pressed": String(!acrossPlaces() && (f.place === path || f.place?.startsWith(path + "/"))), onclick: () => {
        if (acrossPlaces() || f.place !== path) { f.place = path; f.inPlace = !!f.q; if (kids) f.openPlaces.add(path); } else if (kids) { open ? f.openPlaces.delete(path) : f.openPlaces.add(path); return paint(false, true); } else return;
        refresh(); } }, kids ? el("i", {}, open ? "▾" : "▸") : el("i", {}), label, el("span", {}, n || ""));
      return [b, kids && open ? kids() : null];
    };
    // only sentences sit on the tree; rules, wording and notes are listed by their own kind below it
    const onTree = (it) => TREE_FORMATS.has(it.format);
    const unplaced = all.filter((it) => onTree(it) && !(it.tags?.place ?? []).length).length;
    const others = new Map(); for (const it of all) if (!onTree(it)) others.set(it.category, (others.get(it.category) ?? 0) + 1);
    return [el("h4", {}, (S.tree.levels ?? [])[0] ?? "位置"),
      // the left column names the sections only: what a section holds (小節, 使用時機) is the middle's to show, once
      S.tree.tree.map((sec) => node(sec.label, sec.label, 0, null)),
      unplaced ? el("button", { type: "button", class: "tr d0", "aria-pressed": String(!acrossPlaces() && f.place === "?"), onclick: () => { visitPlace(!acrossPlaces() && f.place === "?" ? "" : "?"); } }, el("i", {}), "還沒歸位", el("span", {}, unplaced)) : null,
      others.size ? fold("其他", f.place?.startsWith("="), [...others.entries()].map(([c, n]) => el("button", { type: "button", class: "tr d0", "aria-pressed": String(!acrossPlaces() && f.place === `=${c}`), onclick: () => { visitPlace(!acrossPlaces() && f.place === `=${c}` ? "" : `=${c}`); } }, el("i", {}), catLabel(c), el("span", {}, n)))) : null];
  }
  /** A part of the left column that stays one line until opened (it remembers) or in use. */
  function fold(label, inUse, rows) {
    const key = `${S.fam.id}/${label}`;
    return el("details", { class: "h-fold", open: inUse || S.f.more.has(key) ? true : null, ontoggle: (e) => { e.target.open ? S.f.more.add(key) : S.f.more.delete(key); } }, el("summary", {}, label), rows);
  }
  function tagsPane() {
    const f = S.f, out = [];
    const btn = (label, n, on, click) => el("button", { type: "button", "aria-pressed": String(!!on), onclick: click }, label, el("span", {}, n ?? ""));
    if (isFigure(S.fam)) {
      const parts = Object.fromEntries((S.fam.parts ?? []).map((p) => [p.label, p.count]));
      out.push(el("h4", {}, "階層"), ...Object.entries(LV).map(([k, l]) => btn(l, parts[l], f.level === k, () => { f.level = f.level === k ? "" : k; f.entity = ""; refresh(); })),
        btn("待製作", parts["待製作"], f.entity === "false", () => { f.entity = f.entity === "false" ? "" : "false"; f.level = ""; refresh(); }));
    }
    if (S.tree?.tree?.length && !isCards()) out.push(...treePane());
    const secs = S.tree?.tree?.length ? [] : Object.entries(S.sections ?? {}).sort((x, y) => y[1] - x[1]);
    if (secs.length > 1) out.push(el("h4", {}, "段落"), ...secs.map(([t, n]) => btn(t, n, f.section === t, () => { f.section = f.section === t ? "" : t; refresh(); })));
    for (const [facet, tags] of Object.entries(S.tags)) {
      if (facet === "place" || facet === "paper" || (S.tree?.tree?.length && facet === "kind" && !isFigure(S.fam))) continue; // the tree shows places; the rows' old free tags are not a structure
      const list = Object.entries(tags).sort((x, y) => y[1] - x[1] || x[0].localeCompare(y[0]));
      if (!list.length) continue;
      const open = f.more.has(facet), on = (t) => f.tags.has(`${facet}:${t}`);
      // the tags that group something (two or more), at most eight; chosen ones always stay
      const main = list.filter(([t, n], i) => on(t) || (n > 1 && i < 8)), rest = list.length - main.length;
      const rows = [...(open ? list : main).map(([t, n]) => { const k = `${facet}:${t}`; return el("button", { type: "button", class: "multi", role: "checkbox", "aria-checked": String(f.tags.has(k)), onclick: () => { f.tags.has(k) ? f.tags.delete(k) : f.tags.add(k); refresh(); } }, el("b", {}), t, el("span", {}, n)); }),
        rest > 0 ? el("button", { type: "button", class: "more", onclick: () => { open ? f.more.delete(facet) : f.more.add(facet); paint(); } }, open ? "收起" : `其他 ${rest}`) : null];
      // beside a tree the facets are secondary: one line each until opened (or in use)
      if (S.tree?.tree?.length && !isFigure(S.fam) && !isCards()) out.push(fold(FACET[facet] ?? facet, list.some(([t]) => on(t)), rows));
      else out.push(el("h4", {}, FACET[facet] ?? facet), ...rows);
    }
    return out.length ? el("aside", { class: "h-tags" }, out) : null;
  }
  function head() {
    const f = S.f, sorts = isCards() ? [["updated", "最近修改"], ["created", "最近新增"], ["title", "名稱"], ["todo", "最不熟的先"]] : S.meta?.sorts ?? [["updated", "最近修改"], ["title", "名稱"]];
    let timer = 0;
    return el("div", { class: "h-head" }, el("h2", { title: S.fam.label }, S.fam.label), el("span", { class: "cnt" }, fmt(S.total)), el("span", { class: "sp" }),
      el("input", { type: "search", placeholder: f.inPlace ? "在此位置找" : onTree() ? "關鍵字或位置路徑" : "在這一類裡找", value: f.q, "aria-label": "在這一類裡找",
        title: onTree() ? "輸入使用時機路徑，按 Enter 前往" : "",
        onkeydown: e => {
          if (e.key !== "Enter" || e.isComposing || e.keyCode === 229) return;
          const path = placeShortcut(e.target.value.trim());
          if (!path) return;
          e.preventDefault(); clearTimeout(timer); f.q = ""; visitPlace(path);
        },
        oninput: (e) => { clearTimeout(timer); f.q = e.target.value.trim(); if (!f.q) f.inPlace = false; timer = setTimeout(() => { if (S.f === f && e.target.isConnected) refresh(true); }, 250); } }),
      el("select", { "aria-label": "排序", onchange: (e) => { f.sort = e.target.value; refresh(); } }, sorts.map(([id, label]) => el("option", { value: id, selected: id === f.sort }, label))),
      !S.items.some((it) => it.thumb) && S.f.mode !== "wall" ? null : el("span", { class: "h-sw", role: "group", "aria-label": "顯示方式" }, [["list", "清單"], ["wall", "圖"]].map(([m, t]) => el("button", { type: "button", "aria-pressed": String(f.mode === m), onclick: () => { f.mode = m; try { localStorage.setItem(prefKey(S.fam), m); } catch {} paint(); } }, t))),
      isFigure(S.fam) ? el("label", { class: "h-plus", title: "給 L-Echo 一張流程圖的圖片，拆成流程圖、模塊、元件" }, "從圖片拆…", el("input", { type: "file", accept: "image/png,image/jpeg", hidden: true, onchange: async (e) => { const f = e.target.files?.[0]; e.target.value = ""; if (!f) return; try { await splitPicture(f, ""); } catch (err) { S.host.fail?.(err); } } })) : null,
      addBtn());
  }
  /** ＋ 新增: straight to the form when one category takes it, else a small choice of which. */
  function addBtn() {
    if (isCards()) return el("button", { type: "button", class: "h-plus", "aria-label": "新增知識卡", onclick: () => { location.hash = "#/new"; } }, "＋");
    const cs = addable();
    if (!cs.length) return null;
    if (cs.length === 1) return el("button", { type: "button", class: "h-plus", "aria-label": `新增${cs[0].label}`, onclick: () => add(cs[0].id) }, "＋");
    return el("select", { class: "h-plus", "aria-label": "新增", onchange: (e) => { const v = e.target.value; e.target.value = ""; if (v) add(v); } }, el("option", { value: "" }, "＋ 新增"), cs.map((c) => el("option", { value: c.id }, c.label)));
  }
  let detailEl = null;
  function paint(keepFocus, keepScroll) {
    const q = keepFocus ? S.root.querySelector(".h-head input") : null, pos = q?.selectionStart;
    const top = keepScroll ? S.root.querySelector(".h-mid")?.scrollTop : null, at = keepScroll ? S.sel ?? S.was : null;
    const tp = tagsPane();
    const cat = el("div", { class: `h-cat ${S.sel ? "open" : ""} ${tp ? "" : "notags"}` }, tp, el("div", { class: "h-mid" }, head(), placeTrail(), listBody()), S.sel ? (detailEl ?? el("aside", { class: "h-detail" })) : null);
    S.root.replaceChildren(el("div", { class: "hubv" }, cat));
    window.LoreShell?.focus?.now?.();
    if (q) { const n = S.root.querySelector(".h-head input"); n.focus(); n.setSelectionRange(pos, pos); }
    // opening or closing the detail changes the width of the rows: stay where the reader was, the row in sight
    if (top != null) { const m = S.root.querySelector(".h-mid"); if (m) { m.scrollTop = top; if (at) [...m.querySelectorAll(".h-row")].find((r) => r.dataset.id === at)?.scrollIntoView({ block: "nearest" }); } }
  }
  async function refresh(keepFocus) { const route = routeId; try { await loadItems(); if (route === routeId) paint(keepFocus); } catch (e) { if (route === routeId) S.host.fail?.(e); } }

  // ── the detail to the right ──
  // ── 製作: a reference to make opens in the flow editor (the same one L-Slide uses); saving
  //    stores a drawable figure linked to it (server: figmake.rs) ──
  let flowLoading = null;
  function loadFlow() {
    if (window.LoreFlow?.edit) return Promise.resolve();
    flowLoading ??= new Promise((ok, no) => {
      document.head.append(el("link", { rel: "stylesheet", href: "/flow/editor.css" }));
      document.head.append(el("script", { src: "/flow/editor.js", onload: ok, onerror: () => { flowLoading = null; no(new Error("讀不到流程圖編輯器")); } }));
    });
    return flowLoading;
  }
  async function make(it) {
    try {
      await loadFlow();
      const r = await api("GET", `/api/hub/make/${enc(it.id)}`);
      let spec = r.spec ?? null;
      if (!spec) {
        // a first figure from the description (and the picture), so the editor does not open empty
        S.host.toast?.("正在從描述起草…");
        try { spec = (await api("POST", `/api/hub/make/${enc(it.id)}/draft`)).spec; }
        catch (e) { if (e.status === 422 && /時間軸/.test(e.message)) { S.host.fail?.(e); return; } S.host.toast?.(`沒有起草成功，從空白開始：${e.message}`); }
      }
      await LoreFlow.edit({ target: "brain", title: r.title, api: "/flow/api", doc: "", source: r.source, spec: spec ?? undefined,
        save: async ({ spec: made }) => { try { await api("POST", `/api/hub/make/${enc(it.id)}`, { spec: made, title: r.title }); return true; } catch (e) { return e.message; } } });
      S.sel = null; detailEl = null;   // the reference gave way to its figure
      S.allDirty = true; await loadStats(); await loadItems(); paint();
    } catch (e) { S.host.fail?.(e); }
  }

  const FACET = { domain: "領域", kind: "結構", use: "用途", state: "熟悉度", ckind: "種類", paper: "來源論文", tone: "語氣", place: "使用時機" };
  const META = ["domain", "kind", "use"];
  const cat = (id) => S.meta?.categories.find((c) => c.id === id);
  const fdef = (id) => S.meta?.formats.find((x) => x.id === id);
  const split = (v) => v.split(/[,，、\n]/).map((x) => x.trim()).filter(Boolean);
  const close = () => { S.was = S.sel; S.sel = null; S.selTitle = ""; detailEl = null; paint(false, true); window.LoreShell?.focus?.now?.(); };
  /** The detail: a form where the category can be written, the same things to read where it cannot. */
  function detail(it, d, isNew) {
    const c = cat(it.category), def = fdef(it.format), form = !!(c?.writable && def?.form), meta = !!c && !c.independent;
    // what the form holds until 儲存
    // which tag facets this family's form offers: on a tree, where the item sits and its tone (which paper a sentence came from is not something the author sorts by)
    const metaKeys = S.tree?.tree?.length && !isFigure(S.fam) ? ["place", "tone"] : META;
    const draft = { title: it.title ?? "", fields: { ...(it.fields ?? {}) }, tags: Object.fromEntries(metaKeys.map((k) => [k, (it.tags?.[k] ?? []).join("、")])), triggers: (it.triggers ?? []).join("、") };
    let saveBtn = null;
    const dirty = () => { if (saveBtn) saveBtn.disabled = false; };
    const input = (fd) => {
      const v = draft.fields[fd.name] ?? "", set = (e) => { draft.fields[fd.name] = fd.kind === "number" && e.target.value !== "" ? e.target.value : e.target.value; dirty(); };
      if (fd.kind === "choice" && fd.choices?.length) return el("select", { onchange: set }, el("option", { value: "" }, ""), fd.choices.map((x) => el("option", { value: x, selected: x === v }, x)));
      const long = fd.kind === "markdown" || fd.kind === "latex" || String(v).length > 60 || /template|example|text|message|body|note|usage/.test(fd.name);
      return long ? el("textarea", { rows: fd.name === "body" ? 14 : 2, oninput: set, spellcheck: "false" }, String(v)) : el("input", { value: String(v), type: fd.kind === "number" ? "number" : "text", oninput: set });
    };
    // `what` (generator / drawing / spec / reference) is the program's word, not the author's
    const onTree = metaKeys.includes("place") && metaKeys.length === 2;
    // beside a tree the place says where a sentence goes: the older section / function / position columns stay in the record, unseen
    const fields = (def?.fields ?? []).filter((fd) => fd.name !== "what" && !(fd.name === "image" && it.format === "figure") && typeof (it.fields?.[fd.name] ?? "") !== "object" && !(onTree && ["section", "function", "position"].includes(fd.name)));
    const allPlaces = () => (S.tree?.tree ?? []).flatMap((sec) => (sec.children ?? []).flatMap((sub) => (sub.children ?? []).map((leaf) => `${sec.label}/${sub.label}/${leaf.label ?? leaf}`)));
    /** The places of an item as chips: ✕ takes one away, the menu adds one (the first is the main one). */
    const placeEd = () => {
      const box = el("div", { class: "h-places" });
      const draw = () => {
        const ps = split(draft.tags.place ?? "");
        box.replaceChildren(...ps.map((p, i) => el("span", { class: i ? "pl" : "pl main" },
          el("button", { type: "button", onclick: () => { visitPlace(p); } }, p.split("/").join(" › ")),
          el("button", { type: "button", class: "rm", "aria-label": "拿掉這個使用時機", onclick: () => { draft.tags.place = ps.filter((x) => x !== p).join("、"); dirty(); draw(); } }, "✕"))),
          el("select", { "aria-label": "加一個使用時機", onchange: (e) => { const v = e.target.value; if (v && !ps.includes(v)) { draft.tags.place = [...ps, v].join("、"); dirty(); } draw(); } },
            el("option", { value: "" }, "＋"), allPlaces().map((p) => el("option", { value: p }, p.split("/").join(" › ")))));
      };
      draw();
      return box;
    };
    const builtin = it.fields?.what === "generator";
    const link = (r) => el("button", { type: "button", class: "h-lk", onclick: () => open(r.id) }, thumb(r), r.title);
    // a figure is knowledge: its 用法 (his words), the variables it takes and gives and its
    // connections are his to write on every component, module and figure, built-in ones too
    const KNOW = { prompt: "這是什麼、什麼時候用", inputs: "代號 | 種類 | 意思，一行一個", outputs: "代號 | 種類 | 意思，一行一個", connects: "A -> B，一行一條", commands: "這張圖是怎麼指揮出來的", spoken: "用說的怎麼講" };
    // 指揮文字 and 口語說明 belong to a made figure (what = spec) only
    const MADE_ONLY = ["commands", "spoken"];
    const knowRow = (fd) => el("label", { class: "h-f" }, el("span", {}, fd.label),
      el("textarea", { rows: Math.min(fd.name === "commands" ? 16 : 8, Math.max(fd.name === "prompt" ? 3 : 2, String(draft.fields[fd.name] ?? "").split("\n").length)), spellcheck: "false", placeholder: KNOW[fd.name], style: fd.name === "commands" ? "font-family:ui-monospace,Menlo,monospace" : "",
        oninput: (e) => { draft.fields[fd.name] = e.target.value; dirty(); } }, String(draft.fields[fd.name] ?? "")));
    // text that is only read: its maths is typeset (a description written with $…$ was shown raw)
    const ro = (v) => { const d = el("div", { class: "ro" }, v); if (v.includes("$") && typeof MD !== "undefined" && window.katex) { d.classList.add("md"); d.innerHTML = MD.render(v); } return d; };
    const todo = !isNew && it.format === "figure" && it.entity === false;
    const row = (fd) => it.format === "figure" && fd.name in KNOW && !isNew && it.fields?.what !== "reference" && (!MADE_ONLY.includes(fd.name) || it.fields?.what === "spec") ? knowRow(fd) : form ? el("label", { class: "h-f" }, el("span", {}, fd.label, fd.required ? el("i", {}, "＊") : null), input(fd))
      : (it.fields?.[fd.name] ? el("label", { class: "h-f" }, el("span", {}, fd.label), ro(String(it.fields[fd.name]))) : null);
    const metaIn = (label, key, hint) => el("label", { class: "h-f" }, el("span", {}, label), el("input", { value: key === "triggers" ? draft.triggers : draft.tags[key], placeholder: hint, oninput: (e) => { key === "triggers" ? (draft.triggers = e.target.value) : (draft.tags[key] = e.target.value); dirty(); } }));
    async function save() {
      const first = (def?.fields ?? []).find((fd) => fd.required);
      const title = def?.shape === "row" ? String(draft.fields[first?.name] ?? draft.title).split("\n")[0].slice(0, 80) : draft.title.trim();
      if (onTree && form && "section" in Object.fromEntries((def?.fields ?? []).map((fd) => [fd.name, 1])) && !draft.fields.section) { const sec = split(draft.tags.place ?? "")[0]?.split("/")[0]; if (sec) draft.fields.section = sec; }
      const body = { ...it, line: undefined, thumb: undefined, title, fields: form ? draft.fields : it.format === "figure" ? { ...(it.fields ?? {}), ...Object.fromEntries(Object.keys(KNOW).map((k) => [k, draft.fields[k] ?? ""])) } : it.fields, triggers: split(draft.triggers),
        // the facets the form does not show are kept as they are
        tags: Object.fromEntries(Object.entries({ ...(it.tags ?? {}), ...Object.fromEntries(Object.entries(draft.tags).map(([k, v]) => [k, split(v)])) }).filter(([, v]) => v.length)) };
      try {
        saveBtn.disabled = true;
        const r = isNew ? await api("POST", "/api/hub/items", body) : await api("PUT", `/api/hub/items/${enc(it.id)}`, body);
        const saved = r.item ?? r;
        S.host.toast?.(isNew ? "已新增" : "已儲存");
        S.allDirty = true; await loadStats(); await loadItems(); await open(saved.id);
      } catch (e) {
        saveBtn.disabled = false;
        const probs = e.body?.problems?.map((x) => x.message).join("；");
        S.host.fail?.(probs ? new Error(probs) : e);
      }
    }
    const canMeta = meta && !isNew || form;
    return el("aside", { class: "h-detail" },
      el("div", { class: "hd" }, el("h3", {}, isNew ? `新增${c?.label ?? ""}` : it.title), el("button", { type: "button", class: "x", "aria-label": "關閉", onclick: close }, "✕")),
      isNew ? null : el("div", { class: "ln" }, [c?.label, it.entity === false ? "待製作" : onTree || (it.line ?? "").length > 70 ? null : it.line].filter(Boolean).join(" · ")),
      it.thumb ? el("span", { class: "h-paper stage" }, el("img", { src: it.thumb, alt: "" })) : null,
      // a reference waits for one thing: it is offered under the picture, not below the description
      todo ? el("div", { class: "h-acts first" }, el("button", { type: "button", class: "pri", onclick: () => make(it) }, "製作")) : null,
      form && def?.shape !== "row" ? el("label", { class: "h-f" }, el("span", {}, "名稱", el("i", {}, "＊")), el("input", { value: draft.title, oninput: (e) => { draft.title = e.target.value; dirty(); } })) : null,
      fields.map(row),
      canMeta ? el("details", { class: "h-more", open: isNew ? null : (Object.values(it.tags ?? {}).flat().length || it.triggers?.length ? true : null) }, el("summary", {}, "標籤與關鍵字"), metaKeys.map((k) => k === "place" && onTree ? [el("div", { class: "k" }, "使用時機"), placeEd()] : metaIn(FACET[k], k, k === "place" ? "段落/小節/使用時機，可多個，用、分開" : "用、分開")), metaIn("觸發關鍵字", "triggers", "內容出現這些字就適用")) : [
        Object.entries(it.tags ?? {}).map(([facet, ts]) => [el("div", { class: "k" }, FACET[facet] ?? facet), el("div", { class: "chips" }, ts.map((t) => el("span", { class: "h-tag" }, t)))])],
      (it.tags?.place ?? []).length && !(onTree && canMeta) ? [el("div", { class: "k" }, "使用時機"), el("div", { class: "h-places" }, it.tags.place.map((p, i) => el("button", { type: "button", class: i ? "" : "main", onclick: () => { visitPlace(p); } }, p.split("/").join(" › "))))] : null,
      d?.contains?.length ? [el("div", { class: "k" }, "由這些組成"), d.contains.map(link)] : null,
      d?.used_by?.length ? [el("div", { class: "k" }, "用在"), d.used_by.map(link)] : null,
      el("div", { class: "h-foot" }, c?.independent ? "不與 Lore 共用" : c?.tasks?.length ? `用在 ${c.tasks.length} 個步驟` : "還沒有步驟在用",
        isNew ? null : ` · ${it.source?.kind === "external" ? it.source.name : it.source?.kind === "author" ? "我加的" : "Lore"}`, it.used ? ` · 用過 ${it.used} 次` : null),
      el("div", { class: "h-acts" },
        !isNew && it.fields?.made_from ? el("button", { type: "button", onclick: () => make({ id: it.fields.made_from }) }, "編輯圖形") : null,
        !isNew && it.fields?.made_from ? el("button", { type: "button", onclick: async () => { try { const r = await api("POST", `/api/hub/make/${enc(it.fields.made_from)}/open`); S.host.toast?.(r.opened ? "已在 L-Slide 打開" : "已存檔，在 Finder 顯示"); } catch (e) { S.host.fail?.(e); } } }, "在 L-Slide 打開") : null,
        !isNew && it.fields?.made_from ? el("button", { type: "button", onclick: () => { const a = el("a", { href: `/api/hub/make/${enc(it.fields.made_from)}/pptx`, download: "" }); document.body.append(a); a.click(); a.remove(); } }, "下載 .pptx") : null,
        canMeta ? (saveBtn = el("button", { type: "button", class: "pri", disabled: !isNew, onclick: save }, isNew ? "新增" : "儲存")) : null,
        !isNew ? el("button", { type: "button", onclick: () => window.LoreShell?.focus?.invoke?.({ doc: `hub:${it.id}`, title: it.title, state: { view: "hub", family: S.fam?.id ?? "", item: it.id }, function: "ask" }).catch((e) => S.host.fail?.(e)) }, "問 L-Echo") : null,
        !isNew && c?.writable && !builtin ? el("button", { type: "button", class: "quiet", onclick: () => remove(it) }, "移除") : null),
      !isNew && canMeta ? el("details", { class: "h-more" }, el("summary", {}, "請 L-Echo 改"), askEcho(it)) : null);
  }
  function cardDetail(it) {
    const n = it.node, known = it.state === "known";
    const recall = async (outcome) => { try { await api("POST", `/api/recall/${enc(n.id)}`, { outcome, via: "kb-list" }); await loadStats(); await loadItems(); await open(n.id); } catch (e) { S.host.fail?.(e); } };
    return el("aside", { class: "h-detail" },
      el("div", { class: "hd" }, el("h3", {}, n.title), el("button", { type: "button", class: "x", "aria-label": "關閉", onclick: close }, "✕")),
      el("div", { class: "ln" }, [it.tags.ckind[0], ...it.tags.domain, STATE[it.state]].filter(Boolean).join(" · ")),
      n.aliases?.length ? el("div", { class: "ln" }, n.aliases.join(" · ")) : null,
      n.summary ? el("p", { class: "h-sum" }, n.summary) : null,
      n.tags?.length ? [el("div", { class: "k" }, "標籤"), el("div", { class: "chips" }, n.tags.map((t) => el("span", { class: "h-tag" }, t)))] : null,
      el("div", { class: "h-foot" }, n.next_check_at ? `下次確認 ${n.next_check_at.slice(0, 10).replaceAll("-", "/")}` : known ? "不需再確認" : "還沒排複習", n.streak ? ` · 連續記得 ${n.streak} 次` : null),
      el("div", { class: "h-acts" }, el("button", { type: "button", class: "pri", onclick: () => { location.hash = `#/node/${n.id}`; } }, "打開"),
        el("button", { type: "button", onclick: () => window.LoreShell?.focus?.invoke?.({ doc: n.id, title: n.title, state: { view: "cards", space: n.space ?? "" }, function: "ask" }).catch((e) => S.host.fail?.(e)) }, "問 L-Echo"),
        el("button", { type: "button", onclick: () => recall(known ? "unfamiliar" : "mastered") }, known ? "改回學習" : "已熟悉，不用學")));
  }
  async function open(id) {
    const current = routeId;
    S.sel = id;
    if (isCards()) { const it = S.items.find((x) => x.id === id); if (it) { S.selTitle = it.title ?? ""; detailEl = cardDetail(it); paint(); window.LoreShell?.focus?.now?.(); } else close(); return; }
    // a format with a display of its own (window.HubDisplays, e.g. reading.js) is shown by it, not by the form
    const listed = S.items.find((x) => x.id === id);
    const own = window.HubDisplays?.[listed?.format];
    if (own) { S.selTitle = listed?.title ?? ""; detailEl = own(id, { close, fail: S.host.fail, toast: S.host.toast, refresh: () => loadItems().catch(() => {}) }); paint(false, true); window.LoreShell?.focus?.now?.(); return; }
    try {
      const d = await api("GET", `/api/hub/items/${enc(id)}`);
      if (current !== routeId || S.sel !== id) return;
      S.selTitle = d.item?.title ?? "";
      detailEl = detail(d.item, d, false);
      paint(false, true);
      window.LoreShell?.focus?.now?.();
    } catch (e) { if (current === routeId && S.sel === id) { S.sel = null; S.selTitle = ""; detailEl = null; S.host.fail?.(e); } }
  }
  /** ＋: a blank form for one of the family's categories that can be written by hand. */
  function add(catId) {
    const c = cat(catId);
    S.sel = "new";
    detailEl = detail({ id: "", category: c.id, format: c.format, title: "", fields: {}, tags: {}, triggers: [], entity: true, source: { kind: "author", name: "" } }, null, true);
    paint();
    detailEl.querySelector("input, textarea, select")?.focus();
  }
  const addable = () => (S.fam.categories ?? []).map(cat).filter((c) => c?.writable && fdef(c.format)?.form);
  async function remove(it) {
    try {
      await api("DELETE", `/api/hub/items/${enc(it.id)}`);
      S.sel = null; detailEl = null; S.allDirty = true;
      S.host.toast?.(`「${it.title}」已移除`, { label: "復原", run: async () => { try { await api("POST", `/api/hub/items/${enc(it.id)}/restore`); await loadStats(); await refresh(); } catch (e) { S.host.fail?.(e); } } });
      await loadStats(); await refresh();
    } catch (e) { S.host.fail?.(e); }
  }

  // ── L-Echo: it proposes, the author approves in 待同意 (docs/brain-hub.md §7) ──
  async function echo(path, body) {
    const port = await LoreLinks.ensure("le", { onWait: () => S.host.toast?.("正在開啟 L-Echo…") });
    if (!port) throw new Error("L-Echo 沒有開起來");
    const r = await fetch(`http://127.0.0.1:${port}${path}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(j.error ?? `L-Echo 回答 ${r.status}`);
    return j;
  }
  /** A draft from L-Echo in the right pane: what it would change, and 提出 to put it in 待同意. */
  function draftPane(title, body, proposal, message, picture) {
    const send = el("button", { type: "button", class: "pri", onclick: async () => {
      try {
        send.disabled = true;
        const r = await echo("/api/actions/know/propose", { proposal });
        // the picture waits beside the proposal and becomes the reference's picture once approved
        if (picture?.data_url && r.id) await api("POST", `/api/hub/proposals/${enc(r.id)}/picture`, { name: picture.name, data_url: picture.data_url });
        S.host.toast?.("已放進待同意"); close(); await loadStats();
      }
      catch (e) { send.disabled = false; S.host.fail?.(e); } } }, "提出到待同意");
    S.sel = "draft";
    detailEl = el("aside", { class: "h-detail" },
      el("div", { class: "hd" }, el("h3", {}, title), el("button", { type: "button", class: "x", "aria-label": "關閉", onclick: close }, "✕")),
      el("div", { class: "ln" }, "L-Echo 的提議，還沒有寫入"), body, message ? el("p", { class: "h-sum" }, message) : null,
      el("div", { class: "h-acts" }, proposal ? send : null, el("button", { type: "button", class: "quiet", onclick: close }, "不要")));
    paint();
  }
  /** A changed part in the author's words (`tags.kind` → 標籤, `fields.template` → the field's label). */
  const partName = (n) => (n === "title" ? "名稱" : n === "triggers" ? "觸發關鍵字" : n === "contains" ? "組成" : n.startsWith("tags.") ? "標籤" : (S.meta?.formats.flatMap((f) => f.fields).find((fd) => `fields.${fd.name}` === n)?.label ?? n.replace(/^fields\./, "")));
  const show1 = (v) => (v == null ? "" : typeof v === "string" ? v : Array.isArray(v) ? v.join("、") : JSON.stringify(v));
  const pick = (o, path) => path.split(".").reduce((x, k) => x?.[k], o);
  /** 請 Echo 改: one instruction about one item → a draft of what would change. */
  function askEcho(it) {
    const input = el("textarea", { rows: 3, placeholder: "要怎麼改？例如：改得更簡短、補上英文、加上觸發關鍵字 timeline" });
    const go = el("button", { type: "button", class: "pri", onclick: async () => {
      const instruction = input.value.trim(); if (!instruction) return;
      go.disabled = true; go.textContent = "L-Echo 正在看…";
      try {
        const d = await echo("/api/actions/know/edit", { id: it.id, instruction });
        draftPane(`改「${it.title}」`, [
          (d.changed ?? []).map((name) => el("div", { class: "h-diff" }, el("div", { class: "k" }, partName(name)), el("del", {}, show1(pick(d.before, name))), el("ins", {}, show1(pick(d.after, name))))),
          (d.dropped ?? []).length ? [el("div", { class: "k" }, "沒有採用"), d.dropped.map((x) => el("div", { class: "ln" }, x))] : null], d.proposal, d.proposal ? d.note : d.message);
      } catch (e) { go.disabled = false; go.textContent = "請 Echo 改"; S.host.fail?.(e); }
    } }, "請 Echo 改");
    return el("div", { class: "h-echo" }, input, go);
  }
  /** 從圖片拆: a figure's picture → figure, modules, components as references to make. */
  async function splitPicture(file, note) {
    const data = await new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = () => no(new Error("讀不了這個檔案")); r.readAsDataURL(file); });
    S.host.toast?.("L-Echo 正在看這張圖…");
    const d = await echo("/api/actions/know/figure", { image: data, note });
    const sm = d.summary ?? {};
    draftPane(d.proposal?.title ?? "這張圖", [
      d.image?.data_url ? el("span", { class: "h-paper stage" }, el("img", { src: d.image.data_url, alt: "" })) : null,
      el("div", { class: "h-foot" }, `新的流程圖 ${sm.new_figure ? 1 : 0} · 新的模塊 ${sm.new_modules ?? 0} · 新的元件 ${sm.new_components ?? 0} · 連到已有的 ${sm.linked ?? 0}`),
      (d.proposal?.changes ?? []).map((c) => el("div", { class: "h-ch", style: "grid-template-columns:44px minmax(0,1fr) auto" }, el("span", { class: `op ${c.op}` }, OP[c.op] ?? c.op), el("span", { class: "t" }, c.item?.title ?? ""), el("span", { class: "d" }, LV[c.item?.level] ?? "")))], d.proposal, d.message, d.image);
  }

  // ── 待同意: what an AI or a tool proposes; nothing is written until the author says so ──
  async function proposals() {
    const [open, done] = await Promise.all([api("GET", "/api/hub/proposals?state=open"), api("GET", "/api/hub/proposals?state=applied")]);
    const one = async (p) => {
      const d = await api("GET", `/api/hub/proposals/${enc(p.id)}`), chosen = new Set(d.shown.map((x) => x.index));
      const line = (x) => { const it = x.after ?? x.before ?? {}; const fig = it.thumb || it.format === "figure";
        return el("label", { class: `h-ch ${x.problem ? "bad" : ""}` },
          el("input", { type: "checkbox", checked: !x.problem, disabled: !!x.problem, onchange: (e) => { e.target.checked ? chosen.add(x.index) : chosen.delete(x.index); } }),
          el("span", { class: `op ${x.op}` }, OP[x.op] ?? x.op),
          el("span", { class: "t" }, it.title ?? x.note ?? "", it.level && LV[it.level] ? el("small", {}, LV[it.level]) : null, fig && it.entity === false ? el("small", {}, "待製作") : null),
          // what the change says it does (where a row is placed) comes first; else which parts change
          el("span", { class: "d", title: x.note || null }, x.problem || x.note || (x.op === "update" && x.changed?.length ? `改：${[...new Set(x.changed.map(partName))].join("、")}` : "")));
      };
      if (!d.shown.some((x) => !x.problem)) chosen.clear();
      const act = async (fn, msg) => { try { await fn(); S.host.toast?.(msg); S.allDirty = true; await show(S.root, "proposals"); } catch (e) { S.host.fail?.(e); } };
      // a long batch stays folded: the first few rows, the rest on demand
      const FEW = 6, rows = d.shown.map(line), rest = rows.slice(FEW);
      const more = rest.length ? el("details", { class: "h-rest" }, el("summary", {}, `其餘 ${rest.length} 條`), rest) : null;
      return el("section", { class: "h-box h-prop" },
        el("div", { class: "h-cap" }, p.by === "le" ? "L-Echo" : p.by, el("span", {}, (p.created_at ?? "").slice(0, 10).replaceAll("-", "/"))),
        el("h3", {}, p.title), rows.slice(0, FEW), more,
        el("div", { class: "h-acts" },
          el("button", { type: "button", class: "pri", onclick: () => act(() => api("POST", `/api/hub/proposals/${enc(p.id)}/apply`, { chosen: [...chosen].sort((a, b) => a - b) }), "已套用勾選的") }, "同意勾選的"),
          el("button", { type: "button", class: "quiet", onclick: () => act(() => api("POST", `/api/hub/proposals/${enc(p.id)}/dismiss`), "已略過") }, "都不要")));
    };
    const undo = (p) => el("div", { class: "h-done" }, el("span", {}, p.title), el("button", { type: "button", onclick: async () => { try { const r = await api("POST", `/api/hub/proposals/${enc(p.id)}/undo`); S.host.toast?.(r.not_undone?.length ? r.not_undone[0] : "已復原"); S.allDirty = true; await show(S.root, "proposals"); } catch (e) { S.host.fail?.(e); } } }, "復原"));
    const boxes = await Promise.all((open.proposals ?? []).map(one));
    return el("div", { class: "h-props" }, el("div", { class: "h-head" }, el("h2", {}, "待同意"), el("span", { class: "cnt" }, boxes.length || "")),
      boxes.length ? boxes : el("div", { class: "h-empty" }, "沒有等你同意的修改"),
      (done.proposals ?? []).length ? [el("div", { class: "h-wh" }, "已套用", el("small", {}, done.proposals.length)), done.proposals.slice(0, 10).map(undo)] : null);
  }

  // ── 收件: sentences handed over (read aloud to L-Echo, or selected) wait here, worked out;
  //    加入 writes one into the knowledge, 略過 drops it (docs/brain-hub.md §16) ──
  // 確認: what a model wrote for his own sentences. Three of his sentences a page, each with the
  // other ways to say it; every one is decided on its own (加入 / 不要) and can be taken back.
  const RV = { set: null, groups: [], page: 0, counts: {} }, RV_PER = 3;
  async function review(mode = "open", same = null) {
    const all = await api("GET", "/api/hub/review"), sets = all.sets ?? [];
    const pick = (same && sets.find((s) => s.id === same)) || sets.find((s) => s.counts?.open) || sets.at(-1);
    RV.set = null; RV.groups = []; RV.page = 0; RV.counts = {}; RV.open = all.open ?? 0;
    if (pick) {
      const d = await api("GET", `/api/hub/review/${enc(pick.id)}`);
      RV.set = d.set; RV.counts = d.counts ?? {};
      RV.groups = (d.groups ?? []).filter((g) => g.candidates.some((c) => c.state === mode));
    }
    const box = el("div", { class: "h-rv" });
    reviewPaint(box);
    return box;
  }
  function reviewPaint(box) {
    const pages = Math.ceil(RV.groups.length / RV_PER), c = RV.counts;
    const again = async (mode) => { try { box.replaceWith(await review(mode, mode === "rejected" ? RV.set?.id : null)); } catch (e) { S.host.fail?.(e); } };
    if (RV.page >= pages) {
      box.replaceChildren(el("div", { class: "h-rv-done" },
        el("h2", {}, !RV.set ? "沒有要你決定的" : RV.open ? `還有 ${fmt(RV.open)} 個沒看` : "看完了"),
        RV.set ? el("p", {}, `加入 ${fmt(c.accepted)} 個說法，不要 ${fmt(c.rejected)} 個。`) : null,
        el("div", { class: "h-rv-nav" },
          RV.open ? el("button", { type: "button", class: "pri", onclick: () => again("open") }, "繼續看") : null,
          el("a", { class: RV.open ? "btn" : "pri", href: "#/hub" }, "回總覽"),
          c.rejected ? el("button", { type: "button", class: "q", onclick: () => again("rejected") }, "再看一次不要的") : null)));
      return;
    }
    const row = (cand, own) => {
      const r = el("div", {});
      let busy = false;
      const act = async (what) => {
        if (busy) return;
        busy = true;
        try {
          const j = await api("POST", `/api/hub/review/${enc(RV.set.id)}/${enc(cand.id)}/${what}`);
          Object.assign(cand, j.candidate); RV.counts = j.counts ?? RV.counts; S.allDirty = true; draw();
          loadStats().then(() => { RV.open = S.review?.open ?? RV.open; }).catch(() => {});
        } catch (e) { S.host.fail?.(e); }
        busy = false;
      };
      const draw = () => {
        r.className = `h-rv-r ${cand.state}`;
        r.replaceChildren(el("i", {}),
          el("div", { class: "s" }, cand.kind === "swap" ? [el("span", { class: "was" }, cand.slot), " → ", cand.text] : cand.text),
          cand.note ? el("div", { class: "n" }, cand.note) : null,
          el("div", { class: "act" }, cand.state === "open"
            ? [el("button", { type: "button", class: "q", onclick: () => act("reject") }, "不要"), own ? el("button", { type: "button", class: "pri", onclick: () => act("accept") }, "加入") : null]
            : el("button", { type: "button", class: "q", onclick: () => act("undo") }, `${cand.state === "accepted" ? "已加入" : "不要了"} · 復原`)));
      };
      draw();
      return r;
    };
    const turn = (d) => { RV.page += d; reviewPaint(box); box.scrollTop = 0; };
    box.replaceChildren(
      el("div", { class: "h-rv-bar" }, el("i", { style: `width:${Math.round(((RV.page + 1) / pages) * 100)}%` })),
      el("div", { class: "h-rv-in" },
        el("div", { class: "h-rv-top" }, el("h2", {}, "你會這樣寫嗎？"), el("span", { class: "pg" }, `第 ${RV.page + 1} 頁，共 ${pages} 頁`)),
        el("div", { class: "h-rv-lg" }, el("span", {}, el("i", {}), "你寫的"), el("span", { class: "m" }, el("i", {}), "模型寫的")),
        RV.groups.slice(RV.page * RV_PER, (RV.page + 1) * RV_PER).map((g) => el("div", { class: "h-rv-blk" },
          el("div", { class: `mine ${g.own ? "" : "gone"}` }, el("i", {}), el("span", {}, g.own ? g.own.fields?.template || g.own.title : "這一句已經不在了")),
          g.candidates.map((cand) => row(cand, g.own)))),
        el("div", { class: "h-rv-nav" },
          RV.page ? el("button", { type: "button", class: "q", onclick: () => turn(-1) }, "← 上一頁") : null,
          el("button", { type: "button", class: "next", onclick: () => turn(1) }, RV.page + 1 < pages ? "下一頁 →" : "看完了 →"))));
  }

  let inboxTimer = 0;
  /** What he changed on an entry that still waits (its words, where it goes): kept while the page redraws itself. */
  const inboxDraft = new Map();
  async function inbox() {
    clearTimeout(inboxTimer);
    const r = await api("GET", "/api/hub/inbox?state=ready,failed,waiting,working"), c = r.counts ?? {};
    const again = () => show(S.root, "inbox").catch(() => {});
    const act = async (fn) => { try { await fn(); S.allDirty = true; await again(); } catch (e) { S.host.fail?.(e); } };
    // the writing tree of each family that has something waiting: where a sentence may be filed
    const trees = new Map();
    for (const cat of new Set((r.entries ?? []).filter((e) => e.state === "ready").map((e) => e.category))) {
      const fam = S.stats?.families?.find((f) => (f.categories ?? []).includes(cat));
      const t = fam ? (await api("GET", `/api/hub/tree?family=${enc(fam.id)}`).catch(() => ({}))).tree : null;
      trees.set(cat, t?.tree ?? []);
    }
    /** Where it is filed, as a menu of the tree (one group a section): the first place is the one that changes. */
    const placeMenu = (cat, now, set) => {
      const tree = trees.get(cat) ?? [];
      if (!tree.length) return now ? el("span", { class: "h-tag src" }, now.split("/").join(" › ")) : null;
      const groups = tree.map((sec) => el("optgroup", { label: sec.label }, (sec.children ?? []).flatMap((sub) => (sub.children ?? []).map((leaf) => {
        const path = `${sec.label}/${sub.label}/${leaf.label ?? leaf}`;
        return el("option", { value: path, selected: path === now ? "" : null }, path.split("/").join(" › "));
      }))));
      const known = tree.some((sec) => (sec.children ?? []).some((sub) => (sub.children ?? []).some((leaf) => `${sec.label}/${sub.label}/${leaf.label ?? leaf}` === now)));
      return el("select", { class: "h-in-place", "aria-label": "放在哪裡", onchange: (ev) => set(ev.target.value) },
        known ? null : el("option", { value: "", selected: "" }, now ? now.split("/").join(" › ") : "還沒歸位"), groups);
    };
    const editedOf = new Map();
    const ready = (e) => {
      const it = e.result ?? {}, d = inboxDraft.get(e.id) ?? {};
      const keep = (k, v) => inboxDraft.set(e.id, { ...(inboxDraft.get(e.id) ?? {}), [k]: v });
      const tpl = el("textarea", { rows: 2, spellcheck: "false", oninput: (ev) => keep("template", ev.target.value) }, d.template ?? it.fields?.template ?? it.title ?? "");
      let place = d.place ?? it.tags?.place ?? [];
      const edited = () => {
        const fields = { ...(it.fields ?? {}), template: tpl.value.trim() };
        if (place[0] && "section" in fields) fields.section = place[0].split("/")[0];
        return { ...it, title: tpl.value.trim().slice(0, 80), fields, tags: { ...(it.tags ?? {}), ...(place.length ? { place } : {}) } };
      };
      editedOf.set(e.id, edited);
      const places = () => [placeMenu(e.category, place[0] ?? "", (v) => { if (v) { place = [v, ...place.slice(1).filter((x) => x !== v)]; keep("place", place); } }),
        place.slice(1).map((p) => el("span", { class: "h-tag" }, p.split("/").join(" › ")))];
      return el("section", { class: "h-in" },
        el("div", { class: "src" }, e.text),
        tpl,
        el("div", { class: "meta" }, places(), (it.tags?.tone ?? []).map((t) => el("span", { class: "h-tag" }, t)),
          (e.similar_items ?? []).length ? el("span", { class: "sim", title: e.similar_items.map((x) => x.title).join("\n") }, `和 ${e.similar_items.length} 條已有的很像`) : null),
        el("div", { class: "h-acts" }, el("button", { type: "button", class: "pri", onclick: () => act(() => api("POST", `/api/hub/inbox/${enc(e.id)}/accept`, { item: edited() })) }, "加入"),
          el("button", { type: "button", class: "quiet", onclick: () => act(() => api("POST", `/api/hub/inbox/${enc(e.id)}/skip`)) }, "略過")));
    };
    const failed = (e) => el("section", { class: "h-in bad" }, el("div", { class: "src" }, e.text), el("div", { class: "err" }, e.error),
      el("div", { class: "h-acts" }, el("button", { type: "button", onclick: () => act(() => api("POST", `/api/hub/inbox/${enc(e.id)}/retry`)) }, "再試一次"),
        el("button", { type: "button", class: "quiet", onclick: () => act(() => api("POST", `/api/hub/inbox/${enc(e.id)}/skip`)) }, "略過")));
    const es = r.entries ?? [], rd = es.filter((e) => e.state === "ready"), fl = es.filter((e) => e.state === "failed"), wt = es.filter((e) => e.state === "waiting" || e.state === "working");
    // while something is being worked on, look again by itself
    if (wt.length && S.root?.isConnected) inboxTimer = setTimeout(() => { if (S.view === "inbox") again(); }, 3000);
    return el("div", { class: "h-props" },
      el("div", { class: "h-head" }, el("h2", {}, "收件"), el("span", { class: "cnt" }, rd.length || ""), el("span", { class: "sp" }),
        wt.length ? el("span", { class: "cnt" }, `處理中 ${wt.length}`) : null,
        rd.length > 1 ? el("button", { type: "button", class: "h-plus", onclick: () => act(async () => { for (const e of rd) await api("POST", `/api/hub/inbox/${enc(e.id)}/accept`, { item: editedOf.get(e.id)?.() }); }) }, `全部加入（${rd.length}）`) : null),
      rd.length || fl.length || wt.length ? null : el("div", { class: "h-empty" }, "沒有等你確認的句子"),
      rd.map(ready), fl.map(failed),
      wt.length ? [el("div", { class: "h-wh" }, "排隊中", el("small", {}, wt.length)), wt.slice(0, 20).map((e) => el("div", { class: "h-done" }, el("span", {}, e.text)))] : null);
  }

  // ── 外部來源 (docs/brain-hub.md §9): the cover lists them; the left column's ＋ opens the page that adds one ──
  function sourcesBox(sources) {
    if (!(sources ?? []).length) return null;
    return el("a", { class: "h-box h-src", href: "#/hub/source" }, el("div", { class: "h-cap" }, "外部來源"),
      sources.map((s) => el("div", { class: "h-srow" }, el("span", {}, s.name), el("span", { class: "d" }, s.sets.map((x) => `${catLabel(x.category)} ${x.count}${x.aligned ? "" : "（獨立）"}`).join(" · ")))));
  }
  /** The page behind ＋ 外部來源: who it is from, where it goes (into one of the categories, or a set of its own), the file. */
  async function sourcePage() {
    const listed = el("div", { class: "h-box h-src" });
    const list = async () => { const sources = await api("GET", "/api/hub/sources").catch(() => []); listed.hidden = !sources.length;
      listed.replaceChildren(el("div", { class: "h-cap" }, "已加入"), ...sources.map((s) => el("div", { class: "h-srow" }, el("span", {}, s.name), el("span", { class: "d" }, s.sets.map((x) => `${catLabel(x.category)} ${x.count}${x.aligned ? "" : "（獨立）"}`).join(" · "))))); };
    await list();
    const fams = S.stats.families.filter((f) => f.app !== "kb" && !f.independent);
    const T = { own: false, kind: "align", file: null, items: null };
    const name = el("input", { placeholder: "應用程式的名字", "aria-label": "應用程式的名字", maxlength: 60, oninput: () => sync() });
    const own = el("input", { type: "checkbox", onchange: () => { T.own = own.checked; if (T.own) T.kind = "align"; sync(); } });
    const category = el("select", { "aria-label": "類別", onchange: () => sync() }, fams.map((f) => {
      // only what can be written from here: a template or a layout is changed in its own app
      const cs = f.categories.map(cat).filter((c) => c?.writable);
      return !cs.length ? null : cs.length === 1 ? el("option", { value: cs[0].id }, f.label) : el("optgroup", { label: f.label }, cs.map((c) => el("option", { value: c.id }, c.label)));
    }));
    const setName = el("input", { placeholder: "這一組的名字", "aria-label": "這一組的名字", maxlength: 60, oninput: () => sync() });
    const format = el("select", { "aria-label": "格式", onchange: () => sync() }, (S.meta?.formats ?? []).map((f) => el("option", { value: f.id, selected: f.id === "note" }, f.label)));
    const seg = el("div", { class: "seg" }, [["align", "併入既有類別"], ["independent", "獨立一組"]].map(([k, t]) => el("button", { type: "button", "data-k": k, onclick: () => { T.kind = k; sync(); } }, t)));
    const fileName = el("span", { class: "fn" });
    const file = el("input", { type: "file", accept: ".json,application/json", hidden: true, onchange: async (e) => {
      const f = e.target.files?.[0]; e.target.value = ""; if (!f) return;
      T.file = null; T.items = null;
      try {
        const j = JSON.parse(await f.text());
        const items = Array.isArray(j) ? j : j?.items;
        if (!Array.isArray(items)) throw new Error("檔案裡沒有 items");
        T.file = f.name; T.items = items;
        // a whole file says who and where itself: it fills what is still empty
        if (!Array.isArray(j)) {
          if (!name.value.trim() && typeof j.source === "string") name.value = j.source;
          if (j.target?.kind === "independent" && !setName.value.trim()) { T.kind = "independent"; setName.value = j.target.name ?? ""; if (j.target.format) format.value = j.target.format; }
          else if (j.target?.kind === "align" && cat(j.target.category)) { T.kind = "align"; category.value = j.target.category; }
        }
        out.replaceChildren();
      } catch (err) { out.replaceChildren(el("div", { class: "bad" }, err instanceof SyntaxError ? "不是 JSON 檔" : err.message)); }
      sync();
    } });
    const out = el("div", { class: "h-srcout" });
    const how = el("pre", { class: "h-how" });
    const go = el("button", { type: "submit", class: "btn primary" }, "加入");
    const target = () => (T.kind === "independent" ? { kind: "independent", name: setName.value.trim(), format: format.value } : { kind: "align", category: category.value });
    const fmtOf = () => fdef(T.kind === "independent" ? format.value : cat(category.value)?.format);
    function sync() {
      name.disabled = T.own;
      for (const b of seg.children) { b.setAttribute("aria-pressed", String(b.dataset.k === T.kind)); b.disabled = T.own && b.dataset.k === "independent"; }
      category.hidden = T.kind !== "align"; indep.hidden = T.kind !== "independent";
      fileName.textContent = T.file ? `${T.file} · ${T.items.length} 條` : "";
      go.disabled = !(T.items && (T.own || name.value.trim()) && (T.kind === "align" ? category.value : setName.value.trim()));
      // what the application has to write, for the place chosen
      const fields = Object.fromEntries((fmtOf()?.fields ?? []).map((x) => [x.name, x.kind === "choice" ? x.choices.join(" | ") : `${x.label}${x.required ? "（必填）" : ""}`]));
      how.textContent = JSON.stringify({ lore_know: 1, source: T.own ? "" : name.value.trim(), target: target(), items: [{ id: "", title: "名稱", fields, tags: {}, triggers: [] }] }, null, 2);
    }
    const indep = el("div", { class: "row" }, setName, format);
    const form = el("form", { class: "h-box h-addsrc", onsubmit: async (e) => {
      e.preventDefault(); if (go.disabled) return;
      go.disabled = true;
      try {
        const r = await api("POST", `/api/hub/import${T.own ? "?own=1" : ""}`, { lore_know: 1, source: T.own ? "" : name.value.trim(), target: target(), items: T.items });
        S.meta = null; S.allDirty = true; await Promise.all([loadStats(), loadMeta()]); await list();
        const fam = S.stats.families.find((f) => (f.categories ?? []).includes(r.category) || f.id === r.category);
        out.replaceChildren(el("div", {}, `新增 ${r.added} · 取代 ${r.replaced} · 移除 ${r.removed}`, fam ? el("a", { class: "open", href: famHash(fam) }, `打開${fam.label}`) : null,
          (r.problems ?? []).slice(0, 8).map((p) => el("div", { class: "bad" }, `${p.at}：${p.message}`)), (r.problems ?? []).length > 8 ? el("div", { class: "bad" }, `還有 ${r.problems.length - 8} 筆不符合`) : null));
        T.file = null; T.items = null; sync();
      } catch (err) { out.replaceChildren(el("div", { class: "bad" }, err.message)); sync(); }
    } },
      el("div", { class: "h-cap" }, "加入外部來源"),
      el("div", { class: "f" }, el("div", { class: "l" }, "來自"), el("div", { class: "c" }, name, el("label", { class: "own" }, own, "這是我自己的檔案"))),
      el("div", { class: "f" }, el("div", { class: "l" }, "放進"), el("div", { class: "c" }, seg, category, indep)),
      el("div", { class: "f" }, el("div", { class: "l" }, "資料"), el("div", { class: "c" }, el("div", { class: "row" }, el("button", { type: "button", class: "h-plus", onclick: () => file.click() }, "選擇檔案"), fileName, file),
        el("details", {}, el("summary", {}, "檔案寫法"), how, el("button", { type: "button", class: "h-plus", onclick: () => navigator.clipboard?.writeText(how.textContent).then(() => S.host.toast?.("已複製")) }, "複製")))),
      el("div", { class: "f" }, el("div", { class: "l" }), el("div", { class: "c" }, go, out)));
    sync();
    return el("div", { class: "h-srcpage" }, form, listed);
  }

  /** Draw the hub for `arg` (undefined: the cover; a family id: its page). */
  async function show(root, arg) {
    remember();
    const route = ++routeId;
    listId++;
    S.root = root;
    try {
      await Promise.all([loadStats(), loadMeta()]);
      if (route !== routeId) return;
      S.view = arg === "inbox" ? "inbox" : arg === "proposals" ? "proposals" : arg === "review" ? "review" : arg === "source" ? "source" : "page";
      if (arg === "source") { S.fam = null; S.sel = null; detailEl = null; nav(); const body = await sourcePage(); if (route === routeId) root.replaceChildren(el("div", { class: "hubv" }, body)); return; }
      if (arg === "review") { S.fam = null; S.sel = null; detailEl = null; nav(); const body = await review(); if (route === routeId) root.replaceChildren(el("div", { class: "hubv" }, body)); return; }
      if (arg === "inbox") { S.fam = null; S.sel = null; detailEl = null; nav(); const body = await inbox(); if (route === routeId) root.replaceChildren(el("div", { class: "hubv" }, body)); return; }
      if (arg === "proposals") { S.fam = null; S.sel = null; detailEl = null; nav(); const body = await proposals(); if (route === routeId) root.replaceChildren(el("div", { class: "hubv" }, body)); return; }
      const fam = arg ? S.stats.families.find((f) => f.id === arg) : null;
      if (fam?.app === "kb") S.reg = null; // labels may have changed
      if (!fam) { S.fam = null; S.sel = null; S.selTitle = ""; detailEl = null; nav(); const sources = await api("GET", "/api/hub/sources").catch(() => []); if (route === routeId) { root.replaceChildren(el("div", { class: "hubv" }, cover(sources))); window.LoreShell?.focus?.now?.(); } return; }
      const saved = S.fam?.id !== fam.id ? bookmarks.get(fam.id) : null;
      if (S.fam?.id !== fam.id) {
        S.f = saved?.filters ?? defaults(fam);
        S.sel = null; S.selTitle = ""; S.was = null; detailEl = null; S.allFor = null;
      }
      if (fam.app === "kb" && S.pendingQ != null) { S.f.q = S.pendingQ; S.pendingQ = null; }
      S.fam = fam; nav();
      await loadItems();
      if (route !== routeId) return;
      paint();
      window.LoreShell?.focus?.now?.();
      if (!saved) return;
      if (saved.id && S.items.some((it) => it.id === saved.id)) await open(saved.id);
      if (route !== routeId) return;
      const mid = root.querySelector(".h-mid"), tags = root.querySelector(".h-tags");
      if (mid) mid.scrollTop = saved.top;
      if (tags) tags.scrollTop = saved.tags;
    } catch (e) {
      if (route !== routeId) return;
      root.replaceChildren(el("div", { class: "hubv" }, el("div", { class: "h-empty" }, e.message || "知識中樞現在打不開")));
    }
  }
  /** Another view took the page: no family is the current one. */
  const leave = () => { remember(); routeId++; listId++; S.fam = null; S.sel = null; S.selTitle = ""; detailEl = null; S.allFor = null; S.view = ""; clearTimeout(inboxTimer); nav(); };
  /** Current focus snapshot `{ doc, title, state }` for LoreShell.focus. */
  function current() {
    if (S.sel && S.sel !== "new" && S.sel !== "draft") {
      if (isCards()) {
        const it = S.items.find((x) => x.id === S.sel);
        if (it) return { doc: it.id, title: it.title ?? S.selTitle ?? "", state: { view: "cards", space: it.node?.space ?? "" } };
      }
      return { doc: `hub:${S.sel}`, title: S.selTitle ?? "", state: { view: "hub", family: S.fam?.id ?? "", item: S.sel } };
    }
    return { doc: "", title: S.fam?.label ?? "", state: { view: isCards() ? "cards" : (S.view || "hub"), family: S.fam?.id ?? null } };
  }
  /** The top search box looks through the cards. */
  const query = (q) => { S.pendingQ = q; if (isCards() && S.f && S.f.q !== q) { S.f.q = q; refresh(); } };
  return { show, leave, query, current, init: (host) => { S.host = host ?? {}; }, refreshNav: () => loadStats().catch(() => {}) };
})();
