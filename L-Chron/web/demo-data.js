// Synthetic demo data (no real person, no real data): loaded only when `?demo` is in the URL.
// Showcases all 5 starter domains (Research, Language, Travel, Health, Stocks) with technical
// blueprint Hero SVGs, rich telemetry series, heatmaps, checklists, feeds, and digests.
(function () {
  const today = new Date(2026, 11, 2);
  const d = (off) => {
    const x = new Date(today);
    x.setDate(x.getDate() + off);
    return x.toISOString().slice(0, 10);
  };

  const robotHero = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">
    <defs>
      <linearGradient id="rbCore" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="var(--accent-2)" stop-opacity="0.28"/><stop offset="100%" stop-color="var(--accent)" stop-opacity="0.06"/></linearGradient>
      <radialGradient id="rbGlow" cx="50%" cy="46%" r="42%"><stop offset="0%" stop-color="var(--accent-2)" stop-opacity="0.22"/><stop offset="100%" stop-color="var(--accent-2)" stop-opacity="0"/></radialGradient>
    </defs>
    <circle cx="500" cy="480" r="395" fill="url(#rbGlow)"/>
    <g fill="none" stroke="currentColor" stroke-opacity="0.24" stroke-width="1.5">
      <circle cx="500" cy="480" r="360" stroke-dasharray="6 10"/><circle cx="500" cy="480" r="265"/>
      <line x1="500" y1="45" x2="500" y2="955" stroke-dasharray="4 8"/><line x1="120" y1="480" x2="880" y2="480" stroke-dasharray="4 8"/>
    </g>
    <g id="part-head" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round">
      <path d="M405 150 L440 105 L560 105 L595 150 L608 265 L575 308 L425 308 L392 265 Z" fill="url(#rbCore)" stroke-width="3.2"/>
      <path d="M440 105 L455 142 L545 142 L560 105" stroke-width="1.6" stroke-opacity="0.7"/>
      <line x1="500" y1="105" x2="500" y2="62" stroke-width="2.4"/>
      <circle cx="500" cy="54" r="10" fill="var(--accent)" fill-opacity="0.35" stroke="var(--accent)" stroke-width="2.2"/>
      <path d="M392 205 L368 205 L368 250 L394 250" stroke-width="2" stroke-opacity="0.75"/>
      <path d="M608 205 L632 205 L632 250 L606 250" stroke-width="2" stroke-opacity="0.75"/>
      <line x1="455" y1="308" x2="455" y2="342" stroke-width="2.4"/><line x1="545" y1="308" x2="545" y2="342" stroke-width="2.4"/>
    </g>
    <g id="part-eyes" fill="none" stroke="currentColor" stroke-linecap="round">
      <rect x="414" y="176" width="172" height="62" rx="14" fill="var(--bg)" fill-opacity="0.45" stroke="var(--accent-2)" stroke-width="2.4"/>
      <circle cx="458" cy="207" r="20" stroke="var(--accent-2)" stroke-width="2.2"/><circle cx="458" cy="207" r="9" fill="var(--accent-2)" fill-opacity="0.45" stroke="var(--accent-2)" stroke-width="1.6"/>
      <circle cx="542" cy="207" r="20" stroke="var(--accent-2)" stroke-width="2.2"/><circle cx="542" cy="207" r="9" fill="var(--accent-2)" fill-opacity="0.45" stroke="var(--accent-2)" stroke-width="1.6"/>
      <line x1="484" y1="207" x2="516" y2="207" stroke="var(--accent-2)" stroke-width="1.4" stroke-dasharray="3 3"/>
    </g>
    <g id="part-chest" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round">
      <path d="M358 348 L642 348 L664 410 L628 604 L575 642 L425 642 L372 604 L336 410 Z" fill="url(#rbCore)" stroke-width="3.2"/>
      <path d="M384 374 L616 374 L596 574 L404 574 Z" stroke-width="1.5" stroke-opacity="0.5"/>
      <polygon points="500,418 552,448 552,508 500,538 448,508 448,448" fill="var(--accent)" fill-opacity="0.16" stroke="var(--accent)" stroke-width="2.4"/>
      <polygon points="500,444 528,460 528,496 500,512 472,496 472,460" stroke="var(--accent-2)" stroke-width="1.6"/>
      <circle cx="500" cy="478" r="10" fill="var(--accent)" fill-opacity="0.7"/>
      <path d="M430 642 L416 686 L584 686 L570 642" stroke-width="2.4"/>
    </g>
    <g id="part-hands" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round">
      <circle cx="328" cy="396" r="24" fill="url(#rbCore)" stroke-width="2.6"/><circle cx="328" cy="396" r="9" stroke="var(--accent-2)" stroke-width="1.8"/>
      <path d="M308 412 L248 518 L272 532 L332 426" stroke-width="2.6"/><circle cx="256" cy="532" r="18" fill="url(#rbCore)" stroke-width="2.4"/>
      <path d="M244 548 L228 648 L254 654 L270 550" stroke-width="2.6"/>
      <path d="M222 652 L206 694 L224 708 M258 656 L270 698 L252 710" stroke="var(--accent)" stroke-width="2.6"/>
      <circle cx="238" cy="672" r="8" fill="var(--accent)" fill-opacity="0.4" stroke="var(--accent)" stroke-width="1.8"/>
      <circle cx="672" cy="396" r="24" fill="url(#rbCore)" stroke-width="2.6"/><circle cx="672" cy="396" r="9" stroke="var(--accent-2)" stroke-width="1.8"/>
      <path d="M692 412 L752 518 L728 532 L668 426" stroke-width="2.6"/><circle cx="744" cy="532" r="18" fill="url(#rbCore)" stroke-width="2.4"/>
      <path d="M756 548 L772 648 L746 654 L730 550" stroke-width="2.6"/>
      <path d="M778 652 L794 694 L776 708 M742 656 L730 698 L748 710" stroke="var(--accent)" stroke-width="2.6"/>
      <circle cx="762" cy="672" r="8" fill="var(--accent)" fill-opacity="0.4" stroke="var(--accent)" stroke-width="1.8"/>
    </g>
    <g id="part-legs" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round">
      <path d="M432 686 L414 786 L458 786 L474 686" fill="url(#rbCore)" stroke-width="2.6"/><circle cx="434" cy="798" r="18" stroke="var(--accent-2)" stroke-width="2.2"/>
      <path d="M418 814 L404 906 L454 906 L450 814" stroke-width="2.6"/><path d="M376 906 L468 906 L474 934 L366 934 Z" fill="url(#rbCore)" stroke-width="2.6"/>
      <path d="M568 686 L586 786 L542 786 L526 686" fill="url(#rbCore)" stroke-width="2.6"/><circle cx="566" cy="798" r="18" stroke="var(--accent-2)" stroke-width="2.2"/>
      <path d="M582 814 L596 906 L546 906 L550 814" stroke-width="2.6"/><path d="M532 906 L624 906 L634 934 L526 934 Z" fill="url(#rbCore)" stroke-width="2.6"/>
    </g>
  </svg>`;

  const langHero = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">
    <defs><radialGradient id="lgHalo" cx="50%" cy="50%" r="46%"><stop offset="0%" stop-color="var(--accent)" stop-opacity="0.22"/><stop offset="60%" stop-color="var(--accent-2)" stop-opacity="0.08"/><stop offset="100%" stop-color="var(--accent-2)" stop-opacity="0"/></radialGradient></defs>
    <circle cx="500" cy="500" r="420" fill="url(#lgHalo)"/>
    <g fill="none" stroke="currentColor" stroke-opacity="0.26" stroke-width="1.6">
      <circle cx="500" cy="500" r="390" stroke-dasharray="5 9"/><circle cx="500" cy="500" r="300"/><circle cx="500" cy="500" r="210" stroke-dasharray="3 6"/>
      <line x1="110" y1="500" x2="890" y2="500" stroke-dasharray="3 7"/><line x1="500" y1="110" x2="500" y2="890" stroke-dasharray="3 7"/>
    </g>
    <g id="part-core" fill="none" stroke="currentColor">
      <polygon points="500,390 595,445 595,555 500,610 405,555 405,445" fill="var(--accent)" fill-opacity="0.14" stroke="var(--accent)" stroke-width="2.8"/>
      <polygon points="500,432 560,466 560,534 500,568 440,534 440,466" stroke="var(--accent-2)" stroke-width="1.8"/>
      <circle cx="500" cy="500" r="24" fill="var(--accent)" fill-opacity="0.32" stroke="var(--accent)" stroke-width="2.4"/>
    </g>
    <g id="part-words" fill="none" stroke="currentColor" stroke-linecap="round">
      <path d="M235 350 A300 300 0 0 0 235 650" stroke="var(--accent-2)" stroke-width="4"/>
      <rect x="176" y="458" width="94" height="84" rx="14" fill="var(--panel)" fill-opacity="0.7" stroke="var(--accent-2)" stroke-width="2.4"/>
      <line x1="196" y1="484" x2="250" y2="484" stroke="var(--accent-2)" stroke-width="2.4"/><line x1="196" y1="504" x2="238" y2="504" stroke-width="2"/><line x1="196" y1="522" x2="246" y2="522" stroke-width="2" stroke-opacity="0.65"/>
    </g>
    <g id="part-grammar" fill="none" stroke="currentColor" stroke-linecap="round">
      <path d="M765 350 A300 300 0 0 1 765 650" stroke="var(--accent-3)" stroke-width="4"/>
      <circle cx="778" cy="468" r="16" stroke="var(--accent-3)" stroke-width="2.4"/><circle cx="814" cy="524" r="16" stroke="var(--accent-3)" stroke-width="2.4"/><circle cx="744" cy="528" r="16" stroke="var(--accent-3)" stroke-width="2.4"/>
      <line x1="778" y1="484" x2="806" y2="510" stroke="var(--accent-3)" stroke-width="2"/><line x1="772" y1="484" x2="752" y2="514" stroke="var(--accent-3)" stroke-width="2"/><line x1="760" y1="526" x2="798" y2="526" stroke="var(--accent-3)" stroke-width="2"/>
    </g>
    <g id="part-stage2" fill="none" stroke="currentColor" stroke-linecap="round">
      <path d="M350 235 A300 300 0 0 1 650 235" stroke="var(--accent)" stroke-width="4"/>
      <polygon points="500,152 544,218 456,218" fill="var(--accent)" fill-opacity="0.2" stroke="var(--accent)" stroke-width="2.4"/>
    </g>
    <g id="part-mock" fill="none" stroke="currentColor" stroke-linecap="round">
      <path d="M350 765 A300 300 0 0 0 650 765" stroke="var(--accent-2)" stroke-width="4"/>
      <rect x="444" y="756" width="112" height="58" rx="10" fill="var(--panel)" fill-opacity="0.7" stroke="var(--accent-2)" stroke-width="2.4"/>
      <polyline points="466,786 488,800 534,768" stroke="var(--ok)" stroke-width="3.2"/>
    </g>
  </svg>`;

  const travelHero = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">
    <defs>
      <radialGradient id="mapSea" cx="52%" cy="50%" r="48%"><stop offset="0%" stop-color="var(--accent-2)" stop-opacity="0.16"/><stop offset="65%" stop-color="var(--accent-2)" stop-opacity="0.04"/><stop offset="100%" stop-color="var(--accent-2)" stop-opacity="0"/></radialGradient>
      <linearGradient id="mapLand" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="var(--accent-2)" stop-opacity="0.22"/><stop offset="100%" stop-color="var(--accent)" stop-opacity="0.10"/></linearGradient>
      <linearGradient id="mapRoute" x1="0" y1="1" x2="1" y2="0"><stop offset="0%" stop-color="var(--ok)" stop-opacity="0.9"/><stop offset="50%" stop-color="var(--accent-2)" stop-opacity="0.95"/><stop offset="100%" stop-color="var(--accent)" stop-opacity="0.95"/></linearGradient>
    </defs>
    <circle cx="500" cy="500" r="445" fill="url(#mapSea)"/>
    <g fill="none" stroke="currentColor" stroke-opacity="0.16" stroke-width="1.2">
      <rect x="75" y="95" width="850" height="810" rx="22"/>
      <line x1="75" y1="265" x2="925" y2="265" stroke-dasharray="4 8"/><line x1="75" y1="445" x2="925" y2="445" stroke-dasharray="4 8"/><line x1="75" y1="625" x2="925" y2="625" stroke-dasharray="4 8"/><line x1="75" y1="795" x2="925" y2="795" stroke-dasharray="4 8"/>
      <line x1="235" y1="95" x2="235" y2="905" stroke-dasharray="4 8"/><line x1="465" y1="95" x2="465" y2="905" stroke-dasharray="4 8"/><line x1="695" y1="95" x2="695" y2="905" stroke-dasharray="4 8"/>
    </g>
    <g fill="currentColor" fill-opacity="0.34" font-family="monospace" font-size="18">
      <text x="90" y="256">36°N</text><text x="90" y="436">32°N</text><text x="90" y="616">28°N</text><text x="90" y="786">24°N</text>
      <text x="244" y="122">122°E</text><text x="474" y="122">130°E</text><text x="704" y="122">136°E</text>
    </g>
    <g fill="currentColor" fill-opacity="0.06" stroke="currentColor" stroke-opacity="0.22" stroke-width="1.6" stroke-linejoin="round">
      <path d="M75 290 L132 320 L158 372 L145 430 L172 486 L156 555 L118 618 L75 650 Z"/>
      <path d="M368 105 L446 112 L462 184 L484 248 L452 296 L402 308 L374 268 L382 204 Z"/>
    </g>
    <g fill="url(#mapLand)" stroke="currentColor" stroke-width="2.4" stroke-linejoin="round" stroke-linecap="round">
      <path d="M498 398 L544 388 L568 424 L560 472 L532 512 L500 502 L486 456 L478 424 Z"/>
      <path d="M582 406 L632 392 L658 412 L646 444 L604 452 L578 434 Z"/>
      <path d="M524 374 L584 352 L644 334 L678 332 L704 358 L734 342 L772 324 L816 336 L838 318 L854 252 L878 176 L852 138 L820 174 L806 246 L768 286 L724 294 L684 298 L636 308 L576 326 L532 350 Z"/>
      <path d="M610 330 L682 316 L752 308 L804 268" fill="none" stroke="var(--accent-2)" stroke-opacity="0.4" stroke-width="1.4" stroke-dasharray="4 5"/>
      <path d="M852 118 L896 105 L916 128 L874 140 Z" fill-opacity="0.5"/>
    </g>
    <g fill="url(#mapLand)" stroke="currentColor" stroke-width="1.8">
      <ellipse cx="456" cy="512" rx="14" ry="7" transform="rotate(-38 456 512)"/><ellipse cx="404" cy="552" rx="20" ry="8" transform="rotate(-42 404 552)"/>
      <ellipse cx="348" cy="594" rx="12" ry="6" transform="rotate(-35 348 594)"/><ellipse cx="304" cy="624" rx="9" ry="5" transform="rotate(-25 304 624)"/>
    </g>
    <g fill="url(#mapLand)" stroke="currentColor" stroke-width="2.6" stroke-linejoin="round">
      <path d="M236 654 L264 676 L268 724 L254 786 L232 824 L208 806 L192 752 L198 698 L216 664 Z"/>
      <path d="M238 682 L244 736 L230 792" fill="none" stroke="var(--accent-2)" stroke-opacity="0.55" stroke-width="1.6"/>
    </g>
    <g fill="currentColor" fill-opacity="0.72" font-family="monospace" font-size="20" font-weight="600">
      <text x="150" y="652">TPE</text><text x="722" y="378">KYOTO / KIX</text>
    </g>
    <path d="M236 668 Q438 468 686 346" fill="none" stroke="url(#mapRoute)" stroke-width="3.6" stroke-dasharray="10 7" stroke-linecap="round"/>
    <path d="M236 668 Q518 622 686 346" fill="none" stroke="currentColor" stroke-opacity="0.22" stroke-width="1.5" stroke-dasharray="3 7"/>
    <g id="part-passport" fill="none" stroke="currentColor"><circle cx="236" cy="668" r="24" fill="var(--ok)" fill-opacity="0.16" stroke="var(--ok)" stroke-width="2.2"/><circle cx="236" cy="668" r="8" fill="var(--ok)" stroke="var(--bg)" stroke-width="2"/></g>
    <g id="part-pack" fill="none" stroke="currentColor" stroke-linejoin="round"><circle cx="224" cy="768" r="22" fill="var(--panel)" fill-opacity="0.8" stroke="var(--accent-3)" stroke-width="2.2"/><rect x="213" y="759" width="22" height="17" rx="3" stroke="var(--accent-3)" stroke-width="2"/><path d="M219 759 L219 754 L229 754 L229 759" stroke="var(--accent-3)" stroke-width="1.8"/></g>
    <g id="part-visa" fill="none" stroke="currentColor"><circle cx="386" cy="540" r="22" fill="var(--panel)" fill-opacity="0.8" stroke="var(--warn)" stroke-width="2.2" stroke-dasharray="5 4"/><polygon points="386,527 397,534 397,546 386,553 375,546 375,534" fill="var(--warn)" fill-opacity="0.25" stroke="var(--warn)" stroke-width="2"/></g>
    <g id="part-flight" fill="none" stroke="currentColor" stroke-linejoin="round"><circle cx="518" cy="442" r="34" fill="var(--accent)" fill-opacity="0.12" stroke="var(--accent)" stroke-width="2" stroke-dasharray="6 5"/><path d="M494 452 L544 426 L520 464 L516 448 Z" fill="var(--accent)" fill-opacity="0.55" stroke="var(--accent)" stroke-width="2.2"/></g>
    <g id="part-stay" fill="none" stroke="currentColor"><circle cx="686" cy="346" r="36" stroke="var(--accent)" stroke-opacity="0.35" stroke-width="1.6" stroke-dasharray="4 6"/><circle cx="686" cy="346" r="20" fill="var(--accent)" fill-opacity="0.2" stroke="var(--accent)" stroke-width="2.4"/><circle cx="686" cy="346" r="7" fill="var(--accent)"/></g>
  </svg>`;

  const healthHero = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">
    <defs><radialGradient id="hlGlow" cx="50%" cy="50%" r="44%"><stop offset="0%" stop-color="var(--ok)" stop-opacity="0.18"/><stop offset="65%" stop-color="var(--accent-2)" stop-opacity="0.08"/><stop offset="100%" stop-color="var(--accent-2)" stop-opacity="0"/></radialGradient></defs>
    <circle cx="500" cy="500" r="410" fill="url(#hlGlow)"/>
    <g fill="none" stroke="currentColor" stroke-opacity="0.24" stroke-width="1.6"><circle cx="500" cy="500" r="370" stroke-dasharray="4 8"/><circle cx="500" cy="500" r="280"/></g>
    <g id="part-weight" fill="none" stroke="currentColor" stroke-linecap="round">
      <path d="M250 430 A260 260 0 0 1 750 430" stroke="var(--accent-2)" stroke-width="4"/>
      <path d="M310 430 A200 200 0 0 1 690 430" stroke="var(--accent-2)" stroke-width="1.6" stroke-dasharray="4 6"/>
      <line x1="500" y1="430" x2="585" y2="275" stroke="var(--accent)" stroke-width="3.2"/>
      <circle cx="500" cy="430" r="14" fill="var(--accent)" fill-opacity="0.35" stroke="var(--accent)" stroke-width="2.4"/>
    </g>
    <g id="part-exercise" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
      <rect x="230" y="540" width="540" height="170" rx="20" fill="var(--panel)" fill-opacity="0.58" stroke="var(--ok)" stroke-width="2"/>
      <polyline points="260,625 365,625 405,578 448,678 492,554 536,668 575,606 612,625 740,625" stroke="var(--ok)" stroke-width="4.2"/>
      <circle cx="492" cy="554" r="9" fill="var(--ok)" fill-opacity="0.5" stroke="var(--ok)" stroke-width="2"/>
    </g>
  </svg>`;

  const projects = [
    { id: "p_demo_robot", name: "具身智慧與機器人研究", description: "視覺感知、操作抓取、世界模型與強化學習五條研究主線，結合論文閱讀與模擬實驗。", tags: ["domain:robotics", "kind:research"], created: d(-120), order: 0, anchor: [{ name: "論文投稿", date: d(54) }], layout: "l_robot_a" },
    { id: "p_demo_lang", name: "日語 N1 檢定衝刺", description: "大目標拆成階段進度；單字累計與 L-Brain 文法卡片自動彙整熟悉度。", tags: ["kind:language", "jlpt:n1"], created: d(-200), order: 1, anchor: [{ name: "考試日", date: d(128) }], layout: "l_lang_a" },
    { id: "p_demo_trip", name: "京都春季行程", description: "出發日定好後，護照、簽證、機票、住宿與行李裝備沿著倒數節點推進。", tags: ["kind:travel", "dest:kyoto"], created: d(-35), order: 2, anchor: [{ name: "出發日", date: d(42) }], layout: "l_trip_a" },
    { id: "p_demo_health", name: "體態與心肺訓練", description: "每週追蹤體重趨勢、心肺運動分鐘與多樣化蔬菜攝取，無壓力穩定累積。", tags: ["kind:health", "habit"], created: d(-90), order: 3, anchor: [{ name: "年度體檢", date: d(86) }], layout: "l_health_a" },
    { id: "p_demo_stocks", name: "半導體供應鏈追蹤", description: "每日收盤走勢搭配精簡產業新聞摘要，不留原文、只保留關鍵訊號。", tags: ["kind:stocks", "semi"], created: d(-60), order: 4, anchor: [], layout: "l_stocks_a" },
  ];

  const P = (pct, detail, state, due) => ({ pct, detail, state: state || null, due: due || null, known: true });
  const progress = {
    p_demo_robot: [
      { milestone: "m_vision", title: "機器視覺感知", parent: null, value: P(95, "19 / 20 篇論文", "done") },
      { milestone: "m_manip", title: "靈巧操作與抓取", parent: null, value: P(64, "7 / 11 篇 · 實驗中", "on_track", d(48)) },
      { milestone: "m_rl", title: "強化學習策略", parent: null, value: P(28, "6 / 21 篇 · 落後兩週", "behind", d(32)) },
      { milestone: "m_wm", title: "世界模型表徵", parent: null, value: P(46, "8 / 17 篇", "on_track") },
      { milestone: "m_exp", title: "模擬抓取基準實驗", parent: null, value: P(50, "2 / 4 階段", "on_track", d(24)) },
      { milestone: "m_locomotion", title: "雙足移動與平衡", parent: null, value: P(38, "5 / 13 篇", "on_track") },
    ],
    p_demo_lang: [
      { milestone: "m_goal", title: "通過 N1 檢定", parent: null, value: P(56, "綜合進度", "on_track", d(128)) },
      { milestone: "m_l1", title: "第一階段：核心基礎", parent: "m_goal", value: P(74, "", "on_track", d(40)) },
      { milestone: "m_words", title: "核心單字 2000", parent: "m_l1", value: P(68, "1,360 / 2,000 字", "on_track") },
      { milestone: "m_grammar", title: "文法卡片熟悉", parent: "m_l1", value: P(81, "97 / 120 張 · Brain", "done") },
      { milestone: "m_l2", title: "第二階段：真題衝刺", parent: "m_goal", value: P(35, "", "behind", d(98)) },
      { milestone: "m_mock", title: "全真模擬考", parent: "m_l2", value: P(50, "1 / 2 回完成", "on_track", d(114)) },
    ],
    p_demo_trip: [
      { milestone: "m_prep", title: "行前總準備", parent: null, value: P(58, "5 項中 2 項完成", "on_track", d(41)) },
      { milestone: "m_passport", title: "護照與影本", parent: "m_prep", value: P(100, "2 / 2 完成", "done", d(-8)) },
      { milestone: "m_visa", title: "入境登錄與保險", parent: "m_prep", value: P(33, "1 / 3 步驟", "behind", d(10)) },
      { milestone: "m_flight", title: "來回機票與選位", parent: "m_prep", value: P(100, "已開票", "done", d(-2)) },
      { milestone: "m_stay", title: "京都四晚住宿", parent: "m_prep", value: P(60, "已訂前兩晚", "on_track", d(18)) },
      { milestone: "m_pack", title: "裝備與打包清單", parent: "m_prep", value: P(38, "3 / 8 項", "on_track", d(40)) },
    ],
    p_demo_health: [
      { milestone: "m_weight", title: "體重目標 65 kg", parent: null, value: P(64, "66.8 kg（起始 70）", "on_track") },
      { milestone: "m_exercise", title: "本季運動 600 分鐘", parent: null, value: P(78, "468 / 600 分鐘", "on_track", d(29)) },
    ],
    p_demo_stocks: [],
  };

  const milestones = {
    p_demo_trip: [
      { id: "m_flight", title: "來回機票與選位", progress: { kind: "manual", pct: 100 } },
      { id: "m_stay", title: "京都四晚住宿", progress: { kind: "manual", pct: 60 } },
      { id: "m_pack", title: "裝備與打包清單", progress: { kind: "checklist", items: [
        { text: "護照正本與電子影本", done: true },
        { text: "日本雙孔轉接頭與快充", done: true },
        { text: "常備藥與過敏藥", done: true },
        { text: "輕量摺疊傘", done: false },
        { text: "行動電源（符合航空規範）", done: false },
        { text: "春季洋蔥式衣物", done: false },
        { text: "旅平險英文證明", done: false },
        { text: "Suica / 日圓現鈔", done: false },
      ] } },
    ],
  };

  const anchors = {
    l_robot_a: [
      { part: "eyes", milestone: "m_vision", x: 458, y: 207, side: "left" },
      { part: "hands", milestone: "m_manip", x: 238, y: 672, side: "left" },
      { part: "head", milestone: "m_rl", x: 556, y: 140, side: "right" },
      { part: "chest", milestone: "m_wm", x: 518, y: 478, side: "right" },
      { part: "legs", milestone: "m_locomotion", x: 566, y: 798, side: "right" },
    ],
    l_lang_a: [
      { part: "words", milestone: "m_words", x: 0, y: 0, side: "left" },
      { part: "core", milestone: "m_goal", x: 0, y: 0, side: "left" },
      { part: "stage2", milestone: "m_l2", x: 0, y: 0, side: "right" },
      { part: "grammar", milestone: "m_grammar", x: 0, y: 0, side: "right" },
      { part: "mock", milestone: "m_mock", x: 0, y: 0, side: "right" },
    ],
    l_trip_a: [
      { part: "visa", milestone: "m_visa", x: 0, y: 0, side: "left" },
      { part: "passport", milestone: "m_passport", x: 0, y: 0, side: "left" },
      { part: "pack", milestone: "m_pack", x: 0, y: 0, side: "left" },
      { part: "stay", milestone: "m_stay", x: 0, y: 0, side: "right" },
      { part: "flight", milestone: "m_flight", x: 0, y: 0, side: "right" },
    ],
    l_health_a: [
      { part: "weight", milestone: "m_weight", x: 0, y: 0, side: "left" },
      { part: "exercise", milestone: "m_exercise", x: 0, y: 0, side: "right" },
    ],
  };

  const specs = {
    l_robot_a: { version: 1, columns: 12, blocks: [
      { type: "hero", span: 12 },
      { type: "milestones", span: 5, show: "pct+status" },
      { type: "series", span: 7, series: "s_papers", period: "week", chart: "bar" },
      { type: "feed", span: 6, folder: "新論文", limit: 4 },
      { type: "timeline", span: 6, range: "30d" },
    ] },
    l_lang_a: { version: 1, columns: 12, blocks: [
      { type: "hero", span: 12 },
      { type: "countdown", span: 4, anchor: "考試日" },
      { type: "milestones", span: 8, depth: 3, show: "pct+status" },
      { type: "series", span: 7, series: "s_words", period: "week", chart: "bar" },
      { type: "heatmap", span: 5, entries: true, range: "90d" },
      { type: "digest", span: 5, period: "week" },
      { type: "timeline", span: 7, range: "30d" },
    ] },
    l_trip_a: { version: 1, columns: 12, blocks: [
      { type: "hero", span: 12 },
      { type: "countdown", span: 4, anchor: "出發日" },
      { type: "milestones", span: 8, depth: 2, show: "pct+status" },
      { type: "checklist", span: 6, milestone: "m_pack" },
      { type: "feed", span: 6, folder: "目的地注意事項", limit: 4 },
      { type: "timeline", span: 12, range: "30d" },
    ] },
    l_health_a: { version: 1, columns: 12, blocks: [
      { type: "hero", span: 8 },
      { type: "ring", span: 4, milestone: "m_exercise" },
      { type: "series", span: 4, series: "s_weight", period: "week", chart: "line" },
      { type: "series", span: 4, series: "s_exercise", period: "week", chart: "bar" },
      { type: "series", span: 4, series: "s_veg", period: "week", chart: "bar" },
      { type: "heatmap", span: 6, entries: true, range: "90d" },
      { type: "digest", span: 6, period: "week" },
      { type: "timeline", span: 12, range: "30d" },
    ] },
    l_stocks_a: { version: 1, columns: 12, blocks: [
      { type: "series", span: 8, series: "s_close", period: "day", chart: "area" },
      { type: "feed", span: 4, folder: "半導體動態", limit: 4 },
      { type: "series", span: 6, series: "s_close", period: "week", chart: "line" },
      { type: "digest", span: 6, period: "week" },
      { type: "timeline", span: 12, range: "30d" },
    ] },
  };

  const series = {
    p_demo_robot: [{ id: "s_papers", name: "每週精讀論文", unit: "篇", aggregate: "sum" }],
    p_demo_lang: [{ id: "s_words", name: "每週單字量", unit: "字", aggregate: "sum" }],
    p_demo_trip: [],
    p_demo_health: [
      { id: "s_weight", name: "體重趨勢", unit: "kg", aggregate: "last" },
      { id: "s_exercise", name: "每週運動量", unit: "分鐘", aggregate: "sum" },
      { id: "s_veg", name: "多樣蔬菜種數", unit: "種", aggregate: "unique" },
    ],
    p_demo_stocks: [{ id: "s_close", name: "追蹤標的收盤價", unit: "TWD", aggregate: "last" }],
  };

  const weeks = (arr) => arr.map((v, i) => ({ start: d(-(arr.length - 1 - i) * 7), end: d(-(arr.length - 1 - i) * 7 + 6), value: v }));
  const days = (arr) => arr.map((v, i) => ({ start: d(-(arr.length - 1 - i)), end: d(-(arr.length - 1 - i)), value: v }));
  const buckets = {
    s_papers: weeks([2, 3, 2, 4, 3, 5, 4, 3, 6, 4, 5, 6]),
    s_words: weeks([180, 220, 195, 260, 240, 290, 275, 310, 285, 340, 320, 360]),
    s_weight: weeks([69.8, 69.5, 69.2, 68.8, 68.6, 68.2, 67.9, 67.7, 67.4, 67.2, 67.0, 66.8]),
    s_exercise: weeks([90, 120, 105, 135, 150, 110, 145, 160, 140, 165, 155, 180]),
    s_veg: weeks([9, 11, 10, 13, 12, 14, 13, 15, 14, 16, 15, 17]),
    s_close: days([972, 978, 975, 986, 994, 991, 1005, 1012, 1008, 1020, 1026, 1018, 1032, 1041]),
  };

  const feed = {
    "新論文": [
      { date: d(0), time: "08:05", title: "以潛在影片預測驅動的雙臂操作世界模型", summary: "在無需精確 3D 標註下，從多視角示範學會物體動力學；未知形變物體抓取成功率提升 18%。", url: "https://arxiv.org/abs/2612.00123" },
      { date: d(-1), time: "08:03", title: "觸覺陣列與視覺融合的閉迴路力控策略", summary: "結合指尖高頻觸覺與腕部相機，在微滑動發生前即時修正夾持力道，真實機械臂表現更穩。", url: "https://arxiv.org/abs/2612.00088" },
      { date: d(-3), time: "08:02", title: "長時程離線強化學習的資料覆蓋度分析", summary: "跨 12 項操作基準顯示，軌跡多樣性對泛化能力的貢獻顯著大於正規化超參數微調。", url: "https://arxiv.org/abs/2611.19842" },
    ],
    "目的地注意事項": [
      { date: d(-1), time: "18:30", title: "Visit Japan Web 入境申報欄位調整", summary: "海關與入境 QR Code 已整合為單一碼，建議於登機前 24 小時完成預填與離線截圖。", url: "https://services.digital.go.jp/" },
      { date: d(-4), time: "18:30", title: "京都市區賞櫻季巴士班次調整", summary: "清水寺與嵐山線週末尖峰改採特急直達車，建議優先搭地鐵轉步行以節省排隊時間。", url: "https://kyoto.travel/" },
    ],
    "半導體動態": [
      { date: d(0), time: "09:15", title: "先進封裝 CoWoS 產能下半年再上修 15%", summary: "受惠雲端 AI 加速器與邊緣推論晶片同步拉貨，關鍵設備交期維持在 9 個月高檔。", url: "https://finance.example.org/semi-1" },
      { date: d(-2), time: "14:20", title: "2nm 製程良率進入量產門檻，行動與資料中心客戶分批投片", summary: "首批客戶預計明年 Q2 進入小量試產，單位電晶體功耗較前代再降約 24%。", url: "https://finance.example.org/semi-2" },
    ],
  };

  const digestWeek = {
    p_demo_robot: "本週完成 6 篇論文精讀，主力集中在世界模型與雙臂觸覺抓取；強化學習進度仍落後兩週，建議下週先補齊離線 RL 兩篇核心綜述。模擬基準第二階段成功率由 41% 提升至 62%。",
    p_demo_lang: "本週背誦 360 字，單字累積達 1,360／2,000；L-Brain 文法卡片熟悉度升至 81%。第二階段模擬考略為落後，建議本週末安排第二回計時測驗並復盤聽力錯題。",
    p_demo_trip: "護照效期與來回機票均已定案；京都住宿尚缺後兩晚需於 18 天內敲定，入境登錄與保險進度稍慢，已列為本週優先事項。",
    p_demo_health: "本週體重續降至 66.8 kg（累計減重 3.2 kg），運動滿 180 分鐘創近 12 週新高，飲食涵蓋 17 種蔬菜，整體節奏非常穩定。",
    p_demo_stocks: "近兩週股價沿 5 日線溫和走高至 1,041，量能健康；消息面聚焦先進封裝擴產與 2nm 良率進展，無負面異常訊號。",
  };

  function timeline(pid) {
    const cells = [];
    const texts = {
      p_demo_robot: [
        "讀完觸覺融合閉迴路力控論文，整理 3 張觀念卡連回 L-Brain",
        "跑完模擬抓取基準第二輪：雜亂桌面成功率提升至 62%",
        "梳理強化學習必讀清單，標記 5 篇與世界模型交集最高的論文",
        "複習雙足平衡 MPC 推導筆記，補齊控制頻率對照",
        "世界模型綜述讀完第 4 節潛在空間預測",
      ],
      p_demo_lang: [
        "背誦高頻名詞 60 字＋聽力精聽 25 分鐘",
        "複習 L-Brain 文法卡片 18 張（接續表現與敬語）",
        "閱讀長文兩篇並標記轉折語氣結構",
        "背誦副詞 50 字；影子跟讀新聞 15 分鐘",
        "完成 N1 第一回模擬考：總分 118 分",
      ],
      p_demo_trip: [
        "確認護照效期至 2030 年並存好離線影本",
        "比價完成並開立台北—關西來回機票與選位",
        "整理鴨川與哲學之道散步動線，預約前兩晚町家住宿",
        "確認行李常備藥與雙孔快充轉接頭",
      ],
      p_demo_health: [
        "晨跑 40 分鐘（Zone 2 心率穩定）＋晚餐 5 種時蔬",
        "肌力訓練 45 分鐘（下肢＋核心）；晨量體重 66.8 kg",
        "快走 35 分鐘＋伸展恢復",
        "游泳 60 分鐘，本週運動時數創近三個月新高",
      ],
      p_demo_stocks: [
        "追蹤法說會 CoWoS 資本支出指引，更新季產能假設",
        "收盤站上 1,041，檢視外資近五日籌碼變化",
        "整理 2nm 與先進封裝供應鏈受惠名單筆記",
      ],
    }[pid] || [];

    // Generate 90 days of synthetic activity for rich heatmaps + 7 recent detailed days
    for (let i = 0; i < 90; i++) {
      const h = ((i * 37 + pid.length * 13) % 11);
      if (i < 7) {
        const t = texts[i % texts.length];
        cells.push({
          start: d(-i), end: d(-i), digest: null,
          entries: t ? [{ id: "e" + i, date: d(-i), text: t, tags: [], refs: i === 0 && pid === "p_demo_robot" ? ["lore-kb://node/n1", "lore-lr://paper/abc"] : [] }] : [],
          values: i % 2 === 0 && series[pid] && series[pid][0] ? [{ series: series[pid][0].id, value: pid === "p_demo_health" ? 66.8 + i * 0.1 : pid === "p_demo_stocks" ? 1041 - i * 4 : 45 + i * 5 }] : [],
          done: i === 2 && pid === "p_demo_trip" ? ["護照與影本"] : [],
          feed: i === 0 && pid === "p_demo_robot" ? feed["新論文"].slice(0, 1) : [],
        });
      } else if (h < 6) {
        cells.push({
          start: d(-i), end: d(-i), digest: null,
          entries: h < 2 ? [{ id: "h" + i, date: d(-i), text: "日常紀錄", tags: [], refs: [] }, { id: "h2_" + i, date: d(-i), text: "延伸整理", tags: [], refs: [] }] : [{ id: "h" + i, date: d(-i), text: "日常紀錄", tags: [], refs: [] }],
          values: h % 2 === 0 ? [{ series: "s", value: 1 }] : [],
          done: [], feed: [],
        });
      }
    }
    return cells;
  }

  const starters = [
    { id: "research", title: "研究／技術學習", blurb: "幾條研究主線：論文資料夾算讀了多少、實驗清單、L-Brain 卡片的熟悉度。" },
    { id: "language", title: "語言", blurb: "有考試日的語言學習：階段拆成小目標，單字從計數算，文法從 L-Brain 卡片算。" },
    { id: "travel", title: "旅遊", blurb: "出發日定好，往回排護照、簽證、機票、住宿、打包；到點提醒。" },
    { id: "health", title: "飲食健身", blurb: "體重、運動分鐘、每週吃了幾種蔬菜。只記錄也可以。" },
    { id: "stocks", title: "股票", blurb: "追一檔股票：每天抓收盤價畫線，新聞只留兩三句摘要，放在同一個資料夾。" },
  ];

  window.CHRON_DEMO = {
    today: d(0), projects, progress, milestones, anchors, specs, buckets, series, feed, digestWeek, timeline, starters,
    hero: { l_robot_a: robotHero, l_lang_a: langHero, l_trip_a: travelHero, l_health_a: healthHero },
  };
})();
