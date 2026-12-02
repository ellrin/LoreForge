// hero: Spatial Telemetry Stage — clean orbital reticle + blueprint/map artwork +
// glowing target nodes + angled leader lines + HUD callouts (zero decorative filler text).
ChronBlocks.add("hero", {
  async render(el, block, ctx) {
    const { esc, pctText, stateText } = ChronBlocks.util;
    const lay = ctx.layout;
    const box = document.createElement("div");
    box.className = "hero";

    const ret = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    ret.setAttribute("class", "hero-reticle");
    ret.setAttribute("aria-hidden", "true");
    box.append(ret);

    let svgText = lay.hero_svg || null;
    const isSvg = svgText || (lay.meta && lay.meta.hero && lay.meta.hero.format === "svg");
    if (!svgText && isSvg && lay.hero_url) svgText = await ctx.api.heroSvg(lay.hero_url);
    let svgEl = null;
    if (svgText) {
      const pic = document.createElement("div");
      pic.className = "pic";
      pic.style.color = "var(--accent-2-text)";
      pic.innerHTML = svgText;
      svgEl = pic.querySelector("svg");
      if (svgEl) {
        svgEl.setAttribute("width", "100%");
        svgEl.setAttribute("height", "100%");
        svgEl.setAttribute("preserveAspectRatio", "xMidYMid meet");
      }
      box.append(pic);
    } else if (lay.hero_url) {
      const img = new Image();
      img.src = lay.hero_url;
      img.alt = "";
      box.append(img);
    }

    const byM = Object.fromEntries(ctx.progress.map((r) => [r.milestone, r]));
    const over = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    over.setAttribute("class", "over");
    box.append(over);
    el.append(box);

    const drawReticle = (W, H) => {
      const cx = W / 2, cy = H / 2, R = Math.min(W * 0.34, H * 0.45);
      ret.setAttribute("viewBox", `0 0 ${W} ${H}`);
      ret.innerHTML = `
        <line class="r-axis" x1="${cx - R * 1.25}" y1="${cy}" x2="${cx + R * 1.25}" y2="${cy}"/>
        <line class="r-axis" x1="${cx}" y1="${cy - R * 1.1}" x2="${cx}" y2="${cy + R * 1.1}"/>
        <circle class="r-ring" cx="${cx}" cy="${cy}" r="${R * 0.64}"/>
        <circle class="r-dash" cx="${cx}" cy="${cy}" r="${R * 0.96}"/>
      `;
    };

    const place = () => {
      over.innerHTML = "";
      box.querySelectorAll(".callout, .hnode").forEach((c) => c.remove());
      const W = box.clientWidth, H = box.clientHeight;
      if (!W || !H) return;
      drawReticle(W, H);

      const picBox = box.querySelector(".pic") || box.querySelector("img");
      const pw = picBox ? picBox.clientWidth : W;
      const ph = picBox ? picBox.clientHeight : H;
      const pLeft = picBox ? picBox.offsetLeft : 0;
      const pTop = picBox ? picBox.offsetTop : 0;
      const s = Math.min(pw, ph) / 1000;
      const ox = pLeft + (pw - 1000 * s) / 2;
      const oy = pTop + (ph - 1000 * s) / 2;

      const vb = svgEl && svgEl.viewBox && svgEl.viewBox.baseVal;
      const placed = (lay.anchors || []).map((a) => {
        if ((a.x || a.y) || !svgEl || !vb || !vb.width) return a;
        const g = svgEl.querySelector(`[id="part-${CSS.escape(a.part)}"]`) || svgEl.querySelector(`[id="${CSS.escape(a.part)}"]`);
        if (!g || !g.getBBox) return a;
        const bb = g.getBBox();
        const side = Math.max(vb.width, vb.height);
        const padX = (side - vb.width) / 2, padY = (side - vb.height) / 2;
        return {
          ...a,
          x: Math.round(((bb.x + bb.width / 2 - vb.x + padX) / side) * 1000),
          y: Math.round(((bb.y + bb.height / 2 - vb.y + padY) / side) * 1000),
        };
      });

      const anchors = placed.filter((a) => byM[a.milestone] && (a.x || a.y));
      const left = anchors.filter((a) => (a.side ? a.side === "left" : a.x < 500)).sort((a, b) => a.y - b.y);
      const right = anchors.filter((a) => (a.side ? a.side === "right" : a.x >= 500)).sort((a, b) => a.y - b.y);
      const callW = W <= 900 ? 132 : W <= 1080 ? 170 : 198;

      const focusPart = (part, path, node, card, on) => {
        box.classList.toggle("focusing", on);
        path.classList.toggle("lit", on);
        node.classList.toggle("lit", on);
        card.classList.toggle("lit", on);
        if (svgEl && part) {
          const g = svgEl.querySelector(`[id="part-${CSS.escape(part)}"]`) || svgEl.querySelector(`[id="${CSS.escape(part)}"]`);
          if (g) g.classList.toggle("lit", on);
        }
      };

      const laySide = (list, side) => list.forEach((a, i) => {
        const r = byM[a.milestone], v = r.value;
        const px = ox + a.x * s, py = oy + a.y * s;
        const cy = H * (i + 1) / (list.length + 1);
        const anchorEdge = side === "left" ? callW + 6 : W - callW - 6;
        const dx = Math.min(44, Math.abs(px - anchorEdge) * 0.45);
        const elbow = side === "left" ? Math.max(anchorEdge + 12, px - dx) : Math.min(anchorEdge - 12, px + dx);
        const stCls = v.state === "overdue" ? "overdue" : v.state === "behind" ? "behind" : (v.state === "done" || v.pct >= 100) ? "done" : "";

        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        path.setAttribute("class", "lead");
        path.setAttribute("d", `M${px.toFixed(1)},${py.toFixed(1)} L${elbow.toFixed(1)},${cy.toFixed(1)} L${anchorEdge.toFixed(1)},${cy.toFixed(1)}`);
        over.append(path);

        const node = document.createElement("div");
        node.className = "hnode " + stCls;
        node.style.left = px + "px";
        node.style.top = py + "px";
        node.title = `${r.title} · ${pctText(v)}`;
        box.append(node);

        const c = document.createElement("div");
        c.className = `callout ${side} ${stCls}`;
        c.style.top = cy + "px";
        c.style[side] = "0px";
        const detail = v.detail || (v.state ? stateText[v.state] : "");
        c.innerHTML = `<div class="c-top"><span class="t">${esc(r.title)}</span><span class="pct">${pctText(v)}</span></div>
          ${detail ? `<div class="c-sub">${esc(detail)}</div>` : ""}
          <div class="bar ${stCls}"><i style="width:${Math.max(0, Math.min(100, v.pct || 0))}%"></i></div>`;

        const openMs = () => ctx.open("timeline", { milestone: a.milestone });
        c.onclick = openMs;
        node.onclick = openMs;
        c.onmouseenter = () => focusPart(a.part, path, node, c, true);
        c.onmouseleave = () => focusPart(a.part, path, node, c, false);
        node.onmouseenter = () => focusPart(a.part, path, node, c, true);
        node.onmouseleave = () => focusPart(a.part, path, node, c, false);
        box.append(c);
      });

      laySide(left, "left");
      laySide(right, "right");
    };

    new ResizeObserver(place).observe(box);
  },
});
