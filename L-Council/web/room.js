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
      <canvas id="holo-bg" aria-hidden="true"></canvas>
      <div id="world">
        <svg id="scene" aria-hidden="true"></svg>
        <div id="seats"></div>
      </div>
      <section class="screen" id="main" aria-label="投影" hidden><header></header><div class="sheet"></div><div class="secs" role="menu" hidden></div></section>
      <section class="screen" id="second" aria-label="第二螢幕" hidden><header></header><div class="sheet"></div><footer hidden></footer></section>
      <section class="box" id="box" aria-label="發言">
        <span class="beam-pin" aria-hidden="true"></span>
        <span class="nametag"></span>
        <div class="line" aria-live="polite"></div>
        <button class="ico small say-on" data-icon="speaker" aria-label="出聲" title="出聲" aria-pressed="true"></button>
        <form class="input"><input id="say" autocomplete="off" aria-label="發言" placeholder="發言"><span id="mic"></span><button class="ico" data-icon="send" aria-label="送出" title="送出 ↵"></button></form>
      </section>
      <section class="echo-pop" id="echo-pop" aria-label="echo 對話" hidden>
        <header><b>echo</b><span class="grow"></span><button class="btn echo-file" type="button" title="直接把本機 PDF／文件傳給全場 KOL（先本機預檢再確認）">傳檔案給全場</button><button class="ico small echo-close" type="button" data-icon="x" aria-label="關閉"></button></header>
        <div class="echo-log" aria-live="polite"></div>
        <form class="echo-form"><input class="echo-in" autocomplete="off" aria-label="跟 echo 說" placeholder="存知識庫、開 L-Chron、找檔案…"><span id="echo-mic"></span><button class="ico small" data-icon="send" aria-label="送出"></button></form>
      </section>`;
    const $ = (sel) => stage.querySelector(sel);
    const canvas = $("#holo-bg"), world = $("#world"), scene = $("#scene"), seatsEl = $("#seats"), box = $("#box"), line = $(".line"), input = $("#say"), beamPin = $(".beam-pin");
    const echoPop = $("#echo-pop"), echoLog = $(".echo-log"), echoForm = $(".echo-form"), echoIn = $(".echo-in");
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

    // ── 3D holographic round-table turntable & event-driven chamber camera ──
    const reducedMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
    let seatNodes = new Map();   // seat id -> { el, baseDeg, x, y, speaking }
    let seatPos = new Map();     // seat id -> { x, y, nx (-1..1), speaking }
    let hoverSeat = null;        // seat id currently hovered by pointer (visual highlight only, no dizzy wobble)
    // Spatially mapped to the keyboard's left & right wings (Q/W on the left, O/P on the right);
    // central variable-count KOLs (2–4) use 1–4.
    const STATION_KEY = {
      scribe: { key: "Q", code: "KeyQ", tip: "按 Q 打開／關閉會議記錄" },
      search: { key: "W", code: "KeyW", tip: "按 W 請搜尋人員查資料" },
      user:   { key: "O", code: "KeyO", tip: "按 O 用我的語氣與詞彙重講一次" },
      echo:   { key: "P", code: "KeyP", tip: "按 P 叫 echo 出來（改寫段落／開啟改寫）" },
    };
    let searchMode = false;
    function defaultSearchQuery() {
      const sel = String(window.getSelection?.() || "").trim().replace(/\s+/g, " ");
      if (sel) return sel.slice(0, 120);
      const sp = String(view.speech?.text || "").trim().replace(/\s+/g, " ");
      if (sp) {
        // take the last sentence or up to 80 chars of the current utterance
        const parts = sp.split(/[。！？!?\n]/).map((x) => x.trim()).filter(Boolean);
        const pick = parts[parts.length - 1] || sp;
        return pick.length > 80 ? pick.slice(0, 80) : pick;
      }
      return "";
    }
    function setSearchMode(onMode) {
      searchMode = !!onMode;
      box.classList.toggle("searching", searchMode);
      input.placeholder = searchMode ? "問搜尋人員要查什麼…（Esc 取消）" : "發言";
      if (searchMode) {
        if (!input.value.trim()) input.value = defaultSearchQuery();
        input.focus();
        input.select();
      }
    }
    let echoHistory = [];
    let echoPendingOpen = null;
    let echoPendingShare = null;
    let echoBusy = false;

    function positionEchoPop() {
      const p = seatPos.get("echo") || [...seatPos.entries()].find(([id]) => id === "echo")?.[1];
      const W = stage.clientWidth, H = stage.clientHeight;
      if (!W || !H) return;
      const popW = Math.min(340, W - 28);
      const right = p ? Math.max(14, Math.min(W - popW - 14, W - p.x - 42)) : 18;
      const bottom = p ? Math.max(18, H - p.y + 38) : 96;
      echoPop.style.width = popW + "px";
      echoPop.style.right = right + "px";
      echoPop.style.bottom = bottom + "px";
    }

    function drawEchoLog() {
      echoLog.replaceChildren();
      if (!echoHistory.length) {
        echoLog.append(el("div", "echo-empty", "直接說或打字：存入 L-Brain 知識庫、開 L-Chron 時程、找檔案…"));
        return;
      }
      for (const m of echoHistory) {
        const row = el("div", "echo-msg " + m.role);
        row.append(el("div", "echo-msg-text", m.text));
        if (m.role === "assistant" && on.shareText) {
          const shareBtn = el("button", "echo-share-btn", "分享給全場");
          shareBtn.type = "button";
          shareBtn.onclick = () => on.shareText("Echo 整理", m.text);
          row.append(shareBtn);
        }
        echoLog.append(row);
      }
      if (echoPendingOpen) {
        const act = el("div", "echo-act");
        const okBtn = el("button", "btn primary", "好，幫我打開");
        okBtn.type = "button";
        okBtn.onclick = () => sendEcho("好");
        act.append(okBtn);
        echoLog.append(act);
      }
      if (echoPendingShare) {
        const act = el("div", "echo-act");
        const s = echoPendingShare;
        const sendBtn = el("button", "btn primary", "好，傳給全場與會人員");
        sendBtn.type = "button";
        sendBtn.onclick = async () => {
          echoPendingShare = null;
          drawEchoLog();
          await on.shareText?.(s.title || "Echo 整理", s.text);
          echoHistory.push({ role: "assistant", text: "已把這份整理傳給全場與會人員，各位專家的背後靈正在吸收。" });
          drawEchoLog();
        };
        act.append(sendBtn);
        if (s.kind === "file_or_text") {
          const fileBtn = el("button", "btn", "選檔傳原文給全場");
          fileBtn.type = "button";
          fileBtn.onclick = async () => {
            echoPendingShare = null;
            drawEchoLog();
            await on.shareFile?.();
          };
          act.append(fileBtn);
        }
        echoLog.append(act);
      }
      echoLog.scrollTop = echoLog.scrollHeight;
    }

    function toggleEchoPop(force) {
      const show = force != null ? !!force : echoPop.hidden;
      echoPop.hidden = !show;
      if (show) {
        positionEchoPop();
        drawEchoLog();
        echoIn.focus();
      }
    }

    async function sendEcho(text) {
      const q = String(text || "").trim();
      if (!q || echoBusy) return;
      // Natural confirmation: if Echo just prepared a share for the meeting and the author says "好 / 傳 / 送出", execute it directly!
      if (echoPendingShare && /^(好|好啊|好的|對|嗯|恩|傳|傳吧|送出|分享|可以|ok)$/i.test(q)) {
        const s = echoPendingShare;
        echoPendingShare = null;
        echoHistory.push({ role: "user", text: q });
        drawEchoLog();
        await on.shareText?.(s.title || "Echo 整理", s.text);
        echoHistory.push({ role: "assistant", text: "已傳給全場與會人員，各位專家的背後靈正在吸收。" });
        drawEchoLog();
        return;
      }
      echoBusy = true;
      echoPendingShare = null;
      echoHistory.push({ role: "user", text: q });
      const ctxSpeech = String(view.speech?.text || "").trim();
      const msgs = echoHistory.slice(-8);
      if (ctxSpeech && echoHistory.length === 1) {
        msgs[0] = { role: "user", text: `（目前會議剛講到：${ctxSpeech.slice(0, 180)}）\n${q}` };
      }
      drawEchoLog();
      try {
        const res = await on.echoChat?.({ messages: msgs, ...(echoPendingOpen ? { open: echoPendingOpen } : {}) });
        echoPendingOpen = res?.open || null;
        echoPendingShare = res?.share || null;
        echoHistory.push({ role: "assistant", text: res?.reply || "完成了。" });
      } catch (e) {
        echoHistory.push({ role: "err", text: e?.message || "連不上 L-Echo" });
      }
      echoBusy = false;
      drawEchoLog();
    }

    function activateSeat(s) {
      if (s.kind === "search" && !s.hand) {
        setSearchMode(!searchMode);
        return;
      }
      if (s.kind === "echo" && !s.hand) {
        toggleEchoPop();
        return;
      }
      if (searchMode) setSearchMode(false);
      lookSeat = s.id;
      syncSeatFocusClasses();
      on.pick?.(s.id);
    }
    let lookSeat = null;         // seat id the turntable is currently facing (updated on click/1-9 OR when a new speaker starts)
    let lastSpeaking = null;     // last speaking seat id seen from view, so a new speaker auto-turns the table
    let tableRot = 0;            // current turntable rotation in degrees (smoothly rotates speaker to 270° center)
    let camYaw = 0, camPitch = 0;
    let spokesGroup = null;      // SVG <g> of tabletop radial spokes that rotate with the turntable
    let tableGeom = null;        // { cx, cy, rx, ry, W, H }
    let rafId = 0, lastW = 0, lastH = 0, themeKey = "";
    let pal = { a1: "#ff3fb4", a2: "#2de2e6", a3: "#ffd23f", line: "#33365e", light: false };

    // Deterministic 3D ambient motes & upper-sky constellation nodes
    const hash = (i, n) => { const x = Math.sin(i * 127.1 + n * 311.7) * 43758.5453; return x - Math.floor(x); };
    const motes = Array.from({ length: 96 }, (_, i) => ({
      x: (hash(i, 1) - 0.5) * 2000, y: (hash(i, 2) - 0.5) * 900, z: 120 + hash(i, 3) * 980,
      r: 1.0 + hash(i, 4) * 2.4, spd: 8 + hash(i, 5) * 20, phase: hash(i, 6) * Math.PI * 2,
      hue: i % 3 === 0 ? 3 : i % 5 === 0 ? 1 : 2,
    }));

    // 3D upper-sky holographic neural/constellation mesh nodes (fills top-left, canopy & top-right)
    const skyNodes = Array.from({ length: 44 }, (_, i) => {
      const col = (i % 11) - 5;
      const row = Math.floor(i / 11);
      return {
        x: col * 240 + (hash(i, 11) - 0.5) * 140,
        y: -440 + row * 115 + (hash(i, 12) - 0.5) * 70,
        z: 320 + hash(i, 13) * 480,
        phase: hash(i, 14) * Math.PI * 2,
        warm: i % 7 === 0,
      };
    });

    // Pre-computed 3D holographic wireframe towers placed in the visible left & right wings
    const towers = [
      { xFrac: -0.66, cz: 460, h: 470, rBot: 128, rWaist: 82, rTop: 106, rings: 16, struts: 22, sparks: 46 },
      { xFrac: -0.46, cz: 580, h: 350, rBot: 96,  rWaist: 64, rTop: 80,  rings: 13, struts: 18, sparks: 32 },
      { xFrac:  0.66, cz: 450, h: 490, rBot: 132, rWaist: 86, rTop: 110, rings: 16, struts: 22, sparks: 48 },
      { xFrac:  0.46, cz: 570, h: 360, rBot: 98,  rWaist: 66, rTop: 82,  rings: 13, struts: 18, sparks: 32 },
      { xFrac: -0.84, cz: 540, h: 320, rBot: 78,  rWaist: 50, rTop: 64,  rings: 11, struts: 14, sparks: 22 },
      { xFrac:  0.84, cz: 540, h: 320, rBot: 78,  rWaist: 50, rTop: 64,  rings: 11, struts: 14, sparks: 22 },
    ].map((tw, ti) => ({
      ...tw,
      pts: Array.from({ length: tw.sparks }, (_, si) => {
        const u = hash(ti * 97 + si, 7);
        const ang = hash(ti * 97 + si, 8) * Math.PI * 2;
        const radFrac = 0.72 + hash(ti * 97 + si, 9) * 0.28;
        return { u, ang, radFrac, phase: hash(ti * 97 + si, 10) * Math.PI * 2, big: si % 6 === 0 };
      }),
    }));

    // Pre-computed wireframe architectural tech-blocks along the horizon
    const blocks = [
      { xFrac: -0.75, z: 540, w: 140, h: 150, d: 85 },
      { xFrac: -0.55, z: 520, w: 170, h: 175, d: 95 },
      { xFrac: -0.34, z: 600, w: 120, h: 115, d: 75 },
      { xFrac:  0.34, z: 600, w: 120, h: 115, d: 75 },
      { xFrac:  0.55, z: 520, w: 170, h: 175, d: 95 },
      { xFrac:  0.75, z: 540, w: 140, h: 150, d: 85 },
    ];

    function readPalette() {
      const root = document.documentElement;
      const key = (root.dataset.theme || "") + "|" + (root.dataset.mode || "");
      if (key === themeKey) return;
      themeKey = key;
      const cs = getComputedStyle(root);
      const get = (k, fb) => cs.getPropertyValue(k).trim() || fb;
      const light = root.dataset.mode === "light";
      pal = {
        a1: get(light ? "--accent-text" : "--accent", "#ff3fb4"),
        a2: get(light ? "--accent-2-text" : "--accent-2", "#2de2e6"),
        a3: get(light ? "--accent-3-text" : "--accent-3", "#ffd23f"),
        line: get("--line-strong", "#33365e"),
        light,
      };
    }

    const isFixedRole = (kind) => kind !== "expert";

    // Who the turntable rotates to center-front: only revolving KOL seats (expert / user).
    // Fixed support stations (scribe, search, echo) stay anchored on the left/right flanks.
    function turnTargetId() {
      if (lookSeat && seatNodes.has(lookSeat) && !seatNodes.get(lookSeat).fixed) return lookSeat;
      const sp = view.seats.find((s) => s.speaking && !isFixedRole(s.kind));
      if (sp && seatNodes.has(sp.id)) return sp.id;
      return null;
    }

    function activeSeatId() {
      if (hoverSeat && seatPos.has(hoverSeat)) return hoverSeat;
      if (lookSeat && seatPos.has(lookSeat)) return lookSeat;
      const sp = view.seats.find((s) => s.speaking);
      if (sp && seatPos.has(sp.id)) return sp.id;
      return null;
    }

    // Wrap an angle into [-span/2, +span/2] so every revolving KOL keeps strictly uniform spacing
    const wrapDeg = (d, span) => ((((d + span / 2) % span) + span) % span) - span / 2;

    // Update each revolving KOL's live elliptical position as the turntable spins; fixed stations stay put
    function updateTurntable(rotDeg) {
      if (!tableGeom) return;
      const { cx, cy, rx, ry, W, span } = tableGeom;
      const focusId = turnTargetId();
      const half = span / 2;
      for (const [id, info] of seatNodes) {
        if (info.fixed) continue;
        const relDeg = wrapDeg(info.baseDeg + rotDeg, span);
        const a = rad(270 + relDeg);
        const frontness = Math.max(0, Math.cos(rad(relDeg))); // 1 at dead center (270°)
        const d = (46 + 14 * frontness) * (id === focusId ? 1.12 : 1);
        const x = cx + rx * Math.cos(a);
        const y = cy + ry * Math.sin(a) - d * 0.5;
        const edgeFade = Math.min(1, Math.max(0.2, (half - Math.abs(relDeg)) / 9));
        info.x = x; info.y = y;
        info.el.style.left = x.toFixed(1) + "px";
        info.el.style.top = y.toFixed(1) + "px";
        info.el.style.setProperty("--d", d.toFixed(1) + "px");
        info.el.style.setProperty("--edge-a", edgeFade.toFixed(2));
        info.el.style.zIndex = String(Math.round(12 + frontness * 20 + (id === focusId ? 20 : 0)));
        seatPos.set(id, { x, y, nx: W ? ((x / W) - 0.5) * 2 : 0, speaking: info.speaking });
      }
      // Rotate the tabletop's radial spokes in sync with the KOL turntable!
      if (spokesGroup) {
        const lines = spokesGroup.children;
        for (let i = 0; i < lines.length; i++) {
          const a = rad(i * 30 + rotDeg);
          lines[i].setAttribute("x1", (cx + rx * 0.24 * Math.cos(a)).toFixed(1));
          lines[i].setAttribute("y1", (cy + ry * 0.24 * Math.sin(a)).toFixed(1));
          lines[i].setAttribute("x2", (cx + rx * 0.98 * Math.cos(a)).toFixed(1));
          lines[i].setAttribute("y2", (cy + ry * 0.98 * Math.sin(a)).toFixed(1));
        }
      }
      syncSeatFocusClasses();
    }

    function syncSeatFocusClasses() {
      const focusId = activeSeatId();
      for (const n of seatsEl.querySelectorAll(".seat")) {
        const id = n.dataset.id;
        n.classList.toggle("focused", !!focusId && id === focusId);
        n.classList.toggle("dimmed", !!focusId && id !== focusId);
      }
      // align the subtle glowing pin on top of the dialogue box with the focused/speaking KOL
      if (beamPin) {
        const p = focusId ? seatPos.get(focusId) : null;
        if (p && box.offsetWidth > 0) {
          const br = box.getBoundingClientRect(), sr = stage.getBoundingClientRect();
          const relX = Math.max(28, Math.min(br.width - 28, (p.x - (br.left - sr.left))));
          beamPin.style.left = relX + "px";
          beamPin.style.opacity = "1";
        } else {
          beamPin.style.opacity = "0";
        }
      }
    }

    // 3D rotation & perspective projection helpers
    function proj3(x, y, z, cx, cy, fov, cyaw, cpitch) {
      const cosY = Math.cos(cyaw), sinY = Math.sin(cyaw);
      let x1 = x * cosY - z * sinY;
      let z1 = x * sinY + z * cosY;
      const cosP = Math.cos(cpitch), sinP = Math.sin(cpitch);
      let y2 = y * cosP - z1 * sinP;
      let z2 = y * sinP + z1 * cosP;
      const d = fov + z2;
      if (d < 40) return null;
      const k = fov / d;
      return { x: cx + x1 * k, y: cy + y2 * k, k, z: z2 };
    }

    function rot3(p, rx, ry, rz) {
      let [x, y, z] = p;
      let c = Math.cos(rx), s = Math.sin(rx);
      [y, z] = [y * c - z * s, y * s + z * c];
      c = Math.cos(ry); s = Math.sin(ry);
      [x, z] = [x * c + z * s, -x * s + z * c];
      c = Math.cos(rz); s = Math.sin(rz);
      [x, y] = [x * c - y * s, x * s + y * c];
      return [x, y, z];
    }

    function glowDot(ctx, x, y, r, color, alpha) {
      if (r <= 0.4) return;
      const g = ctx.createRadialGradient(x, y, 0, x, y, r * 3.4);
      g.addColorStop(0, "#ffffff");
      g.addColorStop(0.28, color);
      g.addColorStop(1, "transparent");
      ctx.globalAlpha = alpha;
      ctx.fillStyle = g;
      ctx.beginPath();
      ctx.arc(x, y, r * 3.4, 0, Math.PI * 2);
      ctx.fill();
    }

    // Dense glowing wireframe hyperboloid tower (like ref images 1 & 2)
    function drawHyperboloidTower(ctx, tw, twX, floorY, t, cx, cy, fov, kAlpha) {
      const radiusAt = (u) => {
        const w = (u - 0.62) / 0.62;
        const base = tw.rWaist + (tw.rBot - tw.rWaist) * w * w;
        return u > 0.62 ? tw.rWaist + (tw.rTop - tw.rWaist) * Math.pow((u - 0.62) / 0.38, 1.8) : base;
      };
      ctx.strokeStyle = pal.a2;
      for (let ri = 0; ri <= tw.rings; ri++) {
        const u = ri / tw.rings;
        const r = radiusAt(u);
        const y = floorY - u * tw.h;
        const isRim = ri === 0 || ri === tw.rings;
        ctx.lineWidth = isRim ? 1.5 : 0.8;
        ctx.globalAlpha = (isRim ? 0.62 : 0.28) * kAlpha;
        ctx.beginPath();
        let started = false;
        const steps = 28;
        for (let s = 0; s <= steps; s++) {
          const a = (s / steps) * Math.PI * 2;
          const p = proj3(twX + Math.cos(a) * r, y, tw.cz + Math.sin(a) * r, cx, cy, fov, camYaw, camPitch);
          if (!p) { started = false; continue; }
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      }
      ctx.lineWidth = 0.75;
      ctx.globalAlpha = 0.26 * kAlpha;
      for (let si = 0; si < tw.struts; si++) {
        const baseA = (si / tw.struts) * Math.PI * 2;
        ctx.beginPath();
        let started = false;
        for (let ri = 0; ri <= 10; ri++) {
          const u = ri / 10;
          const r = radiusAt(u);
          const a = baseA + u * 0.28;
          const p = proj3(twX + Math.cos(a) * r, floorY - u * tw.h, tw.cz + Math.sin(a) * r, cx, cy, fov, camYaw, camPitch);
          if (!p) { started = false; continue; }
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      }
      for (const sp of tw.pts) {
        const u = (sp.u + t * 0.025) % 1;
        const r = radiusAt(u) * sp.radFrac;
        const p = proj3(twX + Math.cos(sp.ang) * r, floorY - u * tw.h, tw.cz + Math.sin(sp.ang) * r, cx, cy, fov, camYaw, camPitch);
        if (!p) continue;
        const twk = 0.45 + 0.55 * Math.sin(t * 2.8 + sp.phase);
        glowDot(ctx, p.x, p.y, (sp.big ? 2.6 : 1.3) * p.k, sp.big ? pal.a1 : pal.a3, twk * 0.85 * kAlpha);
      }
    }

    // Wireframe architectural cyber block along horizon
    function drawWireBlock(ctx, b, bx, floorY, cx, cy, fov, kAlpha) {
      const hw = b.w / 2, hd = b.d / 2, y0 = floorY, y1 = floorY - b.h;
      const corners = [
        [bx - hw, y0, b.z - hd], [bx + hw, y0, b.z - hd], [bx + hw, y0, b.z + hd], [bx - hw, y0, b.z + hd],
        [bx - hw, y1, b.z - hd], [bx + hw, y1, b.z - hd], [bx + hw, y1, b.z + hd], [bx - hw, y1, b.z + hd],
      ].map((c) => proj3(c[0], c[1], c[2], cx, cy, fov, camYaw, camPitch));
      if (corners.some((c) => !c)) return;
      const edges = [[0, 1], [1, 2], [2, 3], [3, 0], [4, 5], [5, 6], [6, 7], [7, 4], [0, 4], [1, 5], [2, 6], [3, 7]];
      ctx.strokeStyle = pal.a2;
      ctx.lineWidth = 0.9;
      ctx.globalAlpha = 0.28 * kAlpha;
      ctx.beginPath();
      for (const [i, j] of edges) {
        ctx.moveTo(corners[i].x, corners[i].y);
        ctx.lineTo(corners[j].x, corners[j].y);
      }
      for (let f = 1; f <= 3; f++) {
        const y = y0 - (b.h * f) / 4;
        const pL = proj3(bx - hw, y, b.z - hd, cx, cy, fov, camYaw, camPitch);
        const pR = proj3(bx + hw, y, b.z - hd, cx, cy, fov, camYaw, camPitch);
        if (pL && pR) { ctx.moveTo(pL.x, pL.y); ctx.lineTo(pR.x, pR.y); }
      }
      ctx.stroke();
    }

    // Rotating 3D Sacred-Geometry Astrolabe & Energy Crystal Totem (for upper-left & upper-right wings!)
    function drawWingTotem(ctx, center, radius, side, t, cx, cy, fov, kAlpha) {
      const drawRing = (r, segs, rot, col, al, w, dashed) => {
        ctx.strokeStyle = col;
        ctx.globalAlpha = al * kAlpha;
        ctx.lineWidth = w;
        ctx.beginPath();
        let started = false;
        for (let i = 0; i <= segs; i++) {
          if (dashed && i % 4 === 3) { started = false; continue; }
          const a = (i / segs) * Math.PI * 2;
          const v = rot3([Math.cos(a) * r, Math.sin(a) * r, 0], rot[0], rot[1], rot[2]);
          const p = proj3(center[0] + v[0], center[1] + v[1], center[2] + v[2], cx, cy, fov, camYaw, camPitch);
          if (!p) { started = false; continue; }
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      };
      // Outer segmented HUD halo + counter-rotating hexagonal rune frame + tilted inner energy ring
      drawRing(radius * 1.18, 48, [0.22, side * 0.35 + t * 0.14 * side, t * 0.08], pal.a2, 0.36, 1.3, true);
      drawRing(radius * 0.96, 60, [-0.18, side * 0.25 - t * 0.18 * side, 0.2], pal.a2, 0.52, 1.5, false);
      drawRing(radius * 0.78, 6,  [0.32, t * 0.24 * side, t * 0.22 * side], pal.a1, 0.48, 1.4, false);
      drawRing(radius * 0.58, 36, [t * 0.32, -t * 0.28 * side, 0.45], pal.a3, 0.44, 1.1, true);
      // Orbiting bright energy satellite nodes around the wing totem
      for (let k = 0; k < 3; k++) {
        const a = t * 0.75 * side + (k * Math.PI * 2) / 3;
        const v = rot3([Math.cos(a) * radius * 0.96, Math.sin(a) * radius * 0.96, 0], -0.18, side * 0.25 - t * 0.18 * side, 0.2);
        const p = proj3(center[0] + v[0], center[1] + v[1], center[2] + v[2], cx, cy, fov, camYaw, camPitch);
        if (p) glowDot(ctx, p.x, p.y, 2.4 * p.k, k === 0 ? pal.a3 : pal.a2, 0.85 * kAlpha);
      }
      // Rotating 3D octahedron energy crystal at the center of the totem
      const s = radius * 0.36 * (1 + Math.sin(t * 2.3 + side) * 0.07);
      const verts = [[0, -s, 0], [s, 0, 0], [0, 0, s], [-s, 0, 0], [0, 0, -s], [0, s, 0]].map((v) => {
        const r = rot3(v, t * 0.45, t * 0.6 * side, t * 0.2);
        return proj3(center[0] + r[0], center[1] + r[1], center[2] + r[2], cx, cy, fov, camYaw, camPitch);
      });
      if (!verts.some((v) => !v)) {
        const faces = [[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1], [5, 2, 1], [5, 3, 2], [5, 4, 3], [5, 1, 4]];
        ctx.fillStyle = pal.a2;
        ctx.strokeStyle = pal.a2;
        ctx.lineWidth = 1.2;
        for (const [a, b, c] of faces) {
          ctx.beginPath();
          ctx.moveTo(verts[a].x, verts[a].y);
          ctx.lineTo(verts[b].x, verts[b].y);
          ctx.lineTo(verts[c].x, verts[c].y);
          ctx.closePath();
          ctx.globalAlpha = 0.14 * kAlpha;
          ctx.fill();
          ctx.globalAlpha = 0.62 * kAlpha;
          ctx.stroke();
        }
      }
      // Warm glowing core heart
      const cp = proj3(center[0], center[1], center[2], cx, cy, fov, camYaw, camPitch);
      if (cp) glowDot(ctx, cp.x, cp.y, 4.2 * cp.k, pal.a3, 0.72 * kAlpha);
    }

    // Upper-sky 3D neural constellation lattice (fills top-left, canopy & top-right like ref image 4)
    function drawSkyLattice(ctx, t, cx, cy, fov, kAlpha) {
      const pts = skyNodes.map((n) => {
        const y = n.y + Math.sin(t * 0.7 + n.phase) * 10;
        const p = proj3(n.x, y, n.z, cx, cy, fov, camYaw, camPitch);
        return p ? { ...p, n } : null;
      });
      ctx.strokeStyle = pal.a2;
      ctx.lineWidth = 0.8;
      for (let i = 0; i < pts.length; i++) {
        const a = pts[i];
        if (!a) continue;
        for (let j = i + 1; j < pts.length; j++) {
          const b = pts[j];
          if (!b) continue;
          const dx = a.n.x - b.n.x, dy = a.n.y - b.n.y, dz = a.n.z - b.n.z;
          const dist2 = dx * dx + dy * dy + dz * dz;
          if (dist2 < 145000) {
            ctx.globalAlpha = (1 - dist2 / 145000) * 0.24 * kAlpha;
            ctx.beginPath();
            ctx.moveTo(a.x, a.y);
            ctx.lineTo(b.x, b.y);
            ctx.stroke();
          }
        }
      }
      for (const p of pts) {
        if (!p) continue;
        const twk = 0.5 + 0.5 * Math.sin(t * 2.1 + p.n.phase);
        glowDot(ctx, p.x, p.y, (p.n.warm ? 2.1 : 1.5) * p.k, p.n.warm ? pal.a3 : pal.a2, twk * 0.52 * kAlpha);
      }
    }

    // Central luminous geodesic energy dome (Image 3 centerpiece)
    function drawGeodesicDome(ctx, center, radius, floorY, t, cx, cy, fov, kAlpha) {
      ctx.strokeStyle = pal.a2;
      // Latitude rings
      for (let lat = 0; lat <= 7; lat++) {
        const phi = (lat / 7) * (Math.PI * 0.5);
        const r = Math.cos(phi) * radius;
        const y = floorY - Math.sin(phi) * radius * 0.85;
        ctx.lineWidth = lat === 0 ? 1.6 : 0.9;
        ctx.globalAlpha = (lat === 0 ? 0.62 : 0.3) * kAlpha;
        ctx.beginPath();
        let started = false;
        for (let s = 0; s <= 36; s++) {
          const a = (s / 36) * Math.PI * 2 + t * 0.05;
          const p = proj3(center[0] + Math.cos(a) * r, y, center[2] + Math.sin(a) * r, cx, cy, fov, camYaw, camPitch);
          if (!p) { started = false; continue; }
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      }
      // Longitude arcs
      ctx.lineWidth = 0.8;
      ctx.globalAlpha = 0.25 * kAlpha;
      for (let lon = 0; lon < 16; lon++) {
        const a = (lon / 16) * Math.PI * 2 + t * 0.05;
        ctx.beginPath();
        let started = false;
        for (let lat = 0; lat <= 10; lat++) {
          const phi = (lat / 10) * (Math.PI * 0.5);
          const r = Math.cos(phi) * radius;
          const y = floorY - Math.sin(phi) * radius * 0.85;
          const p = proj3(center[0] + Math.cos(a) * r, y, center[2] + Math.sin(a) * r, cx, cy, fov, camYaw, camPitch);
          if (!p) { started = false; continue; }
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      }
      // Warm glowing core heart inside the dome
      const coreP = proj3(center[0], floorY - radius * 0.34, center[2], cx, cy, fov, camYaw, camPitch);
      if (coreP) {
        const pulse = 1 + Math.sin(t * 2.2) * 0.1;
        const g = ctx.createRadialGradient(coreP.x, coreP.y, 0, coreP.x, coreP.y, radius * 0.9 * coreP.k * pulse);
        g.addColorStop(0, pal.a3);
        g.addColorStop(0.35, pal.a2);
        g.addColorStop(1, "transparent");
        ctx.globalAlpha = 0.36 * kAlpha;
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.arc(coreP.x, coreP.y, radius * 0.9 * coreP.k * pulse, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Sweeping luminous orbital energy ribbon with comet head & stardust trail (Image 3!)
    function drawEnergyRibbon(ctx, center, radius, rot, t, speed, cx, cy, fov, color, kAlpha) {
      const segs = 80;
      const pts = [];
      for (let i = 0; i <= segs; i++) {
        const a = (i / segs) * Math.PI * 2;
        const v = rot3([Math.cos(a) * radius, Math.sin(a) * radius, 0], rot[0], rot[1], rot[2]);
        pts.push(proj3(center[0] + v[0], center[1] + v[1], center[2] + v[2], cx, cy, fov, camYaw, camPitch));
      }
      // Triple-pass glowing orbital ring: soft outer bloom -> mid neon -> bright filament
      for (const [w, al, col] of [[7, 0.12, color], [2.6, 0.34, color], [1.0, 0.72, pal.light ? color : "#ffffff"]]) {
        ctx.strokeStyle = col;
        ctx.lineWidth = w;
        ctx.globalAlpha = al * kAlpha;
        ctx.beginPath();
        let started = false;
        for (const p of pts) {
          if (!p) { started = false; continue; }
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      }
      // Two glowing comet heads + stardust trail particles zipping along the orbit
      for (const offset of [0, Math.PI]) {
        const headA = t * speed + offset;
        for (let k = 0; k < 10; k++) {
          const a = headA - k * 0.085;
          const v = rot3([Math.cos(a) * radius, Math.sin(a) * radius, 0], rot[0], rot[1], rot[2]);
          const p = proj3(center[0] + v[0], center[1] + v[1], center[2] + v[2], cx, cy, fov, camYaw, camPitch);
          if (!p) continue;
          const fade = 1 - k / 10;
          glowDot(ctx, p.x, p.y, (k === 0 ? 3.6 : 1.5 * fade) * p.k, k === 0 ? pal.a3 : color, fade * 0.9 * kAlpha);
        }
      }
    }

    // The original layout is always available, including on devices without WebGL.
    stage.dataset.layout = "base";
    stage.dataset.projection = "holo";
    const scenePicker = el("select", "scene-picker");
    scenePicker.setAttribute("aria-label", "會議場景");
    ["線框", "星環", "藏書閣", "夜城"].forEach((name, i) => scenePicker.add(new Option(name, String(i))));
    let selectedScene = "1";
    try { selectedScene = localStorage.getItem("lc.scene") ?? selectedScene; } catch {}
    stage.dataset.place = scenePicker.value = /^[0-3]$/.test(selectedScene) ? selectedScene : "1";
    scenePicker.onchange = () => {
      stage.dataset.place = scenePicker.value;
      try { localStorage.setItem("lc.scene", scenePicker.value); } catch {}
    };
    stage.append(scenePicker);
    function drawHoloFrame(now) {
      rafId = requestAnimationFrame(drawHoloFrame);
      if (stage.hidden || document.hidden) return;
      const W = stage.clientWidth, H = stage.clientHeight;
      if (!W || !H) return;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      if (W !== lastW || H !== lastH) {
        lastW = W; lastH = H;
        canvas.width = Math.round(W * dpr);
        canvas.height = Math.round(H * dpr);
      }
      readPalette();

      // Round-table turntable physics: smoothly rotate via shortest arc so the speaking/clicked KOL
      // glides to center-front (270°) while EVERY seat stays strictly equidistant (zero bunching!).
      const turnId = turnTargetId();
      const span = tableGeom?.span || 176;
      const desired = turnId && seatNodes.has(turnId) ? -seatNodes.get(turnId).baseDeg : 0;
      const rotDelta = wrapDeg(desired - tableRot, span);
      const ease = reducedMotion ? 1 : 0.07;
      if (Math.abs(rotDelta) > 0.02 || reducedMotion) {
        tableRot += rotDelta * ease;
        if (W >= 900) updateTurntable(tableRot);
      }

      // Monumental 3D chamber counter-pan tied strictly to the turntable rotation (not mouse jitter)
      const targetYaw = -(wrapDeg(tableRot, span) / 90) * 0.24;
      const targetPitch = turnId ? 0.022 : 0;
      camYaw += (targetYaw - camYaw) * (reducedMotion ? 1 : 0.045);
      camPitch += (targetPitch - camPitch) * (reducedMotion ? 1 : 0.045);
      world.style.transform = "";

      const focusId = activeSeatId();
      const focus = focusId ? seatPos.get(focusId) : null;

      if (window.LCStage?.({stage,view,W,H,seatNodes,seatPos,tableRot,wrapDeg,span,focusId,now,beamPin,box,reducedMotion,icons:KIND_ICON})) return;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, W, H);

      const t = reducedMotion ? 0 : now * 0.001;
      const cx = W * 0.5, cy = H * 0.42, fov = Math.max(W, H) * 0.72;
      const floorY = H * 0.26;
      const kAlpha = pal.light ? 0.42 : 0.82;
      const kFocus = pal.light ? 0.62 : 1.0;

      // Additive bloom in dark mode for true luminous hologram look!
      ctx.save();
      ctx.globalCompositeOperation = pal.light ? "source-over" : "lighter";

      // 0. Upper-sky 3D neural constellation lattice (fills upper-left, canopy & upper-right)
      drawSkyLattice(ctx, t, cx, cy, fov, kAlpha);

      // 1. Warm golden + cyan cinematic horizon energy flare
      const hProj = proj3(0, floorY, 580, cx, cy, fov, camYaw, camPitch);
      if (hProj) {
        const hg = ctx.createRadialGradient(hProj.x, hProj.y, 4, hProj.x, hProj.y, W * 0.56);
        hg.addColorStop(0, pal.a3);
        hg.addColorStop(0.18, pal.a1);
        hg.addColorStop(0.48, pal.a2);
        hg.addColorStop(1, "transparent");
        ctx.globalAlpha = 0.2 * kAlpha;
        ctx.fillStyle = hg;
        ctx.fillRect(0, hProj.y - H * 0.25, W, H * 0.42);
      }

      // 2. Reflective neon perspective floor grid + glowing cyan/amber bokeh nodes
      ctx.strokeStyle = pal.a2;
      ctx.lineWidth = 1;
      for (let gx = -9; gx <= 9; gx++) {
        const p1 = proj3(gx * 150, floorY, 40, cx, cy, fov, camYaw, camPitch);
        const p2 = proj3(gx * 150, floorY, 1050, cx, cy, fov, camYaw, camPitch);
        if (!p1 || !p2) continue;
        ctx.globalAlpha = Math.max(0.03, 0.24 - Math.abs(gx) * 0.02) * kAlpha;
        ctx.beginPath(); ctx.moveTo(p1.x, p1.y); ctx.lineTo(p2.x, p2.y); ctx.stroke();
      }
      for (let gz = 1; gz <= 9; gz++) {
        const z = gz * 115;
        const p1 = proj3(-1350, floorY, z, cx, cy, fov, camYaw, camPitch);
        const p2 = proj3(1350, floorY, z, cx, cy, fov, camYaw, camPitch);
        if (!p1 || !p2) continue;
        ctx.globalAlpha = Math.max(0.03, 0.25 - gz * 0.021) * kAlpha;
        ctx.beginPath(); ctx.moveTo(p1.x, p1.y); ctx.lineTo(p2.x, p2.y); ctx.stroke();
      }
      for (let gx = -7; gx <= 7; gx++) {
        for (let gz = 1; gz <= 6; gz++) {
          if ((gx + gz * 3) % 2 !== 0) continue;
          const p = proj3(gx * 150, floorY, gz * 135, cx, cy, fov, camYaw, camPitch);
          if (!p) continue;
          const warm = (gx * 7 + gz * 5) % 3 === 0;
          const pulse = 0.55 + 0.45 * Math.sin(t * 2.2 + gx * 0.9 + gz * 1.3);
          glowDot(ctx, p.x, p.y, (warm ? 2.5 : 3.0) * p.k, warm ? pal.a3 : pal.a2, pulse * 0.68 * kAlpha);
        }
      }

      // 3. Dense 3D Holographic Wireframe Architecture spanning the visible left & right wings
      for (const b of blocks) drawWireBlock(ctx, b, b.xFrac * W, floorY, cx, cy, fov, kAlpha);
      for (const tw of towers) drawHyperboloidTower(ctx, tw, tw.xFrac * W, floorY, t, cx, cy, fov, kAlpha);

      // 4. Upper-Left & Upper-Right Floating 3D Astrolabe / Energy Crystal Totems (visible outside screens!)
      const wingR = Math.min(W, H) * 0.145;
      drawWingTotem(ctx, [-W * 0.58, -H * 0.26, 290], wingR, -1, t, cx, cy, fov, kAlpha);
      drawWingTotem(ctx, [ W * 0.58, -H * 0.26, 290], wingR,  1, t, cx, cy, fov, kAlpha);

      // 5. Central Luminous Geodesic Council Dome + Sweeping Orbital Energy Ribbons
      const domeCenter = [0, floorY - 80, 480];
      drawGeodesicDome(ctx, [0, 0, 480], 175, floorY, t, cx, cy, fov, kAlpha);
      const orbitR = Math.min(W, H) * 0.36;
      drawEnergyRibbon(ctx, domeCenter, orbitR * 1.08, [0.55, t * 0.16, 0.42], t, 0.9, cx, cy, fov, pal.a2, kAlpha * 0.85);
      drawEnergyRibbon(ctx, domeCenter, orbitR * 0.96, [-0.52, -t * 0.2, -0.58], t, -1.1, cx, cy, fov, pal.a2, kAlpha * 0.85);
      drawEnergyRibbon(ctx, domeCenter, orbitR * 0.84, [1.05, t * 0.24, 0.18], t, 1.35, cx, cy, fov, pal.a1, kAlpha * 0.78);

      // 5. Floating 3D ambient cyan & golden stardust motes
      for (const m of motes) {
        const y = ((m.y - t * m.spd + 410) % 820) - 410;
        const p = proj3(m.x, y, m.z, cx, cy, fov, camYaw, camPitch);
        if (!p || p.x < -10 || p.x > W + 10 || p.y < -10 || p.y > H + 10) continue;
        const glow = 0.4 + 0.6 * Math.sin(t * 2.4 + m.phase);
        const col = m.hue === 1 ? pal.a1 : m.hue === 3 ? pal.a3 : pal.a2;
        glowDot(ctx, p.x, p.y, Math.max(0.8, m.r * p.k), col, glow * 0.62 * kAlpha);
      }

      // 6. Focused / Speaking KOL volumetric spotlight column, sonar ripple & energy stream (high-contrast foreground focus!)
      if (focus && W >= 900) {
        const fx = focus.x;
        const fy = focus.y;
        const col = focus.speaking ? pal.a1 : pal.a2;
        const g = ctx.createLinearGradient(fx, fy - 210, fx, fy + 44);
        g.addColorStop(0, "transparent");
        g.addColorStop(0.55, col);
        g.addColorStop(1, "transparent");
        ctx.globalAlpha = (focus.speaking ? 0.28 : 0.18) * kFocus;
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.moveTo(fx - 54, fy - 210);
        ctx.lineTo(fx + 54, fy - 210);
        ctx.lineTo(fx + 22, fy + 44);
        ctx.lineTo(fx - 22, fy + 44);
        ctx.closePath();
        ctx.fill();

        const rPhase = (t * 0.85) % 1;
        ctx.strokeStyle = col;
        ctx.lineWidth = 1.6;
        ctx.globalAlpha = (1 - rPhase) * 0.72 * kFocus;
        ctx.beginPath();
        ctx.ellipse(fx, fy + 26, 22 + rPhase * 64, 7 + rPhase * 20, 0, 0, Math.PI * 2);
        ctx.stroke();

        const tableCx = W / 2, tableCy = 0.685 * H;
        ctx.strokeStyle = col;
        ctx.lineWidth = 1.6;
        ctx.globalAlpha = (focus.speaking ? 0.62 : 0.36) * kFocus;
        ctx.setLineDash([7, 7]);
        ctx.lineDashOffset = -t * 42;
        ctx.beginPath();
        ctx.moveTo(tableCx, tableCy);
        ctx.quadraticCurveTo((tableCx + fx) * 0.5, Math.min(tableCy, fy) - 28, fx, fy);
        ctx.stroke();
        ctx.setLineDash([]);
      }
      ctx.restore();
    }

    rafId = requestAnimationFrame(drawHoloFrame);

    const svg = (tag, attrs, cls) => { const n = document.createElementNS(NS, tag); for (const k in attrs) n.setAttribute(k, attrs[k]); if (cls) n.setAttribute("class", cls); scene.append(n); return n; };
    const ell = (cx, cy, rx, ry, cls) => svg("ellipse", { cx, cy, rx, ry }, cls);
    const place = (n, r) => { Object.assign(n.style, { left: r.x + "px", top: r.y + "px", width: r.w + "px", height: r.h + "px", transform: r.t || "", transformOrigin: r.o || "" }); };

    function seatNode(s, x, y, d, showHand, W, baseDeg, idx, fixed) {
      const station = fixed ? STATION_KEY[s.kind] : null;
      const keyLabel = idx != null && idx < 9 ? String(idx + 1) : (station ? station.key : "");
      const n = el("div", "seat" + (s.speaking ? " speaking" : "") + (s.hand ? " hand" : "") + (fixed ? " station" : ""));
      n.dataset.id = s.id;
      if (keyLabel) n.dataset.key = keyLabel;
      n.style.left = x + "px"; n.style.top = y + "px"; n.style.setProperty("--d", d + "px");
      const nx = W ? ((x / W) - 0.5) * 2 : 0;
      seatPos.set(s.id, { x, y, nx, speaking: !!s.speaking });
      if (baseDeg != null || fixed) seatNodes.set(s.id, { el: n, baseDeg: baseDeg || 0, x, y, speaking: !!s.speaking, fixed: !!fixed });
      const orb = el("button", "orb"); orb.type = "button";
      orb.title = station ? station.tip : (keyLabel ? `${s.name}（按 ${keyLabel} 發言）` : s.name);
      orb.setAttribute("aria-label", s.hand ? `${s.name}：${s.hand}` : s.name);
      if (s.picture) { const img = new Image(); img.alt = ""; img.src = s.picture; img.onerror = () => { img.replaceWith(icon(KIND_ICON[s.kind] || "seatExpert")); }; orb.append(img); }
      else orb.append(icon(KIND_ICON[s.kind] || "seatExpert"));
      orb.onmouseenter = () => { hoverSeat = s.id; syncSeatFocusClasses(); };
      orb.onmouseleave = () => { if (hoverSeat === s.id) hoverSeat = null; syncSeatFocusClasses(); };
      orb.onfocus = () => { hoverSeat = s.id; syncSeatFocusClasses(); };
      orb.onblur = () => { if (hoverSeat === s.id) hoverSeat = null; syncSeatFocusClasses(); };
      orb.onclick = () => activateSeat(s);
      const under = el("div", "under");
      const nameRow = el("div", "nm-row");
      if (keyLabel) {
        const kbd = el("kbd", "key" + (fixed ? " fn" : ""), keyLabel);
        kbd.title = station ? station.tip : (s.hand ? `按 ${keyLabel} 請${s.name}發表意見` : `按 ${keyLabel} 請${s.name}發言`);
        kbd.onclick = () => activateSeat(s);
        nameRow.append(kbd);
      }
      nameRow.append(el("span", "nm", s.name));
      under.append(nameRow);
      if (s.status) {
        const st = el("span", "st");
        st.append(el("i", s.status.link === "ok" ? "" : s.status.link));
        if (s.status.label) st.append(el("span", "", s.status.label));
        if (s.status.asking) st.append(icon(s.kind === "scribe" ? "pen" : "search"));   // looking something up; the scribe: writing the closing list
        st.title = { ok: "連線正常", slow: "更新變慢", off: "更新失敗" }[s.status.link] || "";
        under.append(st);
      }
      if (s.hand && showHand) {
        const hl = el("span", "hl", s.hand); hl.title = s.hand;
        hl.onmouseenter = () => { hoverSeat = s.id; syncSeatFocusClasses(); };
        hl.onmouseleave = () => { if (hoverSeat === s.id) hoverSeat = null; syncSeatFocusClasses(); };
        hl.onclick = () => { lookSeat = s.id; syncSeatFocusClasses(); on.pick?.(s.id); };
        under.append(hl);
      }
      n.append(orb, under);
      seatsEl.append(n);
    }

    function tableDefs() {
      const d = svg("defs", {});
      d.innerHTML =
        '<radialGradient id="tableFill" cx="50%" cy="46%" r="54%">'
        + '<stop offset="0" style="stop-color:var(--accent-2);stop-opacity:.18"/>'
        + '<stop offset="55%" style="stop-color:var(--panel);stop-opacity:.92"/>'
        + '<stop offset="100%" style="stop-color:var(--panel);stop-opacity:.97"/>'
        + '</radialGradient>'
        + '<linearGradient id="beam" x1="0" y1="1" x2="0" y2="0">'
        + '<stop offset="0" style="stop-color:var(--accent-2);stop-opacity:.42"/>'
        + '<stop offset="45%" style="stop-color:var(--accent-2);stop-opacity:.14"/>'
        + '<stop offset="100%" style="stop-color:var(--accent-2);stop-opacity:.02"/>'
        + '</linearGradient>'
        + '<radialGradient id="glow">'
        + '<stop offset="0" style="stop-color:var(--accent-2);stop-opacity:.62"/>'
        + '<stop offset="55%" style="stop-color:var(--accent-2);stop-opacity:.18"/>'
        + '<stop offset="100%" style="stop-color:var(--accent-2);stop-opacity:0"/>'
        + '</radialGradient>';
    }

    function beam(cx, cy, top, sh, half) {
      svg("polygon", { points: `${cx - 30},${cy} ${cx + 30},${cy} ${cx + half},${top + sh} ${cx - half},${top + sh}`, fill: "url(#beam)" });
      svg("line", { x1: cx - 30, y1: cy, x2: cx - half, y2: top + sh }, "beam-edge");
      svg("line", { x1: cx + 30, y1: cy, x2: cx + half, y2: top + sh }, "beam-edge");
      ell(cx, cy, 108, 26, "").setAttribute("fill", "url(#glow)");
      ell(cx, cy, 42, 11, "core-ring");
      ell(cx, cy, 24, 6.5, "core");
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
        seats.forEach((s, k) => seatNode(s, m + 26 + (seats.length > 1 ? (k * (w - 52)) / (seats.length - 1) : 0), y, 38, false, W, null, k));
        place(box, { x: m, y: y + 74, w, h: H - y - 74 - m });
        toastAbove(y - 19);   // above the row of seats: their names touch the box
        syncSeatFocusClasses();
        return;
      }
      const cx = W / 2, cy = 0.685 * H, rx = 0.47 * W, ry = 0.165 * H, top = 0.04 * H, sh = 0.4 * H, x0 = cx - 0.345 * W, gap = 16;
      // an open drawer lay over the end of the box, its errors, 送出 and the second screen's buttons
      const side = stage.querySelector(".drawer:not([hidden])"), w = Math.min(0.69 * W, W - (side ? side.offsetWidth + 16 : 0) - x0);
      const span = 104; // central revolving arc for KOLs (-52°..+52°); support stations anchor outside at ±66°..±82°
      tableGeom = { cx, cy, rx, ry, W, H, span };
      tableDefs();
      ell(cx, cy, rx * 1.14, ry * 1.24, "faint");
      ell(cx, cy, rx * 1.06, ry * 1.12, "arc");
      ell(cx, cy, rx, ry, "tabletop");
      // perspective radial HUD spokes across the tabletop (rotate in sync with the turntable!)
      spokesGroup = svg("g", {});
      for (let i = 0; i < 12; i++) {
        const a = rad(i * 30 + tableRot);
        const ln = document.createElementNS(NS, "line");
        ln.setAttribute("x1", (cx + rx * 0.24 * Math.cos(a)).toFixed(1));
        ln.setAttribute("y1", (cy + ry * 0.24 * Math.sin(a)).toFixed(1));
        ln.setAttribute("x2", (cx + rx * 0.98 * Math.cos(a)).toFixed(1));
        ln.setAttribute("y2", (cy + ry * 0.98 * Math.sin(a)).toFixed(1));
        ln.setAttribute("class", "spoke");
        spokesGroup.append(ln);
      }
      ell(cx, cy, rx, ry, "rim");
      ell(cx, cy, rx * 0.86, ry * 0.86, "rim2");
      ell(cx, cy, rx * 0.56, ry * 0.56, "dash");
      ell(cx, cy, rx * 0.26, ry * 0.26, "rim2");
      if (view.main || two) beam(cx, cy, top, sh, two ? 0.33 * W : 0.21 * W);
      else { ell(cx, cy, 42, 11, "core-ring"); ell(cx, cy, 24, 6.5, "core"); }
      // Screens stay flat in crisp 2D space so text never blurs or skews
      if (two) {
        const sw = (w - gap) / 2;
        place(main, { x: x0, y: top, w: sw, h: sh });
        place(second, { x: x0 + sw + gap, y: top, w: sw, h: sh });
      } else {
        const one = Math.min(w, ((w - gap) / 2) * 1.25);
        place(main, { x: x0 + (w - one) / 2, y: top, w: one, h: sh });
      }
      // Split seats into fixed support stations (scribe, search, echo) and revolving KOL panel (expert, user)
      const indexed = seats.map((s, k) => ({ s, k }));
      const fixedSeats = indexed.filter(({ s }) => isFixedRole(s.kind));
      const panelSeats = indexed.filter(({ s }) => !isFixedRole(s.kind));
      const hasEcho = fixedSeats.some(({ s }) => s.kind === "echo");

      // Anchor fixed staff stations symmetrically on the left & right flanks (no numeric keycaps — click directly)
      for (const { s } of fixedSeats) {
        let deg;
        if (s.kind === "scribe") deg = -82;
        else if (s.kind === "search") deg = -66;
        else if (s.kind === "user") deg = hasEcho ? 66 : 74;
        else deg = 82; // echo anchored on the far-right flank under the rewrite screen
        const a = rad(270 + deg), d = 42;
        seatNode(s, cx + rx * Math.cos(a), cy + ry * Math.sin(a) - d * 0.5, d, true, W, deg, null, true);
      }

      // Distribute revolving KOLs evenly across the central turntable arc (hotkeys 1..N belong strictly to KOLs)
      panelSeats.forEach(({ s }, idx) => {
        const step = panelSeats.length ? span / panelSeats.length : 0;
        const baseDeg = panelSeats.length > 1 ? -span / 2 + (idx + 0.5) * step : 0;
        const a = rad(270 + baseDeg), d = 48 + 12 * Math.cos(rad(baseDeg));
        seatNode(s, cx + rx * Math.cos(a), cy + ry * Math.sin(a) - d * 0.5, d, true, W, baseDeg, idx, false);
      });
      place(box, { x: x0, y: 0.745 * H, w, h: 0.215 * H });
      toastAbove(0.745 * H);
      updateTurntable(tableRot);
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

    // Formulas: `$…$`, `$$…$$`, `\\(…\\)`, `\\[…\\]` in a text, and a formula of the paper. KaTeX is read the
    // first time one shows; what it cannot set (a macro of the paper) stays as its source.
    const MATH = /\$\$([\s\S]+?)\$\$|\\\[([\s\S]+?)\\\]|\\\(([\s\S]+?)\\\)|\$([^\s$](?:[^$\n]*[^\s$])?)\$(?!\d)/g;
    let katexReady = null;
    const loadMath = () => (katexReady ??= new Promise((ok) => {
      const css = el("link"); css.rel = "stylesheet"; css.href = "vendor/katex/katex.min.css";
      const s = el("script"); s.src = "vendor/katex/katex.min.js"; s.onload = () => ok(true); s.onerror = () => ok(false);
      document.head.append(css, s);
    }));
    const formula = (src, display) => {
      const n = el("span", "tex");
      try { window.katex.render(src.replace(/\\label\{[^}]*\}/g, ""), n, { displayMode: display, throwOnError: true, strict: "ignore", output: "html" }); return n; } catch { return null; }
    };
    /** `text` in `node`, its formulas set (at once, or when KaTeX has arrived and the text is still the same). */
    function putText(node, text, whole = false) {
      node.textContent = text; node.dataset.src = text;
      MATH.lastIndex = 0;
      if (!whole && !MATH.test(text)) return;
      const set = () => {
        if (!window.katex || node.dataset.src !== text) return;
        if (whole) { const f = formula(text, true); if (f) node.replaceChildren(f); return; }
        const parts = []; let at = 0;
        MATH.lastIndex = 0; // matchAll starts where the last test() ended
        for (const m of text.matchAll(MATH)) {
          const f = formula(m[1] ?? m[2] ?? m[3] ?? m[4], (m[1] ?? m[2]) != null);
          parts.push(text.slice(at, m.index), f ?? m[0]); at = m.index + m[0].length;
        }
        node.replaceChildren(...parts, text.slice(at));
      };
      if (window.katex) set(); else loadMath().then(set);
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
      } else {
        n = el(b.kind === "text" ? "p" : "pre", "blk" + (b.kind === "text" ? "" : " src"));
        putText(n, b.text, b.kind === "equation");
      }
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
      seatPos.clear(); seatNodes.clear(); spokesGroup = null; tableGeom = null;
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
      if (line.dataset.src !== text) { putText(line, text); if (stuck) line.scrollTop = line.scrollHeight; }
      fade();
    }

    line.addEventListener("scroll", () => { stuck = line.scrollTop + line.clientHeight >= line.scrollHeight - 24; fade(); });
    stage.addEventListener("scroll", fade, true);

    // Keyboard shortcuts (matched via `e.code` so they work even with macOS 注音 / 中文輸入法!):
    // - 1–9: spin that KOL to center-front and let them speak (Option+1–9 while typing)
    // - M (書記: 會議記錄), S (搜尋: 查資料), U (使用者: 用我的語氣重講), E (echo: 叫出改寫)
    window.addEventListener("keydown", (e) => {
      if (stage.hidden || e.metaKey || e.ctrlKey) return;
      if (e.key === "Escape") {
        if (!echoPop.hidden) { toggleEchoPop(false); return; }
        if (searchMode) { setSearchMode(false); return; }
      }
      const t = e.target;
      const typing = t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable);
      if (typing && (!e.altKey || e.isComposing)) return;
      const m = /^(?:Digit|Numpad)([1-9])$/.exec(e.code);
      const digit = m ? Number(m[1]) : (/^[1-9]$/.test(e.key) ? Number(e.key) : 0);
      if (digit) {
        const kols = view.seats.filter((s) => !isFixedRole(s.kind));
        const seat = kols[digit - 1];
        if (!seat) return;
        e.preventDefault();
        activateSeat(seat);
        return;
      }
      for (const [kind, meta] of Object.entries(STATION_KEY)) {
        if (e.code === meta.code) {
          const seat = view.seats.find((s) => s.kind === kind);
          if (!seat) return;
          e.preventDefault();
          activateSeat(seat);
          return;
        }
      }
    });
    sheetOf().addEventListener("scroll", () => {
      if (!doc || performance.now() < mine) return;
      clearTimeout(settle); settle = setTimeout(scrolled, 350);
    });
    addEventListener("pointerdown", (e) => { if (!$("#main .secs").hidden && !e.target.closest?.(".secs, .where")) secMenu(false); });
    addEventListener("keydown", (e) => { if (e.key === "Escape" && !$("#main .secs").hidden) secMenu(false); });
    $(".say-on").onclick = () => on.aloud?.(!view.aloud);
    $("form.input").onsubmit = (e) => {
      e.preventDefault();
      const t = input.value.trim();
      if (!t) return;
      input.value = "";
      if (searchMode) { setSearchMode(false); on.search?.(t); }
      else on.say?.(t);
    };
    input.addEventListener("input", () => { if (input.value.length === 1) on.typing?.(); });
    // 按住說話 is the shared button (commons/ui/choices.js): the words land in the field, ↵ sends them.
    // It sits right before 送出, as next to every field of L-Paper: speaking and sending follow each other.
    if (window.LoreChoices) {
      const mic = LoreChoices.mic(input, () => {});
      mic.addEventListener("pointerdown", () => {
        on.typing?.();
        // In search mode, clear the prefilled highlighted default so spoken words replace it cleanly
        if (searchMode && input.selectionStart === 0 && input.selectionEnd === input.value.length) input.value = "";
      });
      $("#mic").replaceWith(mic);
      const echoMic = LoreChoices.mic(echoIn, () => {});
      $("#echo-mic").replaceWith(echoMic);
    } else {
      $("#mic").remove();
      $("#echo-mic").remove();
    }
    $(".echo-close").onclick = () => toggleEchoPop(false);
    $(".echo-file").onclick = () => on.shareFile?.();
    echoForm.onsubmit = (e) => { e.preventDefault(); const t = echoIn.value.trim(); if (!t) return; echoIn.value = ""; sendEcho(t); };
    new ResizeObserver(() => { draw(); if (!echoPop.hidden) positionEchoPop(); }).observe(stage);

    return {
      /** Draw the room for this view. A change of the speech text alone does not redraw the scene. */
      render(next) {
        const key = (v) => JSON.stringify([v.seats, v.main && (v.main.paper ? [v.main.paper.key, v.main.goto?.n] : v.main.record ? [v.main.record.topic, v.main.record.items, v.main.record.files.length] : [v.main.head, v.main.text, v.main.parts, !!v.main.ask]), v.second && [v.second.head, v.second.text, v.second.parts, v.second.why, (v.second.actions || []).map((a) => [a.label, a.disabled])]]);
        const scene_changed = key(next) !== key(view);
        view = next;
        const sp = (next.seats || []).find((s) => s.speaking)?.id || null;
        if (sp && sp !== lastSpeaking) {
          lastSpeaking = sp;
          lookSeat = sp;
        } else if (!sp) {
          lastSpeaking = null;
        }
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
      redraw: draw,
    };
  }

  window.Room = { mount };
})();
