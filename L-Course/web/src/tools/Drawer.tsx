import { useState } from "react";
import {
  ArrowRight,
  BookOpen,
  Boxes,
  Check,
  ChevronRight,
  Clock3,
  Dice3,
  FileText,
  GitBranch,
  GraduationCap,
  Hand,
  Library,
  MapPin,
  MessageCircle,
  Network,
  PanelsTopLeft,
  PenLine,
  Search,
  ShieldCheck,
  Sparkles,
  TriangleAlert,
  UsersRound,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { asset, Frame } from "./Frame";
import { Heatmap } from "./Analytics";

const apps = [
  ["Council", "教案議會塔", UsersRound],
  ["Brain", "記憶星雲館", Network],
  ["Chron", "時鐘觀測站", Clock3],
  ["Paper", "書寫鑄造廠", PenLine],
  ["Reader", "學者研究室", BookOpen],
  ["Shelf", "資料港", Library],
  ["Echo", "共學休憩站", MessageCircle],
  ["Slide", "發表廳", PanelsTopLeft],
  ["Deck", "桌面小工具", Boxes],
] as const;
const council = [
  [
    "教案設計師",
    "教學順序",
    "先讓學員區分控制平面與工作節點，再討論兩者交換的狀態。",
    GraduationCap,
  ],
  [
    "系統架構師",
    "模型邊界",
    "保留一個節點失聯的反例，檢查學員是否理解期望狀態。",
    GitBranch,
  ],
  [
    "評量裁判",
    "通過條件",
    "要求學員畫出跨分支連線，並用自己的話說明連線上的動詞。",
    ShieldCheck,
  ],
] as const;
function Council() {
  const [raised, setRaised] = useState(false);
  const [speaker, setSpeaker] = useState(0);
  return (
    <>
      <h2 className="tool-feature-title">調度塔的下一堂課</h2>
      <p>三位議員正在檢視「從期望狀態到實際狀態」教案。</p>
      <div className="council-stage">
        <div className="council-ring" />
        <div className="council-core">
          <UsersRound size={30} />
          <b>教案圓桌</b>
        </div>
        {council.map(([name, , , Icon], i) => (
          <button
            key={name}
            className={"council-seat s" + i}
            aria-pressed={i === speaker}
            onClick={() => setSpeaker(i)}
          >
            <span>
              <Icon size={21} />
            </span>
            {name}
          </button>
        ))}
      </div>
      <div className="tool-quote" aria-live="polite">
        <strong>
          {council[speaker][0]} <small>／ {council[speaker][1]}</small>
        </strong>
        <p>{council[speaker][2]}</p>
      </div>
      {raised ? (
        <div className="tool-notice">
          <Check />
          已記錄你的提案：加入節點失聯的反例。
        </div>
      ) : (
        <button className="tool-primary" onClick={() => setRaised(true)}>
          <Hand size={17} /> 舉手提議加入反例
        </button>
      )}
    </>
  );
}
const repairCount = (p: ScreenProps) =>
  Number(!p.progress.reviewed) + Number(!p.progress.passed);
function Brain({ p }: { p: ScreenProps }) {
  const merged = !!p.progress.merged;
  const alerts = repairCount(p);
  const [idx, setIdx] = useState(0);
  const pts = [
    [105, 94],
    [240, 64],
    [326, 151],
    [172, 180],
    ...(merged ? [[370, 55]] : []),
  ];
  const nodes = ["控制平面", "期望狀態", "工作節點", "協調迴圈", "回報延遲"];
  return (
    <>
      <h2 className="tool-feature-title">調度概念星圖</h2>
      <p>選取一個節點，檢視它在調度流程中的關聯。</p>
      <button className="brain-repair" onClick={() => p.go("quests")}>
        <TriangleAlert size={20} />
        <span>
          <b>{alerts} 棟建築待修</b>
          <small>
            {[
              !p.progress.reviewed && "時鐘觀測站 · 複習期望狀態",
              !p.progress.passed && "調度塔 · 查出 Pod 的位置",
            ]
              .filter(Boolean)
              .join(" ／ ") || "本期維修已完成"}
          </small>
        </span>
        <ChevronRight size={18} />
      </button>
      <svg
        className="brain-graph"
        viewBox="0 0 440 235"
        role="group"
        aria-label="調度概念的關係圖"
      >
        {[
          [0, 1],
          [0, 3],
          [1, 2],
          [2, 3],
          [1, 3],
          ...(merged ? [[2, 4]] : []),
        ].map(([a, b]) => (
          <line
            key={a + "-" + b}
            x1={pts[a][0]}
            y1={pts[a][1]}
            x2={pts[b][0]}
            y2={pts[b][1]}
          />
        ))}
        {pts.map(([x, y], i) => (
          <g
            key={x}
            role="button"
            aria-label={nodes[i]}
            tabIndex={0}
            onClick={() => setIdx(i)}
            onKeyDown={(e) => {
              if (["Enter", " "].includes(e.key)) {
                e.preventDefault();
                setIdx(i);
              }
            }}
          >
            <circle cx={x} cy={y} r={idx === i ? 16 : 10} />
            <text x={x} y={y + 34} textAnchor="middle">
              {nodes[i]}
            </text>
          </g>
        ))}
      </svg>
      <div className="tool-quote">
        <b>{nodes[idx]}</b>
        <p>
          {
            [
              "協調叢集狀態，將工作排程到合適節點。",
              "記錄使用者要求系統維持的目標。",
              "執行被排程的工作，定期回報實際狀態。",
              "比較期望與觀測，持續修正差異。",
              "修訂 04 新增的反例：回報延遲時，觀測不足以推定節點停機。",
            ][idx]
          }
        </p>
      </div>
    </>
  );
}
const documents = ["調度塔基礎手冊", "工作節點巡檢筆記", "控制器與期望狀態"];
function Shelf({ go }: Pick<ScreenProps, "go">) {
  const [query, setQuery] = useState("");
  const files = documents.filter((d) => d.includes(query));
  return (
    <>
      <h2 className="tool-feature-title">調度特區資料架</h2>
      <label className="tool-search">
        <Search size={18} />
        <input
          aria-label="搜尋文件"
          placeholder="搜尋文件名稱"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
      </label>
      {files.map((d) => (
        <button
          className="tool-listbtn"
          onClick={() =>
            go((["manual", "room", "rumor"] as const)[documents.indexOf(d)])
          }
          key={d}
        >
          <FileText />
          {d}
          <small>
            文件 {String(documents.indexOf(d) + 1).padStart(2, "0")}
          </small>
          <ChevronRight />
        </button>
      ))}
      {!files.length && <p>這個資料架沒有符合的文件。</p>}
    </>
  );
}
function Reader() {
  const [page, setPage] = useState(0);
  return (
    <>
      <h2 className="tool-feature-title">閱讀調度手冊</h2>
      <article className="reader-page">
        <small>教學手稿 ／ 調度塔基礎手冊</small>
        <h3>{["兩種角色", "狀態的落差", "一次調和"][page]}</h3>
        <p>
          {
            [
              "控制平面負責做決策，工作節點負責執行。先分辨兩種角色，再畫出它們之間的資訊流。",
              "控制器讀取觀測值，將它與期望值比較。兩者的落差指出下一次需要進行的調整。",
              "當節點回報工作已就緒，控制器再次核對副本數。若兩者相符，便等待下一次更新。",
            ][page]
          }
        </p>
        <footer>第 {page + 1} 頁 ／ 共 3 頁</footer>
      </article>
      <div className="tool-tabs">
        {[0, 1, 2].map((i) => (
          <button aria-pressed={i === page} key={i} onClick={() => setPage(i)}>
            第 {i + 1} 頁
          </button>
        ))}
      </div>
    </>
  );
}
function Paper() {
  const [direction, setDirection] = useState(0);
  const [preview, setPreview] = useState(false);
  const [title, setTitle] = useState("我的調度塔攻略本");
  const [created, setCreated] = useState("");
  return (
    <>
      <div className="tool-tabs">
        {["特區手冊 → 書稿", "文獻夾 → 特區"].map((v, i) => (
          <button
            key={v}
            aria-pressed={direction === i}
            onClick={() => setDirection(i)}
          >
            {v}
          </button>
        ))}
      </div>
      {direction === 1 ? (
        <>
          <h2 className="tool-feature-title">從文獻夾規劃新特區</h2>
          <p>用《控制器與期望狀態》文獻夾裡的三段手稿建立教學路線草圖。</p>
          <div className="tool-quote">
            <b>控制迴圈文獻夾</b>
            <p>工作佇列與調度　／　節點如何回報　／　觀測與調和</p>
          </div>
          <button className="tool-primary" onClick={() => setPreview(true)}>
            <GitBranch size={17} /> 預覽特區規劃
          </button>
          {preview && (
            <div className="tool-quote" role="status">
              <strong>控制迴圈特區 · 草圖</strong>
              <p>調度塔 → 回報觀測站 → 調和機房</p>
            </div>
          )}
        </>
      ) : (
        <>
          <h2 className="tool-feature-title">從特區手冊寫一本書</h2>
          <p>選用已整理的學習段落，預覽它們組成的書稿。</p>
          <label className="tool-field">
            書稿名稱
            <input
              value={title}
              maxLength={60}
              onChange={(e) => {
                setTitle(e.target.value);
                setCreated("");
              }}
            />
          </label>
          <div className="tool-quote">
            {["特區導覽", "節點觀察", "調度反例"].map((x, i) => (
              <div key={x} className="chapter-row">
                <small>第 {i + 1} 章</small>
                {x}
              </div>
            ))}
          </div>
          <button
            className="tool-primary"
            disabled={!title.trim()}
            onClick={() => setCreated(title.trim())}
          >
            <PenLine size={17} /> 建立書稿預覽
          </button>
          {created && (
            <div className="tool-notice">
              <Check />《{created}》已組成三章示範書稿。
            </div>
          )}
        </>
      )}
    </>
  );
}
export function Drawer(p: ScreenProps) {
  const [idx, setIdx] = useState(0);
  const [app, name, Icon] = apps[idx];
  return (
    <Frame back={p.back} scene location="學院工具">
      <div className="drawer-view">
        <div className="street-tag">
          <MapPin size={19} />
          <div>
            <small>目前所在</small>
            <strong>K8s 調度特區</strong>
          </div>
        </div>
        <aside className="tools-drawer">
          <div className="drawer-head">
            <div className="tool-kicker">學院工具</div>
            <h1>應用程式抽屜</h1>
          </div>
          <nav className="drawer-tabs" aria-label="應用程式">
            {apps.map(([key, , I], i) => (
              <button
                key={key}
                aria-pressed={idx === i}
                onClick={() => setIdx(i)}
              >
                <I size={16} />
                {key}
              </button>
            ))}
          </nav>
          <section className="drawer-content" key={app}>
            <div className="drawer-app-title">
              <Icon size={17} />
              {name}
              <span>L-{app}</span>
            </div>
            {app === "Council" && <Council />}
            {app === "Brain" && <Brain p={p} />}
            {app === "Chron" && (
              <>
                <h2 className="tool-feature-title">這一季的複習節奏</h2>
                <p>2026 年 9 月 21 日至 12 月 20 日</p>
                <Heatmap />
                <button
                  className="tool-secondary"
                  onClick={() => p.go("analytics")}
                >
                  查看五維評估 <ArrowRight />
                </button>
              </>
            )}
            {app === "Paper" && <Paper />}
            {app === "Reader" && <Reader />}
            {app === "Shelf" && <Shelf go={p.go} />}
            {app === "Echo" && (
              <>
                <div className="echo-hero">
                  <div>
                    <h2 className="tool-feature-title">和 Echo 練習答辯</h2>
                    <p>讓共學夥伴扮演剛入學的學生，聽你解釋調度流程。</p>
                  </div>
                  <img src={asset("echo")} alt="共學夥伴 Echo" />
                </div>
                <button
                  className="tool-primary"
                  onClick={() => p.go("dialogue")}
                >
                  <MessageCircle size={17} /> 開始共學對話
                </button>
              </>
            )}
            {app === "Slide" && <Slide />}
            {app === "Deck" && (
              <>
                <h2 className="tool-feature-title">今日學院摘要</h2>
                <p>預覽桌面卡片上的專注力、待修建築與本週挑戰。</p>
                <button className="tool-primary" onClick={() => p.go("widget")}>
                  開啟小工具預覽 <ArrowRight size={17} />
                </button>
              </>
            )}
          </section>
        </aside>
      </div>
    </Frame>
  );
}
function Slide() {
  const [slide, setSlide] = useState(0);
  return (
    <>
      <h2 className="tool-feature-title">調度塔成果發表</h2>
      <article className="slide-preview">
        <small>成果簡報 ／ {slide + 1} · 3</small>
        <h3>{["認識調度塔", "追蹤工作節點", "驗證調度結果"][slide]}</h3>
        <p>
          {
            [
              "從單一節點出發，畫出整個叢集。",
              "以回報狀態理解工作如何被執行。",
              "利用期望與實際的落差解釋下一步。",
            ][slide]
          }
        </p>
      </article>
      <button
        className="tool-secondary"
        onClick={() => setSlide((slide + 1) % 3)}
      >
        下一張 <ArrowRight />
      </button>
    </>
  );
}
export function Widget(p: ScreenProps) {
  const remaining = 3 - [0, 1, 2].filter((n) => p.progress["focus" + n]).length;
  const alerts = repairCount(p);
  return (
    <Frame back={p.back} location="L-Deck 小工具" scene>
      <div className="widget-view">
        <div>
          <div className="tool-kicker">L-Deck ／ 網頁預覽</div>
          <h1>桌面學習摘要</h1>
          <p>380 × 240 px</p>
        </div>
        <section className="deck-widget">
          <div className="deck-head">
            <img src={import.meta.env.BASE_URL + "logo.svg"} alt="" />
            <b>K8s 調度特區</b>
            <span>12.20 日</span>
          </div>
          <div className="deck-body">
            <div>
              <small>今日精力骰</small>
              <div className="deck-dice" aria-label={`剩餘 ${remaining} 顆`}>
                {[0, 1, 2].map((i) => (
                  <Dice3
                    key={i}
                    className={i < remaining ? undefined : "spent"}
                  />
                ))}
              </div>
            </div>
            <div className="deck-ring">
              <b>3 天</b>
              <small>週挑戰</small>
            </div>
          </div>
          <button onClick={() => p.go("quests")}>
            <TriangleAlert size={17} /> {alerts} 棟建築待修{" "}
            <ChevronRight size={16} />
          </button>
          <footer>
            <Sparkles size={15} />
            {p.progress.reviewed
              ? "已複習 · 控制器的期望狀態"
              : "待複習 · 控制器的期望狀態"}
          </footer>
        </section>
      </div>
    </Frame>
  );
}
