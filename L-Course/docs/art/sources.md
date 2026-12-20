# L-Course 遊戲美術清單

## M03.3.2　調度塔前 · 第三版靜態分鏡

| 分層 | 來源與用途 |
|---|---|
| [夜間街景](tower-night.webp) | 以 [第二版底圖](street-v2.webp) 的調度塔形體和夜景光線為參考，用 imagegen 編修一次。視點後移，保留高架、護欄、雨後路面與機櫃。門外到機房中央走道維持同一平面。兩側建築只留結構、管線與窗光。 |
| [人物定格](tower-pair.webp) | LangGame 角色模組的靜態背影。中央為可自訂的玩家造型，左側以 Chrome drifter 預設呈現隨行夥伴。以 Three.js 分別配置暖色背光、青色側光、腳底接觸陰影和近地倒影。只收錄合成用的透明定格圖。 |
| 塔名、門邊電力指示、地面光圈與 HUD | 依 M03.3.2 與 M06.3.2 繪製的文字與原創 SVG，使用共用介面色票的澀谷主題。時鐘、骰數和進度採排版示例。 |

角色模組的臉部基礎模型來自 VRoid Project 的 [Base_Female](https://handy.moe/3d/files/base-female.vrm)，依該模型附帶的 [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) 標示記錄。本幕從人物背後取景。街景與人物各為 1440 × 900 的說明書用圖，與執行版素材分開存放。

## 歷版素材

共用[前端素材](../../web/public/assets)以內建 imagegen 產生原創插畫，再以 cwebp 縮放與壓縮。霓虹店舖與人流退到街邊，目標入口保持明亮。青色外輪廓標示位置，主題強調色留給當下操作。文字、按鍵、事件狀態由介面繪製。圖像不含實際使用者、私人模型或論文。

| 檔案 | 使用位置 | 設計判準 |
|---|---|---|
| [street](../../web/public/assets/street.webp) | M03 街區 | 保留核准的調度塔入口，主角與夥伴分立兩側 |
| [room](../../web/public/assets/room.webp) | M04 機房 | 左單機櫃、右工作機群，與塔門採相同的頂燈 |
| [echo](../../web/public/assets/echo.webp) | M05 夥伴 | 藍髮耳機輪廓，透明背景 |
| [map](../../web/public/assets/map.webp) 與 [day](../../web/public/assets/day.webp) | M01、M03 | 以街景為建築參考，白晝圖由夜景換光。調度塔在左上，右上起重機，右下未建置區 |
| [buildings](../../web/public/assets/buildings.webp) | M03 圖鑑 | 透明圖集，每格 256 × 256。調度塔、運算機架、閘道橋、實驗室、鑄造廠、展館、劇場、街機廳 |
| [items](../../web/public/assets/items.webp) | M05、M06 | 透明圖集，每格 224 × 224。晶體、連結體、捲軸、地圖、晶片、凍結盾、透鏡、沙漏 |
| [scholar](../../web/public/assets/scholar.webp) | M09 辯論 | 參照夥伴線條和陰影。原創學者立繪，胸針沿用調度塔符號 |
| [slice](../../web/public/assets/slice.webp) | M09 影像練習 | 人工合成的灰階教學示意，僅供遮罩操作練習，無臨床標註 |

圖集均由左至右、先上再下，每列四格。遊戲使用的 WebP 控制在每檔 80,000 bytes 以內。說明書截圖、初版原畫與 UI 審稿檔獨立保存於 docs，避免打包進遊戲。圖集中建築是圖鑑插畫，和漫步場景中的幾何模型分開管理。

## 提示詞紀錄

街景、機房與夥伴沿用[首版提示詞與參考關係](../design/art-v1.md)。下列為這一批的生成原文。

### map.webp

Input is the approved street reference, use its sophisticated industrial architecture and crisp Japanese animated sci-fi lighting only. New composition. Full bleed LANDSCAPE 16:10. A highly legible navigable isometric aerial map for an original cyberpunk education RPG, full city fills frame. Camera: 40 degree elevated three quarter bird's eye view, long lens. Rainy blue hour. Large circular CENTRAL city campus on a round platform with six distinctive modern slender graphite glass towers and cyan illuminated edge strips around an open central circular transit plaza in the middle at (50% x,50% y), with elevated metro tracks and radial bridges. Architecture includes a round forum, archives, astronomical dome. The most prominent glowing ice-cyan data center skyscraper with twin vertical cyan stripes and chamfered corners is on a separate connected platform to upper LEFT (28% x,36% y); an industrial dock of muted robotic assembly cranes upper right (77%,38%). Empty platform with a delicate simple blueprint wireframe skyline lower right (73%,75%). Other highrises framing edges and metro trains crossing elevated bridges. Restrained palette of deep ink blue, soft atmospheric turquoise haze, amber ribbons of windows and isolated rose neon reflections, no blown highlights. Authentic metropolitan megastructure. Exquisite cel art, clean broad forms and silhouettes. Leave air between landmarks. No type, words, symbols, people, labels, icons, numbers, graphic overlays, lines in sky or HUD. NO ancient roofs, no temples, no sakura, no fantasy, no celestial effects.

### buildings.webp

Reference is our approved street; use its hard-surface futurist architecture and night colours only. Create a production sprite sheet for an isometric cyberpunk campus. Exact LANDSCAPE 2:1 aspect ratio, TRUE transparent background. Precisely EIGHT small detached 3D architectural miniatures evenly spaced. STRICT invisible 4 equal columns × 2 equal rows, each sprite entirely inside its own square, centered, ample transparent padding on every side, no touching, no grid lines, no cards. Same isometric view, matte dark graphite structures with sharply chamfered industrial paneling, ice cyan edge lights, tiny warm window lights, cel shaded futuristic anime rooftop details. Distinct silhouettes. Row one left to right: 1 tall high-rise black glass control tower with two cyan vertical lines and beveled plaza gate like reference; 2 three blocky server racks scaled up to a skyscraper; 3 twin piers with elevated metro bridge; 4 glass scholars lab with radio telescope dish. Row two: 5 industrial code foundry with amber-orange crucible; 6 cantilevered angular modernist white art gallery; 7 low round theater with geodesic dome; 8 rose neon urban arcade with bright vertical neon bars. Each stands on a tiny hexagonal plinth. No typography, letters, words, labels, background, asian traditional roofs, fantasy, sky or people.

### items.webp

Precision cutout sprite atlas of exactly 8 shiny high-tech collectible equipment items for an original Japanese anime cyberpunk academy game. TRUE transparent BG. Landscape 2:1 format: FOUR equal width columns, TWO equal height rows, no grid lines. Perfectly aligned and individually centered in their invisible square cells with generous 16% padding, same scale, no touching. Crisp industrial design enamel hard cel shadows, fine black linework, graphite titanium chamfered casing, ice-blue edge highlights, vivid translucent core per item, minimal, striking, readable silhouettes at 96px. TOP ROW left to right: 1 teal triangular glass prism levitating in open black metal cradle; 2 two violet tetrahedrons connected by slim metal hinge; 3 rolled cyan luminous blueprint scroll with black high tech endcaps; 4 folded dark navy holographic map with cyan points. BOTTOM ROW: 5 square gold high tech microprocessor with contact pins; 6 blue transparent shield with bold snowflake in center; 7 futuristic compact magenta magnifying lens with short graphite handle; 8 small standing green glass hourglass in black metal frame. No jewels, no fantasy, no borders, no frames, no written characters, letters, labels, UI, people, no shadows between objects.

### day.webp

Lighting edit of this exact campus map. Keep same 16:10 landscape, all locations, geometry and landmarks unchanged. Set in bright calm spring morning after rain, solar powered future city. Pale silver and warm ivory facade with teal trim, jade green gardens between buildings, soft turquoise water, pale blue atmosphere, fine clean shadows, sunlight shining on rooftops. Legible angular masses, same crisp high-end anime linework. Keep control tower on left, cranes right, campus center, blueprint site at bottom right. No icons or text.

### scholar.webp

Reference is the production cast style only. Create a different original character, a senior male scholar NPC for the same Taiwanese sci-fi academy game. One isolated waist-up anime sprite with true transparency. An imposing but thoughtful 55 year old professor with short charcoal hair streaked silver at temples, precise short dark beard and moustache, narrow hexagonal gold glasses, one side with a thin augmented ear cuff. Sharp expression, deliberate questioning brow, mature and composed three quarter face looking slightly to viewer's RIGHT, arms crossed, warm amber eyes. Sophisticated dark navy high-collar techwear professor's jacket with subtle copper angled panel seams and a small luminous cyan stacked-cube badge. Sharp confident Japanese animation linework and graphic cel-shaded shadows. No traditional robes. Head and both shoulders and elbows completely visible. Portrait canvas, no words, no logos, no frame, no background.

### slice.webp

Single synthetic grayscale axial head MRI-like reference for a purely simulated image segmentation exercise UI. Square composition, top-down axial brain cross section, symmetrical ventricles and gyri, clearly visible grayscale gradients, dark gray matter, textured lighter white matter. Anatomical teaching phantom, grayscale only. Neutral black background. Entire head centered with margin. NO text or reference labels, no watermark, no frame or comparison views, no overlays, no indicators.

## 第二版調度塔街口

[街景底圖](street-v2.webp)保留原街口的鏡位，前景兩位人物已移除。遊戲使用壓縮過的 [approach.webp](../../web/public/assets/approach.webp)。兩位前景人物由 Three.js 渲染，角色外觀由本機安裝提供。巡檢機為[原創向量圖](../../web/src/arrival/patrol-01.svg)，機房警示燈、對話和 HUD 在介面層呈現。此處僅涵蓋街口。

### 底圖編修紀錄

內建 imagegen，輸入 [street-v1.webp](street-v1.webp)，使用以下提示。

> Edit the supplied 16:10 landscape illustration to make one clean background plate for a game. Inpaint ONLY the two large foreground people and their shadows/reflections out of the existing image: the black-haired guy in the yellow jacket on left, and pale blue-haired woman with headphones on right. Replace them with the natural continuation of the wet reflective tiled pavement, its two thin turquoise perspective guide lines, and building bases behind their silhouettes. Keep the original composition, precise camera position, empty dark unlettered facade, centered warm open tower entrance and server racks visible through the door, scale, the tiny faraway pedestrians on the right, steaming noodle stall and its cook on left, elevated train and city skyline exactly as in input. Same crisp dark cinematic anime ink rendering with rain, sparse cyan lit edges and warm window lights, calm areas for a HUD. The broad foreground walking path must be completely empty with nobody in it. No new characters, no vehicles or objects in foreground, no added text, signs, icons, logos, UI or HUD. Preserve framing, aspect ratio, and light levels.
