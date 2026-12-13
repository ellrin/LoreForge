// Side panel (format / animations / slide), dialogs (table, equation,
// components, progressive reveal). Text formatting goes through style-pack tags
// and emphasis tags only — no free font or size.
"use strict";

const CM = 360000;
const h = (tag, attrs = {}, ...kids) => {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v;
    else if (k.startsWith("on")) e[k] = v;
    else if (k === "style") e.style.cssText = v;
    else if (v !== false && v != null) e.setAttribute(k, v === true ? "" : v);
  }
  for (const k of kids.flat()) if (k != null && k !== false) e.append(k.nodeType ? k : document.createTextNode(k));
  return e;
};
const secOpen = (() => { try { return JSON.parse(localStorage.getItem("sc.secOpen") ?? "{}"); } catch { return {}; } })();
const sec = (title, ...kids) => h("div", { class: "sec" }, title ? h("h4", {}, title) : null, ...kids);
function secCard(id, title, ...kids) {
  const open = secOpen[id] ?? true;
  const body = h("div", { class: "sec-body" }, ...kids);
  const chev = h("span", { class: "sec-chev", "aria-hidden": "true" }, open ? "▾" : "▸");
  const head = h("button", { type: "button", class: "sec-head", "aria-expanded": String(open), onclick: () => {
    const next = !(secOpen[id] ?? true);
    secOpen[id] = next;
    try { localStorage.setItem("sc.secOpen", JSON.stringify(secOpen)); } catch {}
    card.dataset.open = String(next);
    head.setAttribute("aria-expanded", String(next));
    chev.textContent = next ? "▾" : "▸";
  } }, h("span", {}, title), chev);
  const card = h("div", { class: "sec-card", "data-sec": id, "data-open": String(open) }, head, body);
  return card;
}
const row = (...kids) => h("div", { class: "row" }, ...kids);
const ib = (icon, label, onclick, pressed) => { const b = iconButton(icon, label, onclick); if (pressed !== undefined) b.setAttribute("aria-pressed", pressed ? "true" : "false"); return b; };

function swatches(cur, onpick, { none = true } = {}) {
  const box = h("div", { class: "swatches" });
  if (none) box.append(h("button", { type: "button", class: "sw none", title: "無", "aria-pressed": cur == null ? "true" : "false", onclick: () => onpick(null) }));
  for (const { hex, name } of paletteHex()) {
    box.append(h("button", { type: "button", class: "sw", title: `${name} #${hex}`, style: `background:#${hex}`, "aria-pressed": cur === hex ? "true" : "false", onclick: () => onpick(hex) }));
  }
  return box;
}

function colorName(hex) {
  if (!hex) return "無";
  const hit = paletteHex().find((p) => p.hex.toUpperCase() === hex.toUpperCase());
  return hit?.name || `#${hex}`;
}

/** Compact color trigger + floating glassmorphic swatch popover (replaces 30+ inline swatches). */
function colorPicker(cur, onpick, { none = true, ariaLabel = "色彩" } = {}) {
  const chip = h("span", { class: cur ? "sw" : "sw none", style: cur ? `background:#${cur}` : "" });
  const btn = h("button", { type: "button", class: "sw-trigger", "aria-label": ariaLabel, "aria-haspopup": "dialog", onclick: (e) => {
    e.stopPropagation();
    const existing = $(".sw-pop");
    const same = existing && existing._anchor === btn;
    existing?.remove();
    if (same) return;
    const pop = h("div", { class: "sw-pop", role: "dialog", "aria-label": ariaLabel },
      swatches(cur, (hex) => { pop.remove(); onpick(hex); }, { none }));
    pop._anchor = btn;
    document.body.append(pop);
    const r = btn.getBoundingClientRect();
    const pw = pop.offsetWidth || 248, ph = pop.offsetHeight || 120;
    const top = r.bottom + 6 + ph > innerHeight - 8 && r.top - ph - 6 > 8 ? r.top - ph - 6 : Math.min(r.bottom + 6, innerHeight - ph - 8);
    const left = Math.max(8, Math.min(r.left, innerWidth - pw - 8));
    pop.style.top = `${top}px`;
    pop.style.left = `${left}px`;
    const close = (ev) => {
      if (ev.type === "keydown" && ev.key !== "Escape") return;
      if (ev.type === "pointerdown" && (pop.contains(ev.target) || btn.contains(ev.target))) return;
      pop.remove();
      document.removeEventListener("pointerdown", close, true);
      document.removeEventListener("keydown", close, true);
    };
    setTimeout(() => {
      document.addEventListener("pointerdown", close, true);
      document.addEventListener("keydown", close, true);
    }, 0);
  } }, chip, h("span", { class: "sw-label" }, colorName(cur)));
  return btn;
}
// Display names for style-pack keys: the pack's own `label`/`name` when it has
// one, else this map, else the key. The key stays visible as secondary text.
const ZH = {
  tags: { "cover-title": "封面標題", venue: "期刊／年份", subtitle: "副標題", title: "標題", body: "內文", "body-dense": "內文（密集）", takeaway: "重點結論", label: "小標", caption: "圖說", table: "表格", reference: "參考文獻", equation: "方程式", note: "註記", heading: "小節標題" },
  emphasis: { key: "關鍵結果", note: "符號註記", "concept-1": "概念 1", "concept-2": "概念 2", "concept-3": "概念 3", strong: "粗體", ghost: "變淡" },
  alpha: { overlay: "遮罩", "overlay-strong": "遮罩（深）", "overlay-light": "遮罩（淺）", "ghost-picture": "變淡圖片", "ghost-picture-light": "變淡圖片（淺）", "ghost-line": "變淡線條" },
  arrows: { default: "標準箭頭", bold: "粗箭頭", elbow: "肘形箭頭", dashed: "虛線箭頭", curved: "曲線箭頭" },
  components: { "numbered-circle": "編號圓圈", "model-trapezoid": "模型梯形", "tab-card": "標籤卡", "highlight-box": "重點框（紅框）", "semantic-overlay": "語意淡色遮罩" },
};
function zh(kind, key) {
  const def = { tags: S.style?.tags, emphasis: S.style?.emphasis, arrows: S.style?.arrows, components: S.style?.components }[kind]?.[key];
  return def?.label ?? def?.name ?? ZH[kind]?.[key] ?? key;
}
function alphaSelect(cur, onpick) {
  const levels = [["100%", 1], ...Object.entries(S.style?.palette?.alpha ?? {}).map(([k, v]) => [`${zh("alpha", k)} ${Math.round(v * 100)}% · ${k}`, v])];
  if (!levels.some(([, v]) => Math.abs(v - cur) < 1e-6)) levels.push([`${Math.round(cur * 100)}%`, cur]);
  const s = h("select", { onchange: (e) => onpick(+e.target.value) }, levels.map(([l, v]) => h("option", { value: v, selected: Math.abs(v - cur) < 1e-6 }, l)));
  return s;
}

// ── Text formatting ───────────────────────────────────────────────────────
function textTargets() {
  return selObjs().filter((o) => o.text || o.type === "table");
}
function eachBody(o, fn) {
  if (o.text) fn(o.text);
  if (o.type === "table") o.rows.forEach((r) => r.cells.forEach((c) => fn(c.text)));
}
async function bodyChange(label, fnRuns, fnParas) {
  if (S.editing) {
    editTransform((tb, sel) => {
      let a = sel.a, b = sel.b;
      if (a.p === b.p && a.o === b.o) { a = { p: a.p, o: 0 }; b = { p: a.p, o: Infinity }; }
      if (fnRuns) fnRuns(runsInRange(tb, a, b).filter((r) => r.kind === "text" || r.kind === "field"));
      if (fnParas) fnParas(selectedParas(tb, sel));
    });
    renderSide();
    return;
  }
  const ops = [];
  for (const o of textTargets()) {
    const c = clone(o);
    eachBody(c, (tb) => {
      if (fnRuns) fnRuns(tb.paras.flatMap((p) => p.runs).filter((r) => r.kind === "text" || r.kind === "field"));
      if (fnParas) fnParas(tb.paras);
    });
    if (o.type === "table") ops.push(setObj(o.id, "/rows", c.rows));
    else ops.push(setObj(o.id, "/text", c.text));
  }
  await commit(ops, label);
}
const applyTag = (tag) => bodyChange("套用標籤", (runs) => runs.forEach((r) => { r.tag = tag; r.look = tagLook(tag, r.em) ?? r.look; }), (paras) => paras.forEach((p) => { if (!p.runs.length) p.end = tagLook(tag) ?? p.end; }));
function applyEm(em, on) {
  return bodyChange("強調", (runs) => runs.forEach((r) => {
    r.em = on ? em : null;
    if (r.tag) r.look = tagLook(r.tag, r.em, r.look.size) ?? r.look;
    else if (on && S.style.emphasis[em]?.color) { r.look = { ...r.look, color: S.style.emphasis[em].color.toUpperCase(), bold: r.look.bold || !!S.style.emphasis[em].bold }; }
  }));
}
const applyPara = (label, fn) => bodyChange(label, null, (paras) => paras.forEach(fn));
const applySize = (size) => bodyChange("字級（標籤範圍內）", (runs) => runs.forEach((r) => { if (r.tag) r.look = { ...r.look, size }; }));

/** Current text info for the panel (from the edit selection or the whole object). */
function textInfo() {
  let tbs = [];
  let paras = [];
  if (S.editing) {
    const root = editRoot();
    const o = findObj(S.editing);
    if (root && o) {
      const tb = domToText(root, S.editOrig);
      const sel = getTextSel(root) ?? { a: { p: 0, o: 0 }, b: { p: 0, o: 0 } };
      paras = selectedParas(tb, sel);
      tbs = [tb];
    }
  } else {
    for (const o of textTargets()) eachBody(o, (tb) => { tbs.push(tb); paras.push(...tb.paras); });
  }
  const runs = paras.flatMap((p) => p.runs).filter((r) => r.kind === "text" && r.text.trim());
  const uniq = (v) => [...new Set(v)];
  return { tbs, paras, runs, tags: uniq(runs.map((r) => r.tag ?? "")), ems: uniq(runs.map((r) => r.em ?? "")) };
}

function textSection() {
  const t = textInfo();
  if (!t.tbs.length) return null;
  const tags = Object.entries(S.style?.tags ?? {});
  const curTag = t.tags.length === 1 ? t.tags[0] : t.tags.length ? "*" : t.paras[0]?.end ? "" : "";
  const sel = h("select", { onchange: (e) => e.target.value && e.target.value !== "*" && applyTag(e.target.value) },
    t.tags.length > 1 ? h("option", { value: "*", selected: true }, "（多個標籤）") : null,
    t.tags.includes("") ? h("option", { value: "", selected: t.tags.length === 1 }, "（未標籤：匯入的格式）") : null,
    tags.map(([k, v]) => h("option", { value: k, selected: curTag === k }, `${zh("tags", k)} ${v.size}pt${v.bold ? " 粗體" : ""} · ${k}`)));
  const ems = h("div", { class: "row em-grid" });
  for (const [k, e] of Object.entries(S.style?.emphasis ?? {})) {
    const on = t.ems.length === 1 && t.ems[0] === k;
    ems.append(h("button", { type: "button", class: "em", "aria-pressed": on ? "true" : "false", title: `${k}${e.meaning ? `：${e.meaning}` : ""}${k === "strong" ? "（⌘B）" : ""}`, onclick: () => applyEm(k, !on) }, h("i", { style: `background:#${e.color ?? "000"}` }), zh("emphasis", k)));
  }
  if (t.ems.some(Boolean)) ems.append(h("button", { type: "button", class: "em em-clear", onclick: () => applyEm(null, false) }, "清除"));
  const tagDef = S.style?.tags?.[curTag];
  const sizeCtl = tagDef?.size_range ? row(h("label", {}, "字級", h("input", { type: "number", step: 0.5, min: tagDef.size_range[0], max: tagDef.size_range[1], value: t.runs[0]?.look.size ?? tagDef.size, onchange: (e) => applySize(Math.min(tagDef.size_range[1], Math.max(tagDef.size_range[0], +e.target.value))) })), h("span", { class: "info" }, `${tagDef.size_range[0]}–${tagDef.size_range[1]}pt`)) : null;
  const p0 = t.paras[0] ?? {};
  const alignSeg = h("div", { class: "seg" }, [["l", "tL", "靠左"], ["ctr", "tC", "置中"], ["r", "tR", "靠右"], ["just", "tJ", "左右對齊"]].map(([v, ic, lab]) => {
    const b = h("button", { type: "button", "aria-pressed": p0.align === v ? "true" : "false", "aria-label": lab, title: lab, onclick: () => applyPara("對齊", (p) => (p.align = v)) });
    b.append(icon(ic));
    return b;
  }));
  const buKind = p0.bullet?.kind === "num" ? "num" : p0.bullet?.kind === "char" ? "char" : "none";
  const setBullet = (kind, scheme) => applyPara("項目符號", (p) => {
    p.bullet = kind === "none" ? { kind: "none" } : kind === "char" ? { kind: "char", ch: (p.level ?? 0) ? "–" : "•" } : { kind: "num", scheme, start: 1 };
    setLevel(p, p.level ?? 0);
  });
  const bullets = h("div", { class: "seg" },
    h("button", { type: "button", "aria-pressed": buKind === "none" ? "true" : "false", onclick: () => setBullet("none") }, "無"),
    h("button", { type: "button", "aria-pressed": buKind === "char" ? "true" : "false", onclick: () => setBullet("char") }, "• 項目"),
    h("button", { type: "button", "aria-pressed": buKind === "num" && p0.bullet.scheme === "arabicPeriod" ? "true" : "false", onclick: () => setBullet("num", "arabicPeriod") }, "1."),
    h("button", { type: "button", "aria-pressed": buKind === "num" && p0.bullet.scheme === "alphaLcPeriod" ? "true" : "false", onclick: () => setBullet("num", "alphaLcPeriod") }, "a."));
  const lvl = row(bullets, ib("outdent", "減少階層", () => applyPara("階層", (p) => setLevel(p, 0))), ib("indent", "增加階層（第 2 層）", () => applyPara("階層", (p) => setLevel(p, 1))));
  const ls = h("select", { onchange: (e) => applyPara("行距", (p) => { p.line = +e.target.value; delete p.line_pt; }) },
    [0.9, 1, 1.15, 1.2, 1.5, 2].map((v) => h("option", { value: v, selected: Math.abs((p0.line ?? 1) - v) < 0.001 }, `${v} 倍`)));
  const before = h("input", { type: "number", step: 1, min: 0, value: p0.before_pt ?? 0, title: "段前 pt", onchange: (e) => applyPara("段距", (p) => (p.before_pt = +e.target.value || undefined)) });
  const tb0 = t.tbs[0];
  const anchor = h("div", { class: "seg" }, [["t", "上"], ["ctr", "中"], ["b", "下"]].map(([v, l]) => h("button", { type: "button", "aria-pressed": tb0?.anchor === v ? "true" : "false", onclick: () => setBodyProp("anchor", v) }, l)));
  return secCard("text", "文字",
    row(h("label", {}, "標籤", sel)),
    sizeCtl,
    ems,
    row(alignSeg, anchor),
    lvl,
    row(h("label", {}, "行距", ls), h("label", {}, "段前", before)),
    t.tags.includes("") ? h("div", { class: "warn-box" }, "部分文字沒有對應的標籤（保留匯入格式）。選一個標籤即可統一。") : null);
}
async function setBodyProp(k, v) {
  if (S.editing) await exitEdit();
  const ops = selObjs().filter((o) => o.text).map((o) => setObj(o.id, `/text/${k}`, v));
  await commit(ops, "文字方塊");
}

// ── Object sections ───────────────────────────────────────────────────────
function arrangeSection(objs) {
  const one = objs.length === 1 ? objs[0] : null;
  const box = h("div", { class: "grid4" });
  let rotRow = null;
  if (one) {
    const f = one.frame;
    // handlers read the object at event time: the field may outlive one panel refresh (it keeps focus)
    const live = () => findObj(one.id)?.frame ?? f;
    const locked = () => !!(S.lockAspect || one.lock_aspect);
    const num = (label, key, scale = CM, digits = 2) => h("label", {}, label, h("input", { type: "number", step: 0.01, "data-k": `frame-${key}`, value: (f[key] / scale).toFixed(digits), onchange: (e) => {
      const cur = live();
      const val = Math.round(+e.target.value * scale);
      const next = { ...cur, [key]: val };
      if (locked() && (key === "w" || key === "h") && cur.w > 0 && cur.h > 0 && val > 0) {
        if (key === "w") next.h = Math.max(1, Math.round(val * (cur.h / cur.w)));
        else next.w = Math.max(1, Math.round(val * (cur.w / cur.h)));
      }
      commit([setObj(one.id, "/frame", next)], key === "w" || key === "h" ? "尺寸" : "位置");
    } }));
    box.append(num("X cm", "x"), num("Y cm", "y"), num("寬 cm", "w"), num("高 cm", "h"));
    rotRow = row(
      h("label", {}, "旋轉°", h("input", { type: "number", step: 1, "data-k": "frame-rot", value: Math.round(f.rot ?? 0), onchange: (e) => commit([setObj(one.id, "/frame", { ...live(), rot: ((+e.target.value % 360) + 360) % 360 })], "旋轉") })),
      h("button", { type: "button", class: "btn small", title: "順時針旋轉 90°", onclick: () => { const cur = live(); commit([setObj(one.id, "/frame", { ...cur, rot: ((Math.round(cur.rot ?? 0) + 90) % 360 + 360) % 360 })], "旋轉"); } }, "↻ 90°"),
      h("button", { type: "button", class: `btn small${locked() ? " on" : ""}`, "aria-pressed": String(locked()), title: "調整寬高時維持等比例", onclick: () => { S.lockAspect = !S.lockAspect; renderSide(); } }, "鎖定比例"));
  }
  const alignTo = (how) => {
    const fs = objs.map((o) => o.frame);
    const b = fs.length === 1 ? { x: 0, y: 0, w: S.deck.size.w, h: S.deck.size.h } : bbox(fs);
    const ops = objs.map((o) => {
      const f = { ...o.frame };
      if (how === "left") f.x = b.x; if (how === "center") f.x = Math.round(b.x + (b.w - f.w) / 2); if (how === "right") f.x = b.x + b.w - f.w;
      if (how === "top") f.y = b.y; if (how === "middle") f.y = Math.round(b.y + (b.h - f.h) / 2); if (how === "bottom") f.y = b.y + b.h - f.h;
      return setObj(o.id, "/frame", f);
    });
    commit(ops, "對齊");
  };
  const distribute = (axis) => {
    if (objs.length < 3) return toast("至少選三個物件才能均分", true);
    const hz = axis === "h";
    const sorted = [...objs].sort((a, b) => (hz ? a.frame.x - b.frame.x : a.frame.y - b.frame.y));
    const total = sorted.reduce((s, o) => s + (hz ? o.frame.w : o.frame.h), 0);
    const first = sorted[0].frame, last = sorted[sorted.length - 1].frame;
    const span = hz ? last.x + last.w - first.x : last.y + last.h - first.y;
    const gap = (span - total) / (sorted.length - 1);
    let pos = hz ? first.x : first.y;
    const ops = sorted.map((o) => { const f = { ...o.frame }; if (hz) { f.x = Math.round(pos); pos += f.w + gap; } else { f.y = Math.round(pos); pos += f.h + gap; } return setObj(o.id, "/frame", f); });
    commit(ops, "均分");
  };
  return secCard("arrange", "排列與尺寸",
    one ? box : null,
    rotRow,
    row(ib("alignL", "靠左對齊", () => alignTo("left")), ib("alignC", "水平置中", () => alignTo("center")), ib("alignR", "靠右對齊", () => alignTo("right")),
      ib("alignT", "靠上對齊", () => alignTo("top")), ib("alignM", "垂直置中", () => alignTo("middle")), ib("alignB", "靠下對齊", () => alignTo("bottom")),
      ib("distH", "水平均分", () => distribute("h")), ib("distV", "垂直均分", () => distribute("v"))),
    row(ib("front", "移到最上層 (⇧⌘])", () => zorder("front")), ib("sendBack", "移到最下層 (⇧⌘[)", () => zorder("back")),
      h("button", { type: "button", class: "btn small", onclick: () => zorder("forward") }, "上移一層"), h("button", { type: "button", class: "btn small", onclick: () => zorder("backward") }, "下移一層")),
    row(ib("group", "群組 (⌘G)", group), ib("ungroup", "取消群組 (⇧⌘G)", ungroup), ib("dup", "複製 (⌘D)", duplicate), ib("trash", "刪除", deleteSel),
      one ? h("label", { class: "row" }, h("input", { type: "checkbox", checked: !!one.hidden, onchange: (e) => commit([setObj(one.id, "/hidden", e.target.checked)], "隱藏物件") }), "隱藏") : null),
    row(!one || one.type === "group" ? h("button", { type: "button", class: `btn small${one?.lock_aspect ? " on" : ""}`, "aria-pressed": String(!!one?.lock_aspect), title: "鎖定比例，字和線一起縮放", onclick: groupAsPicture }, h("span", { "data-icon": "image" }), "一張圖") : null,
      one ? h("button", { type: "button", class: "btn small", onclick: (e) => LoreShell.menu(e.currentTarget, [["png", "PNG"], ["svg", "SVG"], ["pdf", "PDF"]].map(([f, l]) => ({ label: l, run: () => saveObjectImage(f) }))) }, h("span", { "data-icon": "download" }), "另存圖片") : null,
      objs.length ? h("button", { type: "button", class: "btn small", onclick: saveToBrain }, h("span", { "data-icon": "download" }), "存進 L-Brain…") : null,
      one?.type === "group" && one.data?.lore_flow ? h("button", { type: "button", class: "btn small", onclick: () => window.SCFlow?.reedit(one) }, h("span", { "data-icon": "graph" }), "編輯流程圖") : null));
}

function fillLineSection(o) {
  const fill = o.fill ?? { kind: "none" };
  const fillHex = fill.kind === "solid" ? fill.color : null;
  const line = o.line;
  const geoms = [["rect", "矩形"], ["roundRect", "圓角矩形"], ["ellipse", "橢圓"], ["triangle", "三角形"], ["trapezoid", "梯形"], ["parallelogram", "平行四邊形"], ["diamond", "菱形"], ["homePlate", "五邊形箭頭"], ["chevron", "V 形箭頭"], ["rightArrow", "右箭號"]];
  const g = o.geom?.prst;
  return secCard("style", "填色與外框",
    o.type === "shape" || o.type === "text" ? row(h("label", {}, "形狀", h("select", { onchange: (e) => commit([setObj(o.id, "/geom", { prst: e.target.value })], "變更形狀") },
      [...geoms, ...(geoms.some(([k]) => k === g) ? [] : [[g, g === "custom" ? "自由形狀" : g]])].map(([k, l]) => h("option", { value: k, selected: k === g }, l))))) : null,
    row(
      h("span", { class: "fld-lbl" }, "填色"),
      fill.kind === "gradient"
        ? h("span", { class: "info" }, "漸層（保留原樣）")
        : colorPicker(fillHex, (hex) => commit([setObj(o.id, "/fill", hex ? { kind: "solid", color: hex, alpha: fill.alpha ?? 1 } : { kind: "none" })], "填色"), { ariaLabel: "填色" }),
      fill.kind === "solid" ? alphaSelect(fill.alpha ?? 1, (a) => commit([setObj(o.id, "/fill", { ...fill, alpha: a })], "透明度")) : null),
    row(
      h("span", { class: "fld-lbl" }, "外框"),
      colorPicker(line?.color ?? null, (hex) => commit([setObj(o.id, "/line", hex ? { ...(line ?? { width_pt: 1, dash: "solid", head: "none", tail: "none" }), color: hex } : null)], "外框"), { ariaLabel: "外框" })),
    line ? strokeControls(o, line, "/line") : null);
}

function strokeControls(o, line, path) {
  const set = (patch, label) => commit([setObj(o.id, path, { ...line, ...patch })], label);
  return h("div", { class: "sec" },
    row(h("label", {}, "粗細", h("select", { onchange: (e) => set({ width_pt: +e.target.value }, "線條粗細") }, [0.5, 0.75, 1, 1.5, 2.25, 3, 4.5].concat(line.width_pt).filter((v, i, a) => a.indexOf(v) === i).sort((a, b) => a - b).map((v) => h("option", { value: v, selected: v === line.width_pt }, `${v} pt`)))),
      h("label", {}, "樣式", h("select", { onchange: (e) => set({ dash: e.target.value }, "虛線") }, [["solid", "實線"], ["dash", "虛線"], ["sysDash", "短虛線"], ["sysDot", "點線"], ["lgDash", "長虛線"], ["dashDot", "虛點線"]].map(([v, l]) => h("option", { value: v, selected: v === line.dash }, l))))),
    row(h("label", {}, "不透明度", alphaSelect(line.alpha ?? 1, (a) => set({ alpha: a }, "線條透明度")))));
}

function connectorSection(o) {
  const line = o.line ?? { color: inkColor(), width_pt: 1.5, dash: "solid", head: "none", tail: "triangle" };
  const ends = [["none", "無"], ["triangle", "三角"], ["stealth", "尖箭"], ["arrow", "開放"], ["oval", "圓"], ["diamond", "菱形"]];
  const set = (patch, label) => commit([setObj(o.id, "/line", { ...line, ...patch })], label);
  const presets = Object.entries(S.style?.arrows ?? {});
  return secCard("connector", "線條／連接線",
    row(h("div", { class: "seg" }, [["straightConnector1", "直線"], ["bentConnector3", "肘形"], ["curvedConnector3", "曲線"]].map(([v, l]) => h("button", { type: "button", "aria-pressed": o.geom === v ? "true" : "false", onclick: () => commit([setObj(o.id, "/geom", v)], "連接線種類") }, l)))),
    presets.length ? row(h("label", {}, "樣式", h("select", { onchange: (e) => { const a = S.style.arrows[e.target.value]; if (a) commit([setObj(o.id, "/line", { color: a.color.toUpperCase(), width_pt: a.width_pt, dash: a.dash, head: a.head || "none", tail: a.tail, alpha: line.alpha ?? 1 }), setObj(o.id, "/geom", a.connector)], "箭頭樣式"); } }, h("option", { value: "" }, "—"), presets.map(([k]) => h("option", { value: k }, `${zh("arrows", k)} · ${k}`))))) : null,
    row(h("label", {}, "起點", h("select", { onchange: (e) => set({ head: e.target.value }, "箭頭") }, ends.map(([v, l]) => h("option", { value: v, selected: v === line.head }, l)))),
      h("label", {}, "終點", h("select", { onchange: (e) => set({ tail: e.target.value }, "箭頭") }, ends.map(([v, l]) => h("option", { value: v, selected: v === line.tail }, l))))),
    row(h("span", { class: "fld-lbl" }, "色彩"), colorPicker(line.color, (hex) => hex && set({ color: hex }, "線條顏色"), { none: false, ariaLabel: "線條顏色" })),
    strokeControls(o, line, "/line"),
    o.start || o.end ? row(h("span", { class: "info" }, `黏著：${o.start ? `起點→#${o.start.id}` : ""} ${o.end ? `終點→#${o.end.id}` : ""}`), h("button", { type: "button", class: "btn small", onclick: () => commit([setObj(o.id, "/start", null), setObj(o.id, "/end", null)], "解除黏著") }, "解除")) : null);
}

function pictureSection(o) {
  const addMask = () => commit([setObj(o.id, "/masks", [...(o.masks ?? []), { x: 0.35, y: 0.35, w: 0.3, h: 0.3 }])], "白色遮罩");
  const isPlot = !!window.SCPlot?.isPlot?.(o);
  return secCard("picture", "圖片",
    isPlot ? row(h("button", { type: "button", class: "btn small primary", onclick: () => window.SCPlot.reedit(o) }, h("span", { "data-icon": "chart" }), "編輯圖表")) : null,
    row(h("label", {}, "不透明度", alphaSelect(o.alpha ?? 1, (a) => commit([setObj(o.id, "/alpha", a)], "圖片透明度")))),
    row(h("button", { type: "button", class: "btn small", "aria-pressed": S.crop === o.id, onclick: () => { S.crop = S.crop === o.id ? null : o.id; renderOverlay(); renderSide(); } }, h("span", { "data-icon": "crop" }), S.crop === o.id ? "完成裁切" : "裁切"),
      h("button", { type: "button", class: "btn small", onclick: () => { const c = o.crop, f = o.frame; const W = f.w / (1 - c.l - c.r), H = f.h / (1 - c.t - c.b); commit([setObj(o.id, "/crop", { l: 0, t: 0, r: 0, b: 0 }), setObj(o.id, "/frame", { ...f, x: Math.round(f.x - c.l * W), y: Math.round(f.y - c.t * H), w: Math.round(W), h: Math.round(H) })], "重設裁切"); } }, "重設裁切")),
    (o.crop.l || o.crop.t || o.crop.r || o.crop.b) ? h("div", { class: "info" }, `裁切 左 ${(o.crop.l * 100).toFixed(1)}% 上 ${(o.crop.t * 100).toFixed(1)}% 右 ${(o.crop.r * 100).toFixed(1)}% 下 ${(o.crop.b * 100).toFixed(1)}%`) : null,
    row(h("button", { type: "button", class: "btn small", onclick: addMask }, "加白色遮罩"), (o.masks ?? []).length ? h("button", { type: "button", class: "btn small", onclick: () => commit([setObj(o.id, "/masks", [])], "移除遮罩") }, `移除遮罩（${o.masks.length}）`) : null),
    (o.masks ?? []).map((m, i) => row(h("span", { class: "info" }, `遮罩 ${i + 1}`), ...["x", "y", "w", "h"].map((k) => h("input", { type: "number", step: 0.01, min: 0, max: 1, value: m[k].toFixed(2), style: "width:54px", onchange: (e) => { const ms = clone(o.masks); ms[i][k] = +e.target.value; commit([setObj(o.id, "/masks", ms)], "遮罩"); } })))),
    row(h("span", { class: "fld-lbl" }, "外框"), colorPicker(o.line?.color ?? null, (hex) => commit([setObj(o.id, "/line", hex ? { ...(o.line ?? { width_pt: 2.25, dash: "solid", head: "none", tail: "none" }), color: hex } : null)], "圖片外框"), { ariaLabel: "圖片外框" })),
    (o.effects ?? []).length ? h("div", { class: "info" }, `保留的影像效果：${o.effects.join("、")}`) : null);
}

function tableSection(o) {
  const ec = S.editingCell?.id === o.id ? S.editingCell : null;
  const r = ec?.r ?? o.rows.length - 1, c = ec?.c ?? o.cols.length - 1;
  const emptyCell = (src) => ({ text: { insets: [91440, 45720, 91440, 45720], anchor: "t", wrap: true, autofit: "none", paras: [newPara([], "table")] }, borders: [null, null, null, null], ...(src ? { src } : {}) });
  const t = clone(o);
  const save = (label) => commit([setObj(o.id, "", { ...o, cols: t.cols, rows: t.rows, frame: { ...o.frame, w: t.cols.reduce((a, b) => a + b, 0), h: t.rows.reduce((a, b) => a + b.h, 0) } })], label);
  return secCard("table", "表格",
    row(h("button", { type: "button", class: "btn small", onclick: () => { const base = t.rows[r]; t.rows.splice(r + 1, 0, { h: base.h, src: base.src, cells: base.cells.map((x) => emptyCell(x.src)) }); save("插入列"); } }, "下方插入列"),
      h("button", { type: "button", class: "btn small", onclick: () => { if (t.rows.length > 1) { t.rows.splice(r, 1); save("刪除列"); } } }, "刪除列")),
    row(h("button", { type: "button", class: "btn small", onclick: () => { t.cols.splice(c + 1, 0, t.cols[c]); t.rows.forEach((row) => row.cells.splice(c + 1, 0, emptyCell(row.cells[c]?.src))); save("插入欄"); } }, "右方插入欄"),
      h("button", { type: "button", class: "btn small", onclick: () => { if (t.cols.length > 1) { t.cols.splice(c, 1); t.rows.forEach((row) => row.cells.splice(c, 1)); save("刪除欄"); } } }, "刪除欄")),
    ec ? row(h("span", { class: "fld-lbl" }, `格 (${r + 1},${c + 1})`), colorPicker(o.rows[r].cells[c].fill ?? null, (hex) => commit([setObj(o.id, `/rows/${r}/cells/${c}/fill`, hex)], "儲存格底色"), { ariaLabel: "儲存格底色" })) : null);
}

function slidePane() {
  const sl = slide();
  if (!sl) return [];
  const layouts = S.backdrops.map((b) => b.layout);
  const warn = SC.renderWarnings(sl);
  let untagged = 0, runs = 0;
  const visit = (o) => { const tbs = []; if (o.text) tbs.push(o.text); if (o.type === "table") o.rows.forEach((r) => r.cells.forEach((c) => tbs.push(c.text))); if (o.type === "group") o.children.forEach(visit); tbs.forEach((tb) => tb.paras.forEach((p) => p.runs.forEach((r) => { if (r.kind === "text" && r.text.trim()) { runs++; if (!r.tag) untagged++; } }))); };
  sl.objects.forEach(visit);
  return [
    sec("",
      row(h("label", {}, "版面配置", h("select", { onchange: (e) => commit([{ op: "set_slide", slide: sl.uid, path: "/layout", value: e.target.value }], "版面配置") }, layouts.map((l) => h("option", { selected: l === sl.layout }, l))))),
      row(h("label", { class: "row" }, h("input", { type: "checkbox", checked: !!sl.hidden, onchange: hideSlide }), "隱藏（備用頁）")),
      h("div", { class: "info mono" }, `${sl.objects.length} 物件 · ${runs} 段文字 · 未標籤 ${untagged}`)),
    warn.length ? sec("無法完整顯示（匯出原樣保留）", h("ul", { class: "warn-box" }, warn.map((w) => h("li", {}, warningText(w))))) : null,
  ];
}

/** `12 fill:group` → a sentence. */
function warningText(w) {
  const m = /^(\d+) ([a-z-]+):(.*)$/.exec(w);
  if (!m) return w;
  const [, id, kind, d] = m;
  const o = findObj(+id);
  const who = o?.name ? `「${o.name}」` : `物件 #${id}`;
  const fills = { group: "沿用群組的填色", pattern: "圖樣填滿", blip: "圖片填滿", picture: "圖片填滿" };
  switch (kind) {
    case "locked": return `${who}是 ${d} 物件，只能移動，內容無法在這裡編輯。`;
    case "geom": return `${who}的形狀（${d}）以矩形近似顯示。`;
    case "conn": return `${who}的連接線樣式（${d}）以直線近似顯示。`;
    case "pic-effects": return `${who}的圖片效果（${d.split("+").join("、")}）沒有顯示。`;
    case "fill": return `${who}的填色（${fills[d] ?? d}）以淡灰色代替。`;
    default: return `${who}：${kind} ${d}`;
  }
}

function animPane() {
  const sl = slide();
  if (!sl) return [];
  const anims = sl.anims ?? [];
  const names = { appear: "出現", fade: "淡入", fly_in: "飛入", wipe: "擦去", zoom: "縮放" };
  const trig = { click: "按一下", with: "與前一動畫同時", after: "接續前一動畫" };
  const save = (list, label) => commit([{ op: "set_slide", slide: sl.uid, path: "/anims", value: list }], label);
  const one = selObjs()[0];
  let eff = "fade";
  const list = h("ol", { class: "anim-list" }, anims.map((a, i) => {
    const o = findObj(a.obj);
    return h("li", { class: S.sel.includes(a.obj) ? "cur" : "" },
      h("span", { class: "n" }, i + 1),
      h("div", {}, h("div", {}, `${names[a.effect] ?? a.effect} · ${o?.name ?? `#${a.obj}`}`),
        row(h("select", { onchange: (e) => { const l = clone(anims); l[i].trigger = e.target.value; save(l, "動畫觸發"); } }, Object.entries(trig).map(([k, v]) => h("option", { value: k, selected: k === a.trigger }, v))),
          h("select", { onchange: (e) => { const l = clone(anims); l[i].effect = e.target.value; save(l, "動畫效果"); } }, Object.entries(names).map(([k, v]) => h("option", { value: k, selected: k === a.effect }, v))),
          h("input", { type: "number", step: 100, min: 0, value: a.duration_ms, title: "毫秒", style: "width:64px", onchange: (e) => { const l = clone(anims); l[i].duration_ms = +e.target.value; save(l, "動畫時間"); } }))),
      h("div", { class: "row" },
        ib("chevron", "上移", () => { if (!i) return; const l = clone(anims); [l[i - 1], l[i]] = [l[i], l[i - 1]]; save(l, "動畫順序"); }),
        ib("x", "移除", () => { const l = clone(anims); l.splice(i, 1); save(l, "移除動畫"); })));
  }));
  return [sec("",
    one ? row(h("select", { onchange: (e) => (eff = e.target.value) }, Object.entries(names).map(([k, v]) => h("option", { value: k, selected: k === "fade" }, v))),
      h("button", { class: "btn small primary", onclick: () => save([...anims, ...S.sel.map((id) => ({ obj: id, effect: eff, trigger: "click", duration_ms: 500, delay_ms: 0 }))], "加入動畫") }, h("span", { "data-icon": "plus" }), "加入")) : null,
    anims.length ? list : null)];
}

// ── 00 版型: 輔助線, defaults (封面 / 內頁 / 封底), the recipe gallery ──────────
const KIND_NAMES = { cover: "封面", content: "內頁", end: "封底" };
const FILTERS = { academic: "學術", design: "設計", all: "全部" };

/** A recipe thumbnail (lazy: drawn when it scrolls into view). */
const THUMBS = new Map(); // `${deck}|${recipe}|${layout}` → rendered slide node
const thumbSeen = new IntersectionObserver((es) => es.forEach((e) => {
  if (!e.isIntersecting) return;
  thumbSeen.unobserve(e.target);
  const r = recipeById(e.target.dataset.recipe);
  if (!r || e.target.firstChild) return;
  const key = `${S.name}|${r.id}|${e.target.dataset.layout}|${GUIDES.on}`;
  let node = THUMBS.get(key);
  if (!node) { node = recipeThumb(r, e.target.dataset.layout); THUMBS.set(key, node); }
  else if (node.isConnected) node = node.cloneNode(true);
  node.style.transform = `scale(${e.target.clientWidth / SC.px(S.deck.size.w)})`;
  e.target.append(node);
}));
function thumbFrame(r, layout) {
  const f = h("div", { class: "rthumb", "data-recipe": r.id, "data-layout": layout ?? "" });
  let cached = THUMBS.get(`${S.name}|${r.id}|${layout ?? ""}|${GUIDES.on}`);
  if (cached?.isConnected) cached = cached.cloneNode(true);
  if (cached) { f.append(cached); requestAnimationFrame(() => (cached.style.transform = `scale(${f.clientWidth / SC.px(S.deck.size.w)})`)); }
  else thumbSeen.observe(f);
  return f;
}

function arrangePane() {
  const sl = slide();
  if (!sl) return [];
  if (!S.arr) { loadArrangements().then(() => { renderSide(); renderGuides(); }).catch(() => {}); return [h("div", { class: "empty" }, "…")]; }

  const guides = h("label", { class: "row check" }, h("input", { type: "checkbox", checked: GUIDES.on, onchange: (e) => toggleGuides(e.target.checked) }), "輔助線");

  const chips = h("div", { class: "seg filters" }, Object.entries(FILTERS).map(([k, v]) =>
    h("button", { type: "button", "aria-pressed": String(ARR.filter === k), onclick: () => { ARR.filter = k; renderSide(); } }, v)));

  const galleryWrap = h("div", { class: "recipes-wrap" });
  const drawGallery = () => {
    const q = (ARR.query ?? "").trim().toLowerCase();
    const list = S.arr.recipes.filter((r) => {
      if (ARR.filter !== "all" && (ARR.filter === "academic") !== isAcademic(r)) return false;
      if (!q) return true;
      return `${r.name ?? ""} ${r.description ?? ""} ${r.id ?? ""}`.toLowerCase().includes(q);
    });
    const current = sl.arrangement;
    galleryWrap.textContent = "";
    if (!list.length) {
      galleryWrap.append(h("div", { class: "empty" }, "找不到符合的版型"));
      return;
    }
    galleryWrap.append(h("div", { class: "recipes" }, list.map((r) =>
      h("button", { type: "button", class: "recipe", "aria-pressed": String(current === r.id), title: r.description || r.name,
        onclick: () => applyArrangement(r.id) },
        thumbFrame(r, sl.layout),
        h("span", {}, r.name.replace(/^[^｜]*｜/, ""))))));
  };
  const search = h("input", {
    type: "search",
    class: "arr-search",
    placeholder: "篩選版型…",
    value: ARR.query ?? "",
    oninput: (e) => { ARR.query = e.target.value; drawGallery(); },
  });
  drawGallery();

  return [guides, chips, search, galleryWrap];
}

// ── Contextual side panel: pinned task blocks + 4 focused tabs (auto-switches on selection) ──
const OVERLAY_BLOCKS = [
  { id: "polish", title: "排版用字", when: () => POLISH.open && POLISH.name === S.name, kids: () => polishPane(),
    key: () => [POLISH.ver, POLISH.busy ? 1 : 0, S.deck?.slides.map((s) => s.uid).join(",")].join("|"),
    help: "產生簡報後自動做的排版與用字修正。每一項可以單獨復原；用詞一致是建議，按套用才會改。都會進復原紀錄（⌘Z）。" },
  { id: "reveal", title: "漸進揭露", when: () => !!S.reveal, kids: () => revealPane(),
    help: "這一頁複製成數頁，每頁強調一組物件，其餘依底版的規則變淡（圖片透明、文字灰、線條淡）。在投影片上選物件（Shift 多選）後加入步驟，至少兩步。議程加粗：清單的每個第一層項目產生一頁，當前項目加粗。" },
];
const SIDE_TABS = [
  { id: "fmt", title: "格式", kids: () => formatKids(),
    help: "文字只能套用標籤，顏色只從色票挑；字級只能在標籤允許的範圍內調整。連接線：把端點拖到圖形的連接點就會黏著；肘形線中間的黃點可以調整中段位置。" },
  { id: "arr", title: "版型", kids: () => arrangePane(),
    key: () => [S.cur, slide()?.arrangement, slide()?.layout, ARR.filter, !!S.arr, GUIDES.on].join("|"),
    help: "點縮圖就套用到這一頁；按 Enter 或＋新增的頁沿用目前這頁的版型。輔助線是這個版型的構圖線，只在編輯時顯示。圖片位置點兩下或把圖拖進去就能放圖；沒填的位置放映與匯出時不會出現。" },
  { id: "page", title: "頁面", kids: () => slidePane(),
    help: "版面配置來自底版。隱藏的頁是備用頁，匯出時保留、放映時略過。" },
  { id: "anim", title: "動畫", kids: () => animPane(),
    help: "選物件後加入進場動畫，依清單順序播放。通常用漸進揭露代替動畫。" },
];

const SIDE = { tab: "arr", slideTab: "arr", lastSelKey: "" };

/** Pure tab-switching rule: selecting an object auto-focuses "fmt"; clearing selection returns to the last slide tab. */
function nextSideTab(prevTab, prevSlideTab, prevSelKey, curSelKey, hasSelection) {
  if (curSelKey === prevSelKey) return prevTab;
  if (hasSelection) return "fmt";
  return prevTab === "fmt" ? (prevSlideTab || "arr") : prevTab;
}

function setSideTab(id) {
  SIDE.tab = id;
  if (id !== "fmt") SIDE.slideTab = id;
  renderSide();
}

function renderSide() {
  const box = $("#blocks");
  if (!S.deck) { box.textContent = ""; box.dataset.ids = ""; return; }
  if (S.reveal && S.reveal.uid !== S.cur) S.reveal = null;

  const hasSel = S.sel.length > 0 || !!S.editing;
  const selKey = `${S.cur}|${S.sel.join(",")}|${S.editing ?? ""}`;
  const prevTab = SIDE.tab;
  SIDE.tab = nextSideTab(SIDE.tab, SIDE.slideTab, SIDE.lastSelKey, selKey, hasSel);
  SIDE.lastSelKey = selKey;
  if (SIDE.tab !== prevTab && $("#side")) $("#side").scrollTop = 0;

  const overlays = OVERLAY_BLOCKS.filter((b) => !b.when || b.when());
  const active = SIDE_TABS.find((t) => t.id === SIDE.tab) ?? SIDE_TABS[1];
  const structKey = [overlays.map((b) => b.id).join(","), active.id].join("::");

  if (box.dataset.ids !== structKey) {
    box.dataset.ids = structKey;
    box.textContent = "";
    for (const b of overlays) box.append(blockShell(b));
    const tabs = h("div", { class: "side-tabs", role: "tablist", "aria-label": "檢視器" },
      SIDE_TABS.map((t) => h("button", {
        type: "button",
        role: "tab",
        class: "side-tab",
        "data-tab": t.id,
        "aria-selected": String(t.id === active.id),
        onclick: () => setSideTab(t.id),
      }, t.title, t.id === "fmt" ? h("span", { class: "tab-badge", hidden: true }) : null)));
    const head = h("div", { class: "side-active-head" }, h("h3", {}, active.title), helpButton(active.help));
    const body = h("section", { class: "side-body", "data-id": active.id }, head, h("div", { class: "pane" }));
    box.append(tabs, body);
    paintIcons(box);
  }

  // Update selection count badge on 格式 tab
  const badge = box.querySelector('.side-tab[data-tab="fmt"] .tab-badge');
  if (badge) {
    const n = S.sel.length || (S.editing ? 1 : 0);
    badge.hidden = !n;
    badge.textContent = n ? String(n) : "";
  }

  for (const b of overlays) {
    const el = box.querySelector(`.block[data-id="${b.id}"]`);
    if (!el) continue;
    el.dataset.open = "true";
    const pane = el.querySelector(".pane");
    if (b.key) { const k = b.key(); if (pane.dataset.key === k) continue; fillPane(pane, b.kids(), k); continue; }
    fillPane(pane, b.kids(), [b.id, S.cur, S.sel.join(","), S.editing, S.crop, S.reveal ? "r" : ""].join("|"));
  }

  const pane = box.querySelector(`.side-body[data-id="${active.id}"] > .pane`);
  if (pane) {
    if (active.key) {
      const k = active.key();
      if (pane.dataset.key !== k) fillPane(pane, active.kids(), k);
    } else {
      fillPane(pane, active.kids(), [active.id, S.cur, S.sel.join(","), S.editing, S.crop, S.lockAspect ? 1 : 0].join("|"));
    }
  }
}
function blockShell(b) {
  const head = h("div", { class: "block-head" }, h("h3", {}, b.title), helpButton(b.help));
  const close = ib("x", "關閉", () => { if (b.id === "polish") POLISH.open = false; else S.reveal = null; renderSide(); });
  close.classList.add("small");
  close.style.marginLeft = "auto";
  head.append(close);
  return h("section", { class: "block", "data-id": b.id }, head, h("div", { class: "block-body" }, h("div", { class: "pane" })));
}
/** The "?" next to a block title: the only place with explanatory text. */
function helpButton(text) {
  if (!text) return null;
  const b = h("button", { class: "help", "aria-label": "說明", "aria-expanded": "false" }, "?");
  b.onclick = (e) => {
    e.stopPropagation();
    const was = $(".tip");
    was?.remove();
    $$(".help[aria-expanded=true]").forEach((x) => x.setAttribute("aria-expanded", "false"));
    if (was?.dataset.for === text) return;
    const t = h("div", { class: "tip", "data-for": text }, text);
    document.body.append(t);
    const r = b.getBoundingClientRect();
    t.style.top = `${r.bottom + 6}px`;
    t.style.left = `${Math.max(8, Math.min(r.left - 8, innerWidth - t.offsetWidth - 8))}px`;
    b.setAttribute("aria-expanded", "true");
    setTimeout(() => document.addEventListener("pointerdown", () => { t.remove(); b.setAttribute("aria-expanded", "false"); }, { once: true }), 0);
  };
  return b;
}
function fillPane(pane, kids, key) {
  const ae = document.activeElement;
  // a focused number field (X/Y/W/H…) is kept: refresh values in place instead of rebuilding under it
  if (pane.dataset.key === key && ae?.dataset?.k && pane.contains(ae)) {
    const fresh = h("div", {}, ...kids.flat().filter(Boolean));
    const now = $$("[data-k]", pane), next = $$("[data-k]", fresh);
    if (now.length === next.length && now.every((e, i) => e.dataset.k === next[i].dataset.k)) {
      now.forEach((e, i) => { if (e !== ae || +e.value !== +next[i].value) e.value = next[i].value; });
      return;
    }
  }
  pane.dataset.key = key;
  pane.textContent = "";
  for (const k of kids.flat()) if (k) pane.append(k);
  if (!pane.childElementCount) pane.append(h("div", { class: "empty" }, "—"));
  paintIcons(pane);
}
function objKindLabel(o) {
  if (!o) return "";
  if (o.equation) return "方程式";
  if (o.type === "shape") return { rect: "矩形", roundRect: "圓角矩形", ellipse: "橢圓", triangle: "三角形", trapezoid: "梯形", custom: "多邊形" }[o.geom?.prst] ?? "圖形";
  return { text: "文字方塊", picture: "圖片", connector: "線條", table: "表格", group: "群組", locked: "鎖定物件" }[o.type] ?? "物件";
}

function formatKids() {
  const kids = [];
  const objs = selObjs();
  const one = objs.length === 1 ? objs[0] : null;
  const editingObj = S.editing ? findObj(S.editing) : null;
  if (!objs.length && !editingObj) {
    return [h("div", { class: "empty fmt-empty" }, "點選畫布上的物件以調整格式")];
  }
  const target = one ?? editingObj;
  const title = target ? `${objKindLabel(target)} · ${objLabel(target)}` : `已選 ${objs.length} 個物件`;
  const canCopyStyle = one && one.type !== "locked" && one.type !== "group" && one.type !== "table";
  const styleBtns = [];
  if (canCopyStyle) {
    styleBtns.push(h("button", {
      type: "button",
      class: `btn tiny sel-fp${S.copiedStyle ? " armed" : ""}`,
      title: "複製外觀 ⌥⌘C",
      onclick: () => copyStyle(one),
    }, "複製外觀"));
  }
  if (S.copiedStyle && objs.length) {
    styleBtns.push(h("button", {
      type: "button",
      class: "btn tiny primary sel-fp",
      title: "套用外觀 ⌥⌘V",
      onclick: () => applyCopiedStyle(objs),
    }, "套用外觀"));
  }
  kids.push(h("div", { class: "sel-summary" },
    h("span", { class: "sel-summary-title", title }, title),
    styleBtns.length ? h("span", { class: "sel-summary-acts" }, ...styleBtns) : null));
  if (editingObj || textTargets().length) kids.push(textSection());
  if (one) {
    if (one.type === "shape" || one.type === "text") kids.push(fillLineSection(one));
    if (one.type === "connector") kids.push(connectorSection(one));
    if (one.type === "picture") kids.push(pictureSection(one));
    if (one.type === "table") kids.push(tableSection(one));
    if (one.type === "locked") kids.push(secCard("locked", "鎖定物件", h("div", { class: "info" }, one.kind)));
    if (one.equation) kids.push(secCard("eq", "方程式", row(h("button", { type: "button", class: "btn small", onclick: () => openEquation(one) }, h("span", { "data-icon": "sigma" }), "編輯 LaTeX"))));
  }
  if (objs.length) kids.push(arrangeSection(objs));
  return kids;
}

/** KaTeX parse errors → short Chinese hints. */
function katexZh(m) {
  m = String(m).replace(/^KaTeX parse error: /, "");
  let x;
  if (/Unexpected end of input|Expected '\}'|expected '\}'/.test(m)) return "括號沒有成對（少了 }）";
  if ((x = /Undefined control sequence: (\\\S+)/.exec(m))) return `不認得的指令 ${x[1]}`;
  if (/Extra \}/.test(m)) return "多了一個 }";
  if (/Double (sub|super)script/.test(m)) return "上標或下標重複，請用大括號分組";
  return m;
}
/** Where a new object of size w×h goes: the wanted spot (x, y) when free, else the first free place
 *  in the content area (reading order), else one cascade step per object already there. */
function freeSpot(x, y, w = 0, h = 0) {
  const d = Math.round(IN / 8), sz = S.deck.size, m = Math.round(0.4 * IN);
  const objs = (slide()?.objects ?? []).filter((o) => o.type !== "connector" && !o.hidden && !isEmptySlot(o) && slotKind(o) !== "deco" && o.frame.w * o.frame.h < 0.6 * sz.w * sz.h);
  const hit = (px, py) => objs.some((o) => px < o.frame.x + o.frame.w - 1 && px + w > o.frame.x + 1 && py < o.frame.y + o.frame.h - 1 && py + h > o.frame.y + 1);
  if (!hit(x, y)) return [x, y];
  const step = Math.round(IN / 4);
  for (let py = m; py + h <= sz.h - m; py += step) {
    if (!hit(x, py)) return [x, py];
    for (let px = m; px + w <= sz.w - m; px += step) if (!hit(px, py)) return [px, py];
  }
  for (let k = 1; k < 40; k++) if (!objs.some((o) => Math.abs(o.frame.x - (x + k * d)) < d / 2 && Math.abs(o.frame.y - (y + k * d)) < d / 2)) return [x + k * d, y + k * d];
  return [x, y];
}
/** What a person calls an object: its text, else its kind. */
function objLabel(o) {
  const t = (o.text?.paras ?? []).flatMap((p) => p.runs).map((r) => r.text ?? "").join(" ").replace(/\s+/g, " ").trim();
  if (o.equation) return "方程式";
  if (t) return t.length > 14 ? `${t.slice(0, 14)}…` : t;
  return { table: "表格", picture: "圖片", connector: "連接線", group: "群組" }[o.type] ?? o.name ?? `#${o.id}`;
}
/** Rendered size (EMU) of a no-wrap text body, as the canvas draws it. */
async function measureMath(tb) {
  measureText(tb);                       // makes the browser fetch the KaTeX fonts
  try { await document.fonts.ready; } catch {}
  const [w, hh] = measureText(tb);
  return [w + Math.round(0.08 * IN), hh]; // a little air: superscripts and italics overhang the measured box
}
function measureText(tb) {
  const host = h("div", { class: "slide", style: "position:fixed;left:-10000px;top:0;width:4000px;height:2000px;visibility:hidden" });
  const t = SC.renderText(tb, { latex: (m) => S.latex.get(m) });
  host.append(t);
  document.body.append(host);
  const r = $(".tb", t).getBoundingClientRect();
  host.remove();
  const [l, tp, rr, b] = tb.insets;
  return [Math.max(Math.round(0.3 * IN), Math.ceil(r.width * EMU) + l + rr + 2 * EMU), Math.max(Math.round(0.2 * IN), Math.ceil(r.height * EMU) + tp + b)];
}

// ── Dialogs ───────────────────────────────────────────────────────────────
function dialog(build) {
  const d = $("#dlg");
  if (d.open) d.close();
  d.textContent = "";
  d.removeAttribute("style");
  const box = h("div", { class: "dlg" });
  build(box, () => d.close());
  d.append(box);
  paintIcons(d);
  d.showModal();
  return d;
}

function openTableDialog() {
  dialog((box, close) => {
    const r = h("input", { type: "number", min: 1, max: 30, value: 4 }), c = h("input", { type: "number", min: 1, max: 12, value: 3 });
    box.append(h("h3", {}, "插入表格"), row(h("label", {}, "列", r), h("label", {}, "欄", c)), h("div", { class: "info" }, "格式：無樣式、表格格線；文字標籤 table。"),
      h("div", { class: "actions" }, h("button", { class: "btn", onclick: close }, "取消"), h("button", { class: "btn primary", onclick: async () => {
        const nr = +r.value, nc = +c.value;
        const W = Math.round(S.deck.size.w * 0.84), rh = 0.4 * IN;
        const cell = () => ({ text: { insets: [91440, 45720, 91440, 45720], anchor: "t", wrap: true, autofit: "none", paras: [newPara([], "table")] }, borders: [null, null, null, null] });
        const [tx, ty] = freeSpot(Math.round((S.deck.size.w - W) / 2), Math.round(S.deck.size.h / 3), W, Math.round(rh * nr));
        const o = { ...baseObj("table", { x: tx, y: ty, w: Math.round(W), h: Math.round(rh * nr) }, "表格"),
          cols: Array(nc).fill(Math.round(W / nc)), rows: [...Array(nr)].map(() => ({ h: Math.round(rh), cells: [...Array(nc)].map(cell) })), style_id: "{5940675A-B579-460E-94D1-54222C63F5DA}" };
        close();
        await insertObj(o, "插入表格");
      } }, "插入")));
  });
}

function openEquation(o) {
  const run = o?.text?.paras.flatMap((p) => p.runs).find((r) => r.kind === "math");
  const cur = run ? run.latex ?? S.latex.get(run.omml) ?? "" : "";
  dialog((box, close) => {
    const ta = h("textarea", { placeholder: "例如 \\mathcal{L} = \\lambda_1 L_{adv} + \\lambda_2 L_{rec}" }, cur);
    const pv = h("div", { class: "preview" });
    const msg = h("div", { class: "info" }, "存檔時經 pandoc（lore-math）轉成原生 OMML，PowerPoint 可直接編輯。");
    let ok = false;
    const go = h("button", { class: "btn primary", onclick: async () => {
        const latex = ta.value.trim();
        if (!latex || !ok) return;
        const size = S.style?.tags?.equation?.size ?? 14;
        let omml;
        try { omml = (await api("/api/math", { body: { latex, size } })).omml; } catch (e) { toast(e.message, true); return; }
        S.latex.set(omml, latex);
        const look = tagLook("equation") ?? { font: "Cambria Math", size, color: inkColor() };
        const mrun = { kind: "math", text: latex, tag: S.style?.tags?.equation ? "equation" : null, look, omml, latex };
        close();
        if (o) {
          const t = clone(o.text);
          let done = false;
          t.paras.forEach((p) => p.runs.forEach((r, i) => { if (!done && r.kind === "math") { p.runs[i] = { ...r, omml, latex, text: latex }; done = true; } }));
          // only a box that is just the equation follows its size
          const solo = o.text.paras.length === 1 && o.text.paras[0].runs.every((r) => r.kind === "math" || !(r.text ?? "").trim());
          const ops = [setObj(o.id, "/text", t)];
          if (solo && !o.frame.rot) { const [w, hh] = await measureMath(t); ops.push(setObj(o.id, "/frame", { ...o.frame, w, h: hh })); }
          await commit(ops, "編輯方程式");
        } else {
          const tb = { insets: [0, 0, 0, 0], anchor: "t", wrap: false, autofit: "shape", paras: [{ ...newPara([mrun], "equation"), end: look }] };
          const [w, hh] = await measureMath(tb);
          const [x, y] = freeSpot(Math.round((S.deck.size.w - w) / 2), Math.round((S.deck.size.h - hh) / 2), w, hh);
          await insertObj({ ...baseObj("text", { x, y, w, h: hh }, "方程式"), geom: { prst: "rect" }, fill: { kind: "none" }, text: tb, equation: true }, "插入方程式");
        }
      } }, o ? "更新" : "插入");
    const upd = () => {
      const v = ta.value.trim();
      try { katex.render(v || "\\;", pv, { throwOnError: false, displayMode: true }); } catch {}
      let err = null;
      try { if (v) katex.renderToString(v, { throwOnError: true }); } catch (e) { err = e; }
      ok = !!v && !err;
      go.disabled = !ok;
      msg.style.color = err ? "var(--err)" : "";
      msg.textContent = err ? `LaTeX 有錯誤，修正後才能${o ? "更新" : "插入"}：${katexZh(err.message)}` : v ? "存檔時經 pandoc（lore-math）轉成原生 OMML，PowerPoint 可直接編輯。" : "輸入 LaTeX，下方即時預覽。";
    };
    ta.oninput = upd;
    upd();
    box.append(h("h3", {}, o ? "編輯方程式" : "插入方程式"), ta, pv, msg, h("div", { class: "actions" }, h("button", { class: "btn", onclick: close }, "取消"), go));
    setTimeout(() => ta.focus(), 30);
  });
}

/** Add-slide picker popover: pick a layout/structure instead of starting from blank. */
async function openAddSlideMenu(anchor) {
  const existing = $(".add-slide-pop");
  if (existing) { existing.remove(); return; }
  await loadArrangements().catch(() => {});
  const sl = slide();
  let filter = "academic";
  let query = "";

  const pop = h("div", { class: "add-slide-pop", role: "dialog", "aria-label": "新增投影片" });
  const close = () => {
    pop.remove();
    document.removeEventListener("pointerdown", onOut, true);
    document.removeEventListener("keydown", onKey, true);
  };
  const onOut = (e) => { if (!pop.contains(e.target) && !anchor.contains(e.target)) close(); };
  const onKey = (e) => { if (e.key === "Escape") close(); };

  const quickRow = h("div", { class: "asp-quick" },
    h("button", { type: "button", class: "btn small primary", onclick: () => { close(); addArrangedSlide("content"); } }, "沿用目前版型"),
    h("button", { type: "button", class: "btn small", onclick: () => { close(); addArrangedSlide("content", ""); } }, "空白頁"));

  const seg = h("div", { class: "seg filters" });
  const search = h("input", { type: "search", class: "arr-search", placeholder: "搜尋版型（二分、三分、黃金比例…）" });
  const gridWrap = h("div", { class: "asp-grid" });

  const draw = () => {
    seg.textContent = "";
    for (const [k, v] of Object.entries(FILTERS)) {
      seg.append(h("button", { type: "button", "aria-pressed": String(filter === k), onclick: () => { filter = k; draw(); } }, v));
    }
    const q = query.trim().toLowerCase();
    const list = (S.arr?.recipes ?? []).filter((r) => {
      if (filter !== "all" && (filter === "academic") !== isAcademic(r)) return false;
      if (!q) return true;
      return `${r.name ?? ""} ${r.description ?? ""} ${r.id ?? ""}`.toLowerCase().includes(q);
    });
    gridWrap.textContent = "";
    if (!list.length) { gridWrap.append(h("div", { class: "empty" }, "找不到符合的版型")); return; }
    gridWrap.append(h("div", { class: "recipes" }, list.map((r) =>
      h("button", { type: "button", class: "recipe", title: r.description || r.name, onclick: () => { close(); addArrangedSlide("content", r.id); } },
        thumbFrame(r, sl?.layout),
        h("span", {}, r.name.replace(/^[^｜]*｜/, ""))))));
  };
  search.oninput = (e) => { query = e.target.value; draw(); };
  draw();

  pop.append(quickRow, seg, search, gridWrap);
  document.body.append(pop);
  const r = anchor.getBoundingClientRect();
  const pw = Math.min(340, innerWidth - 16);
  pop.style.width = `${pw}px`;
  pop.style.left = `${Math.max(8, Math.min(r.left, innerWidth - pw - 8))}px`;
  pop.style.top = `${Math.min(r.bottom + 6, innerHeight - 360)}px`;
  setTimeout(() => {
    document.addEventListener("pointerdown", onOut, true);
    document.addEventListener("keydown", onKey, true);
    search.focus();
  }, 0);
}

async function insertLoreIcon(ic) {
  const color = `#${inkColor()}`;
  const svg = String(ic.svg || "").replace(/currentColor/g, color);
  if (!svg) return;
  try {
    const bytes = new TextEncoder().encode(svg);
    const r = await api(`${deckApi("/assets")}?ext=svg`, { body: bytes, raw: true });
    const side = Math.round(0.75 * IN);
    const [x, y] = freeSpot(Math.round((S.deck.size.w - side) / 2), Math.round((S.deck.size.h - side) / 2), side, side);
    await insertObj({ ...baseObj("picture", { x, y, w: side, h: side }, ic.title || ic.id), asset: r.asset, crop: { l: 0, t: 0, r: 0, b: 0 }, alpha: 1, clip: "rect" }, `插入圖示 ${ic.title || ic.id}`);
  } catch (e) { toast(e.message, true); }
}

function openComponentMenu(anchor, initialTab = "comp") {
  const existing = $(".comp-pop");
  if (existing) { existing.remove(); return; }
  $(".menu")?.remove();
  const comps = Object.entries(S.style?.components ?? {}).filter(([k]) => k !== "gradient-bar");
  const arrows = Object.entries(S.style?.arrows ?? {});
  let tab = initialTab === "icons" ? "icons" : "comp";
  let look = "line";
  let iconQ = "";
  let iconTimer = null;

  const pop = h("div", { class: "comp-pop", role: "dialog", "aria-label": "元件與圖示" });
  const close = () => {
    pop.remove();
    document.removeEventListener("pointerdown", onOut, true);
    document.removeEventListener("keydown", onKey, true);
  };
  const onOut = (e) => { if (!pop.contains(e.target) && !anchor.contains(e.target)) close(); };
  const onKey = (e) => { if (e.key === "Escape") close(); };

  const tabs = h("div", { class: "seg comp-tabs" });
  const body = h("div", { class: "comp-body" });

  const renderCompTab = () => {
    body.textContent = "";
    let n = 1 + slide().objects.filter((o) => o.geom?.prst === "ellipse" && o.frame.w < 400000).length;
    if (comps.length) {
      body.append(h("div", { class: "comp-hd" }, "風格元件"));
      const list = h("div", { class: "comp-list" });
      for (const [k] of comps) {
        list.append(h("button", { type: "button", class: "comp-item", onclick: async () => {
          close();
          try {
            const [x, y] = freeSpot(Math.round(S.deck.size.w / 2 - IN / 2), Math.round(S.deck.size.h / 2 - IN / 3), IN, Math.round(0.67 * IN));
            const o = await api(deckApi("/component"), { body: { name: k, slide: S.cur, x, y, n: k === "numbered-circle" ? n : 1 } });
            await insertObj(o, `插入${zh("components", k)}`);
          } catch (e) { toast(e.message, true); }
        } }, zh("components", k)));
      }
      body.append(list);
    }
    if (arrows.length) {
      body.append(h("div", { class: "comp-hd" }, "風格箭頭"));
      const list = h("div", { class: "comp-list" });
      for (const [k] of arrows) {
        list.append(h("button", { type: "button", class: "comp-item", onclick: async () => {
          close();
          const a = S.style.arrows[k];
          const [x, y] = freeSpot(Math.round(S.deck.size.w / 2 - IN), Math.round(S.deck.size.h / 2), 2 * IN, Math.round(0.2 * IN));
          await insertObj({ ...baseObj("connector", connFrame([x, y], [x + 2 * IN, y]), zh("arrows", k)), geom: a.connector, line: { color: a.color.toUpperCase(), width_pt: a.width_pt, dash: a.dash, head: a.head || "none", tail: a.tail } }, "插入箭頭");
        } }, zh("arrows", k)));
      }
      body.append(list);
    }
    body.append(h("div", { class: "comp-hd" }, "流程與時序圖"));
    body.append(h("div", { class: "comp-list" },
      h("button", { type: "button", class: "comp-item", onclick: () => { close(); insertTimelinePreset("steps", 4); } }, "橫向步驟條（4 步）"),
      h("button", { type: "button", class: "comp-item", onclick: () => { close(); insertTimelinePreset("cards", 4); } }, "卡片時間軸（4 節點）"),
      h("button", { type: "button", class: "comp-item", onclick: () => { close(); insertTimelinePreset("ring", 4); } }, "交替時間軸（4 節點）"),
      h("button", { type: "button", class: "comp-item", onclick: () => { close(); window.SCFlow?.create?.(); } }, "開啟流程／時序圖編輯器…")));
    if (!comps.length && !arrows.length) body.append(h("div", { class: "empty" }, "這份簡報的風格包沒有元件。"));
  };

  const renderIconTab = () => {
    body.textContent = "";
    const search = h("input", { type: "search", class: "arr-search", placeholder: "搜尋圖示（中英文皆可，如 醫院、server、arrow…）", value: iconQ });
    const lookSeg = h("div", { class: "seg filters" },
      h("button", { type: "button", "aria-pressed": String(look === "line"), onclick: () => { look = "line"; loadIcons(); } }, "線條"),
      h("button", { type: "button", "aria-pressed": String(look === "filled"), onclick: () => { look = "filled"; loadIcons(); } }, "實心"));
    const grid = h("div", { class: "icon-grid" }, h("div", { class: "empty" }, "載入中…"));

    const loadIcons = async () => {
      lookSeg.querySelectorAll("button").forEach((b, i) => b.setAttribute("aria-pressed", String((i === 0 ? "line" : "filled") === look)));
      try {
        const qs = new URLSearchParams({ q: iconQ.trim(), look, limit: "48" });
        const res = await fetch(`/flow/api/icons?${qs}`).then((r) => r.json());
        grid.textContent = "";
        const items = res?.icons ?? [];
        if (!items.length) { grid.append(h("div", { class: "empty" }, "找不到符合的圖示")); return; }
        for (const ic of items) {
          const btn = h("button", { type: "button", class: "icon-cell", title: `${ic.title} (${ic.id})`, onclick: () => { close(); insertLoreIcon(ic); } });
          btn.innerHTML = ic.svg;
          grid.append(btn);
        }
      } catch {
        grid.textContent = "";
        grid.append(h("div", { class: "empty" }, "無法載入圖示庫"));
      }
    };
    search.oninput = (e) => {
      iconQ = e.target.value;
      clearTimeout(iconTimer);
      iconTimer = setTimeout(loadIcons, 140);
    };
    body.append(search, lookSeg, grid);
    loadIcons();
    setTimeout(() => search.focus(), 0);
  };

  const drawTabs = () => {
    tabs.textContent = "";
    tabs.append(
      h("button", { type: "button", "aria-pressed": String(tab === "comp"), onclick: () => { tab = "comp"; drawTabs(); renderCompTab(); } }, "風格元件"),
      h("button", { type: "button", "aria-pressed": String(tab === "icons"), onclick: () => { tab = "icons"; drawTabs(); renderIconTab(); } }, "向量圖示"));
  };
  drawTabs();
  if (tab === "icons") renderIconTab();
  else renderCompTab();

  pop.append(tabs, body);
  document.body.append(pop);
  const r = anchor.getBoundingClientRect();
  const pw = Math.min(312, innerWidth - 16);
  pop.style.width = `${pw}px`;
  pop.style.left = `${Math.max(8, Math.min(r.left, innerWidth - pw - 8))}px`;
  pop.style.top = `${Math.min(r.bottom + 6, innerHeight - 360)}px`;
  setTimeout(() => {
    document.addEventListener("pointerdown", onOut, true);
    document.addEventListener("keydown", onKey, true);
  }, 0);
}

/** Progressive reveal, docked in the side panel (the slide stays clickable). */
function openReveal() {
  const sl = slide();
  if (!sl) return;
  S.reveal = { uid: sl.uid, steps: [], mode: "ghost", future: "ghost", agenda: null };
  togglePanel("side", true);
  renderSide();
}
function agendaCount(o) {
  return o.text.paras.filter((p) => !(p.level ?? 0) && p.runs.some((r) => r.kind === "math" || (r.text ?? "").trim())).length;
}
function revealPane() {
  const R = S.reveal;
  const sl = slide();
  const close = () => { S.reveal = null; renderSide(); };
  const list = h("ol", { class: "steps" });
  R.steps.forEach((st, i) => list.append(h("li", {}, h("b", {}, `步驟 ${i + 1}`), h("span", { class: "ids" }, st.map((id) => (findObj(id) ? objLabel(findObj(id)) : `#${id}`)).join("、")), ib("x", "移除這個步驟", () => { R.steps.splice(i, 1); renderSide(); }))));
  const lists = sl.objects.filter((o) => o.text && agendaCount(o) > 1);
  if (R.agenda == null || !lists.some((o) => o.id === R.agenda)) R.agenda = lists.find((o) => S.sel.includes(o.id))?.id ?? lists[0]?.id ?? null;
  const ghostBox = h("div", { class: "sec" },
    row(h("button", { class: "btn small primary", disabled: !S.sel.length, onclick: () => { R.steps.push([...S.sel]); S.sel = []; renderOverlay(); renderSide(); } }, h("span", { "data-icon": "plus" }), `步驟 ${R.steps.length + 1}${S.sel.length ? `（${S.sel.length}）` : ""}`)),
    list,
    row(h("label", {}, "之後的物件", h("select", { onchange: (e) => (R.future = e.target.value) }, h("option", { value: "ghost", selected: R.future === "ghost" }, "變淡"), h("option", { value: "hide", selected: R.future === "hide" }, "先隱藏")))));
  const agendaBox = h("div", { class: "sec" },
    lists.length ? row(h("label", {}, "清單", h("select", { onchange: (e) => (R.agenda = +e.target.value) }, lists.map((o) => h("option", { value: o.id, selected: o.id === R.agenda }, `${objLabel(o)} · ${agendaCount(o)} 項`))))) : h("div", { class: "empty" }, "—"));
  const pick = (m) => { R.mode = m; renderSide(); };
  const seg = h("div", { class: "seg" },
    h("button", { "aria-pressed": R.mode === "ghost" ? "true" : "false", onclick: () => pick("ghost") }, "複製頁＋變淡"),
    h("button", { "aria-pressed": R.mode === "agenda" ? "true" : "false", onclick: () => pick("agenda") }, "議程加粗"));
  const g = S.style?.ghost;
  const ready = R.mode === "ghost" ? R.steps.length >= 2 : R.agenda != null;
  return [h("div", { class: "pane-inner sec" },
    seg,
    R.mode === "ghost" ? ghostBox : agendaBox,
    R.mode === "ghost" && g ? h("div", { class: "info mono" }, `變淡：圖片 ${Math.round(g.picture_alpha * 100)}%、線條 ${Math.round(g.line_alpha * 100)}%、填色 ${Math.round((g.fill_alpha || g.line_alpha) * 100)}%、文字 #${g.text_color}`) : null,
    h("div", { class: "actions row" }, h("button", { class: "btn small", onclick: close }, "取消"), h("button", { class: "btn small primary", disabled: !ready, title: ready ? "" : "至少兩個步驟", onclick: async () => {
      // a connector appears with the step of the shape it points to (else the one it starts from)
      const stepOf = (id) => R.steps.findIndex((st) => st.includes(id));
      const steps = R.steps.map((st) => [...st]);
      for (const c of sl.objects.filter((o) => o.type === "connector" && stepOf(o.id) < 0)) {
        const i = [c.end?.id, c.start?.id].map((id) => (id == null ? -1 : stepOf(id))).find((k) => k >= 0);
        if (i != null && i >= 0) steps[i].push(c.id);
      }
      const spec = R.mode === "ghost" ? { mode: "ghost", steps, future: R.future } : { mode: "agenda", obj: R.agenda, em: "strong" };
      await serial(async () => {
        try { absorb(await api(deckApi("/reveal"), { body: { slide: R.uid, spec } })); S.reveal = null; renderSide(); toast("已產生漸進揭露頁"); } catch (e) { toast(e.message, true); }
      });
    } }, R.mode === "ghost" ? `產生 ${R.steps.length} 頁` : "產生")))];
}


// ── 排版用字 report (decks/<name>/polish.json, docs/paper-deck.md): the 論文報告 job writes it;
// opened with ?polish=1 after the job, or from the AI menu. 復原／套用 go through Rust
// (POST /api/decks/{name}/polish/{item}), so they are ordinary undoable edits. ──
const POLISH = { name: null, rep: null, open: false, ver: 0, busy: false };
const polishHasContent = (rep) => Boolean(rep?.items?.length || rep?.notes?.length);

async function loadPolish(name, open) {
  try {
    const rep = await api(`/api/decks/${encodeURIComponent(name)}/polish`);
    if (S.name !== name) return;
    Object.assign(POLISH, { name, rep, ver: POLISH.ver + 1 });
    if (open && polishHasContent(rep)) showPolish();
    else renderSide();
  } catch {}
}

/** AI menu → 排版用字: the report of a deck a 論文報告 job made. */
async function openPolish() {
  if (!S.name) return;
  if (POLISH.name !== S.name) await loadPolish(S.name, false);
  if (!polishHasContent(POLISH.rep)) { toast("這份簡報沒有排版用字報告"); return; }
  showPolish();
}

/** The report block, first in the right panel (the drawer is opened on narrow windows). */
function showPolish() {
  POLISH.open = true;
  renderSide();
  const side = $("#side"), r = side?.getBoundingClientRect();
  if (r && (r.width === 0 || r.left >= innerWidth - 4)) shell.drawer?.("right", true);
  $(`.block[data-id="polish"]`)?.scrollIntoView({ block: "start" });
}

async function recheckPolish() {
  if (!S.name || POLISH.busy) return;
  POLISH.busy = true;
  POLISH.ver++;
  renderSide();
  await exitEdit();
  const name = S.name;
  try {
    const rep = await serial(() => api(`/api/decks/${encodeURIComponent(name)}/polish`, { body: {} }));
    if (S.name !== name) return;
    if (rep.items?.some((i) => i.state === "applied")) {
      const fresh = await api(`/api/decks/${encodeURIComponent(name)}`);
      if (S.name === name && fresh?.deck) {
        S.deck = fresh.deck;
        S.status = fresh.status;
        if ("file" in fresh) setFile(fresh.file);
        undoButtons();
      }
    }
    Object.assign(POLISH, { name, rep, ver: POLISH.ver + 1 });
    renderAll();
    toast("已完成重新檢查");
  } catch (e) {
    toast(e.message, true);
  } finally {
    POLISH.busy = false;
    POLISH.ver++;
    renderSide();
  }
}

async function polishAct(it, action) {
  if (POLISH.busy) return;
  POLISH.busy = true;
  await exitEdit();
  try {
    const r = await serial(() => api(deckApi(`/polish/${it.id}`), { body: { action } }));
    Object.assign(it, r.item);
    POLISH.ver++;
    absorb(r);
  } catch (e) { toast(e.message, true); } finally { POLISH.busy = false; }
}

function polishPane() {
  const items = POLISH.rep?.items ?? [];
  const notes = POLISH.rep?.notes ?? [];
  const no = (uid) => S.deck.slides.findIndex((s) => s.uid === uid) + 1;
  const line = (it, btn) => h("li", { class: `pol ${it.state}` },
    h("button", { class: "pg mono", title: "到這一頁", onclick: () => no(it.slide) && gotoSlide(it.slide) }, no(it.slide) ? String(no(it.slide)) : "—"),
    h("span", { class: "msg" }, it.message),
    btn);
  const act = (it) => {
    if (it.state === "applied") return h("button", { class: "btn small", onclick: () => polishAct(it, "undo") }, "復原");
    if (it.state === "suggested" || it.state === "undone") return h("button", { class: "btn small", onclick: () => polishAct(it, "apply") }, "套用");
    return h("span", { class: "st" }, "手動");
  };
  // the model's one-term-per-concept suggestions are deck-wide (no object)
  const terms = items.filter((i) => i.check === 6 && i.object == null && i.state !== "manual");
  const fixes = items.filter((i) => !terms.includes(i));
  const summary = [
    notes.length ? `注意 ${notes.length}` : null,
    items.length ? `項目 ${items.length}` : null,
  ].filter(Boolean).join(" · ") || "沒有要修正的";
  const kids = [
    h("div", { class: "pol-head" },
      h("span", { class: "pol-sum" }, summary),
      h("button", { type: "button", class: "btn small", disabled: POLISH.busy, onclick: recheckPolish },
        h("span", { "data-icon": "refresh" }),
        POLISH.busy ? "檢查中…" : "重新檢查")),
  ];
  if (notes.length) {
    kids.push(h("div", { class: "pol-warn", role: "status", "aria-label": "注意" },
      h("div", { class: "pol-warn-head" }, "注意"),
      h("ul", { class: "info polish-notes" }, ...notes.map((n) => h("li", {}, n)))));
  }
  if (fixes.length) kids.push(sec(`修正 ${fixes.filter((i) => i.state === "applied").length}`, h("ul", { class: "pol-list" }, fixes.map((i) => line(i, act(i))))));
  if (terms.length) kids.push(sec(`用詞 ${terms.length}`, h("ul", { class: "pol-list" }, terms.map((i) => line(i, act(i))))));
  if (!notes.length && !fixes.length && !terms.length) kids.push(h("div", { class: "empty" }, "沒有要修正的"));
  return kids;
}
