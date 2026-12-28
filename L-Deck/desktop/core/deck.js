/*
 * L-Deck 核心：橋接 Swift、載入小工具、主題切換、Monolith 收束外殼、多螢幕純鏡像同步、版面編輯。
 */

const bridge = window.webkit?.messageHandlers?.deck;
const listeners = new Map();
const lastValue = new Map();

let mockImpl;   // 不在 App 裡（例如用 Chrome 預覽）時改用假資料
async function call(method, params = null) {
  if (bridge) return bridge.postMessage({ method, params });
  mockImpl ||= (await import('./mock.js')).createMock(emit);
  return mockImpl(method, params);
}

function on(channel, fn, { replay = true } = {}) {
  if (!listeners.has(channel)) listeners.set(channel, new Set());
  listeners.get(channel).add(fn);
  if (replay && lastValue.has(channel)) { try { fn(lastValue.get(channel)); } catch (e) { console.error(e); } }
  return () => listeners.get(channel)?.delete(fn);
}

function emit(channel, payload) {
  lastValue.set(channel, payload);
  listeners.get(channel)?.forEach(fn => { try { fn(payload); } catch (e) { console.error(`[${channel}]`, e); } });
}

window.__deck = { receive: ({ c, p }) => emit(c, p) };

// JS 錯誤寫到 ~/Library/Logs/NeonDeck.log
window.addEventListener('error', e => call('log', `ERROR ${e.message} @ ${e.filename}:${e.lineno}`).catch(() => {}));
window.addEventListener('unhandledrejection', e => call('log', `REJECT ${e.reason?.stack || e.reason}`).catch(() => {}));
const _cerr = console.error;
console.error = (...a) => { _cerr(...a); call('log', 'console.error ' + a.map(x => x?.stack || String(x)).join(' ')).catch(() => {}); };

// ---------------------------------------------------------------------------

const DEFAULT_THEME = 'v4-monolith-zen';
const desktop = document.getElementById('desktop');
const themeLink = document.getElementById('theme-css');
const SNAP = 8;

let layout = { theme: DEFAULT_THEME, widgets: {}, positions: {} };
let available = { widgets: [], themes: [] };
let info = {};
let editing = false;
let shellSpec = null;          // 目前主題的 monolith 設定（null = 自由擺放模式）
const mounted = new Map();     // id -> { id, def, el, inst, unsubs }

const uid = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 6);
const snap = v => Math.round(v / SNAP) * SNAP;

// ---------- 依螢幕解析度的版面（自由擺放模式用） ----------

const LEGACY_REF = [1512, 982];
let view = { key: '', entry: null, s: 1 };

const screenKey = () => `${innerWidth}x${innerHeight}`;
const themeScreens = (t = layout.theme) => (layout.positions[t] ||= {});
const isRect = v => v && typeof v === 'object' && typeof v.x === 'number';

function normalizeScreens(p, ref = LEGACY_REF) {
  if (!p || typeof p !== 'object') return {};
  const vals = Object.values(p);
  if (vals.length && vals.every(isRect)) return { [`${ref[0]}x${ref[1]}`]: { ref: [...ref], items: p } };
  for (const [k, e] of Object.entries(p)) if (!e?.items || !Array.isArray(e.ref)) delete p[k];
  return p;
}

function pickEntry() {
  const screens = themeScreens();
  const key = screenKey();
  if (screens[key]) return screens[key];
  const W = innerWidth, H = innerHeight;
  let best = null, bestScore = Infinity;
  for (const e of Object.values(screens)) {
    const [w, h] = e.ref;
    const score = Math.abs(Math.log((W / H) / (w / h))) * 4 + Math.abs(Math.log((W * H) / (w * h)));
    if (score < bestScore) { bestScore = score; best = e; }
  }
  return best || (screens[key] = { ref: [W, H], items: {} });
}

function applyView() {
  if (shellSpec?.shell === 'monolith') {
    view.s = 1;
    Object.assign(desktop.style, { inset: '0', left: '', top: '', width: '', height: '', transformOrigin: '', transform: '' });
    return;
  }
  const [w, h] = view.entry.ref;
  const s = Math.min(innerWidth / w, innerHeight / h);
  const ox = Math.round((innerWidth - w * s) / 2), oy = Math.round((innerHeight - h * s) / 2);
  view.s = s;
  Object.assign(desktop.style, {
    inset: 'auto', left: '0', top: '0', width: w + 'px', height: h + 'px',
    transformOrigin: '0 0',
    transform: s === 1 && !ox && !oy ? '' : `translate(${ox}px, ${oy}px) scale(${s})`,
  });
}

function selectView() {
  view.key = screenKey();
  view.entry = pickEntry();
  applyView();
}

const pos = () => view.entry.items;

function ownPos() {
  const screens = themeScreens();
  if (screens[view.key] !== view.entry) {
    view.entry = screens[view.key] = structuredClone(view.entry);
  }
  return view.entry.items;
}

const eachEntry = fn => Object.values(themeScreens()).forEach(fn);

let saveTimer;
function saveLayout() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => call('saveLayout', layout).catch(console.error), 300);
  reportHits();
}

// ---------- Monolith 收束外殼（左側垂直光柱單項滑出 + 中置環鐘 + 底部無框微狀態） ----------

let mz = null;  // { railEl, drawerEl, drawerTag, drawerTitle, drawerPin, stageEl, ambientEl, slots, panes, activeId, lockedId, closeTimer, unsubs }

function destroyMonolith() {
  if (!mz) return;
  clearTimeout(mz.closeTimer);
  mz.unsubs.forEach(u => u());
  mz.railEl.remove();
  mz.drawerEl.remove();
  mz.stageEl.remove();
  mz.ambientEl.remove();
  document.body.classList.remove('mode-monolith', 'mz-open');
  mz = null;
}

function setActiveRail(id, { broadcast = true, lock = undefined, forceUnlock = false } = {}) {
  if (!mz) return;
  cancelMonolithClose();

  if (forceUnlock) mz.lockedId = null;
  if (lock === true) mz.lockedId = id;
  else if (lock === false) mz.lockedId = null;

  const next = id || null;
  const changed = mz.activeId !== next;
  mz.activeId = next;

  const group = next ? shellSpec.rail.find(r => r.id === next) : null;
  document.body.classList.toggle('mz-open', !!group);
  mz.drawerEl.classList.toggle('open', !!group);

  if (group) {
    mz.drawerEl.style.setProperty('--h', group.hue || '#2DE2FF');
    mz.drawerTag.textContent = group.tag || group.id.toUpperCase();
    mz.drawerTitle.textContent = group.title || group.id.toUpperCase();
    mz.drawerPin.classList.toggle('on', mz.lockedId === group.id);
    mz.drawerPin.title = mz.lockedId === group.id ? '已鎖定（點擊解除，或按 Esc）' : '點擊鎖定此面板';
  }

  for (const [rid, btn] of mz.slots) {
    btn.classList.toggle('active', rid === next);
    btn.classList.toggle('locked', rid === mz.lockedId);
  }
  for (const [rid, pane] of mz.panes) {
    pane.classList.toggle('active', rid === next);
  }

  if (group) {
    // 打開抽屜時通知裡面的小工具重算尺寸（例如 net.js 的 canvas）
    requestAnimationFrame(() => {
      for (const wid of group.widgets || []) mounted.get(wid)?.inst?.resize?.();
      reportHits();
    });
  } else {
    requestAnimationFrame(reportHits);
  }

  if (broadcast && (changed || lock !== undefined || forceUnlock)) {
    call('syncState', { activeRail: mz.activeId, lockedRail: mz.lockedId }).catch(() => {});
  }
}

// The author's rule: a panel is gone 0.8 s after the mouse left it; without one place for it, panels stayed open.
const CLOSE_AFTER = 800;

function cancelMonolithClose() {
  if (!mz) return;
  clearTimeout(mz.closeTimer);
  mz.closeTimer = null;
}

// 只在離開的那一刻起算；已經在倒數就不重來，否則在面板邊緣移動會一直延後。
function scheduleMonolithClose() {
  if (!mz || !mz.activeId || mz.lockedId || mz.closeTimer) return;
  mz.closeTimer = setTimeout(() => {
    if (!mz) return;
    mz.closeTimer = null;
    if (mz.lockedId) return;
    // 打到一半的字、開著的鬧鐘視窗不收掉；處理完就照常收合
    const f = document.activeElement;
    const typing = f?.matches?.('input, textarea') && mz.drawerEl.contains(f) && f.value;
    if (typing || document.querySelector('.hit-extra')) { scheduleMonolithClose(); return; }
    setActiveRail(null, { broadcast: true });
  }, CLOSE_AFTER);
}

function buildMonolithShell(spec) {
  destroyMonolith();
  document.body.classList.add('mode-monolith');

  const railEl = document.createElement('nav');
  railEl.className = 'mz-rail';
  railEl.innerHTML = `<div class="mz-brand"></div><div class="mz-slots"></div><div class="mz-foot">L-DECK</div>`;
  const slotsWrap = railEl.querySelector('.mz-slots');

  const drawerEl = document.createElement('aside');
  drawerEl.className = 'mz-drawer';
  drawerEl.innerHTML = `
    <div class="mz-d-frame"><div class="mz-d-panel">
      <div class="mz-d-head">
        <span class="mz-d-tag"></span>
        <span class="mz-d-title"></span>
        <button class="mz-d-pin" title="鎖定面板">📌</button>
      </div>
      <div class="mz-d-panes"></div>
    </div></div>`;
  const panesWrap = drawerEl.querySelector('.mz-d-panes');
  const drawerTag = drawerEl.querySelector('.mz-d-tag');
  const drawerTitle = drawerEl.querySelector('.mz-d-title');
  const drawerPin = drawerEl.querySelector('.mz-d-pin');

  const stageEl = document.createElement('div');
  stageEl.className = 'mz-stage';

  const ambientEl = document.createElement('div');
  ambientEl.className = 'mz-ambient';
  ambientEl.innerHTML = `
    <span class="mz-amb-item mz-amb-git"><b style="color:#2DE2FF">GIT</b> <span class="v">掃描中…</span></span>
    <span class="mz-amb-sep">/</span>
    <span class="mz-amb-item mz-amb-sys"><b style="color:#3D8BFF">SYS</b> <span class="v">--% · --%</span></span>
    <span class="mz-amb-sep">/</span>
    <span class="mz-amb-item mz-amb-cal"><b style="color:#C04BFF">DATE</b> <span class="v"></span></span>`;

  desktop.append(stageEl, ambientEl, railEl, drawerEl);

  const slots = new Map();
  const panes = new Map();
  const subLabels = new Map();

  for (const g of spec.rail || []) {
    const btn = document.createElement('button');
    btn.className = 'mz-slot';
    btn.dataset.rail = g.id;
    btn.style.setProperty('--h', g.hue || '#2DE2FF');
    btn.innerHTML = `<span class="mz-tag">${g.tag}</span><span class="mz-sub">·</span>`;
    slotsWrap.append(btn);
    slots.set(g.id, btn);
    subLabels.set(g.id, btn.querySelector('.mz-sub'));

    const pane = document.createElement('div');
    pane.className = `mz-pane mz-pane-${g.id}`;
    pane.dataset.rail = g.id;
    panesWrap.append(pane);
    panes.set(g.id, pane);

    btn.addEventListener('mouseenter', () => {
      if (editing || bridge) return;   // App 裡只聽 Swift 的 nativeHover，兩套判定會互相打架
      cancelMonolithClose();
      if (mz.lockedId && mz.lockedId !== g.id) {
        setActiveRail(g.id, { broadcast: true, lock: true });
      } else {
        setActiveRail(g.id, { broadcast: true });
      }
    });

    btn.addEventListener('click', e => {
      e.stopPropagation();
      if (mz.lockedId === g.id) setActiveRail(null, { broadcast: true, forceUnlock: true });
      else setActiveRail(g.id, { broadcast: true, lock: true });
    });
  }

  drawerPin.addEventListener('click', e => {
    e.stopPropagation();
    if (!mz?.activeId) return;
    if (mz.lockedId === mz.activeId) setActiveRail(mz.activeId, { broadcast: true, lock: false });
    else setActiveRail(mz.activeId, { broadcast: true, lock: true });
  });

  if (!bridge) {   // 用瀏覽器預覽時
    railEl.addEventListener('mouseleave', scheduleMonolithClose);
    drawerEl.addEventListener('mouseenter', cancelMonolithClose);
    drawerEl.addEventListener('mouseleave', scheduleMonolithClose);
  }

  // 即時更新光柱微數值與底部無框微狀態
  const unsubs = [];
  const updateDateBadge = () => {
    const d = new Date();
    const md = `${d.getMonth() + 1}/${d.getDate()}`;
    if (subLabels.get('cal')) subLabels.get('cal').textContent = md;
    const wk = ['週日', '週一', '週二', '週三', '週四', '週五', '週六'][d.getDay()];
    ambientEl.querySelector('.mz-amb-cal .v').textContent = `${md} ${wk}`;
  };
  updateDateBadge();
  const dateTimer = setInterval(updateDateBadge, 60000);
  unsubs.push(() => clearInterval(dateTimer));

  if (subLabels.get('kb')) subLabels.get('kb').textContent = 'KB';
  if (subLabels.get('news')) subLabels.get('news').textContent = 'RSS';
  if (subLabels.get('app')) subLabels.get('app').textContent = 'GO';
  if (subLabels.get('res')) subLabels.get('res').textContent = '研究';

  unsubs.push(on('stats', s => {
    const cpu = s.cpu != null ? Math.round(s.cpu * 100) : null;
    const mem = s.mem ? Math.round(s.mem.used / s.mem.total * 100) : null;
    if (cpu != null && subLabels.get('sys')) subLabels.get('sys').textContent = `${cpu}%`;
    ambientEl.querySelector('.mz-amb-sys .v').textContent = `CPU ${cpu ?? '--'}% · MEM ${mem ?? '--'}%`;
  }));

  unsubs.push(on('gitSummary', g => {
    if (!g || g.loading) return;
    const repos = g.repos || [];
    const top = repos[0];
    const totalDirty = repos.reduce((acc, r) => acc + (r.dirty || 0), 0);
    if (subLabels.get('git')) {
      subLabels.get('git').textContent = totalDirty > 0 ? `*${totalDirty}` : (top ? `+${top.recentCount || 0}` : '0');
    }
    const gitText = top
      ? `${top.name}${top.recentCount ? ` +${top.recentCount}` : ''}${totalDirty > 0 ? ` · ${totalDirty} 未提交` : ''}`
      : '尚無近期 commit';
    ambientEl.querySelector('.mz-amb-git .v').textContent = gitText;
  }));

  mz = {
    railEl, drawerEl, drawerTag, drawerTitle, drawerPin, stageEl, ambientEl,
    slots, panes, activeId: null, lockedId: null, closeTimer: null, unsubs,
  };
}

// ---------- 滑鼠穿透區域回報 ----------

function reportHits() {
  const extras = [...document.querySelectorAll('.hit-extra')];
  let els;
  if (mz && !editing) {
    // 收束模式：平常只攔截左側 58px 光柱；有打開單一抽屜時才加上該抽屜；其餘 95% 區域完全穿透！
    els = [mz.railEl, ...(mz.activeId ? [mz.drawerEl] : []), ...extras];
  } else {
    els = [...[...mounted.values()].map(m => m.el), ...extras];
  }
  const rects = els.map(el => {
    const r = el.getBoundingClientRect();
    return [r.x, r.y, r.width, r.height];
  }).filter(r => r[2] > 0 && r[3] > 0);
  call('hitRegions', { editing, rects }).catch(() => {});
}

let resizeTimer;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(async () => {
    if (!view.entry) return;
    const prev = view.entry;
    selectView();
    if (!mz && view.entry !== prev) {
      for (const id of [...mounted.keys()]) unmountWidget(id);
      await mountAll();
    }
    reportHits();
  }, 150);
});
document.addEventListener('contextmenu', e => { if (!e.target.closest('input, textarea')) e.preventDefault(); });

// ---------- 主題 ----------

async function themeDefaults(name) {
  try { return await (await fetch(`themes/${name}.layout.json?v=${Date.now()}`)).json(); }
  catch { return { widgets: {}, positions: {} }; }
}

async function ensureThemeLayout(name) {
  const d = await themeDefaults(name);
  shellSpec = d.shell === 'monolith' ? d : null;

  // 確保這個主題需要的預設小工具都存在於 layout.widgets（不覆蓋使用者既有設定）
  for (const [id, w] of Object.entries(d.widgets || {})) {
    if (!layout.widgets[id]) layout.widgets[id] = structuredClone(w);
  }

  layout.positions[name] = normalizeScreens(layout.positions[name]);
  if (!Object.values(layout.positions[name]).some(e => Object.keys(e.items).length)) {
    layout.positions[name] = normalizeScreens(structuredClone(d.positions || {}), d.screen || LEGACY_REF);
  }
}

function loadThemeCSS(name) {
  return new Promise(resolve => {
    themeLink.onload = themeLink.onerror = () => resolve();
    themeLink.href = `themes/${name}.css?v=${Date.now()}`;
    document.body.dataset.theme = name;
  });
}

async function switchTheme(name, { save = true } = {}) {
  if (!available.themes.includes(name)) name = available.themes.includes(DEFAULT_THEME) ? DEFAULT_THEME : available.themes[0];
  for (const id of [...mounted.keys()]) unmountWidget(id);
  destroyMonolith();
  layout.theme = name;
  await ensureThemeLayout(name);
  selectView();
  await loadThemeCSS(name);
  if (shellSpec?.shell === 'monolith') buildMonolithShell(shellSpec);
  await mountAll();
  emit('theme', name);
  const sel = document.getElementById('eb-theme');
  if (sel) sel.value = name;
  if (save) saveLayout();
  else reportHits();
}

on('setTheme', name => switchTheme(name, { save: true }), { replay: false });

on('cssChanged', () => {
  document.querySelectorAll('link[rel=stylesheet]').forEach(l => {
    const u = new URL(l.href, location.href);
    u.searchParams.set('v', Date.now());
    l.href = u.pathname + u.search;
  });
  setTimeout(() => { emit('theme', layout.theme); reportHits(); }, 150);
}, { replay: false });

// ---------- 多螢幕純鏡像同步 & 原生免點擊懸停 ----------

let overPanel = false;   // 滑鼠現在在這個螢幕的按鈕或面板上

on('nativeHover', ({ x, y, inside } = {}) => {
  if (!mz || editing) return;
  const el = inside ? document.elementFromPoint(x, y) : null;
  const rid = el?.closest?.('.mz-slot')?.dataset.rail;
  if (!rid && !el?.closest?.('.mz-drawer, .hit-extra')) {
    overPanel = false;
    scheduleMonolithClose();
    return;
  }
  const arrived = !overPanel;
  overPanel = true;
  cancelMonolithClose();
  if (rid && mz.activeId !== rid) {
    setActiveRail(rid, { broadcast: true, lock: mz.lockedId ? true : undefined });
  } else if (arrived && mz.activeId) {
    // 從另一個螢幕移過來：告訴它這裡還在用，取消它的倒數
    call('syncState', { activeRail: mz.activeId, lockedRail: mz.lockedId }).catch(() => {});
  }
}, { replay: false });

// 點進輸入框時才請 Swift 啟用視窗鍵盤焦點；平常點按鈕不搶前景且第一下就生效
document.addEventListener('focusin', e => {
  if (e.target?.matches?.('input, textarea')) call('focusWindow').catch(() => {});
});

on('syncState', st => {
  if (!st || typeof st !== 'object') return;
  // Swift drops empty keys, so a missing activeRail means closed; skipping it left the other screen's panel open.
  if (mz) {
    mz.lockedId = st.lockedRail || null;
    setActiveRail(st.activeRail || null, { broadcast: false });
  }
}, { replay: false });

on('layoutUpdated', async next => {
  if (!next || typeof next !== 'object') return;
  const prevTheme = layout.theme;
  layout = {
    theme: next.theme || DEFAULT_THEME,
    widgets: structuredClone(next.widgets || {}),
    positions: structuredClone(next.positions || {}),
  };
  for (const t of Object.keys(layout.positions)) layout.positions[t] = normalizeScreens(layout.positions[t]);
  if (layout.theme !== prevTheme) {
    await switchTheme(layout.theme, { save: false });
  } else {
    for (const id of [...mounted.keys()]) unmountWidget(id);
    await mountAll();
  }
}, { replay: false });

// ---------- 頻道訂閱 ----------

function updateSubscriptions() {
  const set = new Set();
  for (const m of mounted.values()) (m.def.channels || []).forEach(c => set.add(c));
  if (mz) { set.add('stats'); set.add('gitSummary'); }
  call('subscribe', [...set]).catch(() => {});
}

// ---------- 掛載小工具 ----------

const defCache = new Map();
async function loadDef(type) {
  if (!defCache.has(type)) defCache.set(type, import(`../widgets/${type}.js?v=${Date.now()}`).then(m => m.default));
  return defCache.get(type);
}

function place(el, p) {
  if (mz) return;   // Monolith 模式由外殼排版，不用絕對座標
  const [W, H] = view.entry.ref;
  const w = Math.min(p.w, W), h = Math.min(p.h, H);
  el.style.left = Math.max(0, Math.min(p.x, W - w)) + 'px';
  el.style.top = Math.max(0, Math.min(p.y, H - h)) + 'px';
  el.style.width = w + 'px';
  el.style.height = h + 'px';
}

async function mountWidget(id, order, targetContainer = null) {
  const w = layout.widgets[id];
  const p = pos()[id];
  if (!w || (!p && !targetContainer)) return;
  const el = document.createElement('section');
  el.className = `widget w-${w.type}`;
  el.dataset.id = id;
  el.style.zIndex = order;
  el.innerHTML = `
    <div class="w-frame"><div class="w-panel">
      <header class="w-head"><span class="w-tag"></span><span class="w-title"></span></header>
      <div class="w-body"></div>
    </div></div>
    <button class="w-del" title="從這個主題移除">✕</button>
    <div class="w-resize"></div>`;
  if (p) place(el, p);
  (targetContainer || desktop).appendChild(el);
  const body = el.querySelector('.w-body');
  const titleEl = el.querySelector('.w-title');
  const unsubs = [];

  let def;
  try {
    def = await loadDef(w.type);
  } catch (e) {
    titleEl.textContent = w.type;
    body.innerHTML = `<div class="w-error">載入 widgets/${w.type}.js 失敗\n${e}</div>`;
    mounted.set(id, { id, def: { channels: [] }, el, inst: {}, unsubs });
    wireEditing(el, id, {});
    return;
  }

  w.config = { ...structuredClone(def.defaultConfig || {}), ...(w.config || {}) };
  const cfg = w.config;
  if (cfg.className) el.classList.add(...String(cfg.className).split(/\s+/).filter(Boolean));
  if (cfg.hue) el.style.setProperty('--h', cfg.hue);
  el.classList.toggle('no-head', !!cfg.hideHeader);
  titleEl.textContent = cfg.title ?? def.title ?? w.type;
  el.querySelector('.w-tag').textContent = cfg.tag ?? def.tag ?? '';

  const ctx = {
    id, el, info,
    get config() { return w.config; },
    get editing() { return editing; },
    get theme() { return layout.theme; },
    save: saveLayout,
    call,
    syncState: patch => call('syncState', patch).catch(() => {}),
    on: (c, fn, opts) => { const u = on(c, fn, opts); unsubs.push(u); return u; },
    setTitle: t => { titleEl.textContent = t; },
    refreshHits: () => requestAnimationFrame(reportHits),
  };

  let inst = {};
  try {
    inst = def.mount(body, ctx) || {};
  } catch (e) {
    console.error(e);
    body.innerHTML = `<div class="w-error">${w.type}.mount() 錯誤\n${e.stack || e}</div>`;
  }
  if (inst.resize) {
    const ro = new ResizeObserver(() => inst.resize());
    ro.observe(body);
    unsubs.push(() => ro.disconnect());
  }
  mounted.set(id, { id, def, el, inst, unsubs });
  if (!mz) wireEditing(el, id, def);
}

async function mountAll() {
  if (mz && shellSpec) {
    const jobs = [];
    let order = 1;
    const placed = new Set();
    for (const id of shellSpec.ambient || []) {
      placed.add(id);
      jobs.push(mountWidget(id, order++, mz.stageEl));
    }
    for (const g of shellSpec.rail || []) {
      const pane = mz.panes.get(g.id);
      for (const id of g.widgets || []) {
        placed.add(id);
        jobs.push(mountWidget(id, order++, pane));
      }
    }
    await Promise.all(jobs);
    updateSubscriptions();
    reportHits();
    return;
  }

  const ids = Object.keys(pos());
  await Promise.all(ids.map((id, i) => mountWidget(id, i + 1)));
  updateSubscriptions();
  reportHits();
}

function unmountWidget(id) {
  const m = mounted.get(id);
  if (!m) return;
  try { m.inst.destroy?.(); } catch (e) { console.error(e); }
  m.unsubs.forEach(u => u());
  m.el.remove();
  mounted.delete(id);
}

// ---------- 編輯：拖曳 / 縮放 / 刪除 ----------

function wireEditing(el, id, def) {
  const min = def.minSize || { w: 80, h: 40 };

  el.querySelector('.w-del').addEventListener('click', e => {
    e.stopPropagation();
    unmountWidget(id);
    eachEntry(e => delete e.items[id]);
    const used = Object.values(layout.positions).some(scr => Object.values(scr).some(e => e.items?.[id]));
    if (!used) delete layout.widgets[id];
    saveLayout();
    updateSubscriptions();
  });

  const startDrag = (e, mode) => {
    if (!editing || e.button !== 0) return;
    if (mode === 'move' && e.target.closest('.w-del, .w-resize, .edit-live')) return;
    e.preventDefault();
    e.stopPropagation();
    const p = ownPos()[id];
    if (!p) return;
    const sx = e.clientX, sy = e.clientY;
    const orig = { ...p };
    const [maxW, maxH] = view.entry.ref;
    const s = view.s;
    el.classList.add('dragging');
    el.setPointerCapture(e.pointerId);
    const move = ev => {
      const dx = (ev.clientX - sx) / s, dy = (ev.clientY - sy) / s;
      if (mode === 'move') {
        p.x = Math.max(0, Math.min(maxW - p.w, snap(orig.x + dx)));
        p.y = Math.max(0, Math.min(maxH - p.h, snap(orig.y + dy)));
      } else {
        p.w = Math.max(min.w, Math.min(maxW - p.x, snap(orig.w + dx)));
        p.h = Math.max(min.h, Math.min(maxH - p.y, snap(orig.h + dy)));
      }
      place(el, p);
    };
    const up = () => {
      el.classList.remove('dragging');
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      saveLayout();
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
  };
  el.addEventListener('pointerdown', e => startDrag(e, 'move'));
  el.querySelector('.w-resize').addEventListener('pointerdown', e => startDrag(e, 'resize'));
}

function setEditing(v, tellSwift = true) {
  editing = v;
  document.body.classList.toggle('editing', v);
  emit('editMode', v);
  if (tellSwift) call('setEditMode', v).catch(() => {});
  reportHits();
}
on('editMode', v => { if (v !== editing) setEditing(v, false); }, { replay: false });

async function addWidget(type) {
  let def;
  try { def = await loadDef(type); } catch (e) { console.error(e); return; }
  const size = def.defaultSize || { w: 300, h: 200 };
  const id = type + '-' + uid();
  layout.widgets[id] = { type, config: structuredClone(def.defaultConfig || {}) };
  ownPos();
  eachEntry(e => {
    const [W, H] = e.ref;
    e.items[id] = { x: snap((W - size.w) / 2), y: snap((H - size.h) / 2), w: size.w, h: size.h };
  });
  if (!mz) await mountWidget(id, Object.keys(pos()).length);
  saveLayout();
  updateSubscriptions();
}
on('addWidget', type => addWidget(type), { replay: false });

document.addEventListener('keydown', e => {
  if (e.key === 'Escape') {
    if (editing) setEditing(false);
    else if (mz?.activeId) setActiveRail(null, { broadcast: true, forceUnlock: true });
  }
});

function setupEditBar() {
  const add = document.getElementById('eb-add');
  for (const t of available.widgets) add.append(new Option(t, t));
  add.addEventListener('change', () => { if (add.value) addWidget(add.value); add.value = ''; });
  const theme = document.getElementById('eb-theme');
  for (const t of available.themes) theme.append(new Option(`主題：${t}`, t));
  theme.value = layout.theme;
  theme.addEventListener('change', () => switchTheme(theme.value, { save: true }));
  document.getElementById('eb-done').addEventListener('click', () => setEditing(false));
}

// ---------- 啟動 ----------

async function boot() {
  let init;
  try { init = await call('ready'); }
  catch (e) {
    desktop.innerHTML = `<div class="w-error" style="position:absolute;top:60px;left:40px">${e.message}</div>`;
    return;
  }
  available = { widgets: init.widgets || [], themes: init.themes || [] };
  info = init.info || {};
  emit('info', info);
  if (init.gitSummary) emit('gitSummary', init.gitSummary);

  const l = JSON.parse(JSON.stringify(init.layout || {}));
  layout = Array.isArray(l.widgets) || !l.positions
    ? { theme: DEFAULT_THEME, widgets: {}, positions: {} }
    : { theme: l.theme || DEFAULT_THEME, widgets: l.widgets || {}, positions: l.positions || {} };
  for (const t of Object.keys(layout.positions)) layout.positions[t] = normalizeScreens(layout.positions[t]);

  setupEditBar();
  await switchTheme(layout.theme, { save: false });

  // 套用從其他螢幕同步過來的展開狀態
  if (init.uiState && mz) {
    mz.lockedId = init.uiState.lockedRail || null;
    if (init.uiState.activeRail) setActiveRail(init.uiState.activeRail, { broadcast: false });
    scheduleMonolithClose();   // 重新載入時滑鼠可能早就不在面板上
  }
  if (init.uiState) emit('syncState', init.uiState);

  call('log', `booted ${mounted.size} widgets, theme=${layout.theme}, mode=${mz ? 'monolith' : 'free'}, screen=${view.key}`).catch(() => {});
}

boot();
