// Synthetic demo data (no real person, no real data): used when /api is not reachable, so the
// screens can be drawn and discussed before the server exists. Shapes follow docs/l-chron-api.md.
(function () {
  const today = new Date(2026, 11, 2);
  const d = (off) => { const x = new Date(today); x.setDate(x.getDate() + off); return x.toISOString().slice(0, 10); };

  const robotHero = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">
    <g fill="none" stroke="currentColor" stroke-width="10" stroke-linejoin="round" stroke-linecap="round" opacity=".85">
      <rect x="370" y="120" width="260" height="200" rx="46"/>
      <circle cx="445" cy="215" r="30"/><circle cx="555" cy="215" r="30"/>
      <line x1="500" y1="120" x2="500" y2="70"/><circle cx="500" cy="58" r="14"/>
      <rect x="340" y="350" width="320" height="300" rx="40"/>
      <rect x="430" y="420" width="140" height="110" rx="18"/>
      <path d="M340 400 L240 520 L260 640"/><circle cx="262" cy="668" r="26"/>
      <path d="M660 400 L760 520 L740 640"/><circle cx="738" cy="668" r="26"/>
      <path d="M420 650 L410 860"/><path d="M580 650 L590 860"/>
      <rect x="360" y="860" width="100" height="40" rx="12"/><rect x="540" y="860" width="100" height="40" rx="12"/>
    </g></svg>`;

  const projects = [
    { id: "p_demo_robot", name: "機器人研究（示範）", description: "視覺、操作、學習三條線，各有論文要讀、實驗要做。", tags: ["domain:robotics"], created: d(-120), order: 0, anchor: [], layout: "l_robot_a" },
    { id: "p_demo_lang", name: "語言檢定（示範）", description: "大目標拆成幾層小目標；單字從卡片算進度。", tags: ["kind:learning"], created: d(-200), order: 1, anchor: [{ name: "考試日", date: d(214) }], layout: "l_lang_a" },
    { id: "p_demo_trip", name: "旅行（示範）", description: "出發日定好後，往回排要準備的事。", tags: ["kind:travel"], created: d(-10), order: 2, anchor: [{ name: "出發日", date: d(75) }], layout: "l_trip_a" },
  ];

  const P = (pct, detail, state, due) => ({ pct, detail, state: state || null, due: due || null, known: true });
  const progress = {
    p_demo_robot: [
      { milestone: "m_vision", title: "機器視覺", parent: null, value: P(95, "19 / 20 篇") },
      { milestone: "m_manip", title: "操作與抓取", parent: null, value: P(58, "7 / 12 篇", "on_track", d(60)) },
      { milestone: "m_rl", title: "強化學習", parent: null, value: P(22, "5 / 23 篇", "behind", d(45)) },
      { milestone: "m_wm", title: "世界模型", parent: null, value: P(12, "2 / 17 篇") },
      { milestone: "m_exp", title: "實驗：模擬環境抓取", parent: null, value: P(40, "2 / 5 項", "on_track", d(30)) },
      { milestone: "m_locomotion", title: "移動與平衡", parent: null, value: P(33, "4 / 12 篇") },
    ],
    p_demo_lang: [
      { milestone: "m_goal", title: "通過最高級", parent: null, value: P(38, "", "on_track", d(214)) },
      { milestone: "m_l2", title: "第二級", parent: "m_goal", value: P(71, "", "behind", d(94)) },
      { milestone: "m_w4000", title: "單字 4000", parent: "m_l2", value: P(64, "2560 / 4000") },
      { milestone: "m_gram", title: "文法卡片熟悉", parent: "m_l2", value: P(78, "94 / 120 張") },
      { milestone: "m_mock", title: "模擬考", parent: "m_goal", value: P(50, "1 / 2 項") },
    ],
    p_demo_trip: [
      { milestone: "m_pass", title: "護照效期確認", parent: null, value: P(100, "", "done", d(-3)) },
      { milestone: "m_visa", title: "簽證", parent: null, value: P(30, "1 / 3 項", "behind", d(-15 + 30)) },
      { milestone: "m_flight", title: "機票", parent: null, value: P(0, "", "on_track", d(15)) },
      { milestone: "m_stay", title: "住宿", parent: null, value: P(0, "", "on_track", d(30)) },
      { milestone: "m_pack", title: "打包清單", parent: null, value: P(10, "3 / 28 項", "on_track", d(73)) },
    ],
  };

  const anchors = {
    l_robot_a: [
      { part: "eyes", milestone: "m_vision", x: 500, y: 215 },
      { part: "hands", milestone: "m_manip", x: 262, y: 668 },
      { part: "head", milestone: "m_rl", x: 500, y: 150 },
      { part: "chest", milestone: "m_wm", x: 500, y: 475 },
      { part: "legs", milestone: "m_locomotion", x: 590, y: 820 },
      { part: "right_hand", milestone: "m_exp", x: 738, y: 668 },
    ],
  };

  const specs = {
    l_robot_a: { version: 1, columns: 12, blocks: [
      { type: "hero", span: 8 },
      { type: "milestones", span: 4, show: "pct+status" },
      { type: "series", span: 6, series: "s_papers", period: "week", chart: "bar" },
      { type: "feed", span: 6, folder: "新論文", limit: 4 },
      { type: "timeline", span: 12, range: "30d" },
    ] },
    l_lang_a: { version: 1, columns: 12, blocks: [
      { type: "milestones", span: 7, depth: 3, show: "pct+status" },
      { type: "countdown", span: 5, anchor: "考試日" },
      { type: "series", span: 7, series: "s_words", period: "week", chart: "bar" },
      { type: "heatmap", span: 5, entries: true, range: "90d" },
      { type: "digest", span: 12, period: "week" },
      { type: "timeline", span: 12, range: "30d" },
    ] },
    l_trip_a: { version: 1, columns: 12, blocks: [
      { type: "countdown", span: 4, anchor: "出發日" },
      { type: "milestones", span: 8, show: "pct+status" },
      { type: "checklist", span: 6, milestone: "m_pack" },
      { type: "feed", span: 6, folder: "目的地注意事項", limit: 4 },
      { type: "timeline", span: 12, range: "30d" },
    ] },
  };

  const weeks = (vals) => vals.map((v, i) => ({ start: d(-7 * (vals.length - 1 - i)), end: d(-7 * (vals.length - 1 - i) + 6), value: v, names: [] }));
  const buckets = {
    s_papers: weeks([1, 0, 2, 3, 1, 2, 4, 2, 3, 1, 2, 3]),
    s_words: weeks([180, 220, 160, 240, 310, 120, 280, 260, 300, 210, 330, 290]),
  };
  const series = {
    p_demo_robot: [{ id: "s_papers", name: "讀完的論文", unit: "篇", kind: "count", period: "week", aggregate: "sum" }],
    p_demo_lang: [{ id: "s_words", name: "背了幾個字", unit: "字", kind: "count", period: "week", aggregate: "sum" }],
    p_demo_trip: [],
  };

  const feed = {
    "新論文": [
      { date: d(0), time: "08:10", title: "以影片預訓練的世界模型用於操作規劃", summary: "作者用大量無標註影片訓練動態模型，再接上少量機器人資料微調。實驗顯示在新物體上的成功率提升明顯。", url: "https://example.org/a" },
      { date: d(-1), time: "08:05", title: "觸覺回饋與視覺融合的抓取策略", summary: "結合觸覺陣列與相機，讓夾爪在滑動前就調整力道。真實機器人上比只用視覺穩定。", url: "https://example.org/b" },
      { date: d(-3), time: "08:02", title: "離線強化學習的保守估計再檢討", summary: "比較幾種保守 Q 值方法在長時程任務的表現。結論是資料覆蓋比演算法差異更重要。", url: "https://example.org/c" },
    ],
    "目的地注意事項": [
      { date: d(-1), time: "18:30", title: "入境規定更新", summary: "入境需提前線上填寫申報表。護照效期須在六個月以上。", url: "https://example.org/d" },
      { date: d(-4), time: "18:30", title: "交通罷工預告", summary: "下個月中旬可能有兩天鐵路停駛。建議預留彈性行程。", url: "https://example.org/e" },
    ],
  };

  const digestWeek = {
    p_demo_robot: "這週讀完 3 篇論文，集中在操作與抓取；強化學習仍落後，期限剩 45 天。模擬環境的抓取實驗完成第二項，成功率從 41% 升到 58%。",
    p_demo_lang: "這週背了 290 個字，累計 2560／4000。文法卡片熟悉度到 78%。第二級的期限剩 94 天，照目前速度會晚約兩週，建議每天多 20 個字。",
    p_demo_trip: "護照確認完成。簽證只準備了照片，申請表與財力證明還沒做，已落後。機票價格這週持平。",
  };

  function timeline(pid) {
    const cells = [];
    const texts = {
      p_demo_robot: ["讀完觸覺融合的論文，筆記連到 3 張卡片", "跑完抓取實驗第二輪：成功率 58%", "整理強化學習的論文清單，挑出 5 篇先讀", "", "世界模型綜述讀到第 4 節"],
      p_demo_lang: ["背了 50 個字", "文法：被動與使役 12 張卡片", "背了 40 個字；聽力練習 30 分鐘", "", "模擬考第一回：62 分"],
      p_demo_trip: ["護照效期確認：到 2029 年", "查了三家航空的價格", "", "簽證照片拍好", ""],
    }[pid] || [];
    for (let i = 0; i < 7; i++) {
      const t = texts[i % texts.length];
      cells.push({ start: d(-i), end: d(-i), digest: i === 0 ? null : null,
        entries: t ? [{ id: "e" + i, date: d(-i), text: t, tags: [], refs: i === 0 && pid === "p_demo_robot" ? ["lore-kb://node/n1", "lore-lr://paper/abc"] : [] }] : [],
        values: i % 2 === 0 && pid === "p_demo_lang" ? [{ series: "背了幾個字", value: 40 + i * 5 }] : [],
        done: i === 3 && pid === "p_demo_trip" ? ["護照效期確認"] : [],
        feed: i === 0 && pid === "p_demo_robot" ? feed["新論文"].slice(0, 1) : [] });
    }
    return cells;
  }

  const starters = [
    { id: "learning", title: "學習目標", blurb: "大目標拆成幾層，單字或卡片自動算進度。" },
    { id: "health", title: "健康紀錄", blurb: "體重、運動、每週吃了幾種蔬菜。不用設目標也可以。" },
    { id: "news", title: "追蹤新聞", blurb: "關注的主題每天慢慢抓，只留兩三句摘要。" },
    { id: "research", title: "研究主題", blurb: "論文資料夾、讀懂多少、實驗清單。" },
    { id: "trip", title: "旅行", blurb: "出發日定好，往回排要準備的事。" },
  ];

  window.CHRON_DEMO = {
    today: d(0), projects, progress, anchors, specs, buckets, series, feed, digestWeek, timeline, starters,
    hero: { l_robot_a: robotHero },
  };
})();
