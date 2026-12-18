// L-Slide quick tools: timeline/step presets (#5), slash insert palette (#6),
// smart spacing guides (#8), and format painter (#9).
// Loaded right before app.js; pure builders are safe to run in Node vm tests.
"use strict";

const QT_EMU_PER_CM = 360000;
const QT_IN = 914400;

function qtLuminance(hex) {
  const n = parseInt(String(hex || "000000").replace(/^#/, ""), 16);
  return 0.2126 * ((n >> 16) & 255) + 0.7152 * ((n >> 8) & 255) + 0.0722 * (n & 255);
}

function qtConnFrame(a, b) {
  return {
    x: Math.round(Math.min(a[0], b[0])),
    y: Math.round(Math.min(a[1], b[1])),
    w: Math.round(Math.abs(b[0] - a[0])),
    h: Math.round(Math.abs(b[1] - a[1])),
    rot: 0,
    flip_h: b[0] < a[0],
    flip_v: b[1] < a[1],
  };
}

function qtAccentHex(paletteList, inkHex, style) {
  const c = style?.palette?.colors ?? {};
  const cand = c.accent ?? c.primary ?? c.highlight ?? c.emphasis;
  if (cand) return String(cand).toUpperCase();
  const pick = (paletteList ?? []).find((x) => {
    const h = String(x.hex || "").toUpperCase();
    return h && h !== inkHex && qtLuminance(h) > 35 && qtLuminance(h) < 210;
  });
  return pick ? pick.hex.toUpperCase() : inkHex;
}

function qtMakeText(lines, tag, align, lookFn) {
  const mkLook = (t) => (lookFn ? lookFn(t, null) : null) ?? { font: "Calibri", size: 14, color: "000000" };
  const look = mkLook(tag);
  return {
    insets: [91440, 45720, 91440, 45720],
    anchor: "ctr",
    wrap: true,
    autofit: "none",
    paras: lines.map((txt) => ({
      align: align ?? "ctr",
      level: 0,
      bullet: { kind: "none" },
      mar_l: 0,
      indent: 0,
      runs: txt ? [{ kind: "text", text: txt, tag, em: null, look: { ...look } }] : [],
      end: { ...look },
    })),
  };
}

/**
 * Pure builder for native lore-canvas timeline & step bar presets.
 * kind: "steps" | "cards" | "ring"
 */
function buildTimelinePreset(kind, steps = 4, env = {}) {
  const n = Math.max(2, Math.min(8, Math.round(steps || 4)));
  const size = env.size ?? { w: 12192000, h: 6858000 };
  const style = env.style ?? null;
  const tag = env.defaultTag ?? "body";
  const lookFn = env.tagLook ?? null;
  const fill = env.defaultFill ?? { kind: "solid", color: "F4F4F5" };
  const baseLine = env.defaultLine ?? { color: "1F2937", width_pt: 1, dash: "solid", head: "none", tail: "none" };
  const ink = String(env.inkColor ?? baseLine.color ?? "1F2937").toUpperCase();
  const accent = qtAccentHex(env.palette ?? [], ink, style);
  const arrowCfg = style?.arrows?.default;
  const arrowColor = String(arrowCfg?.color ?? ink).toUpperCase();
  const arrowWidth = arrowCfg?.width_pt ?? 1.5;
  const arrowTail = arrowCfg?.tail ?? "triangle";
  const sitePick = env.closestSite ?? null;

  let nextId = (env.startId ?? 10) + 1;
  const alloc = () => nextId++;
  const objs = [];

  const connect = (fromObj, toObj, { tail = "none", width_pt = arrowWidth, name = "連接線" } = {}) => {
    const fA = fromObj.frame, fB = toObj.frame;
    const cA = [fA.x + fA.w / 2, fA.y + fA.h / 2];
    const cB = [fB.x + fB.w / 2, fB.y + fB.h / 2];
    let pA, pB, startRef, endRef;
    if (sitePick) {
      const sA = sitePick(fromObj, cB);
      const sB = sitePick(toObj, cA);
      pA = sA.p; pB = sB.p;
      startRef = { id: fromObj.id, site: sA.site };
      endRef = { id: toObj.id, site: sB.site };
    } else {
      const horiz = Math.abs(cB[0] - cA[0]) >= Math.abs(cB[1] - cA[1]);
      if (horiz) {
        const right = cB[0] >= cA[0];
        pA = [right ? fA.x + fA.w : fA.x, cA[1]];
        pB = [right ? fB.x : fB.x + fB.w, cB[1]];
        startRef = { id: fromObj.id, site: right ? 3 : 1 };
        endRef = { id: toObj.id, site: right ? 1 : 3 };
      } else {
        const down = cB[1] >= cA[1];
        pA = [cA[0], down ? fA.y + fA.h : fA.y];
        pB = [cB[0], down ? fB.y : fB.y + fB.h];
        startRef = { id: fromObj.id, site: down ? 2 : 0 };
        endRef = { id: toObj.id, site: down ? 0 : 2 };
      }
    }
    objs.push({
      id: alloc(),
      name,
      type: "connector",
      frame: qtConnFrame(pA, pB),
      geom: "straightConnector1",
      line: { color: arrowColor, width_pt, dash: "solid", head: "none", tail },
      start: startRef,
      end: endRef,
    });
  };

  const marginX = Math.round(size.w * 0.07);
  const availW = size.w - marginX * 2;

  if (kind === "steps") {
    const gap = Math.round(size.w * 0.036);
    const boxW = Math.round((availW - gap * (n - 1)) / n);
    const boxH = Math.round(size.h * 0.24);
    const y = Math.round((size.h - boxH) / 2);
    const boxes = [];
    for (let i = 0; i < n; i++) {
      const x = marginX + i * (boxW + gap);
      const num = String(i + 1).padStart(2, "0");
      const box = {
        id: alloc(),
        name: `步驟 ${num}`,
        type: "shape",
        frame: { x, y, w: boxW, h: boxH, rot: 0 },
        geom: { prst: "roundRect" },
        fill: { ...fill },
        line: { ...baseLine, color: accent, width_pt: Math.max(baseLine.width_pt ?? 1, 1.5) },
        text: qtMakeText([num, `步驟 ${i + 1}`], tag, "ctr", lookFn),
      };
      boxes.push(box);
      objs.push(box);
    }
    for (let i = 0; i < boxes.length - 1; i++) {
      connect(boxes[i], boxes[i + 1], { tail: arrowTail, name: `步驟箭頭 ${i + 1}` });
    }
    return objs;
  }

  if (kind === "cards") {
    const gap = Math.round(size.w * 0.028);
    const cardW = Math.round((availW - gap * (n - 1)) / n);
    const dotS = Math.round(0.36 * QT_IN);
    const axisY = Math.round(size.h * 0.30);
    const cardY = axisY + Math.round(0.55 * QT_IN);
    const cardH = Math.round(size.h * 0.36);

    const centersX = [];
    for (let i = 0; i < n; i++) centersX.push(marginX + i * (cardW + gap) + Math.round(cardW / 2));

    // Horizontal timeline axis behind nodes
    objs.push({
      id: alloc(),
      name: "時間軸線",
      type: "connector",
      frame: qtConnFrame([centersX[0], axisY], [centersX[n - 1], axisY]),
      geom: "straightConnector1",
      line: { color: arrowColor, width_pt: 2, dash: "solid", head: "none", tail: "none" },
    });

    for (let i = 0; i < n; i++) {
      const cx = centersX[i];
      const dot = {
        id: alloc(),
        name: `節點 ${i + 1}`,
        type: "shape",
        frame: { x: Math.round(cx - dotS / 2), y: Math.round(axisY - dotS / 2), w: dotS, h: dotS, rot: 0 },
        geom: { prst: "ellipse" },
        fill: { kind: "solid", color: accent },
        line: { color: accent, width_pt: 1, dash: "solid", head: "none", tail: "none" },
        text: qtMakeText([String(i + 1)], tag, "ctr", lookFn),
      };
      const card = {
        id: alloc(),
        name: `卡片 ${i + 1}`,
        type: "shape",
        frame: { x: marginX + i * (cardW + gap), y: cardY, w: cardW, h: cardH, rot: 0 },
        geom: { prst: "roundRect" },
        fill: { ...fill },
        line: { ...baseLine },
        text: qtMakeText([`階段 ${i + 1}`, "重點說明"], tag, "ctr", lookFn),
      };
      objs.push(dot, card);
      connect(dot, card, { tail: "none", width_pt: 1.25, name: `軸線連接 ${i + 1}` });
    }
    return objs;
  }

  // "ring": alternating timeline (center axis + alternating top/bottom cards)
  const gap = Math.round(size.w * 0.025);
  const cardW = Math.round((availW - gap * (n - 1)) / n);
  const dotS = Math.round(0.34 * QT_IN);
  const midY = Math.round(size.h * 0.50);
  const cardH = Math.round(size.h * 0.25);
  const stemGap = Math.round(0.38 * QT_IN);

  const centersX = [];
  for (let i = 0; i < n; i++) centersX.push(marginX + i * (cardW + gap) + Math.round(cardW / 2));

  objs.push({
    id: alloc(),
    name: "交替時間軸線",
    type: "connector",
    frame: qtConnFrame([centersX[0], midY], [centersX[n - 1], midY]),
    geom: "straightConnector1",
    line: { color: arrowColor, width_pt: 2, dash: "solid", head: "none", tail: "none" },
  });

  for (let i = 0; i < n; i++) {
    const cx = centersX[i];
    const above = i % 2 === 0;
    const dot = {
      id: alloc(),
      name: `節點 ${i + 1}`,
      type: "shape",
      frame: { x: Math.round(cx - dotS / 2), y: Math.round(midY - dotS / 2), w: dotS, h: dotS, rot: 0 },
      geom: { prst: "ellipse" },
      fill: { kind: "solid", color: accent },
      line: { color: accent, width_pt: 1, dash: "solid", head: "none", tail: "none" },
      text: qtMakeText([String(i + 1)], tag, "ctr", lookFn),
    };
    const cardY = above ? midY - stemGap - cardH : midY + stemGap;
    const card = {
      id: alloc(),
      name: `節點卡片 ${i + 1}`,
      type: "shape",
      frame: { x: marginX + i * (cardW + gap), y: Math.round(cardY), w: cardW, h: cardH, rot: 0 },
      geom: { prst: "roundRect" },
      fill: { ...fill },
      line: { ...baseLine },
      text: qtMakeText([`里程碑 ${i + 1}`, "說明內容"], tag, "ctr", lookFn),
    };
    objs.push(dot, card);
    connect(dot, card, { tail: "none", width_pt: 1.25, name: `節點連線 ${i + 1}` });
  }
  return objs;
}

async function insertTimelinePreset(kind, steps = 4) {
  if (!S?.deck || !S?.cur) return;
  const objs = buildTimelinePreset(kind, steps, {
    size: S.deck.size,
    style: S.style,
    startId: maxId(),
    defaultTag: defaultTag(),
    tagLook,
    defaultFill: defaultFill(),
    defaultLine: defaultLine(),
    inkColor: inkColor(),
    palette: paletteHex(),
    closestSite,
  });
  const ops = objs.map((obj) => ({ op: "insert_obj", slide: S.cur, parent: null, index: 9999, obj }));
  const ok = await commit(ops, "插入時序圖");
  if (ok === true) {
    S.sel = objs.map((o) => o.id);
    setFocus("canvas");
    renderOverlay();
    renderSide();
  }
}

// ── Smart Spacing Guides (#8) ────────────────────────────────────────────────
/**
 * Detects equal horizontal/vertical gaps between movingFrame and neighboring frames.
 * Returns { dx, dy, guides } where each guide is:
 *   { spacing: true, axis: "h" | "v", x1, y1, x2, y2, cm }
 */
function computeSpacingGuides(movingFrame, others, tol, { snapX = true, snapY = true } = {}) {
  const res = { dx: 0, dy: 0, guides: [] };
  if (!movingFrame || !others || others.length < 2) return res;

  const roundCm = (emu) => Math.max(0.01, Math.round((emu / QT_EMU_PER_CM) * 100) / 100);
  const mf = movingFrame;

  // Horizontal equal-spacing detection
  if (snapX) {
    const row = others
      .filter((f) => Math.min(mf.y + mf.h, f.y + f.h) - Math.max(mf.y, f.y) > 0)
      .sort((a, b) => a.x - b.x);
    if (row.length >= 2) {
      let best = null;
      const tryCand = (dx, gap, bars) => {
        if (gap <= 1000 || Math.abs(dx) > tol) return;
        if (!best || Math.abs(dx) < Math.abs(best.dx)) best = { dx, gap, bars };
      };

      // Existing positive gaps between adjacent row neighbors
      const gaps = [];
      for (let i = 0; i < row.length - 1; i++) {
        const a = row[i], b = row[i + 1];
        const g = b.x - (a.x + a.w);
        if (g > 1000) {
          const yMid = Math.round((Math.max(a.y, b.y) + Math.min(a.y + a.h, b.y + b.h)) / 2);
          gaps.push({ g, x1: a.x + a.w, x2: b.x, y: yMid });
        }
      }

      for (const ref of gaps) {
        for (const nb of row) {
          const yMid = Math.round((Math.max(mf.y, nb.y) + Math.min(mf.y + mf.h, nb.y + nb.h)) / 2);
          // Moving object to the right of nb at distance ref.g
          const targetR = nb.x + nb.w + ref.g;
          const dxR = targetR - mf.x;
          if (Math.abs(dxR) <= tol) {
            const overlapsAnother = row.some((o) => o !== nb && targetR < o.x + o.w && targetR + mf.w > o.x);
            if (!overlapsAnother) {
              tryCand(dxR, ref.g, [
                { axis: "h", x1: ref.x1, y1: ref.y, x2: ref.x2, y2: ref.y },
                { axis: "h", x1: nb.x + nb.w, y1: yMid, x2: targetR, y2: yMid },
              ]);
            }
          }
          // Moving object to the left of nb at distance ref.g
          const targetL = nb.x - ref.g - mf.w;
          const dxL = targetL - mf.x;
          if (Math.abs(dxL) <= tol) {
            const overlapsAnother = row.some((o) => o !== nb && targetL < o.x + o.w && targetL + mf.w > o.x);
            if (!overlapsAnother) {
              tryCand(dxL, ref.g, [
                { axis: "h", x1: ref.x1, y1: ref.y, x2: ref.x2, y2: ref.y },
                { axis: "h", x1: targetL + mf.w, y1: yMid, x2: nb.x, y2: yMid },
              ]);
            }
          }
        }
      }

      // Centered evenly between two adjacent neighbors L and R
      for (let i = 0; i < row.length - 1; i++) {
        const L = row[i], R = row[i + 1];
        const span = R.x - (L.x + L.w) - mf.w;
        if (span > 2000) {
          const g = span / 2;
          const targetX = L.x + L.w + g;
          const dx = targetX - mf.x;
          if (Math.abs(dx) <= tol) {
            const yMidL = Math.round((Math.max(mf.y, L.y) + Math.min(mf.y + mf.h, L.y + L.h)) / 2);
            const yMidR = Math.round((Math.max(mf.y, R.y) + Math.min(mf.y + mf.h, R.y + R.h)) / 2);
            tryCand(dx, g, [
              { axis: "h", x1: L.x + L.w, y1: yMidL, x2: targetX, y2: yMidL },
              { axis: "h", x1: targetX + mf.w, y1: yMidR, x2: R.x, y2: yMidR },
            ]);
          }
        }
      }

      if (best) {
        res.dx = best.dx;
        const cm = roundCm(best.gap);
        for (const bar of best.bars) res.guides.push({ spacing: true, ...bar, cm });
      }
    }
  }

  // Vertical equal-spacing detection
  if (snapY) {
    const col = others
      .filter((f) => Math.min(mf.x + mf.w, f.x + f.w) - Math.max(mf.x, f.x) > 0)
      .sort((a, b) => a.y - b.y);
    if (col.length >= 2) {
      let best = null;
      const tryCand = (dy, gap, bars) => {
        if (gap <= 1000 || Math.abs(dy) > tol) return;
        if (!best || Math.abs(dy) < Math.abs(best.dy)) best = { dy, gap, bars };
      };

      const gaps = [];
      for (let i = 0; i < col.length - 1; i++) {
        const a = col[i], b = col[i + 1];
        const g = b.y - (a.y + a.h);
        if (g > 1000) {
          const xMid = Math.round((Math.max(a.x, b.x) + Math.min(a.x + a.w, b.x + b.w)) / 2);
          gaps.push({ g, y1: a.y + a.h, y2: b.y, x: xMid });
        }
      }

      for (const ref of gaps) {
        for (const nb of col) {
          const xMid = Math.round((Math.max(mf.x, nb.x) + Math.min(mf.x + mf.w, nb.x + nb.w)) / 2);
          // Below nb
          const targetB = nb.y + nb.h + ref.g;
          const dyB = targetB - mf.y;
          if (Math.abs(dyB) <= tol) {
            const overlapsAnother = col.some((o) => o !== nb && targetB < o.y + o.h && targetB + mf.h > o.y);
            if (!overlapsAnother) {
              tryCand(dyB, ref.g, [
                { axis: "v", x1: ref.x, y1: ref.y1, x2: ref.x, y2: ref.y2 },
                { axis: "v", x1: xMid, y1: nb.y + nb.h, x2: xMid, y2: targetB },
              ]);
            }
          }
          // Above nb
          const targetT = nb.y - ref.g - mf.h;
          const dyT = targetT - mf.y;
          if (Math.abs(dyT) <= tol) {
            const overlapsAnother = col.some((o) => o !== nb && targetT < o.y + o.h && targetT + mf.h > o.y);
            if (!overlapsAnother) {
              tryCand(dyT, ref.g, [
                { axis: "v", x1: ref.x, y1: ref.y1, x2: ref.x, y2: ref.y2 },
                { axis: "v", x1: xMid, y1: targetT + mf.h, x2: xMid, y2: nb.y },
              ]);
            }
          }
        }
      }

      // Centered evenly between two adjacent vertical neighbors T and B
      for (let i = 0; i < col.length - 1; i++) {
        const T = col[i], B = col[i + 1];
        const span = B.y - (T.y + T.h) - mf.h;
        if (span > 2000) {
          const g = span / 2;
          const targetY = T.y + T.h + g;
          const dy = targetY - mf.y;
          if (Math.abs(dy) <= tol) {
            const xMidT = Math.round((Math.max(mf.x, T.x) + Math.min(mf.x + mf.w, T.x + T.w)) / 2);
            const xMidB = Math.round((Math.max(mf.x, B.x) + Math.min(mf.x + mf.w, B.x + B.w)) / 2);
            tryCand(dy, g, [
              { axis: "v", x1: xMidT, y1: T.y + T.h, x2: xMidT, y2: targetY },
              { axis: "v", x1: xMidB, y1: targetY + mf.h, x2: xMidB, y2: B.y },
            ]);
          }
        }
      }

      if (best) {
        res.dy = best.dy;
        const cm = roundCm(best.gap);
        for (const bar of best.bars) res.guides.push({ spacing: true, ...bar, cm });
      }
    }
  }

  return res;
}

// ── Format Painter (#9) ──────────────────────────────────────────────────────
function extractStyle(o, env = {}) {
  if (!o || o.type === "locked" || o.type === "group" || o.type === "table") return null;
  const out = { sourceType: o.type };
  if (o.type === "shape" || o.type === "text") {
    out.fill = o.fill ? structuredClone(o.fill) : { kind: "none" };
    out.line = o.line ? structuredClone(o.line) : null;
  } else if (o.type === "connector") {
    out.line = o.line ? structuredClone(o.line) : null;
  } else if (o.type === "picture") {
    out.line = o.line ? structuredClone(o.line) : null;
  }
  if (o.text?.paras?.length) {
    const firstRun = o.text.paras.flatMap((p) => p.runs ?? []).find((r) => r.kind === "text" || r.kind === "field");
    if (firstRun) {
      out.tag = firstRun.tag ?? (env.tagForLook ? env.tagForLook(firstRun.look) : null);
      out.em = firstRun.em ?? null;
    } else if (o.text.paras[0]?.end && env.tagForLook) {
      out.tag = env.tagForLook(o.text.paras[0].end);
      out.em = null;
    }
  }
  return out;
}

function buildApplyStyleOps(objs, copiedStyle, env = {}) {
  if (!copiedStyle || !objs?.length) return [];
  const slideUid = env.slide ?? null;
  const style = env.style ?? null;
  const lookFn = env.tagLook ?? null;
  const mkSet = (id, path, value) => ({ op: "set_obj", slide: slideUid, id, path, value });
  const ops = [];

  for (const o of objs) {
    if (!o || o.type === "locked" || o.type === "group") continue;
    if (o.type === "shape" || o.type === "text") {
      if (copiedStyle.fill !== undefined && copiedStyle.fill?.kind !== "gradient") {
        ops.push(mkSet(o.id, "/fill", structuredClone(copiedStyle.fill)));
      }
      if (copiedStyle.line !== undefined) {
        const nextLine = copiedStyle.line
          ? { color: copiedStyle.line.color, width_pt: copiedStyle.line.width_pt, dash: copiedStyle.line.dash ?? "solid", head: "none", tail: "none", ...(copiedStyle.line.alpha != null ? { alpha: copiedStyle.line.alpha } : {}) }
          : null;
        ops.push(mkSet(o.id, "/line", nextLine));
      }
    } else if (o.type === "connector" && copiedStyle.line) {
      const cur = o.line ?? { color: copiedStyle.line.color, width_pt: 1.5, dash: "solid", head: "none", tail: "triangle" };
      const nextLine = {
        ...cur,
        color: copiedStyle.line.color,
        width_pt: copiedStyle.line.width_pt ?? cur.width_pt,
        dash: copiedStyle.line.dash ?? cur.dash,
        ...(copiedStyle.line.alpha != null ? { alpha: copiedStyle.line.alpha } : {}),
      };
      if (copiedStyle.sourceType === "connector") {
        if (copiedStyle.line.head) nextLine.head = copiedStyle.line.head;
        if (copiedStyle.line.tail) nextLine.tail = copiedStyle.line.tail;
      }
      ops.push(mkSet(o.id, "/line", nextLine));
    } else if (o.type === "picture" && copiedStyle.line !== undefined) {
      const nextLine = copiedStyle.line
        ? { color: copiedStyle.line.color, width_pt: copiedStyle.line.width_pt, dash: copiedStyle.line.dash ?? "solid", head: "none", tail: "none", ...(copiedStyle.line.alpha != null ? { alpha: copiedStyle.line.alpha } : {}) }
        : null;
      ops.push(mkSet(o.id, "/line", nextLine));
    }

    if (o.text && copiedStyle.tag) {
      const validTag = !style?.tags || style.tags[copiedStyle.tag] ? copiedStyle.tag : null;
      const validEm = copiedStyle.em && (!style?.emphasis || style.emphasis[copiedStyle.em] || copiedStyle.em === "ghost") ? copiedStyle.em : null;
      if (validTag) {
        const nextText = structuredClone(o.text);
        for (const p of nextText.paras ?? []) {
          for (const r of p.runs ?? []) {
            if (r.kind !== "text" && r.kind !== "field") continue;
            r.tag = validTag;
            r.em = validEm;
            const computed = lookFn ? lookFn(validTag, validEm, r.look?.size) : null;
            if (computed) r.look = computed;
          }
          if (!p.runs?.length) {
            const endLook = lookFn ? lookFn(validTag, null) : null;
            if (endLook) p.end = endLook;
          }
        }
        ops.push(mkSet(o.id, "/text", nextText));
      }
    }
  }
  return ops;
}

function copyStyle(o) {
  const target = o ?? (selObjs().length === 1 ? selObjs()[0] : null);
  if (!target) return false;
  const st = extractStyle(target, { tagForLook });
  if (!st) {
    toast("這個物件類型無法複製外觀");
    return false;
  }
  S.copiedStyle = st;
  renderSide();
  toast("已複製外觀（⌥⌘V 套用）");
  return true;
}

async function applyCopiedStyle(objs) {
  if (!S?.copiedStyle) {
    toast("尚未複製外觀，請先選取物件並按 ⌥⌘C");
    return false;
  }
  const targets = objs ?? selObjs();
  if (!targets.length) return false;
  const ops = buildApplyStyleOps(targets, S.copiedStyle, { slide: S.cur, style: S.style, tagLook });
  if (!ops.length) {
    toast("已複製的外觀沒有可套用的屬性");
    return false;
  }
  await commit(ops, "套用外觀");
  return true;
}

// ── Slash Insert Command Palette (#6) ────────────────────────────────────────
function slashCatalog() {
  return [
    { id: "text", label: "文字方塊", kw: "text 文字 方塊 textbox", icon: "text", run: () => setTool("text") },
    { id: "rect", label: "矩形", kw: "rect square 矩形 方塊", icon: "square", run: () => setTool("rect") },
    { id: "roundRect", label: "圓角矩形", kw: "roundrect rounded 圓角 矩形", icon: "rounded", run: () => setTool("roundRect") },
    { id: "ellipse", label: "橢圓", kw: "ellipse circle 橢圓 圓形", icon: "circle", run: () => setTool("ellipse") },
    { id: "polygon", label: "多邊形", kw: "polygon 多邊形 自由形狀", icon: "polygon", run: () => setTool("polygon") },
    { id: "arrow", label: "箭頭", kw: "arrow 箭頭 指標", icon: "arrow", run: () => setTool("arrow") },
    { id: "conn", label: "連接線", kw: "connector line 連接線 線條 肘形", icon: "conn", run: () => setTool("conn-elbow") },
    { id: "table", label: "表格", kw: "table 表格 資料表", icon: "table", run: () => openTableDialog() },
    { id: "eq", label: "方程式", kw: "equation math latex 方程式 數學", icon: "sigma", run: () => openEquation(null) },
    { id: "tl-steps", label: "橫向步驟條", kw: "steps timeline 橫向 步驟條 時序圖 流程", icon: "steps", run: () => insertTimelinePreset("steps", 4) },
    { id: "tl-cards", label: "卡片時間軸", kw: "cards timeline 卡片 時間軸 時序圖", icon: "steps", run: () => insertTimelinePreset("cards", 4) },
    { id: "tl-ring", label: "交替時間軸", kw: "alternating ring timeline 交替 時間軸 時序圖", icon: "steps", run: () => insertTimelinePreset("ring", 4) },
    { id: "icons", label: "向量圖示", kw: "icon svg 向量 圖示 搜尋", icon: "puzzle", run: () => openComponentMenu($("#insComp"), "icons") },
    { id: "flow", label: "流程圖", kw: "flow diagram 流程圖 架構圖", icon: "graph", run: () => window.SCFlow?.create?.() },
    { id: "plot", label: "圖表", kw: "plot chart 圖表 統計 折線 柱狀", icon: "chart", run: () => window.SCPlot?.create?.() },
  ];
}

function openSlashMenu() {
  if (!S?.deck || !S?.cur || document.body.classList.contains("at-home")) return;
  const existing = document.querySelector(".slash-pop");
  if (existing) { existing.remove(); return; }

  const all = slashCatalog();
  let filtered = all;
  let active = 0;

  const pop = document.createElement("div");
  pop.className = "slash-pop";
  pop.setAttribute("role", "dialog");
  pop.setAttribute("aria-label", "快速插入");

  const head = document.createElement("div");
  head.className = "slash-head";
  const badge = document.createElement("span");
  badge.className = "slash-prefix";
  badge.textContent = "/";
  const input = document.createElement("input");
  input.type = "text";
  input.className = "slash-input";
  input.placeholder = "搜尋要插入的物件或時序圖…";
  input.autocomplete = "off";
  head.append(badge, input);

  const list = document.createElement("div");
  list.className = "slash-list";
  list.setAttribute("role", "listbox");

  pop.append(head, list);

  const close = () => {
    pop.remove();
    document.removeEventListener("pointerdown", onOut, true);
  };
  const onOut = (e) => { if (!pop.contains(e.target)) close(); };

  const runItem = (it) => {
    if (!it) return;
    close();
    it.run();
  };

  const renderList = () => {
    list.textContent = "";
    if (!filtered.length) {
      const empty = document.createElement("div");
      empty.className = "empty";
      empty.textContent = "找不到符合的項目";
      list.append(empty);
      return;
    }
    if (active >= filtered.length) active = 0;
    if (active < 0) active = filtered.length - 1;
    filtered.forEach((it, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "slash-item" + (idx === active ? " active" : "");
      btn.setAttribute("role", "option");
      btn.setAttribute("aria-selected", String(idx === active));
      if (typeof icon === "function" && it.icon) btn.append(icon(it.icon));
      const lbl = document.createElement("span");
      lbl.textContent = it.label;
      btn.append(lbl);
      btn.onmouseenter = () => {
        if (active === idx) return;
        active = idx;
        list.querySelectorAll(".slash-item").forEach((el, j) => {
          el.classList.toggle("active", j === active);
          el.setAttribute("aria-selected", String(j === active));
        });
      };
      btn.onclick = () => runItem(it);
      list.append(btn);
    });
    list.querySelector(".slash-item.active")?.scrollIntoView({ block: "nearest" });
  };

  input.addEventListener("input", () => {
    const q = input.value.trim().toLowerCase();
    filtered = q ? all.filter((it) => it.label.toLowerCase().includes(q) || it.kw.toLowerCase().includes(q)) : all;
    active = 0;
    renderList();
  });

  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); return; }
    if (e.key === "ArrowDown") { e.preventDefault(); active = (active + 1) % Math.max(1, filtered.length); renderList(); return; }
    if (e.key === "ArrowUp") { e.preventDefault(); active = (active - 1 + Math.max(1, filtered.length)) % Math.max(1, filtered.length); renderList(); return; }
    if (e.key === "Enter") { e.preventDefault(); runItem(filtered[active]); }
  });

  renderList();
  document.body.append(pop);
  setTimeout(() => {
    document.addEventListener("pointerdown", onOut, true);
    input.focus();
  }, 0);
}

if (typeof document !== "undefined") {
  document.addEventListener("keydown", (ev) => {
    if (ev.key !== "/" || ev.metaKey || ev.ctrlKey || ev.altKey) return;
    if (typeof S === "undefined" || !S.deck || !S.cur || S.editing || S.editingCell) return;
    if (document.body.classList.contains("at-home")) return;
    if (ev.target?.closest?.("input, textarea, select, [contenteditable='true'], dialog")) return;
    if (document.querySelector("dialog[open], .slash-pop")) return;
    ev.preventDefault();
    openSlashMenu();
  });
}
