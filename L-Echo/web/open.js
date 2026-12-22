// Opening another Lore app (server: open.rs). SSE `open` (L-Echo's reply asks whether to open it)
// → under the line one button that says the app and what for (「開 L-Reader 找文獻」), or one per
// document when several fit. 「好」 as his next message opens it too: the offer goes back with that
// message (`open` of the chat body). Any new message, 新對話 or the opening itself takes the row
// away. An offer he let pass goes along with the later messages (`asked`): it is not made again.
(() => {
  const O = { offer: null, row: null, passed: [] };

  function el(tag, attrs = {}, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (k.startsWith("on")) e.addEventListener(k.slice(2), v); else e.setAttribute(k, v);
    }
    e.append(...kids);
    return e;
  }

  function row() {
    const target = window.LoreEcho?.activeMsgRow?.();
    if (O.row?.isConnected && (!target || O.row.parentElement === target)) return O.row;
    O.row?.remove();
    O.row = el("div", { class: "opens", id: "opens", hidden: "" });
    if (target) target.append(O.row);
    else document.getElementById("form")?.before(O.row);
    return O.row;
  }

  function clear() {
    O.offer = null;
    if (O.row?.isConnected) { O.row.replaceChildren(); O.row.hidden = true; }
  }

  /** 「開 L-Reader 找文獻」; without a purpose 「開 L-Reader」. A document's own title stays in the tooltip. */
  const what = (d) => ["開", d.name || d.app, d.doing].filter(Boolean).join(" ");
  const pass = (d) => { const k = d && !d.choices?.length && `${d.app}:${d.doing || ""}`; if (k && !O.passed.includes(k)) O.passed.push(k); };

  async function go(app, url, file, btn) {
    btn.disabled = true;
    try {
      const r = await fetch("/api/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ app, url: url || undefined, file: file || undefined }) });
      const d = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(d.error || `${r.status}`);
      clear();
      window.LoreEcho?.say(`${d.name} 開了。`);
    } catch (e) {
      btn.disabled = false;
      LoreShell.toast(e.message, { err: true });
    }
  }

  /** `what`: `{ url?, file? }` (a file of L-Shelf's catalog has no link yet); `place`: where the file is. */
  function button(app, what, label, title, place) {
    const b = el("button", { type: "button", class: "btn small", title, onclick: () => go(app, what.url, what.file, b) }, el("span", { "data-icon": "external" }), el("span", { class: "t" }, label, ...(place ? [el("span", { class: "place" }, place)] : [])));
    return b;
  }

  window.LoreEchoOpen = {
    /** SSE `open`: `{ app, name, url? | file?, title?, choices: [{ title, url? | file?, app?, place? }], more? }`. */
    event(d) {
      const r = row();
      if (!r || !d?.app) return;
      O.offer = d;
      const many = d.choices?.length;
      r.replaceChildren(...(many ? d.choices.map((c) => button(c.app || d.app, c, c.title, c.title, c.place)) : [button(d.app, d, what(d), d.title ? `${d.name}：${d.title}` : d.name)]));
      if (!many) r.firstElementChild.classList.add("primary");   // the one thing to press
      if (d.more) r.append(el("span", { class: "note" }, `還有 ${d.more} 個`));   // not listed: he says it more exactly
      r.hidden = false;
      if (typeof paintIcons === "function") paintIcons(r);
      const hist = document.getElementById("hist");   // the row took room from the history: keep its end in view
      if (hist) hist.scrollTop = hist.scrollHeight;
    },
    /** The `open` part of the next chat body (「好」 opens it; with several to choose from he presses one); clears the row. */
    pending() {
      const o = O.offer;
      pass(o);
      clear();
      return o && !o.choices?.length ? { app: o.app, url: o.url, file: o.file } : undefined;
    },
    /** His 「好」 opened it: that offer was not let pass. */
    opened(d) { O.passed = O.passed.filter((k) => !k.startsWith(`${d.app}:`)); },
    /** The offers he let pass in this conversation (`"<app>:<doing>"`), for the chat body. */
    asked: () => O.passed.slice(-20),
    /** 新對話: they may be made again. */
    fresh() { O.passed = []; clear(); },
    clear,
  };
})();
