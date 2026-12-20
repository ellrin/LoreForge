# 調度塔入口｜首版審閱紀錄

2026-12-20 · M03.3.2 · 深色主題 shibuya · 待審

[看靜態畫面](street-v1.html) · [1440 × 900 截圖](../art/ART-M03-02.webp) · [回到總計畫書](../../l-course-master-plan.html#ART-M03-02)

## 這一幕要確認什麼

玩家已走到第一堂課的門前。先不解釋介面，請看稿者指出下一步會去哪裡、如何操作，以及第一眼吸引他的東西。記錄第一次選擇和遲疑的位置。若先去點「任務」、點塔標找入口，或把 E 認成唯一操作方式，下一版優先調整入口提示。尚未取得真人測試結果。

## 選圖與取捨

- 上一輪的東方屋簷與滿版光效不沿用。夜城的生活感放在街邊餐攤、高架列車、雨後倒影。兩側角色保留剪影，讓出門口與走道。
- 延用 L-Council 首頁的頂緣亮線、左側細線與半透明面板。星環只留下貼地的入口標記，避免光線穿過人物或字。塔標以線框堆疊，固定在建築上。UI 使用共用主題，底圖與繁中文字分層。
- 以本機 learn-studio 的 k8s-campaign 第 1 關為情境。左上顯示學習目標，機房入口下方只留一個實色動作。精力骰、時鐘與進度格均為示意。正式實作預計點門、點提示和按 E 共用同一進入行為，尚未定案或接 API。
- 原稿檢視後將提示往下移，讓門檻和機房內部都看得見。加深左上文字底色，避免遠處霓虹干擾。保留共學夥伴冰藍短髮、耳機與外套剪影。立繪的目光稍偏向畫面左側，排對話框時需再確認位置。

## 交付與邊界

| 說明書編號 | 內容 | 狀態 |
|---|---|---|
| ART-M03-02 | [街景原畫](../art/street-v1.webp) 與 [UI 截圖](../art/ART-M03-02.webp) | 靜態稿待審 |
| ART-M04-01 | [機房內景](../art/room-v1.webp) | 素材候選，未做點讀 UI |
| ART-M05-01 | [共學夥伴](../art/echo-v1.webp) | 透明立繪候選，未做對話 UI |

街景為平面美術，人物與場景同層。按鍵、入口、時鐘和工具列沒有互動或狀態更新。尚未實作 3D、VRM、走動、串流、後端或其他主題。這批 WebP 是說明書審稿檔，保留原圖細節，未達正式遊戲的 80 KB 貼圖目標。美術方向待確認，沒有更新實作或驗證勾選。

在 Chrome 以 1440 × 900、裝置像素比 1 開啟 street-v1.html，等待字體與底圖載入，截取整個視窗並以無損 WebP 保存。六組介面範圍（含招牌）的外接矩形合計約佔 9.9%，不包含陰影。主動作的字色與實色底對比約 7.30∶1，僅代表這組色票。另看過縮小版與手機寬度的說明書。這些檢查不能取代實際操作測試。

## 素材來源

使用內建 imagegen。街景為原創，機房與立繪均以同一張街景為參考。未複製私人角色圖。UI 引用 [LoreForge 主題](../../../commons/ui/theme.css) 與 [L-Course 圖示](../../apps/desktop/icons/logo.svg)。線性工具圖示取自 commons/icons/tabler.json，沿用 [Tabler MIT 授權](../../../commons/icons/LICENSE-tabler.txt)。調度塔標誌與進度環為此版手繪 SVG。

## 生成提示原文

### 街景

A single 16:10 LANDSCAPE full bleed polished environment keyframe for an original cyberpunk academy exploration game, third-person low street level view. High-end cinematic Japanese sci-fi anime background art and two original cel-shaded adult characters, razor precise ink contours, hard shadow shapes, elegant contemporary linework and restrained night palette, evocative rain atmosphere, almost like a beautifully authored playable 3D cel-shaded game scene. An unmistakable FUTURISTIC NEON CITY after rain, not fantasy.

Composition designed for navigation: single-point perspective. Directly at the center (x 50%, y 49%) is the ONE destination, a clearly visible, inviting, human-scale OPEN ENTRANCE into a data center at the base of a massive blue-black angular brutalist tower. Its wide, rectilinear chamfered portal framed by two strips of bright ice cyan light, with a hint of warm apricot interior light and visible tech racks beyond, a few shallow steps. A big unmarked dark slab of facade directly above the door. The straight uninterrupted wet pedestrian walkway leading right to the door occupies center foreground, two thin cyan inlaid lane lines converging toward the entrance reflect subtly on dark rain-slick stone. Keep the central third of the picture absolutely clear of people and props. Frame the entrance with vertical urban canyons and authentic layered Asian future megacity architecture: dense apartment stacks, overhead elevated transit line, ducting, suspended black wires, utility boxes, vending machines and small shadowed street food kiosk, sparse cyan and muted magenta edge lighting and a few vertical neon shop pictograms on the sides. Tiny silhouettes of a few distant pedestrians to one side, beautiful teal fog behind. Dark indigo night sky, deep navy shadows, sparse amber windows. The doorway is the brightest focal point. Keep corners and bottom edge quiet dark navy to accommodate a HUD later.

In foreground, large enough for beautiful character design: main playable young adult man seen from BEHIND on left third at x 29%, top of his tousled black hair at y 38%, wearing an oversized short dark graphite high collar futuristic pilot jacket with striking canary yellow shoulder yoke and asymmetrical yellow sleeve panels, small graphic geometric chevron emblem on back, black tech trousers and boots. Mid stride toward door. On right at x 73%, about a step ahead, a slightly smaller young adult woman companion with sleek chin-length icy blue bob, dark headphones over the ears, black cropped futuristic motorcycle jacket with fine teal luminous piping and a short straight white panel across upper back, utility belt, charcoal cargo pants, viewed from behind in slight three quarter profile, looking toward door. Both realistic adult anime proportions, natural body language. Full figures, their feet at about 88% height. No weapons. Original characters.
No lettering or words, no floating icons, no text or UI or HUD, no frame, no decorative symbols in the sky. No temples, no traditional roofs, no flowers, no giant billboards with faces, no hologram fountain. Restrained bloom. Showcase the beauty of the night city through atmospheric depth and careful composition, NOT noisy oversaturation.

### 機房內景

Reference image is the street seen outside, for mood, continuity and specific architecture. Create a NEW interior view: walk through the central door in this reference and stand inside the server lab. Wide 16:10 landscape clean point-and-click sci-fi anime game background without any HUD or lettering. Composition is by function, intentionally calm and readable. At left third show a SINGLE important tactile dark rack of cluster control servers close and in three-quarter view with cool turquoise status LED dashes and a slim bright cyan edge strip. Central aisle recedes on an angle to a group of worker racks in atmospheric shadow on the right at middle distance. Connected by thin tidy conduits along the dark floor. Clean and precise graphite panels and industrial ceiling, same chamfered door frame language as original. Beyond tall windows at rear see a blue, rainy high-rise downtown, a distant elevated train. Amber rectangular practical overhead lights like the ones seen through the center doorway in reference, cool navy shadows, restrained reflections. Left and center are sharply inked anime architectural art with depth; lower right quadrant uncluttered for an explanatory panel later. Highest quality hand-painted Japanese sci-fi animation background. Absolutely NO people, no text, no type, no labels, no indicators, no interface, no floating holograms or other focal point. No fantasy. The left cabinet is main subject.

### 共學夥伴透明立繪

Reference: use the original blue-haired young adult woman on the RIGHT only as character design reference. Make a single premium original anime visual novel dialogue sprite close-up of this exact adult academy companion with the same headphones, electric cyan thin luminous piping, charcoal cropped tech motorcycle jacket, white sleeve graphic panel stripe detail, immaculate crisp pale ice blue asymmetric chin length bob. Standing on LEFT and looking slightly to viewer's RIGHT, three-quarter FRONT facing view showing expressive face, warm, bright eyes and an intelligent encouraging subtle smile, one hand gently touching a headphone as if listening. Natural elegant anatomy, individual fingers. Clear, strong distinctive silhouette. Render in highly polished Japanese sci-fi anime key animation style with precision black ink lines, exquisite graphic hard-edged cel shadows, subtle reflected cyan and warm apricot highlights from rainy street, defined black material folds, no bloom. Isolated single figure from just below her belt to above her head. Keep full width of both shoulders and elbows uncut, space above hair. Tall portrait image. TRUE TRANSPARENT BACKGROUND for dialogue box. No setting, no words, no UI, no extra character, no logos, no halo or effects.
