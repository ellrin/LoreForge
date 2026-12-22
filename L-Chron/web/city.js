// The same camera projects the ground, buildings and callout anchors.
// The camera turns around the vertical axis. Letters always face the reader.
window.ChronCity = (function () {
  const turn = Math.PI * 2;
  const lots = [[-80,-80],[0,-80],[80,-80],[-80,0],[0,0],[80,0],[-80,80],[0,80]];

  function buildings(rows) {
    // Stable scenery, generated once. Keep streets and the eight project lots clear.
    const blocks = [];
    const occupied = rows.length === 1 ? [[0,0]] : lots.slice(0,rows.length);
    let seed = 132;
    const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
    for (let u = -140; u <= 140; u += 20) {
      for (let v = -140; v <= 140; v += 20) {
        if (Math.abs(u % 80) === 40 || Math.abs(v % 80) === 40 ||
            occupied.some(([x,y]) => Math.abs(x-u) < 25 && Math.abs(y-v) < 25) || random() < .18) continue;
        // A small portfolio leaves more of the street grid visible.
        // Keep context low and dim so only project towers have labels.
        const near = Math.max(0,1-Math.hypot(u,v)/160);
        const h = 5 + random() ** 2 * (30 + near*40);
        blocks.push({ u, v, h, w: 7 + random() * 8 });
      }
    }
    rows.forEach((row, i) => {
      const [u,v] = occupied[i];
      const activityOnly = row.pct == null && !row.incomplete && row.days != null;
      const h = activityOnly ? row.days * 152 / 7 : Math.min(100, Math.max(0, row.pct ?? 0)) * 1.52;
      const windows = [];
      for (let z = 4; z < h; z += 4) if (random() > .25) windows.push([z, random() * .72]);
      blocks.push({ u, v, h, w: rows.length===1 ? 46 : 32, row, windows, activityOnly });
    });
    return blocks;
  }

  function mount(canvas, rows, state, open, preview = () => {}) {
    const c = canvas.getContext("2d");
    const motion = matchMedia("(prefers-reduced-motion: reduce)");
    const blocks = buildings(rows);
    let theme, frame, last = 0, visible = false, hover = false, destroyed = false;
    let focus = null, targets = [], surfaces = [];
    const color = (s, a) => s + Math.round(a * 255).toString(16).padStart(2, "0");

    function palette() {
      const style = getComputedStyle(canvas);
      const token = key => style.getPropertyValue("--" + key).trim();
      theme = { ice: token("accent-2-text"), urgent: token("accent-text"), study: token("accent-3-text"),
        bg: token("bg"), text: token("text") };
      paint();
    }
    function resize() {
      const ratio = Math.min(2, window.devicePixelRatio || 1);
      canvas.width = Math.round(canvas.clientWidth * ratio);
      canvas.height = Math.round(canvas.clientHeight * ratio);
      paint();
    }
    function path(pts, stroke, width = 1, fill) {
      c.beginPath();
      for (let i = 0; i < pts.length; i++) {
        const [x,y] = pts[i];
        if (i) c.lineTo(x, y); else c.moveTo(x, y);
      }
      if (fill) { c.closePath(); c.fillStyle = fill; c.fill(); }
      if (stroke) { c.strokeStyle = stroke; c.lineWidth = width; c.stroke(); }
    }
    function paint() {
      if (!theme || !canvas.width || !canvas.height || destroyed) return;
      const { ice, bg, text } = theme;
      const W = canvas.width, H = canvas.height, k = Math.min(W / 496, H / 354);
      c.setTransform(1,0,0,1,0,0);
      c.clearRect(0,0,W,H);
      c.setTransform(k,0,0,k,W/2,H/2 + 47*k);
      const a = state.angle, co = Math.cos(a), si = Math.sin(a);
      const project = (u,v,z=0) => [co*u - si*v, .46*(si*u + co*v) - z];
      const ring = (r,z) => [[-r,-r],[r,-r],[r,r],[-r,r],[-r,-r]].map(p=>project(...p,z));
      for (let i=-160; i<=160; i+=10) {
        const tint = color(ice, i%40 ? .105 : .28);
        path([project(i,-160),project(i,160)],tint,.62);
        path([project(-160,i),project(160,i)],tint,.62);
      }
      for (const z of [0,-5,-11,-17]) path(ring(160,z),color(ice,z ? .29 : .83),.85);
      if (rows.length === 1) {
        const col = theme[rows[0].tone];
        for (const r of [42,48,57]) {
          c.beginPath();
          c.ellipse(0,0,r,.46*r,0,0,turn);
          c.strokeStyle = color(col,r===48?.76:.35);
          c.lineWidth = r===48?1.5:.7;
          c.stroke();
        }
      }
      const labels = [];
      surfaces = [];
      const order = blocks.map(b=>({ b, floor: project(b.u,b.v)[1] })).sort((p,q)=>p.floor-q.floor);
      for (const { b } of order) {
        const { u,v,h,w,row } = b, r = w/2;
        const col = row ? theme[row.tone] : ice;
        const pts = [[u-r,v-r],[u+r,v-r],[u+r,v+r],[u-r,v+r]];
        const bottom = pts.map(p=>project(...p)), roof = pts.map(p=>project(...p,h));
        // Keep the visible faces in paint order for picking, including overlaps.
        const faces = [roof];
        // Only the two faces directed toward the camera are visible.
        for (const i of [si > 0 ? 1 : 3, co > 0 ? 2 : 0]) {
          const j = (i+1)%4;
          const face = [bottom[i],bottom[j],roof[j],roof[i]];
          if (row) faces.push(face);
          if (b.activityOnly) {
            path(face, color(col,.92), .9, color(col,.055));
            const [x,y] = bottom[i], [X,Y] = bottom[j];
            for (let band=1;band<row.days;band++) {
              const z = band*152/7;
              path([[x,y-z],[X,Y-z]],color(col,.72),.8);
            }
            continue;
          }
          path(face,null,0,bg);
          path(face,color(col,row ? .76 : .25),.65,color(col,(i%2 ? .11 : .24)*(row ? 1 : .25)));
          if (!row) {
            const [x,y] = bottom[i], [X,Y] = bottom[j];
            if (h>16) {
              c.beginPath();
              for (let z=4; z<h; z+=5) {
                c.moveTo(x+(X-x)*.22,y+(Y-y)*.22-z); c.lineTo(X,Y-z);
              }
              c.strokeStyle = color(col,.19); c.lineWidth=.55; c.stroke();
            }
            continue;
          }
          const [x,y] = bottom[i], [X,Y] = bottom[j];
          c.beginPath();
          for (const [z,m] of b.windows) {
            c.moveTo(x+(X-x)*m,y+(Y-y)*m-z); c.lineTo(X,Y-z);
          }
          c.strokeStyle = color(col,.48); c.lineWidth = .63; c.stroke();
        }
        path(roof,color(col,row ? 1 : .34),.84,color(col,row ? .4 : .1));
        if (row) {
          const [x,y] = project(u,v,h);
          surfaces.push({ faces, row });
          if (focus === row.id) {
            for (const face of faces) path(face,text,1.25,color(col,.15));
            // A floating wireframe crown remains visible behind nearer towers.
            for (const z of [5,9]) path(pts.map(p=>project(...p,h+z)),color(col,z===5?.88:.52),1.15);
          }
          labels.push({ x,y,row,col });
        }
      }
      targets = [];
      const slots = [];
      const font = Math.max(10, Math.min(17, 12 * W / canvas.clientWidth / k));
      c.font = "600 " + font + "px Menlo, monospace";
      c.textAlign = "center";
      for (const { x,y,row,col } of labels.sort((a,b)=>a.y-b.y)) {
        const selected = focus === row.id;
        const half = c.measureText(row.code).width/2+4;
        const top = -H/(2*k)-47+font+4;
        let X = x, Y = Math.max(top, y-27);
        for (let n=0; n<24 && slots.some(s=>Math.abs(s.x-X)<half+s.half && Math.abs(s.y-Y)<font+5); n++) {
          if (Y-font-6>top) Y -= font+6;
          else X += x > 0 ? -half*2-6 : half*2+6;
        }
        slots.push({ x:X,y:Y,half });
        path([[x,y],[x,y-6],[X,Y+6]],col,selected ? 1.7 : .8);
        c.shadowColor = col; c.shadowBlur = selected ? 17 : 8;
        c.beginPath(); c.arc(X,Y+6,2.8,0,turn); c.fillStyle = col; c.fill(); c.shadowBlur=0;
        c.fillStyle = color(bg,.86); c.fillRect(X-half,Y-font,half*2,font+2);
        c.fillStyle = selected ? text : col;
        c.fillText(row.code,X,Y);
        targets.push({ row, x:X, y:Y-font/2, half });
      }
    }

    function hit(e) {
      const box = canvas.getBoundingClientRect();
      // Invert the exact transform used for the last paint. The CSS box can
      // resize a frame before ResizeObserver updates the backing pixels.
      const W = canvas.width, H = canvas.height, k = Math.min(W/496, H/354);
      if (!k || !box.width || !box.height) return;
      const x = ((e.clientX-box.left)/box.width-.5)*W/k;
      const y = ((e.clientY-box.top)/box.height-.5)*H/k-47;
      const tag = targets.find(t => Math.abs(x-t.x)<=t.half && Math.abs(y-t.y)<=12);
      if (tag) return tag.row;
      // A bounding box also contains empty corners of a rotated tower.
      const contains = face => {
        let sign = 0;
        for (let i=0;i<face.length;i++) {
          const [a,b]=face[i], [u,v]=face[(i+1)%face.length];
          const d=(u-a)*(y-b)-(v-b)*(x-a);
          if (Math.abs(d)<1e-7) continue;
          if (sign && Math.sign(d)!==sign) return false;
          sign=Math.sign(d);
        }
        return sign !== 0;
      };
      for (let i=surfaces.length-1;i>=0;i--) {
        if (surfaces[i].faces.some(contains)) return surfaces[i].row;
      }
    }
    function tick(now) {
      if (!last || now-last >= 1000/24) {
        if (last) state.angle = (state.angle + Math.min(100, now-last)*turn/90000) % turn;
        last = now;
        paint();
      }
      frame = requestAnimationFrame(tick);
    }
    function sync() {
      cancelAnimationFrame(frame);
      last = 0;
      if (visible && !hover && !document.hidden && !motion.matches && !state.paused && !destroyed) frame = requestAnimationFrame(tick);
    }
    const size = new ResizeObserver(resize);
    const visibility = new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; sync(); });
    size.observe(canvas); visibility.observe(canvas);
    canvas.onpointerenter = () => { hover = true; sync(); };
    canvas.onpointerleave = () => {
      hover = false; focus=null; canvas.title=""; canvas.style.cursor="";
      preview(null); paint(); sync();
    };
    canvas.onpointermove = e => {
      const item = hit(e);
      if ((item?.id ?? null) === focus) return;
      focus = item?.id ?? null;
      preview(item ?? null);
      canvas.title = item ? item.name : "";
      canvas.style.cursor = item ? "pointer" : "";
      paint();
    };
    canvas.onclick = e => { const item=hit(e); if (item) open(item.id); };
    document.addEventListener("visibilitychange",sync);
    document.addEventListener("lore-theme",palette);
    motion.addEventListener("change",sync);
    palette();
    return {
      sync,
      highlight(id) { focus = id; paint(); },
      destroy() {
        destroyed = true; sync(); size.disconnect(); visibility.disconnect();
        document.removeEventListener("visibilitychange",sync);
        document.removeEventListener("lore-theme",palette);
        motion.removeEventListener("change",sync);
      }
    };
  }
  return { mount };
})();
