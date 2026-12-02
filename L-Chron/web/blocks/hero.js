// hero: the generated picture + anchors with leader lines to callouts (docs/l-chron.md §8.2).
// Numbers are drawn here, live, never baked into the picture. Clicking a callout opens that
// milestone's timeline.
ChronBlocks.add("hero", {
  async render(el, block, ctx) {
    const { esc, pctText } = ChronBlocks.util;
    const lay = ctx.layout;
    const box = document.createElement("div");
    box.className = "hero";
    // An SVG (demo, or the server's sanitized fallback) is put in the page so its
    // `<g id="part-<name>">` groups can place anchors that have no position (x = y = 0).
    let svgText = lay.hero_svg || null;
    const isSvg = svgText || (lay.meta && lay.meta.hero && lay.meta.hero.format === "svg");
    if (!svgText && isSvg && lay.hero_url) svgText = await ctx.api.heroSvg(lay.hero_url);
    let svgEl = null;
    if (svgText) {
      const pic = document.createElement("div"); pic.className = "pic"; pic.style.color = "var(--muted)"; pic.innerHTML = svgText;
      svgEl = pic.querySelector("svg");
      if (svgEl) { svgEl.setAttribute("width", "100%"); svgEl.setAttribute("height", "100%"); svgEl.setAttribute("preserveAspectRatio", "xMidYMid meet"); }
      box.append(pic);
    } else if (lay.hero_url) { const img = new Image(); img.src = lay.hero_url; img.alt = ""; box.append(img); }
    const byM = Object.fromEntries(ctx.progress.map((r) => [r.milestone, r]));
    const over = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    over.setAttribute("class", "over");
    box.append(over);
    el.append(box);
    // The picture keeps its aspect (contain): map 0–1000 picture coords into the box.
    const place = () => {
      over.innerHTML = "";
      box.querySelectorAll(".callout").forEach((c) => c.remove());
      const W = box.clientWidth, H = box.clientHeight, s = Math.min(W, H) / 1000;
      const ox = (W - 1000 * s) / 2, oy = (H - 1000 * s) / 2;
      // Anchors without a position: the centre of the part's group, in 0–1000 of the picture.
      const vb = svgEl && svgEl.viewBox && svgEl.viewBox.baseVal;
      const placed = (lay.anchors || []).map((a) => {
        if ((a.x || a.y) || !svgEl || !vb || !vb.width) return a;
        const g = svgEl.querySelector(`[id="part-${CSS.escape(a.part)}"]`) || svgEl.querySelector(`[id="${CSS.escape(a.part)}"]`);
        if (!g || !g.getBBox) return a;
        const bb = g.getBBox();
        const side = Math.max(vb.width, vb.height);
        const padX = (side - vb.width) / 2, padY = (side - vb.height) / 2;
        return { ...a, x: Math.round(((bb.x + bb.width / 2 - vb.x + padX) / side) * 1000), y: Math.round(((bb.y + bb.height / 2 - vb.y + padY) / side) * 1000) };
      });
      const anchors = placed.filter((a) => byM[a.milestone] && (a.x || a.y));
      const left = anchors.filter((a) => a.x < 500).sort((a, b) => a.y - b.y);
      const right = anchors.filter((a) => a.x >= 500).sort((a, b) => a.y - b.y);
      const lay1 = (list, side) => list.forEach((a, i) => {
        const r = byM[a.milestone], v = r.value;
        const px = ox + a.x * s, py = oy + a.y * s;
        const cy = H * (i + 1) / (list.length + 1);
        const cx = side === "left" ? 8 : W - 8;
        const elbow = side === "left" ? Math.max(px - 60, 150) : Math.min(px + 60, W - 150);
        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        path.setAttribute("class", "lead");
        path.setAttribute("d", `M${px},${py} L${elbow},${cy} L${side === "left" ? 140 : W - 140},${cy}`);
        over.append(path);
        const dot = document.createElementNS("http://www.w3.org/2000/svg", "circle");
        dot.setAttribute("class", "dot"); dot.setAttribute("cx", px); dot.setAttribute("cy", py); dot.setAttribute("r", 4.5);
        over.append(dot);
        const c = document.createElement("div");
        c.className = "callout " + (v.state || "");
        c.style.top = cy + "px";
        c.style[side] = "0px";
        c.style.width = "132px";
        const cls = v.state === "behind" ? "behind" : v.state === "done" || v.pct >= 100 ? "done" : "";
        c.innerHTML = `<span class="t">${esc(r.title)}</span><span class="pct">${pctText(v)}</span><div class="bar ${cls}"><i style="width:${v.pct}%"></i></div>`;
        c.onclick = () => ctx.open("timeline", { milestone: a.milestone });
        box.append(c);
        void cx;
      });
      lay1(left, "left"); lay1(right, "right");
    };
    new ResizeObserver(place).observe(box);
    const note = document.createElement("div");
    note.className = "note";
    note.textContent = ChronApi.isDemo() ? "示意圖：實際由模型生成" : "";
    box.append(note);
  },
});
