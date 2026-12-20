import { useState } from "react";
import {
  ArrowRight,
  BookOpen,
  Check,
  ChevronDown,
  ChevronRight,
  FileText,
  GitBranch,
  GitMerge,
  Inbox as InboxIcon,
  Layers,
  Minus,
  Plus,
  Quote,
  ScanLine,
  Shield,
  Undo2,
  X,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { asset, Frame, Heading } from "./Frame";

const classics = [
  "控制迴圈的起點",
  "工作佇列與調度",
  "期望狀態的表示",
  "從單節點到叢集",
  "節點如何回報",
  "副本與容錯",
  "一致性與延遲",
  "宣告式工作負載",
  "觀測與調和",
  "初探調度邊界",
];
const recents = [
  "延遲回報的邊界",
  "失聯節點的觀測",
  "異質工作與排程",
  "跨區副本的成本",
  "長尾延遲案例",
  "以反例重寫門檻",
  "尖峰時段的調度",
  "節點壓力與遷移",
  "多叢集狀態同步",
  "稀疏回報下的調和",
];
const clips = [
  [
    "控制器比較期望與觀測，並依落差提出下一步動作。",
    "排程決策需要先滿足工作條件，才能比較節點的資源。",
    "宣告副本數給出了目標，實際就緒數則需要從回報取得。",
  ],
  [
    "回報的抵達時間與狀態變更的發生時間可以不同。",
    "短暫缺少回報，只能支持「觀測不足」，還需要後續證據。",
    "不同工作負載下的比較需要一致的量測條件。",
  ],
];
const modes = [
  [
    "立場答辯",
    "宣告三個副本之後，就能保證現在有三個副本就緒嗎？",
    "期望值仍需與當下回報核對。",
    "提交宣告即可證明副本已就緒。",
  ],
  [
    "反例挑戰",
    "哪一個案例最能檢驗「沒有回報就是停止工作」？",
    "節點正常回報且工作已完成。",
    "節點仍在處理工作，但回報延遲。",
  ],
  [
    "演進比較",
    "新舊手稿對觀測值的使用有什麼差異？",
    "新手稿補上回報延遲的適用邊界。",
    "新手稿直接取消期望狀態。",
  ],
];

function Archive({
  era,
  pick,
  onPick,
  onEra,
}: {
  era: number;
  pick: number;
  onPick: (v: number) => void;
  onEra: (v: number) => void;
}) {
  return (
    <section className="tool-card paper-archive">
      <h2>
        <Layers />
        思想演進軸 <small>20 篇示範手稿</small>
      </h2>
      <div className="tool-tabs">
        {["奠基期 · 經典 10", "前沿期 · 最新 10"].map((x, i) => (
          <button key={x} aria-pressed={i === era} onClick={() => onEra(i)}>
            {x}
          </button>
        ))}
      </div>
      <div className="archive-list">
        {(era ? recents : classics).map((name, i) => (
          <button
            key={name}
            aria-pressed={pick === i}
            onClick={() => onPick(i)}
          >
            <small>{(era ? 2022 : 2012) + Math.floor(i / 2)}</small>
            <span>{name}</span>
            <ChevronRight size={14} />
          </button>
        ))}
      </div>
    </section>
  );
}
export function Scholar(p: ScreenProps) {
  const [mode, setMode] = useState(0),
    [choice, setChoice] = useState<number | null>(null);
  const [era, setEra] = useState(0),
    [pick, setPick] = useState(0),
    [cite, setCite] = useState(false);
  const correct = [0, 1, 0][mode];
  const success = choice === correct;
  const reasons = [
    [
      "正確。宣告三個副本是目標，還要以就緒回報證明當下的實際數量。",
      "宣告只指定副本目標。請指出哪項觀測能證明三個副本已就緒。",
    ],
    [
      "反例成立。節點繼續工作卻延遲回報，足以推翻「無回報即停機」。",
      "正常回報沒有涵蓋假設中的「缺少回報」。再找一個未回報、仍工作的案例。",
    ],
    [
      "比較成立。新手稿保留期望狀態，並補上觀測值可能過期的條件。",
      "兩期手稿都使用期望狀態。請比較回報時間對判讀的限制。",
    ],
  ];
  const title = (era ? recents : classics)[pick],
    page = 2 + pick,
    q = modes[mode];
  return (
    <Frame back={p.back} location="學者研究室">
      <div className="tool-page">
        <Heading
          eyebrow="學者研究室 ／ 論文演練"
          title="大師論文辯論"
          aside={
            <button className="tool-secondary" onClick={() => p.go("inbox")}>
              <InboxIcon size={17} /> 演進收件匣
            </button>
          }
        >
          以引文支持立場，說出一個論點的適用邊界。
        </Heading>
        <div className="scholar-grid">
          <aside className="scholar-portrait">
            <img src={asset("scholar")} alt="調度系統學者立繪" />
            <div>
              <small>調度系統研究員</small>
              <h2>林教授</h2>
              <p>控制系統 · 分散式調度</p>
            </div>
          </aside>
          <section className="tool-card debate-panel">
            <div className="tool-tabs small">
              {modes.map(([name], i) => (
                <button
                  key={name}
                  aria-pressed={mode === i}
                  onClick={() => {
                    setMode(i);
                    setChoice(null);
                  }}
                >
                  {name}
                </button>
              ))}
            </div>
            <div className="shield">
              <span>
                <Shield size={16} />
                論證護盾
              </span>
              <b>{success ? 60 : 100} / 100</b>
              <div className="tool-track">
                <i style={{ width: success ? "60%" : "100%" }} />
              </div>
            </div>
            <div className="tool-kicker">林教授 提問</div>
            <h2 className="debate-question">{q[1]}</h2>
            <div className="debate-choices">
              {[q[2], q[3]].map((s, i) => (
                <button
                  key={s}
                  aria-pressed={choice === i}
                  onClick={() => setChoice(i)}
                >
                  <span>{i ? "B" : "A"}</span>
                  {s}
                  <ChevronRight size={16} />
                </button>
              ))}
            </div>
            {choice !== null && (
              <p className="tool-feedback" role="status">
                {reasons[mode][success ? 0 : 1]}
              </p>
            )}
            <h3 className="score-heading">
              裁判評分 <small>每項滿分 5 分</small>
            </h3>
            <div className="score-row">
              {["邏輯", "證據", "邊界", "演化"].map((s, i) => (
                <div key={s}>
                  <b>
                    {choice === null
                      ? "—"
                      : (success ? [5, 4, 5, 4] : [2, 1, 2, 1])[i]}
                  </b>
                  <small>{s}</small>
                </div>
              ))}
            </div>
          </section>
          <aside className="archive-column">
            <Archive
              era={era}
              pick={pick}
              onEra={(v) => {
                setEra(v);
                setPick(0);
                setCite(false);
              }}
              onPick={(v) => {
                setPick(v);
                setCite(false);
              }}
            />
            <section className="tool-card citation-panel">
              <div className="tool-kicker">段落引文 ／ 示範手稿</div>
              <h3>{title}</h3>
              <button
                className="tool-secondary"
                aria-expanded={cite}
                onClick={() => setCite(!cite)}
              >
                <BookOpen size={16} /> L-Reader · p.{page}{" "}
                {cite ? <X size={14} /> : <ChevronDown size={14} />}
              </button>
              {cite && (
                <blockquote>
                  <Quote size={16} />
                  {clips[era][pick % 3]}
                  <small>第 {page} 頁 · 第 1 段</small>
                </blockquote>
              )}
            </section>
          </aside>
        </div>
      </div>
    </Frame>
  );
}
const gates = [
  "來源標識",
  "引文索引",
  "頁碼範圍",
  "領域對應",
  "節點型別",
  "名稱唯一",
  "關聯端點",
  "無自我連線",
  "無循環依賴",
  "先修可達",
  "版本一致",
  "可逆變更",
];
export function Inbox(p: ScreenProps) {
  const merged = !!p.progress.merged;
  const [expanded, setExpanded] = useState(false);
  return (
    <Frame back={p.back} location="演進收件匣">
      <div className="tool-page">
        <Heading eyebrow="教案演進 ／ 待審變更" title="演進收件匣">
          核對提案與原教案的差異，決定是否更新這個特區。
        </Heading>
        <div className="inbox-grid">
          <section className="tool-card">
            <div className="tool-kicker">K8s 調度特區 · 修訂 04</div>
            <h2 className="tool-feature-title">加入節點失聯的觀測反例</h2>
            <p>將原本的單一路徑擴充成兩種觀測情境，保留舊說法以供對照。</p>
            <div className="diff-panel">
              <header>
                <GitBranch size={17} /> 調度塔 ／ 節點觀測
              </header>
              <div>
                <Plus />
                <span>
                  <b>新增支線</b>回報延遲時，區分觀測不足與節點停機。
                </span>
              </div>
              <div>
                <Plus />
                <span>
                  <b>新增建築</b>在時鐘觀測站加入回報延遲的練習。
                </span>
              </div>
              <div className="deprecated">
                <Minus />
                <span>
                  <b>標為過時</b>將「未回報即停機」標記為需補充條件。
                </span>
              </div>
            </div>
            <h3>本次變更來源</h3>
            <div className="tool-quote">
              <FileText size={17} /> 示範手稿《失聯節點的觀測》 · 第 3 頁
            </div>
          </section>
          <aside className="tool-card review-card">
            <h2>
              <Shield />
              修訂檢核
            </h2>
            <div className="gate-total">
              12 <span>/ 12</span>
            </div>
            <p>此示範提案的檢核項目已備齊。</p>
            <button
              className="tool-secondary"
              aria-expanded={expanded}
              onClick={() => setExpanded(!expanded)}
            >
              檢視全部項目 <ChevronDown size={16} />
            </button>
            {expanded && (
              <div className="gate-list">
                {gates.map((x) => (
                  <span key={x}>
                    <Check size={14} />
                    {x}
                  </span>
                ))}
              </div>
            )}
            <div className="review-action">
              <small>
                {merged ? "目前狀態 · 已合併" : "目前狀態 · 等待核准"}
              </small>
              <button
                className="tool-primary"
                onClick={() => p.mark("merged", !merged)}
              >
                {merged ? <Undo2 size={17} /> : <GitMerge size={17} />}{" "}
                {merged ? "復原合併" : "核准並合併"}
              </button>
              <p role="status">
                {merged
                  ? "示範特區已套用修訂 04，可復原到修訂 03。"
                  : "目前使用修訂 03。合併後可隨時復原。"}
              </p>
            </div>
          </aside>
        </div>
      </div>
    </Frame>
  );
}
const inside = (x: number, y: number, shift: number) =>
  ((x - 58 - shift) / 11) ** 2 + ((y - 49) / 15) ** 2 <= 1;
function overlap(shift: number) {
  let a = 0,
    b = 0,
    intersection = 0;
  for (let y = 0; y < 100; y++)
    for (let x = 0; x < 100; x++) {
      const ref = inside(x, y, 0),
        pred = inside(x, y, shift);
      if (ref) a++;
      if (pred) b++;
      if (ref && pred) intersection++;
    }
  return {
    a,
    b,
    intersection,
    dice: (2 * intersection) / (a + b),
    iou: intersection / (a + b - intersection),
  };
}
export function Medical(p: ScreenProps) {
  const [roi, setRoi] = useState(true),
    [shift, setShift] = useState(4),
    [answer, setAnswer] = useState<number | null>(null);
  const m = overlap(shift);
  return (
    <Frame back={p.back} location="醫學影像實驗室">
      <div className="tool-page">
        <Heading
          eyebrow="醫學影像特區 ／ 分割練習"
          title="影像分割實驗室"
          aside={
            <span className="tool-date">
              <ScanLine size={17} /> 合成教學切片
            </span>
          }
        >
          調整預測遮罩，觀察重疊範圍如何影響 Dice 分數。
        </Heading>
        <div className="medical-grid">
          <section className="scan-viewer">
            <header>
              <b>軸向切面</b>
              <button aria-pressed={roi} onClick={() => setRoi(!roi)}>
                <Layers size={16} /> {roi ? "隱藏" : "顯示"} ROI
              </button>
            </header>
            <div className="scan-stage">
              <img src={asset("slice")} alt="合成灰階腦部軸向教學示意圖" />
              {roi && (
                <svg
                  viewBox="0 0 100 100"
                  aria-label="青色參照遮罩與白色預測遮罩"
                  role="img"
                >
                  <ellipse
                    cx="58"
                    cy="49"
                    rx="11"
                    ry="15"
                    fill="#50d8e71f"
                    stroke="#70e9f4"
                    strokeWidth=".45"
                  />
                  <ellipse
                    cx={58 + shift}
                    cy="49"
                    rx="11"
                    ry="15"
                    fill="none"
                    stroke="white"
                    strokeWidth=".45"
                    strokeDasharray="1.8 1.1"
                  />
                </svg>
              )}
            </div>
            <footer>
              <span>— 參照 ROI</span>
              <span>┄ 預測 ROI</span>
              <small>100 × 100 遮罩格</small>
            </footer>
          </section>
          <div className="medical-right">
            <section className="tool-card">
              <h2>
                <ScanLine />
                遮罩重疊評估
              </h2>
              <div className="dice-stat">
                <strong>{m.dice.toFixed(3)}</strong>
                <div>
                  Dice 係數<small>IoU {m.iou.toFixed(3)}</small>
                </div>
              </div>
              <label className="tool-field">
                預測遮罩水平偏移 <b>{shift} 格</b>
                <input
                  type="range"
                  min="-12"
                  max="12"
                  value={shift}
                  onChange={(e) => setShift(Number(e.target.value))}
                />
              </label>
              <div className="formula">
                Dice = 2 × {m.intersection} / ({m.a} + {m.b})
              </div>
              <p>以格點計數，將交集乘以二，再除以兩個遮罩的面積總和。</p>
            </section>
            <section className="tool-card">
              <div className="tool-kicker">MedGemma 教學原型 ／ 預設分支</div>
              <h3>如何讓這組遮罩完全重疊？</h3>
              <div className="debate-choices">
                {["將預測偏移調回 0 格", "關閉 ROI 顯示"].map((v, i) => (
                  <button
                    aria-pressed={answer === i}
                    key={v}
                    onClick={() => setAnswer(i)}
                  >
                    {v}
                    <ArrowRight size={16} />
                  </button>
                ))}
              </div>
              {answer !== null && (
                <p role="status">
                  {answer === 0
                    ? "正確。調回 0 格即可讓 Dice 達到 1。"
                    : "顯示開關只影響畫面。試著調整遮罩偏移。"}
                </p>
              )}
            </section>
          </div>
        </div>
      </div>
    </Frame>
  );
}
