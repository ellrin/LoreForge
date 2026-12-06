// The meeting room's drawing (docs/l-council.md §6): the table, the seats, the two screens, the box.
// No state of the meeting lives here: `Room.render(view)` draws what it is given, and the gestures
// call back (`on.pick`, `on.say`, …). The view is plain data:
//   seats:   [{ id, name, kind, picture?, speaking, hand?, status?: { link, label, asking } }]
//   speech:  { name, text, notice? }            what the box shows
//   main:    { paper: { key, sections: [{ file, title, blocks: [{ text, kind, caption, picture? }] }] },
//              goto?: { n, file, index, tell } }   the whole paper, scrolled (`goto`: go to a block once per `n`)
//            | { record: { topic, items: [{ at, text }], files: [{ id, title }], read(file) } }
//                                                a meeting without a document: its 議題, then the scribe's record
//            | { head: [bold, rest…], text, ask?: { label, run } } | null   (`ask`: a line and its one action)
//   second:  { head, text, plain?, sources?, actions?: [{ label, primary, run }], why? } | null
(function () {
  "use strict";
  const NS = "http://www.w3.org/2000/svg";
  const KIND_ICON = { scribe: "notebook", search: "search", expert: "seatExpert", user: "seatUser", echo: "seatEcho" };
  const rad = (d) => (d * Math.PI) / 180;
  const el = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

  // icons the shared set lacks (same style: 24 grid, line only); they move into commons/ui/icons.js once chosen
  if (typeof ICONS !== "undefined") {
    for (const [k, v] of Object.entries({
      seatExpert: '<path d="M2 9.5 12 5l10 4.5-10 4.5z"/><path d="M6 11.5V16c2.5 2.7 9.5 2.7 12 0v-4.5"/><path d="M22 9.5V15"/>',
      seatUser: '<circle cx="9" cy="8" r="3.5"/><path d="M2.5 20a6.5 6.5 0 0 1 13 0"/><path d="M17.5 8H22M17.5 12H22M19 16h3"/>',
      seatEcho: '<rect x="5" y="8" width="14" height="11" rx="3"/><path d="M12 4.5V8M9.5 13v2M14.5 13v2"/><circle cx="12" cy="3.5" r="1"/>',
    })) if (!ICONS[k]) ICONS[k] = v;
  }

  function mount(stage, on) {
    stage.innerHTML = `
      <svg id="scene" aria-hidden="true"></svg>
      <section class="screen" id="main" aria-label="投影" hidden><header></header><div class="sheet"></div><div class="secs" role="menu" hidden></div></section>
      <section class="screen" id="second" aria-label="第二螢幕" hidden><header></header><div class="sheet"></div><footer hidden></footer></section>
      <div id="seats"></div>
      <section class="box" id="box" aria-label="發言">
        <span class="nametag"></span>
        <div class="line" aria-live="polite"></div>
        <button class="ico small say-on" data-icon="speaker" aria-label="出聲" title="出聲" aria-pressed="true"></button>
        <form class="input"><input id="say" autocomplete="off" aria-label="發言" placeholder="發言"><span id="mic"></span><button class="ico" data-icon="send" aria-label="送出" title="送出 ↵"></button></form>
      </section>`;
    const $ = (sel) => stage.querySelector(sel);
    const scene = $("#scene"), seatsEl = $("#seats"), box = $("#box"), line = $(".line"), input = $("#say");
    let view = { seats: [], speech: { name: "", text: "" }, main: null, second: null, aloud: true };
    let stuck = true;   // the speech follows its end until the author scrolls up
    // the paper on the main screen: built once per version of the paper (`key`), never on a redraw
    let doc = null;       // { key, sections } as drawn
    let cur = null;       // 當前段落: { file, index }
    let pinned = false;   // the author picked it: scrolling moves it only once it has left the view
    let went = 0;         // the `goto` already followed
    let mine = 0;         // until when a scroll is the page's own (a restored place, a jump, a new layout)
    let told = "";        // the view last reported
    let settle = 0;
    let wish = null;      // a place just gone to: a picture that loads above it must not push it away
    let rec = "";         // the record of a meeting without a document, as drawn

    const svg = (tag, attrs, cls) => { const n = document.createElementNS(NS, tag); for (const k in attrs) n.setAttribute(k, attrs[k]); if (cls) n.setAttribute("class", cls); scene.append(n); return n; };
    const ell = (cx, cy, rx, ry, cls) => svg("ellipse", { cx, cy, rx, ry }, cls);
    const place = (n, r) => { Object.assign(n.style, { left: r.x + "px", top: r.y + "px", width: r.w + "px", height: r.h + "px", transform: r.t || "", transformOrigin: r.o || "" }); };

    function seatNode(s, x, y, d, showHand) {
      const n = el("div", "seat" + (s.speaking ? " speaking" : "") + (s.hand ? " hand" : ""));
      n.style.left = x + "px"; n.style.top = y + "px"; n.style.setProperty("--d", d + "px");
      const orb = el("button", "orb"); orb.type = "button"; orb.title = s.name; orb.setAttribute("aria-label", s.hand ? `${s.name}：${s.hand}` : s.name);
      if (s.picture) { const img = new Image(); img.alt = ""; img.src = s.picture; img.onerror = () => { img.replaceWith(icon(KIND_ICON[s.kind] || "seatExpert")); }; orb.append(img); }
      else orb.append(icon(KIND_ICON[s.kind] || "seatExpert"));
      orb.onclick = () => on.pick?.(s.id);
      const under = el("div", "under");
      under.append(el("span", "nm", s.name));
      if (s.status) {
        const st = el("span", "st");
        st.append(el("i", s.status.link === "ok" ? "" : s.status.link));
        if (s.status.label) st.append(el("span", "", s.status.label));
        if (s.status.asking) st.append(icon(s.kind === "scribe" ? "pen" : "search"));   // looking something up; the scribe: writing the closing list
        st.title = { ok: "連線正常", slow: "更新變慢", off: "更新失敗" }[s.status.link] || "";
        under.append(st);
      }
      if (s.hand && showHand) { const hl = el("span", "hl", s.hand); hl.title = s.hand; hl.onclick = () => on.pick?.(s.id); under.append(hl); }
      n.append(orb, under);
      seatsEl.append(n);
    }

    function beam(cx, cy, top, sh, half) {
      const d = svg("defs", {});
      d.innerHTML = '<linearGradient id="beam" x1="0" y1="1" x2="0" y2="0"><stop offset="0" style="stop-color:var(--accent-2);stop-opacity:.34"/><stop offset="1" style="stop-color:var(--accent-2);stop-opacity:.03"/></linearGradient>'
        + '<radialGradient id="glow"><stop offset="0" style="stop-color:var(--accent-2);stop-opacity:.5"/><stop offset="1" style="stop-color:var(--accent-2);stop-opacity:0"/></radialGradient>';
      svg("polygon", { points: `${cx - 26},${cy} ${cx + 26},${cy} ${cx + half},${top + sh} ${cx - half},${top + sh}`, fill: "url(#beam)" });
      ell(cx, cy, 90, 22, "").setAttribute("fill", "url(#glow)");
      ell(cx, cy, 26, 7, "core");
    }

    // One computation for a window of W × H with N seats: the two screens share their top and bottom
    // edges; the box shares the screens' outer left and right edges; the seats stand evenly on the far rim.
    function layout(W, H) {
      const main = $("#main"), second = $("#second"), two = !!view.second, seats = view.seats;
      if (W < 900) {
        const m = 14, w = W - 2 * m, sh = 0.3 * H;
        place(main, { x: m, y: m, w, h: sh });
        if (two) place(second, { x: m, y: m + sh + 10, w, h: sh });
        const y = (two ? 0.672 : 0.4) * H;
        svg("line", { x1: m, y1: y, x2: W - m, y2: y }, "rim2");
        seats.forEach((s, k) => seatNode(s, m + 26 + (seats.length > 1 ? (k * (w - 52)) / (seats.length - 1) : 0), y, 38, false));
        place(box, { x: m, y: y + 74, w, h: H - y - 74 - m });
        toastAbove(y - 19);   // above the row of seats: their names touch the box
        return;
      }
      const cx = W / 2, cy = 0.685 * H, rx = 0.47 * W, ry = 0.165 * H, top = 0.04 * H, sh = 0.4 * H, x0 = cx - 0.345 * W, w = 0.69 * W, gap = 16;
      ell(cx, cy, rx * 1.12, ry * 1.2, "faint"); ell(cx, cy, rx, ry, "tabletop"); ell(cx, cy, rx, ry, "rim"); ell(cx, cy, rx * 0.86, ry * 0.86, "rim2"); ell(cx, cy, rx * 0.5, ry * 0.5, "dash");
      if (view.main || two) beam(cx, cy, top, sh, two ? 0.33 * W : 0.2 * W); else ell(cx, cy, 26, 7, "core");
      if (two) {
        const sw = (w - gap) / 2;
        place(main, { x: x0, y: top, w: sw, h: sh, t: "perspective(1600px) rotateY(4deg)", o: "100% 50%" });
        place(second, { x: x0 + sw + gap, y: top, w: sw, h: sh, t: "perspective(1600px) rotateY(-4deg)", o: "0% 50%" });
      } else {
        const one = Math.min(w, ((w - gap) / 2) * 1.25);
        place(main, { x: x0 + (w - one) / 2, y: top, w: one, h: sh });
      }
      seats.forEach((s, k) => {
        const a = rad(200 + (seats.length > 1 ? (k * 140) / (seats.length - 1) : 70)), d = 44 + 12 * Math.abs(Math.cos(a));
        seatNode(s, cx + rx * Math.cos(a), cy + ry * Math.sin(a) - d * 0.5, d, true);
      });
      place(box, { x: x0, y: 0.745 * H, w, h: 0.215 * H });
      toastAbove(0.745 * H);
    }
    // The shared messages (base.css `.toast-stack`) end above `y` of the stage: never on the line the author types in.
    function toastAbove(y) {
      document.documentElement.style.setProperty("--toast-bottom", `${Math.round(window.innerHeight - stage.getBoundingClientRect().top - y + 8)}px`);
    }

    function fillScreen(node, s) {
      node.hidden = !s;
      if (!s) return;
      const head = node.querySelector("header"), sheet = node.querySelector(".sheet"), foot = node.querySelector("footer");
      const words = (s.head || []).filter(Boolean).map((t, i) => el(i ? "span" : "b", "", t));
      head.replaceChildren(...words, el("span", "grow"));
      head.hidden = !words.length;
      if (s.close) { const x = el("button", "ico small"); x.type = "button"; x.dataset.icon = "x"; x.setAttribute("aria-label", "關閉"); x.onclick = s.close; head.append(x); }
      sheet.className = "sheet" + (s.plain ? " plain" : "") + (s.ask ? " empty" : "");
      sheet.replaceChildren();
      if (s.ask) { const b = el("button", "btn primary", s.ask.label); b.type = "button"; b.onclick = s.ask.run; if (s.text) sheet.append(el("span", "", s.text)); sheet.append(b); }
      else for (const part of s.parts || [{ text: s.text || "" }]) sheet.append(part.mark ? el("mark", "", part.text) : document.createTextNode(part.text));
      if (s.sources?.length) {
        const src = el("span", "src");
        s.sources.forEach((p, i) => { const a = el("a", "", p.title || p.url); a.href = p.url; a.target = "_blank"; a.rel = "noreferrer"; src.append(i ? " · " : "", a); });
        sheet.append(src);
      }
      if (foot) {
        foot.hidden = !(s.actions?.length || s.why);
        foot.replaceChildren();
        if (s.why) foot.append(el("span", "why", s.why));
        for (const a of s.actions || []) { const b = el("button", "btn" + (a.primary ? " primary" : ""), a.label); b.type = "button"; b.disabled = !!a.disabled; b.onclick = a.run; foot.append(b); }
      }
    }

    // ── a meeting without a document: its 議題 and the record so far ──
    const LABEL = /^(結論|決定|待辦(?:（[^）]*）)?|未解|未查證|想法)：/;
    const CLOSING = "【整理】";   // lc_core::export::CLOSING_MARK: the list the scribe writes when the author wraps up
    function fileMenu(show, r) {
      const menu = $("#main .secs");
      menu.hidden = !show;
      $("#main header .where")?.setAttribute("aria-expanded", String(!!show));
      if (!show) return;
      menu.replaceChildren(...r.files.map((f) => {
        const b = el("button", "", f.title); b.type = "button"; b.title = f.title; b.setAttribute("role", "menuitem");
        b.onclick = () => { fileMenu(false); r.read(f); };
        return b;
      }));
    }
    function fillRecord(node, s) {
      node.hidden = false;
      const r = s.record, head = node.querySelector("header"), sheet = node.querySelector(".sheet");
      const words = [el("b", "", "議題"), el("span", "grow")];
      if (r.files.length) {
        const where = el("button", "where files"); where.type = "button"; where.setAttribute("aria-haspopup", "menu");
        const more = el("span", "ico-in"); more.dataset.icon = "chevron";
        where.append(el("b", "", "資料"), el("span", "", String(r.files.length)), more);
        where.onclick = () => fileMenu($("#main .secs").hidden, r);
        words.push(where);
      }
      head.replaceChildren(...words); head.hidden = false;
      node.querySelector(".secs").classList.add("right");
      const was = sheet.classList.contains("record"), key = JSON.stringify([r.topic, r.items]);
      if (was && key === rec) return;
      // the record follows its end until the author scrolls up
      const follow = was && sheet.scrollTop + sheet.clientHeight >= sheet.scrollHeight - 24;
      rec = key;
      sheet.className = "sheet record";
      sheet.replaceChildren(...String(r.topic || "").split("\n").map((x) => x.trim()).filter(Boolean).map((x) => el("p", "topic", x)));
      if (r.items.length) {
        const closing = (it) => it.text.trimStart().startsWith(CLOSING);
        // the closing is the last run of marked items: it gets its own heading, without the times
        let from = r.items.length;
        while (from > 0 && closing(r.items[from - 1])) from--;
        const list = (items, timed) => {
          const ul = el("ul");
          for (const it of items) {
            const body = closing(it) ? it.text.trimStart().slice(CLOSING.length) : it.text;
            const li = el("li"), text = el("span"), m = LABEL.exec(body);
            if (m) text.append(el("b", "", m[1]), body.slice(m[0].length)); else text.textContent = body;
            if (timed) li.append(el("time", "", it.at || ""));
            li.append(text);
            ul.append(li);
          }
          return ul;
        };
        if (from > 0) sheet.append(el("h3", "", "會議記錄"), list(r.items.slice(0, from), true));
        if (from < r.items.length) sheet.append(el("h3", "", "整理"), list(r.items.slice(from), false));
      }
      if (follow) sheet.scrollTop = sheet.scrollHeight;
    }

    // ── the paper on the main screen ───────────────────────────────
    const sheetOf = () => $("#main .sheet");
    const blockOf = (at) => (at ? sheetOf().querySelector(`.blk[data-file="${CSS.escape(at.file)}"][data-i="${at.index}"]`) : null);
    const own = (ms) => { mine = performance.now() + ms; };

    // A tabular as rows of cells (rules dropped); null when the block has none to read.
    function rowsOf(text) {
      const m = /\\begin\{tabular[x*]?\}(?:\{[^{}]*(?:\{[^{}]*\}[^{}]*)*\})+([\s\S]*?)\\end\{tabular[x*]?\}/.exec(text);
      if (!m) return null;
      const rows = m[1].replace(/\\(hline|toprule|midrule|bottomrule)\b|\\c(line|midrule)(\([^)]*\))?\{[^}]*\}/g, "").split(/\\\\(?:\[[^\]]*\])?/).map((r) => r.trim()).filter(Boolean).map((r) => r.split(/(?<!\\)&/).map((c) => c.trim()));
      return rows.length ? rows : null;
    }

    function blockNode(b, file, i) {
      let n;
      if (b.kind === "figure") {
        n = el("figure", "blk fig");
        if (b.picture) {
          const img = new Image(); img.alt = b.caption || ""; img.src = b.picture;
          img.onload = () => { if (wish && performance.now() < wish.until) goTo(wish.at, wish.where, true); };
          img.onerror = () => img.replaceWith(el("div", "nopic", `讀不到圖：${b.image || ""}`));
          n.append(img);
        } else n.append(el("div", "nopic", `讀不到圖：${b.image || ""}`));
        if (b.caption) n.append(el("figcaption", "", b.caption));
      } else if (b.kind === "table" && rowsOf(b.text)) {
        n = el("figure", "blk tab");
        if (b.caption) n.append(el("figcaption", "", b.caption));
        const t = el("table");
        rowsOf(b.text).forEach((r, k) => { const tr = el("tr"); for (const c of r) tr.append(el(k ? "td" : "th", "", c.replace(/\\([%&_#$])/g, "$1"))); t.append(tr); });
        const wrap = el("div", "wide"); wrap.append(t); n.append(wrap);
      } else n = el(b.kind === "text" ? "p" : "pre", "blk" + (b.kind === "text" ? "" : " src"), b.text);
      n.dataset.file = file; n.dataset.i = i;
      n.onclick = () => { if (String(getSelection?.() || "")) return; cur = { file, index: i }; pinned = true; mark(); tell(); };
      return n;
    }

    /** Run `change` (a rebuild, a new layout) and put 當前段落 back where it was on the screen. */
    function keep(change) {
      const sheet = sheetOf(), was = blockOf(cur), off = was ? was.offsetTop - sheet.scrollTop : 0;
      change();
      const now = blockOf(cur);
      if (now && Math.abs(now.offsetTop - off - sheet.scrollTop) > 1) { own(150); sheet.scrollTop = now.offsetTop - off; }
    }

    function goTo(at, where, again) {
      const sheet = sheetOf(), n = blockOf(at);
      if (!n) return false;
      cur = at; pinned = false;
      if (!again) wish = { at, where, until: performance.now() + 3000 };
      const head = where === "section" && at.index === 0 ? n.previousElementSibling : null;   // a section opens at its title
      own(150);
      sheet.scrollTop = Math.max(0, (head && head.matches("h3") ? head : n).offsetTop - 14);
      mark();
      return true;
    }

    // What the author sees: the blocks of 當前段落's section that are on the screen.
    function seen() {
      const sheet = sheetOf(), top = sheet.scrollTop, bottom = top + sheet.clientHeight, out = [];
      for (const n of sheet.querySelectorAll(".blk")) {
        const a = n.offsetTop, b = a + n.offsetHeight, part = Math.min(b, bottom) - Math.max(a, top);
        if (part >= Math.min(28, n.offsetHeight)) out.push({ file: n.dataset.file, index: +n.dataset.i, whole: a >= top - 2 });
        else if (a > bottom) break;
      }
      return out;
    }

    function mark() {
      const sheet = sheetOf();
      for (const n of sheet.querySelectorAll('.blk[aria-current="true"]')) n.removeAttribute("aria-current");
      blockOf(cur)?.setAttribute("aria-current", "true");
      const sec = doc && cur ? doc.sections.find((x) => x.file === cur.file) : null;
      const where = $("#main header .where");
      if (where) { where.querySelector("b").textContent = sec ? sec.title || sec.file : ""; where.querySelector("span").textContent = cur ? `第 ${cur.index + 1} 段` : ""; }
    }

    function viewNow() {
      const here = seen().filter((x) => x.file === cur.file).map((x) => x.index);
      return { file: cur.file, first: Math.min(cur.index, ...here), last: Math.max(cur.index, ...here), current: cur.index };
    }
    /** Report the view when it is not the one last reported. */
    function tell() {
      if (!doc || !cur) return;
      const v = viewNow(), k = JSON.stringify(v);
      if (k === told) return;
      told = k;
      on.look?.(v);
    }

    // After the author scrolled: 當前段落 stays while it is in view, else it is the first block wholly in view.
    function scrolled() {
      if (!doc) return;
      const vis = seen();
      if (!vis.length) return;
      wish = null;
      if (!pinned || !cur || !vis.some((x) => x.file === cur.file && x.index === cur.index)) { const x = vis.find((y) => y.whole) || vis[0]; cur = { file: x.file, index: x.index }; pinned = false; }
      mark(); tell();
    }

    function secMenu(show) {
      const menu = $("#main .secs");
      menu.hidden = !show;
      $("#main header .where")?.setAttribute("aria-expanded", String(!!show));
      if (!show) return;
      menu.replaceChildren(...doc.sections.map((sec) => {
        const b = el("button", "", sec.title || sec.file); b.type = "button"; b.setAttribute("role", "menuitem");
        b.setAttribute("aria-current", String(!!cur && cur.file === sec.file));
        b.onclick = () => { secMenu(false); if (goTo({ file: sec.file, index: 0 }, "section")) tell(); };
        return b;
      }));
    }

    function fillPaper(node, s) {
      node.hidden = false;
      const head = node.querySelector("header"), sheet = node.querySelector(".sheet");
      node.querySelector(".secs").classList.remove("right");
      if (!head.querySelector(".where:not(.files)")) {
        const where = el("button", "where"); where.type = "button"; where.setAttribute("aria-haspopup", "menu");
        const more = el("span", "ico-in"); more.dataset.icon = "chevron";
        where.append(el("b"), el("span"), more);
        where.onclick = () => secMenu($("#main .secs").hidden);
        head.replaceChildren(where, el("span", "grow")); head.hidden = false;
      }
      if (!doc || doc.key !== s.paper.key) {
        const build = () => {
          sheet.className = "sheet paper";
          sheet.replaceChildren();
          for (const sec of s.paper.sections) {
            if (!sec.blocks.length) continue;
            sheet.append(el("h3", "", sec.title || sec.file));
            sec.blocks.forEach((b, i) => sheet.append(blockNode(b, sec.file, i)));
          }
        };
        if (doc) keep(build); else build();
        doc = s.paper;
        if (cur && !blockOf(cur)) cur = null;   // the block is gone from the paper
      }
    }

    // After the layout: go where the view asks (once per `goto.n`). A place that was restored is not
    // reported again; one the meeting does not have yet (`tell`), or one that is gone, is.
    function follow(g) {
      const first = sheetOf().querySelector(".blk");
      let say = false;
      if (g && g.n !== went) {
        went = g.n;
        say = !goTo({ file: g.file, index: g.index }, g.index === 0 ? "section" : "") || !!g.tell;
      }
      if (!cur && first) { cur = { file: first.dataset.file, index: +first.dataset.i }; say = true; }
      mark();
      if (!cur) return;
      if (say) tell(); else if (!told) told = JSON.stringify(viewNow());
    }

    function fade() {
      for (const n of stage.querySelectorAll(".sheet, .line")) n.classList.toggle("more", n.scrollHeight > n.clientHeight + 2 && n.scrollTop + n.clientHeight < n.scrollHeight - 2);
    }

    function draw() {
      const W = stage.clientWidth, H = stage.clientHeight;
      if (!W || !H) return;
      scene.replaceChildren(); seatsEl.replaceChildren(); scene.setAttribute("viewBox", `0 0 ${W} ${H}`);
      if (view.main?.paper) fillPaper($("#main"), view.main);
      else {
        doc = null; cur = null; told = "";
        if (view.main?.record) fillRecord($("#main"), view.main);
        else { secMenu(false); rec = ""; fillScreen($("#main"), view.main); }
      }
      fillScreen($("#second"), view.second);
      if (doc) keep(() => layout(W, H)); else layout(W, H);
      if (doc) { const sh = sheetOf(); sh.style.setProperty("--tail", Math.round(sh.clientHeight * 0.55) + "px"); follow(view.main.goto); }
      window.paintIcons?.();
      fade();
    }

    function speech() {
      const s = view.speech || {};
      $(".nametag").textContent = s.notice ? "" : s.name || "";
      line.classList.toggle("notice", !!s.notice);
      const text = s.notice || s.text || "";
      if (line.textContent !== text) { line.textContent = text; if (stuck) line.scrollTop = line.scrollHeight; }
      fade();
    }

    line.addEventListener("scroll", () => { stuck = line.scrollTop + line.clientHeight >= line.scrollHeight - 24; fade(); });
    stage.addEventListener("scroll", fade, true);
    sheetOf().addEventListener("scroll", () => {
      if (!doc || performance.now() < mine) return;
      clearTimeout(settle); settle = setTimeout(scrolled, 350);
    });
    addEventListener("pointerdown", (e) => { if (!$("#main .secs").hidden && !e.target.closest?.(".secs, .where")) secMenu(false); });
    addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("#main .secs").hidden) secMenu(false); });
    $(".say-on").onclick = () => on.aloud?.(!view.aloud);
    $("form.input").onsubmit = (e) => { e.preventDefault(); const t = input.value.trim(); if (!t) return; input.value = ""; on.say?.(t); };
    input.addEventListener("input", () => { if (input.value.length === 1) on.typing?.(); });
    // 按住說話 is the shared button (commons/ui/choices.js): the words land in the field, ↵ sends them.
    // It sits right before 送出, as next to every field of L-Paper: speaking and sending follow each other.
    if (window.LoreChoices) { const mic = LoreChoices.mic(input, () => {}); mic.addEventListener("pointerdown", () => on.typing?.()); $("#mic").replaceWith(mic); }
    else $("#mic").remove();
    new ResizeObserver(draw).observe(stage);

    return {
      /** Draw the room for this view. A change of the speech text alone does not redraw the scene. */
      render(next) {
        const key = (v) => JSON.stringify([v.seats, v.main && (v.main.paper ? [v.main.paper.key, v.main.goto?.n] : v.main.record ? [v.main.record.topic, v.main.record.items, v.main.record.files.length] : [v.main.head, v.main.text, v.main.parts, !!v.main.ask]), v.second && [v.second.head, v.second.text, v.second.parts, v.second.why, (v.second.actions || []).map((a) => [a.label, a.disabled])]]);
        const scene_changed = key(next) !== key(view);
        view = next;
        if (scene_changed) draw();
        speech();
        const b = $(".say-on"); b.setAttribute("aria-pressed", String(!!view.aloud)); b.hidden = view.aloud == null;
      },
      /** For LoreFocus (client rectangles): what L-Echo must not cover (the screens and the box), and the free strip right of the box. */
      areas() {
        const s = stage.getBoundingClientRect(), b = box.getBoundingClientRect();
        return { clear: { left: b.left, top: s.top, width: b.width, height: s.height }, room: { left: b.right + 12, top: b.top, width: Math.max(0, s.right - b.right - 24), height: b.height } };
      },
      input,
    };
  }

  window.Room = { mount };
})();
