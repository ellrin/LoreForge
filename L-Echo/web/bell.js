// The bell (server: chronctx.rs `GET /api/chron/today`): how many L-Chron milestones are due or behind, across
// projects. A count on the bubble and a bell in the header; no badge at 0. It never opens the window and never
// speaks. Refreshed every 5 minutes and after a 記到 Chron commit (`LoreEchoBell.refresh()`). A click on the
// header bell lists project · milestone · pct · due/behind; each row opens the project in L-Chron.
(() => {
  const EVERY = 5 * 60 * 1000;
  const B = { rows: [], count: 0, btn: null, badge: null, bubble: null, pop: null };
  function el(tag, cls, text) {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  }

  function paint() {
    const n = B.count;
    const text = n > 99 ? "99+" : String(n);
    if (B.btn) {
      B.btn.hidden = n === 0;
      B.btn.setAttribute("aria-label", n ? `L-Chron：${n} 項快到期或落後` : "L-Chron 沒有要注意的");
    }
    for (const b of [B.badge, B.bubble]) if (b) { b.hidden = n === 0; b.textContent = text; }
    if (n === 0) closeList();
  }

  async function refresh() {
    try {
      const r = await fetch("/api/chron/today", { cache: "no-store" });
      const d = await r.json();
      B.rows = Array.isArray(d.rows) ? d.rows : [];
      B.count = Number.isFinite(d.bell) ? d.bell : B.rows.length;
    } catch { /* the server is busy: the old count stays until the next time */ }
    paint();
  }

  function closeList() {
    B.pop?.remove();
    B.pop = null;
  }

  function open(url) {
    fetch("/api/links/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ url }) }).catch(() => {});
    closeList();
  }

  function label(r) {
    const due = r.due ? `　${r.due.slice(5).replace("-", "/")}` : "";
    return r.kind === "behind" ? `落後${due}` : `快到期${due}`;
  }

  function list() {
    if (B.pop) { closeList(); return; }
    const pop = el("div", "bell-pop");
    pop.setAttribute("role", "menu");
    pop.append(el("div", "bell-head", "L-Chron 要注意的"));
    for (const r of B.rows) {
      const row = el("button", "bell-row");
      row.type = "button";
      row.setAttribute("role", "menuitem");
      row.append(el("span", "bell-t", `${r.project_name} · ${r.title}`), el("span", "bell-m", `${Math.round(r.pct)}%　${label(r)}`));
      row.addEventListener("click", () => open(r.link));
      pop.append(row);
    }
    (document.getElementById("win") || document.body).append(pop);
    B.pop = pop;
  }

  document.addEventListener("pointerdown", (e) => { if (B.pop && !B.pop.contains(e.target) && !B.btn?.contains(e.target)) closeList(); }, true);
  document.addEventListener("keydown", (e) => { if (e.key === "Escape" && B.pop) { e.stopPropagation(); closeList(); } }, true);

  window.LoreEchoBell = {
    /** The header bell goes into `host` (the shell's header); the count on the bubble is added to #bubble. */
    mount(host) {
      if (B.btn) return;
      B.btn = el("button", "ico bell-btn");
      B.btn.type = "button";
      B.btn.id = "bell";
      B.btn.title = "L-Chron：快到期或落後的里程碑";
      B.badge = el("span", "bell-badge");
      B.btn.append(icon("bell"), B.badge);
      B.btn.addEventListener("click", list);
      host.append(B.btn);
      const bubble = document.getElementById("bubble");
      if (bubble) { B.bubble = el("span", "bell-bubble"); bubble.append(B.bubble); }
      paint();
    },
    refresh,
  };

  setTimeout(refresh, 1200);
  setInterval(refresh, EVERY);
})();
