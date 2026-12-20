// L-Course 數位學院桌面摘要：顯示今日 Focus Dice、紅警故障建築數與本週進度環。
// 透過本機 http://127.0.0.1:7910/api/world 輪詢（離線時靜默顯示離線狀態，不佔資源）；
// 點擊任一紅警建築或卡片 → 透過 lore-crs:// 直接喚起並傳送至對應特區。
import { h, injectCSS } from '../core/util.js';

injectCSS('course', `
:where(.lcrs) { height: 100%; display: flex; flex-direction: column; gap: 8px; min-height: 0; overflow: hidden; }
:where(.lcrs-top) { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 13px; }
:where(.lcrs-pill) { padding: 2px 8px; border-radius: 999px; border: 1px solid currentColor; font-size: 12px; opacity: 0.9; }
:where(.lcrs-alerts) { display: flex; flex-direction: column; gap: 5px; overflow: hidden; flex: 1; }
:where(.lcrs-item) { display: flex; align-items: center; justify-content: space-between; gap: 8px;
  cursor: pointer; text-align: left; border: 0; background: none; color: inherit; font: inherit;
  padding: 4px 6px; border-radius: 6px; font-size: 13.5px; }
:where(.lcrs-item:hover) { background: rgba(255,255,255,0.08); }
:where(.lcrs-dot) { width: 7px; height: 7px; border-radius: 50%; background: #ff6b86; flex-shrink: 0; }
:where(.lcrs-bar) { height: 6px; border-radius: 999px; background: rgba(255,255,255,0.12); overflow: hidden; }
:where(.lcrs-fill) { height: 100%; background: #A3FF12; transition: width 0.25s ease; }
:where(.lcrs-muted) { opacity: 0.65; font-size: 13px; }
`);

export default {
  title: 'L-COURSE',
  tag: 'CRS',
  defaultSize: { w: 360, h: 200 },
  minSize: { w: 220, h: 130 },
  defaultConfig: { baseUrl: 'http://127.0.0.1:7910', pollSec: 60 },

  mount(body, ctx) {
    const cfg = ctx.config;
    const baseUrl = cfg.baseUrl || 'http://127.0.0.1:7910';
    const root = h('div.lcrs');
    body.append(root);

    let summary = null;
    let offline = false;

    function render() {
      root.replaceChildren();
      if (offline || !summary) {
        const btn = h('button.lcrs-item', { type: 'button' }, 'L-Course 未啟動（點擊開啟數位學院）');
        btn.addEventListener('click', () => ctx.call('open', 'lore-crs://hub'));
        root.append(h('div.lcrs-muted', '數位學院待機中'), btn);
        ctx.refreshHits?.();
        return;
      }

      const top = h('div.lcrs-top',
        h('span', `精力槽 高 ${summary.highSlotsLeft} · 低 ${summary.lowSlotsLeft}`),
        h('span.lcrs-pill', `連勝 ${summary.streakDays} 天`)
      );

      const pct = summary.weeklyClockTotal > 0
        ? Math.round((summary.weeklyClockFilled / summary.weeklyClockTotal) * 100)
        : 0;
      const bar = h('div.lcrs-bar', h('div.lcrs-fill', { style: `width:${pct}%` }));

      const list = h('div.lcrs-alerts');
      if (!summary.alertBuildings?.length) {
        list.append(h('div.lcrs-muted', '目前全城區供電穩定，無記憶紅警。'));
      } else {
        for (const a of summary.alertBuildings.slice(0, 3)) {
          const item = h('button.lcrs-item', { type: 'button' },
            h('span', { style: 'display:flex;align-items:center;gap:6px;min-width:0;' },
              h('span.lcrs-dot'),
              h('span', { style: 'overflow:hidden;text-overflow:ellipsis;white-space:nowrap;' }, a.title)
            ),
            h('span.lcrs-muted', '修復 →')
          );
          item.addEventListener('click', () => ctx.call('open', a.deepLink || 'lore-crs://hub'));
          list.append(item);
        }
      }

      root.append(top, bar, list);
      ctx.refreshHits?.();
    }

    async function load() {
      try {
        const res = await fetch(`${baseUrl}/api/world`, { cache: 'no-store' });
        if (!res.ok) throw new Error('bad status');
        const data = await res.json();
        summary = data.summary || null;
        offline = false;
      } catch {
        offline = true;
      }
      render();
    }

    load();
    const timer = setInterval(load, Math.max(15, cfg.pollSec || 60) * 1000);
    return {
      resize() {},
      destroy() { clearInterval(timer); }
    };
  }
};
