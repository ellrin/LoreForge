import { useState } from "react";
import {
  ArrowRight,
  Box,
  Check,
  CircleDot,
  Dice5,
  RotateCcw,
  Layers3,
  LockKeyhole,
  Plus,
  Shield,
  Sparkles,
  Unplug,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { Action, Frame, Heading, ItemArt, itemNames } from "./frame";
const categories = ["思維神器", "實戰藍圖", "認知義體", "消耗品"];
const groups = [0, 0, 1, 1, 2, 3, 3, 3];
const descriptions = [
  "把系統按職責分層，在案例中辨認控制者與執行者。裝入思維閣後可逐步內化。",
  "將兩個事件以可驗證的因果相連。適合整理 Pod 從排程到啟動的路徑。",
  "記錄從查詢 Pod 到定位工作節點的操作順序。再次進入操作台即可演練。",
  "將實體機櫃的位置對應到叢集架構，返回機房可辨識各台設備。",
  "在操作時輔助辨識節點職責。開啟大師模式時，這枚晶片會自動卸下。",
  "保留一次休息週的複習進度。",
  "在推理卡關時，以追問協助你釐清職責。",
  "為下一次專注練習預留一段不受打擾的時間。",
];
export function Inventory(p: ScreenProps) {
  const [cat, setCat] = useState(-1),
    [id, setId] = useState(0);
  const owned = id !== 2 || p.progress.blueprint,
    used = !!p.progress["used" + id],
    eq = !!p.progress["equip" + id];
  function act() {
    if (!owned) {
      p.go("dialogue");
      return;
    }
    if (id === 2 || id === 3) {
      p.go(id === 2 ? "console" : "room");
      return;
    }
    if (groups[id] === 3) {
      p.mark("used" + id);
      return;
    }
    if (id === 4 && p.progress.master) p.mark("master", false);
    p.mark("equip" + id, !eq);
  }
  return (
    <Frame p={p}>
      <div className="ls-content">
        <Heading
          en="個人收藏　／　裝備管理"
          title="隨身道具庫"
          desc="檢視收藏、裝備思維神器，或取出一張實戰藍圖。"
          aside={
            <button
              className={"ls-toggle " + (p.progress.master ? "on" : "")}
              role="switch"
              aria-checked={!!p.progress.master}
              onClick={() => {
                p.mark("master", !p.progress.master);
                if (!p.progress.master) p.mark("equip4", false);
              }}
            >
              <Unplug size={18} />
              裸考大師模式 <i />
            </button>
          }
        />
        <div className="ls-tabs">
          {["全部", ...categories].map((t, i) => (
            <button
              key={t}
              className={cat === i - 1 ? "on" : ""}
              onClick={() => {
                setCat(i - 1);
                if (i && groups[id] !== i - 1) setId(groups.indexOf(i - 1));
              }}
            >
              {t}
            </button>
          ))}
        </div>
        <div className="ls-kit-grid">
          <div className="ls-items">
            {itemNames.map(
              (name, i) =>
                (cat === -1 || cat === groups[i]) && (
                  <button
                    key={name}
                    className={"ls-item " + (id === i ? "selected" : "")}
                    onClick={() => setId(i)}
                  >
                    <div className="ls-between">
                      <small>
                        {i === 2 && !p.progress.blueprint
                          ? "待取得"
                          : p.progress["used" + i]
                            ? "已使用"
                            : p.progress["equip" + i]
                              ? "已裝備"
                              : "已收藏"}
                      </small>
                      {i === 2 && !p.progress.blueprint ? (
                        <LockKeyhole size={14} />
                      ) : p.progress["equip" + i] ? (
                        <Check size={14} />
                      ) : (
                        <Box size={14} />
                      )}
                    </div>
                    <ItemArt i={i} />
                    <b>{name}</b>
                    <span>
                      {p.progress["used" + i]
                        ? "已使用"
                        : p.progress["equip" + i]
                          ? "已裝備"
                          : categories[groups[i]]}
                    </span>
                  </button>
                ),
            )}
          </div>
          <section className="ls-panel ls-detail">
            <div className="ls-eyebrow">{owned ? "已收藏" : "等待取得"}</div>
            <ItemArt i={id} />
            <small>
              {categories[groups[id]]}　·　
              {id < 2 ? "框架裝備" : id < 4 ? "課程工具" : "個人裝備"}
            </small>
            <h2>{itemNames[id]}</h2>
            <p>{descriptions[id]}</p>
            <Action onClick={act} disabled={used}>
              {!owned
                ? "向 Echo 取得"
                : groups[id] === 3
                  ? used
                    ? "已使用"
                    : "使用道具"
                  : id === 2
                    ? "前往操作台"
                    : id === 3
                      ? "展開機房投影"
                      : eq
                        ? "卸下裝備"
                        : "裝備道具"}
            </Action>
          </section>
        </div>
      </div>
    </Frame>
  );
}
function Ring({ count, label }: { count: number; label: string }) {
  return (
    <div className="ls-ring">
      <svg viewBox="0 0 100 100" aria-hidden="true">
        {Array.from({ length: 6 }, (_, i) => (
          <circle
            key={i}
            cx="50"
            cy="50"
            r="40"
            fill="none"
            stroke={i < count ? "currentColor" : "var(--ls-border)"}
            strokeWidth="7"
            pathLength="60"
            strokeDasharray="8.8 51.2"
            transform={"rotate(" + (-90 + i * 60) + " 50 50)"}
          />
        ))}
      </svg>
      <strong>
        {count}
        <small>/6</small>
      </strong>
      <span>{label}</span>
    </div>
  );
}
export function Cabinet(p: ScreenProps) {
  const [mode, setMode] = useState(1),
    [feedback, setFeedback] = useState(""),
    [challenge, setChallenge] = useState(false);
  const spent = [0, 1, 2].filter((i) => p.progress["focus" + i]).length,
    steps = Math.min(3, spent);
  const drills = [
    { q: "排程器屬於哪個層級？", opts: ["控制平面", "工作節點"], answer: 0 },
    {
      q: "哪個元件負責照料節點上的 Pod？",
      opts: ["排程器", "kubelet"],
      answer: 1,
    },
    {
      q: "要查 web-0 所在節點，該看哪個欄位？",
      opts: ["STATUS", "NODE"],
      answer: 1,
    },
  ];
  function practice(choice: number) {
    if (spent >= 3) return;
    if (choice !== drills[spent].answer) {
      setFeedback("再想一想。可先翻閱手冊，這次沒有消耗精力骰。");
      return;
    }
    setChallenge(false);
    p.mark("focus" + spent);
    p.mark("equip0");
    setFeedback(
      [
        "辨認控制平面與工作節點的分工。",
        "沿著 Pod 的部署路徑標記責任交接。",
        "分層思維已內化，開啟被動洞見。",
      ][spent],
    );
  }
  return (
    <Frame p={p}>
      <div className="ls-content">
        <Heading
          en="認知訓練　／　框架內化"
          title="思維閣"
          desc="把反覆用到的觀點留下來，讓它成為下一次判斷的起點。"
        />
        <div className="ls-cab-grid">
          <section className="ls-panel ls-padding">
            <div className="ls-subtitle">
              <Layers3 size={19} />
              思維插槽{" "}
            </div>
            <div className="ls-slots">
              {["分層思維", "因果連結", "未裝備框架", "未裝備框架"].map(
                (n, i) => (
                  <div
                    key={i}
                    className={
                      "ls-slot " +
                      (i < 2 && p.progress["equip" + i] ? "occupied" : "")
                    }
                  >
                    <small>插槽 {i + 1}</small>
                    {i < 2 ? <ItemArt i={i} /> : <Plus className="ls-empty" />}
                    <b>{n}</b>
                    {i < 2 ? (
                      <button
                        className="ls-sub"
                        onClick={() =>
                          p.mark("equip" + i, !p.progress["equip" + i])
                        }
                      >
                        {p.progress["equip" + i] ? "卸下" : "裝備"}
                      </button>
                    ) : (
                      <span>空插槽</span>
                    )}
                  </div>
                ),
              )}
            </div>
            <div className="ls-insight">
              <Sparkles size={24} />
              <div>
                <b>{steps === 3 ? "被動洞見已開啟" : "分層思維內化中"}</b>
                <p>
                  {steps === 3
                    ? "「先找出誰負責決策，再看誰負責執行。」"
                    : "完成三次情境練習，辨認系統架構中的責任邊界。"}
                </p>
              </div>
            </div>
          </section>
          <section className="ls-panel ls-padding">
            <div className="ls-subtitle">
              <Dice5 size={20} />
              專注練習{" "}
            </div>
            <div className="ls-dice">
              {[0, 1, 2].map((i) => (
                <Dice5 key={i} size={45} opacity={i < spent ? 0.18 : 1} />
              ))}
            </div>
            <div className="ls-tabs">
              {["極簡 5m", "標準 20m", "深耕 45m"].map((s, i) => (
                <button
                  onClick={() => setMode(i)}
                  className={mode === i ? "on" : ""}
                  key={s}
                >
                  {s}
                </button>
              ))}
            </div>
            <p>
              {
                ["辨認一項設備職責", "比對兩個節點的角色", "重建整條部署路徑"][
                  mode
                ]
              }{" "}
              · 剩餘 {3 - spent} 顆精力骰
            </p>{" "}
            {challenge && spent < 3 ? (
              <div className="ls-drill">
                <b>{drills[spent].q}</b>
                <div>
                  {drills[spent].opts.map((s, i) => (
                    <button
                      className="ls-sub"
                      key={s}
                      onClick={() => practice(i)}
                    >
                      {s}
                    </button>
                  ))}
                </div>
              </div>
            ) : (
              <Action
                onClick={() => {
                  setChallenge(true);
                  setFeedback("選出答案後，完成這次框架練習。");
                }}
                disabled={spent === 3}
              >
                {spent === 3 ? "本輪已完成" : "投入一顆精力骰"}
              </Action>
            )}
          </section>
        </div>
        <div className="ls-clockrow ls-panel">
          <Ring
            label="專案進度"
            count={Math.min(
              6,
              spent +
                Number(!!p.progress.passed) +
                Number(!!p.progress.linked) +
                Number(!!p.progress.blueprint),
            )}
          />
          <Ring label="記憶保持" count={Math.min(6, 3 + spent)} />
          <div>
            <div className="ls-eyebrow">實戰進度　／　{steps} 次，共 3 次</div>
            <h2>{steps === 3 ? "框架已內化" : "讓思維成為習慣"}</h2>
            <p role="status">
              {feedback ||
                "每次練習推進一格。你可以按自己的步調安排下一次投入。"}
            </p>
          </div>
        </div>
      </div>
    </Frame>
  );
}
const periods = [
  [
    {
      name: "辨識機房裡的兩種角色",
      type: "主線",
      flag: "seenWorker",
      route: "room",
      info: "點讀控制平面與工作節點，比較兩者職責。",
    },
    {
      name: "查出 web-0 的位置",
      type: "實戰",
      flag: "passed",
      route: "console",
      info: "在操作台使用指令手牌，找到 Pod 所在的節點。",
    },
    {
      name: "向 Echo 說明你的發現",
      type: "支線",
      flag: "blueprint",
      route: "dialogue",
      info: "答出誰負責排程，收下第一張巡檢藍圖。",
    },
  ],
  [
    {
      name: "重建部署的因果鏈",
      type: "整合",
      flag: "linked",
      route: "rumor",
      info: "用三條關聯重建從請求到 Pod 啟動的過程。",
    },
    {
      name: "完成三次思維練習",
      type: "修習",
      flag: "focus2",
      route: "cabinet",
      info: "投入本輪三顆專注骰，內化分層思維。",
    },
  ],
  [
    {
      name: "完成調度塔的研究筆記",
      type: "研究",
      flag: "manualNote",
      route: "manual",
      info: "以自己的語言寫下控制平面與工作節點的分工。",
    },
    {
      name: "整合跨域線索",
      type: "隱藏",
      flag: "merged",
      route: "scholar",
      info: "拜訪學者，將跨域案例整合為新線索。",
    },
  ],
] as const;
export function Quests(p: ScreenProps) {
  const [period, setPeriod] = useState(0),
    [review, setReview] = useState(false),
    [recall, setRecall] = useState("");
  const q = periods[period],
    done = (f: string) =>
      !!p.progress[f] && (f !== "seenWorker" || !!p.progress.seenControl),
    complete =
      q.filter((x) => done(x.flag)).length +
      Number(period === 0 && !!p.progress.reviewed),
    total = q.length + Number(period === 0);
  return (
    <Frame p={p}>
      <div className="ls-content">
        <Heading
          en="學習行程　／　調度特區"
          title="任務日誌"
          desc="從一次設備點讀，到一個能獨立解釋的系統。"
        />
        <div className="ls-tabs">
          {["每日行程", "每週挑戰", "每月計畫"].map((s, i) => (
            <button
              key={s}
              onClick={() => setPeriod(i)}
              className={i === period ? "on" : ""}
            >
              {s}
            </button>
          ))}
        </div>
        <div className="ls-quest-layout">
          <div className="ls-quest-list">
            {period === 0 && (
              <div className="ls-review">
                <button
                  aria-expanded={review}
                  onClick={() => setReview(!review)}
                >
                  <span className="ls-questcheck">
                    {p.progress.reviewed ? <Check /> : <RotateCcw />}
                  </span>
                  <div>
                    <small>
                      {p.progress.reviewed ? "已複習" : "到期複習"}
                      　／　時鐘觀測站
                    </small>
                    <h2>控制器的期望狀態</h2>
                  </div>
                  <ArrowRight size={18} />
                </button>
                {review && (
                  <div className="ls-recall">
                    <b>實際副本數低於期望值，控制器會怎麼做？</b>
                    <div>
                      {["建立缺少的副本", "將期望值改成目前的數量"].map(
                        (s, i) => (
                          <button
                            className="ls-sub"
                            key={s}
                            onClick={() => {
                              if (i === 0) p.mark("reviewed");
                              setRecall(
                                i
                                  ? "再想想。宣告的期望值是控制器努力維持的目標。"
                                  : "答對了。控制器會協調實際狀態，使它接近期望值。",
                              );
                            }}
                          >
                            {s}
                          </button>
                        ),
                      )}
                    </div>
                    {recall && <p role="status">{recall}</p>}
                  </div>
                )}
              </div>
            )}
            {q.map((item, i) => (
              <button key={item.flag} onClick={() => p.go(item.route)}>
                <span
                  className={"ls-questcheck " + (done(item.flag) ? "done" : "")}
                >
                  {done(item.flag) ? <Check /> : <CircleDot />}
                </span>
                <div>
                  <small>
                    {item.type}　 /　0{i + 1}
                  </small>
                  <h2>{item.name}</h2>
                  <p>{item.info}</p>
                </div>
                <ArrowRight size={18} />
              </button>
            ))}
          </div>
          <aside className="ls-period ls-panel">
            <div className="ls-eyebrow">
              {["每日進度", "本週進度", "本月進度"][period]}
            </div>
            <div className="ls-calendar">
              <strong>
                {String(complete).padStart(2, "0")}
                <small> / 0{total}</small>
              </strong>
            </div>
            <h2>本期完成進度</h2>
            <progress value={complete} max={total} />
            <div className="ls-line" />
            <Shield size={23} />
            <h3>寬容休息週</h3>
            <p>行程忙碌時，暫停本週的練習提醒。</p>
            <button
              className="ls-sub"
              onClick={() => p.mark("safeHarbor", !p.progress.safeHarbor)}
            >
              {p.progress.safeHarbor ? "結束休眠" : "啟用休眠"}
            </button>
          </aside>
        </div>
      </div>
    </Frame>
  );
}
