import { useState } from "react";
import {
  ArrowRight,
  Check,
  CircleDashed,
  CircuitBoard,
  Cpu,
  GitBranch,
  Landmark,
  LockKeyhole,
  RadioTower,
  Workflow,
} from "lucide-react";
import type { ScreenProps } from "./shared";

export const buildingNames = [
  "調度塔",
  "運算機架",
  "閘道橋",
  "研究實驗室",
  "程式鑄造廠",
  "典藏展館",
  "劇場穹頂",
  "霓虹街機廳",
];
const buildingEnglish = [
  "Control Tower",
  "Compute Rack",
  "Gateway Bridge",
  "Research Lab",
  "Code Foundry",
  "Gallery Hall",
  "Theater Dome",
  "Neon Arcade",
];
const buildingInfo = [
  "中樞指派任務，工作機回報狀態。",
  "每座機架承接 Pod 所需的運算資源。",
  "連接服務入口與特區網路。",
  "整理學者的研究脈絡與方法。",
  "把實戰解法封裝成可重用藍圖。",
  "陳列區域中已收集的概念與道具。",
  "在情境對話中演練自己的理解。",
  "從傳聞網絡探索隱藏的知識連線。",
];
const buildingRoutes = [
  "street",
  "room",
  "console",
  "scholar",
  "inventory",
  "cabinet",
  "dialogue",
  "rumor",
] as const;
export function Buildings({ go }: ScreenProps) {
  const [status, setStatus] = useState(0);
  const [selected, select] = useState(0);
  return (
    <div className="lc-scroll">
      <div className="lc-content">
        <div className="lc-sectionhead">
          <div>
            <h1>建築圖鑑</h1>
          </div>
          <div className="lc-segment">
            {["正常通電", "休眠", "紅警"].map((s, i) => (
              <button
                aria-pressed={status === i}
                key={s}
                onClick={() => setStatus(i)}
              >
                {s}
              </button>
            ))}
          </div>
        </div>
        <div className={"lc-gallery lc-power-" + status}>
          {buildingNames.map((name, i) => (
            <button
              className={"lc-building " + (selected === i ? "selected" : "")}
              key={name}
              onClick={() => select(i)}
              aria-pressed={selected === i}
            >
              <span
                className="lc-sprite"
                style={{
                  backgroundPosition:
                    ((i % 4) * 100) / 3 + "% " + (i < 4 ? 0 : 100) + "%",
                }}
              />
              <strong>{name}</strong>
              <small>{buildingEnglish[i]}</small>
            </button>
          ))}
        </div>
        <div className="lc-spec lc-panel">
          <div>
            <small className="lc-kicker">
              {buildingEnglish[selected].toUpperCase()}
            </small>
            <h2>{buildingNames[selected]}</h2>
            <p>{buildingInfo[selected]}</p>
          </div>
          <button
            className="lc-action"
            onClick={() => go(buildingRoutes[selected])}
          >
            前往探索 <ArrowRight />
          </button>
        </div>
      </div>
    </div>
  );
}
const districts = [
  {
    name: "容器調度特區",
    sub: "Kubernetes 與 Docker",
    icon: RadioTower,
    desc: "從調度塔出發，理解叢集裡的分工。",
    count: "14 關",
    status: "已開放",
  },
  {
    name: "算力港灣特區",
    sub: "KubeRay Operator",
    icon: Cpu,
    desc: "沿著分散式叢集的資料流，追蹤任務如何分派。",
    count: "10 關",
    status: "待解鎖",
  },
  {
    name: "醫學影像館",
    sub: "影像判讀",
    icon: Landmark,
    desc: "透過合成切片，探索影像座標與病灶標註。",
    count: "體驗區",
    status: "已開放",
  },
  {
    name: "機器人工坊",
    sub: "自動控制",
    icon: CircuitBoard,
    desc: "機器人工坊仍在規劃，未配置試煉節點。",
    count: "規劃中",
    status: "未建置",
  },
];
const nodes = [
  ["Axiom", "運算資源有限", "每項工作都會使用處理器與記憶體。"],
  ["Definition", "工作節點", "提供運算資源、執行工作負載的節點。"],
  ["Lemma", "可行節點", "排除資源不足的節點後，才能進行選擇。"],
  ["Theorem", "調度決策", "中樞選擇可行節點，工作機執行後回報。"],
];
export function District({ go, progress }: ScreenProps) {
  const [d, setD] = useState(0),
    [n, setN] = useState(0);
  const active = districts[d],
    open = d === 0 || d === 2;
  return (
    <div className="lc-scroll">
      <div className="lc-content">
        <div className="lc-sectionhead">
          <div>
            <h1>課程特區</h1>
          </div>
          <span className="lc-muted">2 座已開放</span>
        </div>
        <div className="lc-directory">
          <div className="lc-districtlist">
            {districts.map((v, i) => (
              <button
                key={v.name}
                className={"lc-dcard " + (i === d ? "selected" : "")}
                onClick={() => setD(i)}
                aria-pressed={i === d}
              >
                <v.icon />
                <span>
                  <small>{v.sub}</small>
                  <strong>{v.name}</strong>
                </span>
                <em>{v.status}</em>
              </button>
            ))}
          </div>
          <section className="lc-districtdetail lc-panel">
            <div
              className="lc-districtart"
              style={{
                backgroundImage:
                  "url(./assets/" +
                  (d === 0 ? "street" : d === 2 ? "room" : "map") +
                  ".webp)",
              }}
            />
            <div className="lc-disttext">
              <small className="lc-kicker">
                {active.sub}　/　{active.count}
              </small>
              <h2>{active.name}</h2>
              <p>{active.desc}</p>
              <button
                disabled={!open}
                className="lc-action"
                onClick={() => go(d === 2 ? "medical" : "street")}
              >
                {open ? "進入特區" : active.status}{" "}
                {open ? <ArrowRight /> : <LockKeyhole />}
              </button>
            </div>
          </section>
        </div>
        {d === 0 && (
          <section className="lc-dag lc-panel">
            <div className="lc-sectionhead">
              <h2>
                <GitBranch /> 公理依賴樹
              </h2>
              <small>第一關 · 調度基礎</small>
            </div>
            <div className="lc-nodes">
              {nodes.map(([word, name], i) => (
                <button
                  key={word}
                  onClick={() => setN(i)}
                  aria-pressed={i === n}
                >
                  <small>{word}</small>
                  <strong>{name}</strong>
                </button>
              ))}
            </div>
            <p>
              <Workflow /> {nodes[n][2]}
            </p>
            <small className="lc-muted">
              {progress.passed ? <Check /> : <CircleDashed />}{" "}
              {progress.passed ? "已完成機房試煉" : "等待完成機房試煉"}
            </small>
          </section>
        )}
        {d === 1 && (
          <p className="lc-muted">
            <LockKeyhole /> 需先完成 K8s 調度特區課程。
          </p>
        )}
      </div>
    </div>
  );
}
