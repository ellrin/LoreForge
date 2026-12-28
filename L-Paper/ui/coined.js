// Coined compounds the author has not kept yet, marked wherever he reads them (公版, 骨架, the
// page). A click: keep the word for this paper, or edit the text.
(() => {
  "use strict";
  const AREAS = "#paper, .sk-text, .rc-card, .rc-entry";
  const SKIP = ".math, .katex, .cite, .ref, code, textarea, input, mark.coined";
  let words = [], name = null, asked = 0, timer = 0, menu = null;
  const url = () => `/api/papers/${encodeURIComponent(name)}/coined`;

  function mark() {
    for (const area of document.querySelectorAll(AREAS)) {
      const walk = document.createTreeWalker(area, NodeFilter.SHOW_TEXT, {
        acceptNode: (n) => (n.parentElement.closest(SKIP) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
      });
      const nodes = [];
      for (let n; (n = walk.nextNode());) nodes.push(n);
      for (let node of nodes) {
        for (;;) {
          const hit = words.map((w) => [node.data.indexOf(w), w]).filter(([at]) => at >= 0).sort((a, b) => a[0] - b[0])[0];
          if (!hit) break;
          const mid = node.splitText(hit[0]), rest = mid.splitText(hit[1].length);
          const m = document.createElement("mark");
          m.className = "coined";
          m.title = "自造複合詞";
          m.textContent = mid.data;
          mid.replaceWith(m);
          node = rest;
        }
      }
    }
  }

  const unmark = (word) => document.querySelectorAll("mark.coined").forEach((m) => {
    if (word === null || m.textContent === word) { const p = m.parentNode; m.replaceWith(m.textContent); p.normalize(); }
  });

  async function refresh() {
    const now = typeof state !== "undefined" ? state.paper?.name ?? null : null;
    if (now !== name) { name = now; words = []; asked = 0; unmark(null); }
    if (!name) return;
    if (Date.now() - asked > 3000) {
      asked = Date.now();
      try { words = (await api(url())).words ?? []; } catch { return; }
      document.querySelectorAll("mark.coined").forEach((m) => { if (!words.includes(m.textContent)) unmark(m.textContent); });
    }
    if (words.length) mark();
  }
  const later = () => { clearTimeout(timer); timer = setTimeout(refresh, 400); };

  const close = () => { menu?.remove(); menu = null; };
  function open(m) {
    close();
    menu = document.createElement("div");
    menu.className = "coined-menu";
    const button = (label, run) => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = label;
      b.onclick = run;
      menu.append(b);
    };
    button("保留", async () => {
      const word = m.textContent;
      close();
      await api(url(), { word });
      words = words.filter((w) => w !== word);
      unmark(word);
    });
    // the text's own editor opens as if the mark were plain text
    button("改文字", () => { const p = m.parentElement; close(); p.click(); });
    const at = m.getBoundingClientRect();
    menu.style.left = `${at.left}px`;
    menu.style.top = `${at.bottom + 4}px`;
    document.body.append(menu);
  }
  document.addEventListener("click", (e) => {
    const m = e.target.closest?.("mark.coined");
    if (m) { e.preventDefault(); e.stopPropagation(); open(m); }
    else if (menu && !menu.contains(e.target)) close();
  }, true);
  new MutationObserver((list) => {
    // marking changes the page too: only other changes ask for another pass
    if (list.some((x) => ![...x.addedNodes].every((n) => n.nodeName === "MARK" || n.nodeType === 3))) later();
  }).observe(document.body, { childList: true, subtree: true });
  later();
})();
