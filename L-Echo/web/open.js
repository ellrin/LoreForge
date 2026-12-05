// Opening another Lore app (server: open.rs). SSE `open` (L-Echo's reply asks whether to open it)
// → under the line one 「開啟」 button, or one button per document when several fit. 「好」 as his
// next message opens it too: the offer goes back with that message (`open` of the chat body).
// Any new message, 新對話 or the opening itself takes the row away.
(() => {
  const O = { offer: null, row: null };

  function el(tag, attrs = {}, ...kids) {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs)) {
      if (k.startsWith("on")) e.addEventListener(k.slice(2), v); else e.setAttribute(k, v);
    }
    e.append(...kids);
    return e;
  }

  function row() {
    if (O.row?.isConnected) return O.row;
    const line = document.getElementById("line");
    if (!line) return null;
    O.row = el("div", { class: "opens", id: "opens", hidden: "" });
    line.after(O.row);
    return O.row;
  }

  function clear() {
    O.offer = null;
    if (O.row?.isConnected) { O.row.replaceChildren(); O.row.hidden = true; }
  }

  async function go(app, url, btn) {
    btn.disabled = true;
    try {
      const r = await fetch("/api/open", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ app, url: url || undefined }) });
      const d = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(d.error || `${r.status}`);
      clear();
      window.LoreEcho?.say(`${d.name} 開了。`);
    } catch (e) {
      btn.disabled = false;
      LoreShell.toast(e.message, { err: true });
    }
  }

  function button(app, url, label, title) {
    const b = el("button", { type: "button", class: "btn small", title, onclick: () => go(app, url, b) }, el("span", { "data-icon": "external" }), el("span", { class: "t" }, label));
    return b;
  }

  window.LoreEchoOpen = {
    /** SSE `open`: `{ app, name, url?, title?, choices: [{ title, url }] }`. */
    event(d) {
      const r = row();
      if (!r || !d?.app) return;
      O.offer = d;
      const many = d.choices?.length;
      r.replaceChildren(...(many ? d.choices.map((c) => button(d.app, c.url, c.title, c.title)) : [button(d.app, d.url, "開啟", d.title ? `${d.name}：${d.title}` : d.name)]));
      if (d.more) r.append(el("span", { class: "note" }, `還有 ${d.more} 個`));   // not listed: he says it more exactly
      r.hidden = false;
      if (typeof paintIcons === "function") paintIcons(r);
      const hist = document.getElementById("hist");   // the row took room from the history: keep its end in view
      if (hist) hist.scrollTop = hist.scrollHeight;
    },
    /** The `open` part of the next chat body (「好」 opens it; with several to choose from he presses one); clears the row. */
    pending() {
      const o = O.offer;
      clear();
      return o && !o.choices?.length ? { app: o.app, url: o.url } : undefined;
    },
    clear,
  };
})();
