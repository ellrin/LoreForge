import { useState } from "react";
import {
  Activity,
  ArrowRight,
  CalendarDays,
  Crosshair,
  Flag,
  Network,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { Frame, Heading } from "./Frame";

const baseline = [
  {
    code: "MSI",
    name: "記憶穩固度",
    value: 108,
    detail: "穩定 34 天 · 提取率 92%",
  },
  {
    code: "CGC",
    name: "概念連結度",
    value: 67,
    detail: "精確率 89% · 跨分支 2 / 3",
  },
  {
    code: "FGMS",
    name: "費曼掌握度",
    value: 100,
    detail: "答辯 16 / 20 · 最低單項 3",
  },
  {
    code: "TRI",
    name: "跨題遷移力",
    value: 103,
    detail: "掌握率 98% · Elo 差距收斂",
  },
  {
    code: "AFPE",
    name: "實戰優化力",
    value: 105,
    detail: "一次通過 84% · 效能前 28%",
  },
];
function Radar({ metrics }: { metrics: typeof baseline }) {
  const point = (i: number, v: number) => {
    const a = ((i * 72 - 90) * Math.PI) / 180;
    return [185 + Math.cos(a) * v * 0.83, 134 + Math.sin(a) * v * 0.83];
  };
  const poly = (v: number) =>
    metrics.map((_, i) => point(i, v).join(",")).join(" ");
  const labels = [
    [185, 19],
    [315, 91],
    [259, 239],
    [105, 239],
    [57, 91],
  ];
  return (
    <svg
      viewBox="0 0 370 256"
      className="tool-radar"
      role="img"
      aria-label={
        "五維門檻達成率，100% 為達標。" +
        metrics.map((m) => m.code + " " + m.value + "%").join("、")
      }
    >
      {[25, 50, 75, 100, 125].map((v) => (
        <polygon key={v} points={poly(v)} className={v === 100 ? "goal" : ""} />
      ))}
      {metrics.map((m, i) => (
        <line
          key={m.code}
          x1="185"
          y1="134"
          x2={point(i, 125)[0]}
          y2={point(i, 125)[1]}
        />
      ))}
      <polygon
        className="result"
        points={metrics.map((m, i) => point(i, m.value).join(",")).join(" ")}
      />
      {metrics.map((m, i) => (
        <g key={m.code}>
          <circle cx={point(i, m.value)[0]} cy={point(i, m.value)[1]} r="3.6" />
          <text x={labels[i][0]} y={labels[i][1]} textAnchor="middle">
            {m.code} {m.value}%
          </text>
        </g>
      ))}
    </svg>
  );
}
export function Heatmap() {
  const [day, setDay] = useState(90);
  const date = (n: number) =>
    new Date(Date.UTC(2026, 8, 21 + n))
      .toISOString()
      .slice(5, 10)
      .replace("-", "/");
  const count = (n: number) =>
    (n * 13 + Math.floor(n / 7) * 7 + (n % 4) * 3) % 15;
  return (
    <div className="heat-wrap">
      <svg
        viewBox="0 0 420 187"
        role="group"
        aria-label="十三週複習記錄，選取日期查看次數"
      >
        {["一", "三", "五", "日"].map((d, i) => (
          <text key={d} x="2" y={27 + i * 41}>
            週{d}
          </text>
        ))}
        {Array.from({ length: 91 }, (_, n) => {
          const x = 46 + Math.floor(n / 7) * 28,
            y = 13 + (n % 7) * 20.5;
          return (
            <rect
              key={n}
              x={x}
              y={y}
              width="22"
              height="16"
              rx="2"
              fill={
                count(n) === 0
                  ? "var(--surface)"
                  : `color-mix(in srgb,var(--accent-2) ${22 + count(n) * 5}%,var(--surface))`
              }
              stroke={day === n ? "var(--text)" : "none"}
              strokeWidth="2"
              onClick={() => setDay(n)}
              onMouseEnter={() => setDay(n)}
            >
              <title>
                {date(n)} · {count(n)} 次
              </title>
            </rect>
          );
        })}
        {[0, 4, 8, 12].map((w) => (
          <text
            x={46 + w * 28}
            y="170"
            key={w}
            textAnchor={w === 12 ? "middle" : "start"}
          >
            {date(w * 7)}
          </text>
        ))}
      </svg>
      <label className="heat-day">
        <CalendarDays size={16} />{" "}
        <input
          aria-label="選取複習日期"
          type="range"
          min="0"
          max="90"
          value={day}
          onChange={(e) => setDay(Number(e.target.value))}
        />
        <span>
          {date(day)} · {count(day)} 次
        </span>
      </label>
    </div>
  );
}
function Efficiency() {
  const [idx, setIdx] = useState(1);
  const bins = [
    [0, 1, 3, 7, 9],
    [1, 2, 5, 8, 4],
    [2, 4, 8, 5, 1],
  ][idx];
  return (
    <section className="tool-card">
      <header className="efficiency-head">
        <h2>
          <Activity />
          實戰效率分布
        </h2>
        <div className="tool-tabs small">
          {["正確", "效能", "簡潔"].map((s, i) => (
            <button aria-pressed={idx === i} key={s} onClick={() => setIdx(i)}>
              {s}
            </button>
          ))}
        </div>
      </header>
      <svg
        className="tool-hist"
        viewBox="0 0 390 130"
        role="img"
        aria-label={`20 次提交各分位區間次數：${bins.join("、")}`}
      >
        {[0, 5, 10].map((v) => (
          <g key={v}>
            <text x="20" y={93 - v * 7} textAnchor="end">
              {v}
            </text>
            <line x1="29" x2="377" y1={88 - v * 7} y2={88 - v * 7} />
          </g>
        ))}
        {bins.map((v, i) => (
          <g key={i}>
            <rect
              x={43 + i * 67}
              y={88 - v * 7}
              width="43"
              height={v * 7}
              fill={i === 3 ? "var(--accent)" : "var(--accent-2)"}
            />
          </g>
        ))}
        {[0, 20, 40, 60, 80, 100].map((v, i) => (
          <text x={30 + i * 67} y="114" textAnchor="middle" key={v}>
            {v}
          </text>
        ))}
      </svg>
      <div className="tool-sub">縱軸為提交次數，橫軸為百分位區間。</div>
    </section>
  );
}
export function Analytics(p: ScreenProps) {
  const linked = !!p.progress.linked;
  const metrics = baseline.map((m) =>
    m.code === "CGC" && linked
      ? { ...m, value: 100, detail: "精確率 89% · 跨分支 3 / 3" }
      : m,
  );
  return (
    <Frame back={p.back} location="學習觀測站">
      <div className="tool-page analytics-page">
        <Heading
          eyebrow="K8s 調度特區 ／ 學習評估"
          title="學習觀測站"
          aside={
            <span className="tool-date">
              <CalendarDays size={16} /> 2026.09.21 — 12.20
            </span>
          }
        >
          從五個維度，找出通往架構師的下一步。
        </Heading>
        <div className="analytics-top">
          <section className="tool-card">
            <h2>
              <Crosshair />
              五維能力雷達
            </h2>
            <Radar metrics={metrics} />
            <div className="tool-legend">
              <i />
              本期達成率 <i />
              精熟門檻 100%
            </div>
          </section>
          <section className="tool-card">
            <h2>
              <Flag />
              晉升門檻 <small>{linked ? 5 : 4} / 5 已達標</small>
            </h2>
            <div className="tool-metrics">
              {metrics.map((m, i) => (
                <div key={m.code} className={i === 1 && !linked ? "weak" : ""}>
                  <div>
                    <strong>{m.name}</strong>
                    <span>{m.detail}</span>
                    <b>{m.value}%</b>
                  </div>
                  <div className="tool-track">
                    <i style={{ width: `${m.value / 1.25}%` }} />
                  </div>
                </div>
              ))}
            </div>
          </section>
          <section className="gap-card">
            <Network size={31} />
            <div>
              <div className="tool-kicker">
                {linked ? "精熟達標 · CGC" : "目前短板 · CGC"}
              </div>
              <h2>
                {linked ? "已完成" : "補上一條"}
                <br />
                跨分支連線
              </h2>
              <p>
                {linked
                  ? "三組關聯已鎖定。回到推理板可重看本次連線。"
                  : "連接控制平面與工作節點，說明它們如何維持期望狀態。"}
              </p>
            </div>
            <button className="tool-primary" onClick={() => p.go("rumor")}>
              前往推理板 <ArrowRight size={17} />
            </button>
          </section>
        </div>
        <div className="analytics-bottom">
          <section className="tool-card">
            <h2>
              <CalendarDays />
              十三週記憶熱度 <small>每日複習次數</small>
            </h2>
            <Heatmap />
          </section>
          <Efficiency />
        </div>
      </div>
    </Frame>
  );
}
