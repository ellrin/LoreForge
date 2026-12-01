// Git 近期提交 & LoreForge 程式改動摘要（雙類別 + 每日一次 AI 中文濃縮 + 手動立即更新）
// 類別一：自動掃描指定根目錄下所有 Git 專案（固定含 LoreForge）的近期 commits 與未提交狀態。
// 類別二：專門彙整 LoreForge 各模組（L-Paper / L-Brain / L-Deck / L-Slide / L-Reader / L-Echo / L-Shelf / commons）的改動。
import { h, injectCSS } from '../core/util.js';

injectCSS('gitlog', `
:where(.gl) { height: 100%; display: flex; flex-direction: column; gap: 8px; min-height: 0; }
:where(.gl-bar) { flex: none; display: flex; align-items: center; gap: 6px; }
:where(.gl-tabs) { flex: 1; display: flex; gap: 6px; min-width: 0; }
:where(.gl-meta) { flex: none; display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 10.5px; opacity: .78; }
:where(.gl-brief) { flex: none; padding: 8px 10px; line-height: 1.5; font-size: 12px; }
:where(.gl-brief-lbl) { font-size: 10px; letter-spacing: .12em; margin-bottom: 3px; opacity: .8; }
:where(.gl-list) { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 8px; padding-right: 2px; }
:where(.gl-card) { padding: 8px 10px; display: flex; flex-direction: column; gap: 4px; }
:where(.gl-card-head) { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
:where(.gl-name) { font-weight: 700; font-size: 12.5px; cursor: pointer; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
:where(.gl-name:hover) { text-decoration: underline; }
:where(.gl-badges) { display: flex; align-items: center; gap: 5px; flex-shrink: 0; font-size: 10px; }
:where(.gl-note) { font-size: 12px; line-height: 1.45; }
:where(.gl-commits) { display: flex; flex-direction: column; gap: 3px; margin-top: 3px; padding-top: 4px; border-top: 1px solid rgba(255,255,255,.08); }
:where(.gl-c) { display: flex; gap: 6px; font-size: 11px; line-height: 1.35; opacity: .78; }
:where(.gl-c-hash) { flex: none; opacity: .7; }
:where(.gl-c-msg) { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
:where(.gl-c-ago) { flex: none; opacity: .55; font-size: 10px; }
:where(.gl-edit) { flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 10px; }
:where(.gl-row) { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
:where(.gl-roots) { display: flex; flex-direction: column; gap: 4px; }
:where(.gl-root) { display: flex; align-items: center; justify-content: space-between; gap: 6px; padding: 4px 8px; font-size: 11px; }
:where(.gl-root span) { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
`);

const ago = ms => {
  if (!ms) return '';
  const m = Math.max(0, Math.round((Date.now() - ms) / 60000));
  if (m < 1) return '剛剛';
  if (m < 60) return `${m} 分前`;
  const hr = Math.round(m / 60);
  if (hr < 24) return `${hr} 小時前`;
  return `${Math.round(hr / 24)} 天前`;
};

const PROVIDERS = [
  ['auto', '自動'],
  ['local', '本地模型'],
  ['claude', 'Claude'],
  ['agy', 'Agy'],
  ['off', '關閉 AI'],
];

const CADENCES = [
  [24, '每天一次'],
  [12, '每 12 小時'],
  [0, '僅手動'],
];

export default {
  title: 'DEV.SUMMARY',
  tag: 'GIT',
  defaultSize: { w: 380, h: 460 },
  minSize: { w: 280, h: 240 },
  channels: ['gitSummary'],
  defaultConfig: {
    scanRoots: [],
    maxRepos: 10,
    days: 14,
    refreshHours: 24,
    aiProvider: 'auto',
  },

  mount(body, ctx) {
    const cfg = ctx.config;
    let data = null;
    let tab = 'commits';     // 'commits' | 'lore'
    let showSettings = false;
    const expanded = new Set();

    const bar = h('div.gl-bar');
    const meta = h('div.gl-meta.s');
    const content = h('div.gl-list');
    const root = h('div.gl', {}, bar, meta, content);
    body.append(root);

    const requestRefresh = (force = false) => {
      if (data) data = { ...data, aiStatus: force ? 'running' : data.aiStatus };
      render();
      ctx.call('gitSummary', { force, config: cfg }).then(res => {
        if (res && !res.loading) { data = res; render(); }
      }).catch(console.error);
    };

    const setTab = next => {
      tab = next;
      ctx.syncState?.({ gitSubTab: next });
      render();
    };

    ctx.on('syncState', st => {
      if (st?.gitSubTab && st.gitSubTab !== tab) {
        tab = st.gitSubTab;
        render();
      }
    });

    ctx.on('gitSummary', payload => {
      if (payload && typeof payload === 'object') {
        data = payload;
        render();
      }
    });

    function statusText() {
      if (!data) return '正在掃描 Git 專案…';
      const st = data.aiStatus;
      const ai = data.ai;
      if (st === 'running') return 'AI 濃縮摘要更新中…';
      if (st === 'off') return `本地紀錄 · ${ago(data.scannedAt)}掃描`;
      if (st === 'error') return `AI 暫不可用（顯示原始紀錄）${data.aiError ? '· ' + data.aiError : ''}`;
      if (st === 'cooldown') return `有新改動 · 上次 AI：${ago(ai?.generatedAt)}（點 ↻ 立即重整）`;
      if (ai?.generatedAt) return `AI (${ai.provider}) · ${ago(ai.generatedAt)}更新`;
      return `已掃描 ${data.repos?.length || 0} 個專案`;
    }

    function renderBar() {
      const busy = data?.aiStatus === 'running';
      bar.replaceChildren(
        h('div.gl-tabs', {},
          h(`button.chip.mini.edit-live${!showSettings && tab === 'commits' ? '.on' : ''}`, {
            onclick: () => { showSettings = false; setTab('commits'); },
          }, h('span', {}, '近期 Commits')),
          h(`button.chip.mini.edit-live${!showSettings && tab === 'lore' ? '.on' : ''}`, {
            onclick: () => { showSettings = false; setTab('lore'); },
          }, h('span', {}, 'Lore 改動')),
        ),
        h('button.chip.mini.edit-live', {
          title: '立即掃描 Git 並重新產生 AI 摘要',
          disabled: busy,
          onclick: () => requestRefresh(true),
        }, h('span', {}, busy ? '…' : '↻')),
        h(`button.chip.mini.edit-live${showSettings ? '.on' : ''}`, {
          title: '設定掃描路徑與 AI 週期',
          onclick: () => { showSettings = !showSettings; render(); },
        }, h('span', {}, '⚙')),
      );
      meta.textContent = statusText();
    }

    function renderSettings() {
      const roots = cfg.scanRoots || [];
      const detected = data?.scanRoots || [];
      const wrap = h('div.gl-edit');

      const rootList = h('div.gl-roots', {},
        ...(roots.length ? roots.map(p => h('div.gl-root.well', {},
          h('span', { title: p }, p),
          h('button.btn.ghost.edit-live', {
            onclick: () => { cfg.scanRoots = roots.filter(x => x !== p); ctx.save(); render(); },
          }, '✕'),
        )) : [h('div.s', {}, `自動掃描：${detected.join('、') || '家目錄（含 LoreForge）'}`)]),
      );

      wrap.append(
        h('div.s', {}, '追蹤根目錄（會自動掃描底下所有 Git 專案，LoreForge 永遠包含）：'),
        rootList,
        h('div.gl-row', {},
          h('button.chip.mini.edit-live', {
            onclick: async () => {
              const picked = await ctx.call('pickFolders').catch(() => []);
              if (picked?.length) {
                cfg.scanRoots = [...new Set([...(cfg.scanRoots || []), ...picked])];
                ctx.save();
                requestRefresh(false);
                render();
              }
            },
          }, h('span', {}, '＋ 加入資料夾')),
          roots.length ? h('button.chip.mini.edit-live', {
            onclick: () => { cfg.scanRoots = []; ctx.save(); requestRefresh(false); render(); },
          }, h('span', {}, '恢復自動掃描')) : null,
        ),
        h('div.s', {}, 'AI 自動更新頻率（沒新 commit 不會重跑，隨時可點 ↻ 手動更新）：'),
        h('div.gl-row', {}, ...CADENCES.map(([hrs, lbl]) =>
          h(`button.chip.mini.edit-live${(cfg.refreshHours ?? 24) === hrs ? '.on' : ''}`, {
            onclick: () => { cfg.refreshHours = hrs; ctx.save(); render(); },
          }, h('span', {}, lbl)))),
        h('div.s', {}, 'AI 摘要引擎：'),
        h('div.gl-row', {}, ...PROVIDERS.map(([id, lbl]) =>
          h(`button.chip.mini.edit-live${(cfg.aiProvider || 'auto') === id ? '.on' : ''}`, {
            onclick: () => { cfg.aiProvider = id; ctx.save(); render(); },
          }, h('span', {}, lbl)))),
        h('div.gl-row', { style: { marginTop: '4px' } },
          h('button.btn.primary.edit-live', {
            onclick: () => { showSettings = false; requestRefresh(false); },
          }, h('span', {}, '套用設定'))),
      );
      content.replaceChildren(wrap);
    }

    function renderCommits() {
      const repos = data?.repos || [];
      const ai = data?.ai;
      const items = [];

      if (ai?.commitsBrief) {
        items.push(h('div.gl-brief.well', {},
          h('div.gl-brief-lbl.num', {}, 'AI 跨專案總覽'),
          h('div', {}, ai.commitsBrief),
        ));
      }

      if (!repos.length) {
        items.push(h('div.s', { style: { padding: '8px 2px' } }, '尚未找到近期有 commit 的 Git 專案，可點右上角 ⚙ 指定資料夾。'));
      }

      for (const r of repos) {
        const note = ai?.repoNotes?.[r.name];
        const isOpen = expanded.has('r:' + r.name);
        const commits = r.commits || [];
        const shownCommits = isOpen ? commits : commits.slice(0, note ? 1 : 2);

        items.push(h('div.gl-card.well', {},
          h('div.gl-card-head', {},
            h('span.gl-name.num.edit-live', {
              title: `${r.path}（點擊在 Finder 顯示）`,
              onclick: () => ctx.call('revealInFinder', r.path).catch(() => {}),
            }, r.name),
            h('div.gl-badges', {},
              h('span.s', {}, r.branch),
              r.dirty > 0 ? h('span.hl', {}, `${r.dirty} 未提交`) : null,
              commits.length > 1 ? h('button.btn.ghost.edit-live', {
                style: { padding: '0 4px', fontSize: '10px' },
                onclick: () => { isOpen ? expanded.delete('r:' + r.name) : expanded.add('r:' + r.name); render(); },
              }, isOpen ? '收合' : `+${commits.length}`) : null,
            ),
          ),
          note ? h('div.gl-note', {}, note) : null,
          shownCommits.length ? h('div.gl-commits', {},
            ...shownCommits.map(c => h('div.gl-c', {},
              h('span.gl-c-hash.num', {}, c.short),
              h('span.gl-c-msg', { title: c.subject }, c.subject),
              h('span.gl-c-ago', {}, ago(c.time)),
            )),
          ) : null,
        ));
      }
      content.replaceChildren(...items);
    }

    function renderLore() {
      const lore = data?.lore || {};
      const mods = lore.modules || [];
      const ai = data?.ai;
      const items = [];

      if (ai?.loreBrief) {
        items.push(h('div.gl-brief.well', {},
          h('div.gl-brief-lbl.num', {}, 'AI LoreForge 改動總覽'),
          h('div', {}, ai.loreBrief),
        ));
      }

      items.push(h('div.gl-meta.s', { style: { padding: '0 2px' } },
        h('span', {}, `近 ${cfg.days || 14} 天共涉及 ${mods.length} 個模組`),
        h('span', { className: lore.dirtyTotal > 0 ? 'hl' : '' },
          lore.dirtyTotal > 0 ? `工作區 ${lore.dirtyTotal} 檔未提交` : '工作區乾淨'),
      ));

      if (!mods.length) {
        items.push(h('div.s', { style: { padding: '8px 2px' } }, `近 ${cfg.days || 14} 天沒有 LoreForge 改動紀錄。`));
      }

      for (const m of mods) {
        const note = ai?.loreModules?.[m.name];
        const isOpen = expanded.has('l:' + m.name);
        const subjects = m.subjects || [];
        const shown = isOpen ? subjects : subjects.slice(0, note ? 1 : 2);

        items.push(h('div.gl-card.well', {},
          h('div.gl-card-head', {},
            h('span.gl-name.num.edit-live', {
              onclick: () => {
                if (lore.path) ctx.call('revealInFinder', `${lore.path}/${m.name}`).catch(() => {});
              },
            }, m.name),
            h('div.gl-badges', {},
              m.commits > 0 ? h('span.s', {}, `${m.commits} commits`) : null,
              m.dirty > 0 ? h('span.hl', {}, `${m.dirty} 修改中`) : null,
              subjects.length > 1 ? h('button.btn.ghost.edit-live', {
                style: { padding: '0 4px', fontSize: '10px' },
                onclick: () => { isOpen ? expanded.delete('l:' + m.name) : expanded.add('l:' + m.name); render(); },
              }, isOpen ? '收合' : '詳情') : null,
            ),
          ),
          note ? h('div.gl-note', {}, note) : null,
          shown.length ? h('div.gl-commits', {},
            ...shown.map(s => h('div.gl-c', {},
              h('span.gl-c-hash.num', {}, '•'),
              h('span.gl-c-msg', { title: s }, s),
            )),
          ) : null,
        ));
      }
      content.replaceChildren(...items);
    }

    function render() {
      renderBar();
      if (showSettings) return renderSettings();
      if (tab === 'lore') renderLore(); else renderCommits();
    }

    render();
    // 掛載時帶入設定，向 Swift 取目前快取或觸發啟動檢查（24h 內不會重跑 AI）
    requestRefresh(false);
    return {};
  },
};
