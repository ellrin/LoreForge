// 研究進度：最多 3 個研究（名稱、進度、下一步），點了在 L-Chron 打開。
// 資料來自 lorechron-cli research；沒有研究或讀不到時只留一顆開啟鍵。
import { h, injectCSS } from '../core/util.js';

injectCSS('research', `
:where(.rsch) { height: 100%; display: flex; flex-direction: column; justify-content: center; gap: 10px; min-height: 0; overflow: hidden; }
:where(.rsch button) { display: grid; gap: 5px; border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; padding: 6px 8px; border-radius: 6px; min-width: 0; }
:where(.rsch button:hover) { background: color-mix(in srgb, var(--h) 14%, transparent); }
:where(.rsch b) { font-size: 15px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
:where(.rsch-bar) { display: flex; align-items: center; gap: 8px; font-size: 12px; }
:where(.rsch-track) { flex: 1; height: 4px; border-radius: 2px; overflow: hidden; background: color-mix(in srgb, var(--h) 22%, transparent); }
:where(.rsch-track i) { display: block; height: 100%; background: var(--h); }
:where(.rsch-next) { font-size: 13px; color: var(--dim-fg); }
`);

const STAGES = { plan: '時程', know: '懂與不懂', literature: '文獻', teach: '教材', experiment: '實驗', paper: '論文', deck: '簡報' };

export default {
  title: 'RESEARCH',
  tag: 'RES',
  defaultSize: { w: 360, h: 260 },
  minSize: { w: 220, h: 110 },

  mount(body, ctx) {
    const root = h('div.rsch');
    body.append(root);
    let loadedAt = 0;

    const go = (link) => () => ctx.call('open', link).catch(() => {});

    function card(r) {
      const pct = Math.max(0, Math.min(100, Math.round(r.pct || 0)));
      const fill = h('i');
      fill.style.width = `${pct}%`;
      return h('button.edit-live', { type: 'button', title: r.question || r.name, onclick: go(`lore-ch://research/${encodeURIComponent(r.id)}`) },
        h('b', {}, r.name),
        h('span.rsch-bar', {}, h('span.rsch-track', {}, fill), h('span', {}, `${pct}%`)),
        ...(r.next ? [h('span.rsch-next', {}, `下一步：${STAGES[r.next] || r.next}`)] : []));
    }

    function render(data) {
      const list = (data?.research || []).slice(0, 3);
      root.replaceChildren(...(list.length
        ? list.map(card)
        : [h('button.edit-live', { type: 'button', onclick: go('lore-ch://') }, h('b', {}, '開啟 L-Chron'))]));
      ctx.refreshHits?.();
    }

    async function load() {
      loadedAt = Date.now();
      try { render(await ctx.call('research')); } catch { render(null); }
    }

    render(null);
    load();
    const timer = setInterval(load, 5 * 60 * 1000);
    return {
      // 面板打開時也會叫到這裡：超過 10 秒就重讀一次
      resize() { if (Date.now() - loadedAt > 10000) load(); },
      destroy() { clearInterval(timer); }
    };
  }
};
