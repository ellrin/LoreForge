// 時間線：今天的紀錄數、落後／快到期的里程碑、待確認筆數。資料來自本機 L-Chron（GET /api/today）。
// 找 L-Chron 的埠：先問橋接的 ports（若 App 端提供，讀 ports.json 的 `ch`），否則用 config.server。
// 點里程碑 → 開 L-Chron 的那個專案（lore-ch://project/<pid>）。
// L-Chron 沒開 → 安靜顯示「L-Chron 未開啟」；每 pollMinutes 分鐘更新一次，頁面隱藏時暫停。
import { h, injectCSS } from '../core/util.js';

injectCSS('chron', `
:where(.ch) { height: 100%; display: flex; flex-direction: column; gap: 8px; min-height: 0; }
:where(.ch-head) { display: flex; align-items: baseline; gap: 10px; }
:where(.ch-head .grow) { flex: 1; }
:where(.ch-list) { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 8px; }
:where(.ch-row) { display: flex; flex-direction: column; gap: 3px; cursor: pointer; text-align: left; background: none; border: 0; padding: 0; color: inherit; font: inherit; min-width: 0; }
:where(.ch-row:focus-visible) { outline: 1px solid currentColor; outline-offset: 2px; }
:where(.ch-row .t) { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
:where(.ch-bar) { height: 4px; border-radius: 2px; background: currentColor; opacity: .18; position: relative; overflow: hidden; }
:where(.ch-bar > i) { position: absolute; inset: 0 auto 0 0; background: currentColor; opacity: 1; }
:where(.ch-off) { height: 100%; display: flex; align-items: center; }
`);

const pad = n => String(n).padStart(2, '0');
const md = iso => { const d = new Date(iso); return isNaN(d) ? '' : `${d.getMonth() + 1}/${d.getDate()}`; };

export default {
  title: 'CHRON',
  tag: 'CH',
  defaultSize: { w: 300, h: 220 },
  minSize: { w: 200, h: 110 },
  defaultConfig: { server: 'http://127.0.0.1:7710', pollMinutes: 5, maxRows: 5 },

  mount(body, ctx) {
    const cfg = ctx.config;
    let data = null, online = null, lastLoad = 0, busy = false;
    const main = h('div.ch');
    body.append(main);

    // 埠：橋接若有 ports（{ch: 埠}）就用，否則 config.server
    async function base() {
      try {
        const p = await ctx.call('ports');
        const port = p && (p.ch ?? p.CH);
        if (port) return `http://127.0.0.1:${port}`;
      } catch { /* 這個版本的 L-Deck 沒有 ports */ }
      return String(cfg.server || 'http://127.0.0.1:7710').replace(/\/+$/, '');
    }

    async function load() {
      if (busy) return;
      busy = true; lastLoad = Date.now();
      const ctl = new AbortController();
      const t = setTimeout(() => ctl.abort(), 5000);
      try {
        const r = await fetch(await base() + '/api/today', { signal: ctl.signal });
        if (!r.ok) throw new Error(r.statusText);
        data = await r.json();
        online = true;
      } catch { online = false; }
      finally { clearTimeout(t); busy = false; }
      render();
    }

    const open = pid => ctx.call('open', pid ? `lore-ch://project/${encodeURIComponent(pid)}` : 'lore-ch://').catch(() => {});

    // 一列里程碑：標題＋進度條；落後的標出來
    function row(r, behind) {
      const pct = Math.max(0, Math.min(100, Math.round(r.pct ?? r.value?.pct ?? 0)));
      const title = r.title ?? r.milestone?.title ?? '';
      const due = r.due ?? r.value?.due;
      const pid = r.project ?? r.project_id ?? r.pid;
      return h('button.ch-row', { type: 'button', onclick: () => open(pid), title: `${title} · ${pct}%`, 'data-level': behind ? 'warn' : null },
        h('span.t', {}, title, due ? h('span.s', {}, ` · ${md(due)}`) : null, h('span.s', {}, ` · ${pct}%`)),
        h('span.ch-bar', {}, h('i', { style: { width: pct + '%' } })));
    }

    function render() {
      if (online === false) {
        main.replaceChildren(h('div.ch-off', {}, h('span.s', {}, 'L-Chron 未開啟')));
        return;
      }
      if (!data) { main.replaceChildren(h('span.s', {}, '讀取中…')); return; }
      const behind = data.behind || [], due = (data.due || []).filter(d => !behind.some(b => (b.id ?? b.milestone) === (d.id ?? d.milestone) && b.title === d.title));
      const rows = [...behind.map(r => row(r, true)), ...due.map(r => row(r, false))].slice(0, cfg.maxRows || 5);
      const d = data.date ? new Date(data.date) : new Date();
      main.replaceChildren(
        h('div.ch-head', {},
          h('span.s', {}, isNaN(d) ? '' : `${d.getMonth() + 1}/${pad(d.getDate())}`),
          h('span.grow'),
          h('span.s', {}, `今天 ${data.entries ?? 0} 筆`),
          data.pending ? h('span.s', { 'data-level': 'warn' }, `待確認 ${data.pending}`) : null),
        h('div.ch-list', {}, rows.length ? rows : [h('span.s', {}, '沒有落後或快到期的里程碑')]));
    }

    const poll = setInterval(() => {
      if (document.hidden) return;
      if (Date.now() - lastLoad >= (cfg.pollMinutes || 5) * 60000 - 1000) load();
    }, 30000);
    const onVis = () => { if (!document.hidden && Date.now() - lastLoad > 60000) load(); };
    document.addEventListener('visibilitychange', onVis);
    render();
    load();
    return {
      resize() {},
      destroy() { clearInterval(poll); document.removeEventListener('visibilitychange', onVis); },
    };
  },
};
