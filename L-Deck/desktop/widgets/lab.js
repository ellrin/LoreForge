// L-Lab 桌面摘要小工具：顯示連線主機、進行中訓練與異常告警。
// 透過 `lorePorts` 動態查詢 L-Lab 本機 port（預設 dev 退回 7920）輪詢 /api/deck/summary（未開時安靜待機）。
import { h, injectCSS, lorePortResolver } from '../core/util.js';

injectCSS('lab', `
:where(.llab) { height: 100%; display: flex; flex-direction: column; gap: 8px; min-height: 0; overflow: hidden; }
:where(.llab-top) { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 13.5px; }
:where(.llab-pill) { padding: 2px 8px; border-radius: 999px; border: 1px solid currentColor; font-size: 12px; opacity: 0.9; }
:where(.llab-list) { display: flex; flex-direction: column; gap: 5px; overflow: hidden; flex: 1; }
:where(.llab-item) { display: flex; align-items: center; justify-content: space-between; gap: 8px;
  cursor: pointer; text-align: left; border: 0; background: none; color: inherit; font: inherit;
  padding: 5px 6px; border-radius: 6px; font-size: 13.5px; }
:where(.llab-item:hover) { background: rgba(255,255,255,0.08); }
:where(.llab-dot) { width: 7px; height: 7px; border-radius: 50%; background: #FF3358; flex-shrink: 0; }
:where(.llab-muted) { opacity: 0.68; font-size: 13px; }
`);

export default {
  title: 'L-LAB',
  tag: 'LAB',
  defaultSize: { w: 360, h: 190 },
  minSize: { w: 220, h: 120 },
  defaultConfig: { pollSec: 30 },

  mount(body, ctx) {
    const cfg = ctx.config;
    const ports = lorePortResolver(ctx, 'lb', 7920, cfg.baseUrl);
    const root = h('div.llab');
    body.append(root);

    let data = null;
    let offline = false;

    function render() {
      root.replaceChildren();
      if (offline || !data) {
        const btn = h('button.llab-item', { type: 'button' }, 'L-Lab 未啟動（點擊開啟實驗平台）');
        btn.addEventListener('click', () => ctx.call('open', 'lore-lb://'));
        root.append(h('div.llab-muted', '實驗監控待機中'), btn);
        ctx.refreshHits?.();
        return;
      }

      const top = h('div.llab-top',
        h('span', `主機 ${data.hosts_online}/${data.hosts_total} 在線 · 訓練 ${data.running_count}`),
        h('span.llab-pill', data.alert_count > 0 ? `異常 ${data.alert_count}` : '正常')
      );
      const list = h('div.llab-list');
      if (!data.active_runs?.length) {
        list.append(h('div.llab-muted', '目前沒有進行中的背景訓練。'));
      } else {
        for (const r of data.active_runs.slice(0, 3)) {
          const item = h('button.llab-item', { type: 'button' },
            h('span', { style: 'display:flex;align-items:center;gap:6px;min-width:0;' },
              h('span.llab-dot'),
              h('span', { style: 'overflow:hidden;text-overflow:ellipsis;white-space:nowrap;' }, `${r.exp_id} ${r.exp_title}`)
            ),
            h('span.llab-muted', `${r.host_name} · ${r.latest_metric}`)
          );
          item.addEventListener('click', () => ctx.call('open', `lore-lb://study/${r.study_id}/exp/${r.exp_id}`));
          list.append(item);
        }
      }
      root.append(top, list);
      ctx.refreshHits?.();
    }

    async function fetchSummary(url) {
      const res = await fetch(`${url}/api/deck/summary`, { cache: 'no-store' });
      if (!res.ok) throw new Error('bad status');
      return res.json();
    }

    async function load() {
      const url = await ports.resolve(offline);
      try {
        data = await fetchSummary(url);
        offline = false;
      } catch {
        const next = await ports.resolve(true);
        if (next !== url) {
          try {
            data = await fetchSummary(next);
            offline = false;
          } catch {
            ports.invalidate();
            offline = true;
          }
        } else {
          ports.invalidate();
          offline = true;
        }
      }
      render();
    }

    load();
    const timer = setInterval(load, Math.max(10, cfg.pollSec || 30) * 1000);
    return {
      resize() {},
      destroy() { clearInterval(timer); }
    };
  }
};
