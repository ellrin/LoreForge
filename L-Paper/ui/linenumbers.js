// Manuscript line numbers in the left margin of #paper (toggle in status bar).
// Uses Range.getClientRects() on rendered text nodes so wrapped lines, KaTeX
// inline math, and zoom levels all align with the actual visual lines.
const PCLineNumbers = (() => {
  const KEY = "pc.lineNumbers";
  let on = false;
  let raf = 0;
  let ro = null;
  let lastCount = 0;

  const saved = () => {
    try { return JSON.parse(localStorage.getItem(KEY)) === true; }
    catch { return false; }
  };
  on = saved();

  const paper = () => document.getElementById("paper");

  function isHiddenText(node) {
    const p = node.parentElement;
    if (!p) return true;
    return !!p.closest(".katex-mathml, .sr-only, .paper-linenos, script, style");
  }

  /** Unscaled CSS offsetTop of `el` relative to `#paper` (immune to WebKit CSS `zoom` quirks). */
  function offsetTopIn(el, root) {
    let top = 0;
    let cur = el;
    while (cur && cur !== root) {
      top += cur.offsetTop;
      cur = cur.offsetParent;
    }
    return top;
  }

  /** Visual line tops (in #paper's unscaled CSS coordinates) for one element. */
  function blockLines(el, root) {
    const baseTop = offsetTopIn(el, root);
    const elH = el.offsetHeight || 0;
    const elRect = el.getBoundingClientRect();
    // Empirically measure the exact coordinate scale between getBoundingClientRect() and CSS
    // layout px on this engine (handles Safari/WKWebView CSS `zoom` differences without drift).
    const scale = elH > 2 && elRect.height > 2 ? elRect.height / elH : (window.PCZoom?.get?.() || 1);
    const tops = [];
    const tol = 5 * scale;
    const pushTop = (rawTop) => {
      if (tops.length && Math.abs(rawTop - tops[tops.length - 1]) < tol) return;
      tops.push(rawTop);
    };

    const ta = el.querySelector(":scope > textarea");
    if (ta) {
      const r = ta.getBoundingClientRect();
      const cs = getComputedStyle(ta);
      const lh = parseFloat(cs.lineHeight) || 24;
      const pt = parseFloat(cs.paddingTop) || 0;
      const count = Math.max(1, Math.round((ta.scrollHeight - pt * 2) / lh));
      const taBase = offsetTopIn(ta, root);
      for (let i = 0; i < count; i++) {
        tops.push(Math.round(taBase + pt + i * lh));
      }
      return tops;
    }

    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    let node;
    while ((node = walker.nextNode())) {
      if (!node.nodeValue || !node.nodeValue.trim() || isHiddenText(node)) continue;
      range.selectNodeContents(node);
      const rects = range.getClientRects();
      for (let i = 0; i < rects.length; i++) {
        const r = rects[i];
        if (r.width < 0.5 || r.height < 0.5) continue;
        pushTop(r.top);
      }
    }
    range.detach?.();
    return tops.map((t) => {
      const rel = Math.max(0, Math.min(elH, (t - elRect.top) / scale));
      return Math.round(baseTop + rel);
    });
  }

  function draw() {
    raf = 0;
    const p = paper();
    if (!p) return;
    let gutter = p.querySelector(":scope > .paper-linenos");
    if (!on || typeof state === "undefined" || !state.paper) {
      p.classList.remove("has-linenos");
      gutter?.remove();
      lastCount = 0;
      syncButton();
      return;
    }
    p.classList.add("has-linenos");
    if (!gutter) {
      gutter = document.createElement("div");
      gutter.className = "paper-linenos";
      gutter.setAttribute("aria-hidden", "true");
      p.prepend(gutter);
    }
    const frag = document.createDocumentFragment();
    let n = 0;
    const blocks = p.querySelectorAll(":scope > h2, :scope > .para:not(.comment-only):not(.add-para)");
    for (const el of blocks) {
      if (el.classList.contains("display") && !el.querySelector(":scope > textarea")) continue;
      const ys = blockLines(el, p);
      for (const y of ys) {
        n += 1;
        const s = document.createElement("span");
        s.className = "lineno";
        s.style.top = `${y}px`;
        s.textContent = String(n);
        frag.append(s);
      }
    }
    gutter.replaceChildren(frag);
    lastCount = n;
    syncButton();
  }

  function schedule() {
    if (!on) {
      const p = paper();
      p?.classList.remove("has-linenos");
      p?.querySelector(":scope > .paper-linenos")?.remove();
      return;
    }
    if (raf) cancelAnimationFrame(raf);
    raf = requestAnimationFrame(draw);
  }

  function syncButton() {
    const b = document.querySelector("#statusbar .lineno-btn");
    if (!b) return;
    b.setAttribute("aria-pressed", String(on));
    b.classList.toggle("on", on);
    b.textContent = on && lastCount ? `行號 · ${lastCount}` : "行號";
    b.title = on ? `隱藏紙面行號（目前共 ${lastCount} 行）` : "顯示紙面行號";
  }

  function set(next) {
    on = !!next;
    try { store?.set?.(KEY, on); } catch {}
    try { localStorage.setItem(KEY, JSON.stringify(on)); } catch {}
    syncButton();
    if (on) schedule(); else draw();
  }

  function toggle() { set(!on); }

  function restore() {
    on = saved();
    syncButton();
    if (on) schedule(); else draw();
  }

  function control() {
    const b = document.createElement("button");
    b.type = "button";
    b.className = `lineno-btn${on ? " on" : ""}`;
    b.setAttribute("aria-pressed", String(on));
    b.textContent = on && lastCount ? `行號 · ${lastCount}` : "行號";
    b.title = on ? `隱藏紙面行號（目前共 ${lastCount} 行）` : "顯示紙面行號";
    b.onclick = toggle;
    return b;
  }

  function init() {
    const p = paper();
    if (p && !ro && typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(() => { if (on) schedule(); });
      ro.observe(p);
    }
    document.fonts?.ready?.then(() => { if (on) schedule(); });
    window.addEventListener("resize", () => { if (on) schedule(); });
  }

  return { init, control, schedule, toggle, set, restore, isOn: () => on };
})();
window.PCLineNumbers = PCLineNumbers;
