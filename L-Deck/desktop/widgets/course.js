// L-Course：今天這一步（點了直接到那裡）、幾個概念要複習、最多一篇新論文。
// 資料來自 L-Course 的 /api/world（透過 `lorePorts` 動態找 port，預設 dev 退回 7910）；沒開時只留一顆開啟鍵。
import { h, injectCSS, lorePortResolver } from '../core/util.js';

injectCSS('course', `
:where(.lcrs) { height: 100%; display: flex; flex-direction: column; justify-content: center; gap: 10px; min-height: 0; overflow: hidden; }
:where(.lcrs button) { border: 0; background: none; color: inherit; font: inherit; text-align: left; cursor: pointer; padding: 6px 8px; border-radius: 6px; min-width: 0; }
:where(.lcrs button:hover) { background: rgba(255,255,255,0.08); }
:where(.lcrs-step) { display: grid; gap: 3px; }
:where(.lcrs-step b) { font-size: 16px; line-height: 1.4; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
:where(.lcrs-line) { font-size: 13.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
`);

export default {
  title: 'L-COURSE',
  tag: 'CRS',
  defaultSize: { w: 360, h: 170 },
  minSize: { w: 220, h: 110 },
  defaultConfig: { pollSec: 60 },

  mount(body, ctx) {
    const cfg = ctx.config;
    const ports = lorePortResolver(ctx, 'crs', 7910, cfg.baseUrl);
    const root = h('div.lcrs');
    body.append(root);

    let offline = false;

    const go = (link) => () => ctx.call('open', link).catch(() => {});

    function render(s) {
      const step = s?.nextStep;
      const review = s?.alertBuildings?.[0];
      root.replaceChildren(
        step
          ? h('button.lcrs-step.edit-live', { type: 'button', onclick: go(`lore-crs://district/${encodeURIComponent(step.districtId)}`) },
            h('span.s', {}, step.courseTitle), h('b', {}, step.label))
          : h('button.lcrs-step.edit-live', { type: 'button', onclick: go('lore-crs://hub') }, h('b', {}, '開啟 L-Course')),
        ...(review ? [h('button.lcrs-line.edit-live', { type: 'button', onclick: go(review.deepLink) }, `複習 ${s.alertCount} 個概念`)] : []),
        ...(s?.frontierTitle ? [h('button.lcrs-line.edit-live', { type: 'button', title: s.frontierTitle, onclick: go(s.frontierLink || 'lore-crs://hub') }, `新論文：${s.frontierTitle}`)] : []));
      ctx.refreshHits?.();
    }

    async function fetchWorld(url) {
      const res = await fetch(`${url}/api/world`, { cache: 'no-store' });
      if (!res.ok) throw new Error('bad status');
      return (await res.json()).summary;
    }

    async function load() {
      const url = await ports.resolve(offline);
      try {
        const summary = await fetchWorld(url);
        offline = false;
        render(summary);
      } catch {
        const next = await ports.resolve(true);
        if (next !== url) {
          try {
            const summary = await fetchWorld(next);
            offline = false;
            render(summary);
            return;
          } catch { /* fall through */ }
        }
        ports.invalidate();
        offline = true;
        render(null);
      }
    }

    render(null);
    load();
    const timer = setInterval(load, Math.max(15, cfg.pollSec || 60) * 1000);
    return {
      resize() {},
      destroy() { clearInterval(timer); }
    };
  }
};
