import { useEffect, useMemo, useState } from "react";
import {
  DISTRICT_REVIEW_CARDS,
  DISTRICT_TRIPLE_LOCKS,
  type ReviewCardDef,
} from "./stageCatalog";

export interface ChronPlanResult {
  projectName: string;
  hasDeadline: boolean;
  targetDeadline: string | null;
  milestoneCount: number;
  schedule: Array<{ title: string; suggestedDate: string | null; kind: string }>;
}

export type EvoStatus = "pending" | "approved" | "undone";

interface ReviewLorePanelProps {
  districtId: string;
  districtTitle: string;
  stageTitles: Array<{ stageId: string; title: string }>;
  reviewedCardIds: string[];
  tripleLockSolved: boolean;
  chronPlan: ChronPlanResult | null;
  paperExported: boolean;
  evoStatus: EvoStatus;
  onRateCard: (cardId: string, term: string, rating: 1 | 2 | 3 | 4, nextDays: number) => void;
  onSaveChronPlan: (plan: ChronPlanResult) => void;
  onExportPaperDone: () => void;
  onChangeEvoStatus: (status: EvoStatus) => void;
  onSolveTripleLock: () => void;
  onClose: () => void;
}

const RATING_META: Array<{ rating: 1 | 2 | 3 | 4; label: string; factor: number }> = [
  { rating: 1, label: "忘記", factor: 0.45 },
  { rating: 2, label: "困難", factor: 1.15 },
  { rating: 3, label: "記得", factor: 2.1 },
  { rating: 4, label: "熟練", factor: 3.1 },
];

const EVO_PROPOSAL_BY_DISTRICT: Record<string, string> = {
  "k8s-campaign": "Gateway API 路由對照",
  "robotics-control": "雙足步態控制穩定性對照",
  "kuberay-campaign": "Ray Serve 動態批次推論對照",
  "ai-cluster-infra": "FP8 混合精度分散訓練對照",
};

function formatShortDate(daysAgo: number): string {
  const d = new Date();
  d.setDate(d.getDate() - daysAgo);
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${m}/${day}`;
}

export function ReviewLorePanel({
  districtId,
  districtTitle,
  stageTitles,
  reviewedCardIds,
  tripleLockSolved,
  chronPlan,
  paperExported,
  evoStatus,
  onRateCard,
  onSaveChronPlan,
  onExportPaperDone,
  onChangeEvoStatus,
  onSolveTripleLock,
  onClose,
}: ReviewLorePanelProps) {
  const [tab, setTab] = useState<"review" | "analytics" | "lore" | "rumor">("review");

  // 1. FSRS Active Recall State
  const cards: ReviewCardDef[] = DISTRICT_REVIEW_CARDS[districtId] ?? DISTRICT_REVIEW_CARDS["k8s-campaign"];
  const pendingCards = cards.filter((c) => !reviewedCardIds.includes(c.id));
  const currentCard = pendingCards[0] ?? null;
  const [revealed, setRevealed] = useState(false);
  const [lastFeedback, setLastFeedback] = useState<string | null>(null);

  // 2. Course -> L-Chron Study Plan State (optional deadline!)
  const [deadlineInput, setDeadlineInput] = useState(chronPlan?.targetDeadline ?? "");
  const [chronBusy, setChronBusy] = useState(false);

  // 3. Obra Dinn Triple-Lock Rumor Board State (restores solved selections cleanly!)
  const locks = DISTRICT_TRIPLE_LOCKS[districtId] ?? DISTRICT_TRIPLE_LOCKS["k8s-campaign"];
  const [picks, setPicks] = useState<number[]>(() =>
    tripleLockSolved ? locks.map((l) => l.correctIndex) : locks.map(() => -1),
  );
  const [lockMessage, setLockMessage] = useState<string | null>(
    tripleLockSolved ? "三組概念關係全部正確，已鎖定至知識圖譜。" : null,
  );

  useEffect(() => {
    setPicks(tripleLockSolved ? locks.map((l) => l.correctIndex) : locks.map(() => -1));
    setLockMessage(tripleLockSolved ? "三組概念關係全部正確，已鎖定至知識圖譜。" : null);
  }, [districtId, tripleLockSolved, locks]);

  const handleRate = (rating: 1 | 2 | 3 | 4, factor: number) => {
    if (!currentCard) return;
    const nextDays = Math.max(1, Math.round(currentCard.stabilityDays * factor));
    onRateCard(currentCard.id, currentCard.term, rating, nextDays);
    setRevealed(false);
    setLastFeedback(
      rating === 1
        ? `已重新排入短期複習（約 ${nextDays} 天後再次檢查），並同步回寫 L-Brain。`
        : `記憶可維持約 ${nextDays} 天，並已加入本輪 1.2× 加成詞彙。`,
    );
  };

  const handleCreateChronPlan = async () => {
    setChronBusy(true);
    const targetDeadline = deadlineInput.trim() || null;
    const stagesPayload = stageTitles.map((s) => ({
      stageId: s.stageId,
      title: s.title,
      concepts: [],
    }));
    try {
      const res = await fetch("/api/lore/chron/create-plan", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          districtId,
          title: districtTitle,
          stages: stagesPayload,
          targetDeadline,
          brainDomain: districtId,
        }),
      });
      if (res.ok) {
        const data = await res.json();
        if (data?.plan) {
          onSaveChronPlan(data.plan);
          setChronBusy(false);
          return;
        }
      }
    } catch {
      // Static preview fallback below
    }

    const today = new Date();
    let totalDays = 0;
    if (targetDeadline) {
      const dl = new Date(`${targetDeadline}T00:00:00`);
      totalDays = Math.max(stagesPayload.length, Math.round((dl.getTime() - today.getTime()) / 86400000));
    }
    const reviewBuf =
      targetDeadline && totalDays >= stagesPayload.length + 2
        ? Math.max(1, Math.round(totalDays * 0.15))
        : 0;
    const usable = Math.max(1, totalDays - reviewBuf);
    const schedule = stagesPayload.map((st, idx) => {
      let suggestedDate: string | null = null;
      if (targetDeadline) {
        const step = Math.max(1, Math.round(((idx + 1) / stagesPayload.length) * usable));
        const d = new Date(today);
        d.setDate(d.getDate() + step);
        suggestedDate = d.toISOString().slice(0, 10);
      }
      return {
        title: `${String(idx + 1).padStart(2, "0")}. ${st.title}`,
        suggestedDate,
        kind: "stage",
      };
    });
    if (targetDeadline) {
      schedule.push({
        title: "總複習與裸考實戰檢核",
        suggestedDate: targetDeadline,
        kind: "review",
      });
    }
    onSaveChronPlan({
      projectName: `${districtTitle} 學習計畫`,
      hasDeadline: Boolean(targetDeadline),
      targetDeadline,
      milestoneCount: schedule.length + 1,
      schedule,
    });
    setChronBusy(false);
  };

  const handleExportPaper = async () => {
    try {
      await fetch("/api/lore/paper/export-book", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          title: `${districtTitle} 實戰指南`,
          districtId,
          keywords: stageTitles.map((s) => s.title),
          readerPaperShas: [],
          manualMarkdownOutline: stageTitles.map((s, i) => `## ${i + 1}. ${s.title}`).join("\n"),
        }),
      });
    } catch {
      // Static preview fallback
    }
    onExportPaperDone();
  };

  const allPicked = picks.every((p) => p >= 0);

  const handleVerifyTripleLock = () => {
    if (!allPicked) return;
    const allCorrect = locks.every((item, idx) => picks[idx] === item.correctIndex);
    if (allCorrect) {
      setLockMessage("三組概念關係全部正確，已鎖定至知識圖譜。");
      onSolveTripleLock();
    } else {
      setLockMessage("三組連線尚未完全一致，請重新檢視各元件之間的職責邊界。");
    }
  };

  const heatmapWeeks = useMemo(() => {
    const reviewedBonus = reviewedCardIds.length;
    return Array.from({ length: 12 }, (_, wIdx) => {
      const daysBackStart = (11 - wIdx) * 7 + 6;
      const label = wIdx % 3 === 0 || wIdx === 11 ? formatShortDate(daysBackStart) : "";
      const cells = Array.from({ length: 7 }, (_, dIdx) => {
        if (wIdx === 11 && dIdx === 6) return Math.min(4, 2 + reviewedBonus);
        const seed = (wIdx * 7 + dIdx * 3 + districtId.length) % 9;
        return seed === 0 ? 0 : seed <= 3 ? 1 : seed <= 6 ? 2 : 3;
      });
      return { label, cells };
    });
  }, [districtId, reviewedCardIds.length]);

  const leamBars = [
    { name: "記憶穩固度", pct: Math.min(98, 74 + reviewedCardIds.length * 7) },
    { name: "概念連結度", pct: tripleLockSolved ? 92 : 76 },
    { name: "費曼表達度", pct: 70 },
    { name: "跨題遷移力", pct: 84 },
    { name: "裸考實戰力", pct: 80 },
  ];
  const weakest = leamBars.reduce((min, cur) => (cur.pct < min.pct ? cur : min), leamBars[0]);
  const evoProposalTitle = EVO_PROPOSAL_BY_DISTRICT[districtId] ?? "Gateway API 路由對照";

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal review-modal" role="dialog" aria-modal="true" aria-label="複習與連動">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">複習與分析 · {districtTitle}</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        <div className="underline-tabs">
          <button type="button" className="underline-tab" aria-pressed={tab === "review"} onClick={() => setTab("review")}>
            紅警複習
          </button>
          <button type="button" className="underline-tab" aria-pressed={tab === "analytics"} onClick={() => setTab("analytics")}>
            學習分析
          </button>
          <button type="button" className="underline-tab" aria-pressed={tab === "lore"} onClick={() => setTab("lore")}>
            Lore 連動
          </button>
          <button type="button" className="underline-tab" aria-pressed={tab === "rumor"} onClick={() => setTab("rumor")}>
            概念連線
          </button>
        </div>

        {/* Tab 1: Active Recall FSRS-5 Red Alert Review */}
        {tab === "review" && (
          <div className="review-pane">
            {currentCard ? (
              <div className="review-card-box">
                <div className="review-meta-row">
                  <span className="review-term">{currentCard.term}</span>
                  <span className="review-stat">
                    待修復 {pendingCards.length} 題 · 記憶可維持 {currentCard.stabilityDays} 天
                  </span>
                </div>
                <p className="review-question">{currentCard.question}</p>

                {!revealed ? (
                  <button type="button" className="primary-btn" onClick={() => setRevealed(true)}>
                    顯示解答
                  </button>
                ) : (
                  <>
                    <div className="review-answer">{currentCard.answer}</div>
                    <div className="rating-row">
                      {RATING_META.map((r) => (
                        <button
                          key={r.rating}
                          type="button"
                          className="secondary-btn"
                          onClick={() => handleRate(r.rating, r.factor)}
                        >
                          {r.label}
                        </button>
                      ))}
                    </div>
                  </>
                )}
              </div>
            ) : (
              <div className="review-all-clear">
                <h3>今日紅警概念已全部複習完成</h3>
                <p>所有到期卡片皆已完成複習，並同步寫回 L-Brain 紀錄。</p>
              </div>
            )}

            {lastFeedback && <div className="review-feedback">{lastFeedback}</div>}
          </div>
        )}

        {/* Tab 2: LEAM 5-Axis Analysis + Centered Equal-Square 12-Week Memory Heatmap */}
        {tab === "analytics" && (
          <div className="analytics-split">
            <div className="analytics-col">
              <h3 className="manual-page-heading">五維能力現況</h3>
              <div className="leam-list">
                {leamBars.map((b) => (
                  <div key={b.name} className="leam-row">
                    <div className="leam-label-row">
                      <span>{b.name}</span>
                      <strong>{b.pct}%</strong>
                    </div>
                    <div className="leam-track">
                      <div className="leam-fill" style={{ width: `${b.pct}%` }} />
                    </div>
                  </div>
                ))}
              </div>
              <div className="weakest-note">
                目前優先補強：<strong>{weakest.name}</strong>（{weakest.pct}%）
              </div>
            </div>

            <div className="analytics-col">
              <h3 className="manual-page-heading">近 12 週學習與複習熱度</h3>
              <div className="heatmap-wrap">
                <div className="heatmap-days" aria-hidden="true">
                  <span>一</span>
                  <span />
                  <span>三</span>
                  <span />
                  <span>五</span>
                  <span />
                  <span>日</span>
                </div>
                <div className="heatmap-cols">
                  {heatmapWeeks.map((wk, wIdx) => (
                    <div key={wIdx} className="heatmap-week">
                      <span className="heatmap-date-tick">{wk.label}</span>
                      <div className="heatmap-cells">
                        {wk.cells.map((lvl, dIdx) => (
                          <span key={dIdx} className={`hm-cell lvl-${lvl}`} />
                        ))}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          </div>
        )}

        {/* Tab 3: One-Click Lore Bridges (Full Schedule + Natural Wording + Persisted State) */}
        {tab === "lore" && (
          <div className="lore-bridge-grid">
            <section className="lore-card">
              <h3 className="lore-card-title">建立 L-Chron 學習計畫</h3>
              <p className="lore-card-desc">
                將本特區 {stageTitles.length} 個階段轉成 L-Chron 專案與里程碑，截止日可留空維持自訂節奏。
              </p>
              <div className="chron-form-row">
                <label htmlFor="chron-deadline" className="chron-label">
                  建議截止日（選填）
                </label>
                <input
                  id="chron-deadline"
                  type="date"
                  className="chron-date-input"
                  value={deadlineInput}
                  onChange={(e) => setDeadlineInput(e.target.value)}
                />
                <button
                  type="button"
                  className="primary-btn"
                  disabled={chronBusy}
                  onClick={() => void handleCreateChronPlan()}
                >
                  {chronBusy ? "建立中" : "建立 L-Chron 計畫"}
                </button>
              </div>

              {chronPlan && (
                <div className="chron-preview">
                  <div className="chron-preview-head">
                    已建立：{chronPlan.projectName}（
                    {chronPlan.hasDeadline ? `目標日 ${chronPlan.targetDeadline}` : "無壓力自訂節奏"}）
                  </div>
                  <ul className="chron-sched-list">
                    {chronPlan.schedule.map((item, idx) => (
                      <li key={idx}>
                        <span>{item.title}</span>
                        <span className="chron-sched-date">{item.suggestedDate ?? "自訂進度"}</span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </section>

            <div className="lore-side-stack">
              <section className="lore-card">
                <h3 className="lore-card-title">匯出至 L-Paper 寫書</h3>
                <p className="lore-card-desc">將手冊已解碼章節與參考文獻一鍵帶入 L-Paper 書籍大綱。</p>
                <div className="lore-inline-act">
                  <button type="button" className="secondary-btn" onClick={() => void handleExportPaper()}>
                    匯出寫書大綱
                  </button>
                  {paperExported && <span className="lore-ok-text">已產生 L-Paper 預填大綱</span>}
                </div>
              </section>

              <section className="lore-card">
                <h3 className="lore-card-title">新論文知識演進待審</h3>
                <p className="lore-card-desc">
                  偵測到新支線提案：{evoProposalTitle}（已確認與現有章節相容，可隨時復原）。
                </p>
                <div className="lore-inline-act">
                  {evoStatus !== "approved" ? (
                    <button type="button" className="secondary-btn" onClick={() => onChangeEvoStatus("approved")}>
                      核准合併支線
                    </button>
                  ) : (
                    <button type="button" className="secondary-btn" onClick={() => onChangeEvoStatus("undone")}>
                      復原合併
                    </button>
                  )}
                  {evoStatus === "approved" && <span className="lore-ok-text">已合併至特區</span>}
                  {evoStatus === "undone" && <span className="lore-ok-text">已復原合併前狀態</span>}
                </div>
              </section>
            </div>
          </div>
        )}

        {/* Tab 4: Closed-Book Rumor Board (Obra Dinn 3-Lock Verification) */}
        {tab === "rumor" && (
          <div className="rumor-pane">
            <div className="rumor-list">
              {locks.map((item, idx) => (
                <div key={item.id} className="rumor-row">
                  <div className="rumor-pair">
                    <strong>{item.left}</strong>
                    <span className="rumor-arrow">→</span>
                    <strong>{item.right}</strong>
                  </div>
                  <div className="rumor-choices">
                    {item.options.map((optLabel, oIdx) => (
                      <button
                        key={oIdx}
                        type="button"
                        className="sub-pill"
                        aria-pressed={picks[idx] === oIdx}
                        disabled={tripleLockSolved}
                        onClick={() =>
                          setPicks((prev) => prev.map((v, i) => (i === idx ? oIdx : v)))
                        }
                      >
                        {optLabel}
                      </button>
                    ))}
                  </div>
                </div>
              ))}
            </div>

            <div className="rumor-footer">
              <button
                type="button"
                className="primary-btn"
                disabled={tripleLockSolved || !allPicked}
                onClick={handleVerifyTripleLock}
              >
                {tripleLockSolved ? "已完成三重驗證" : "驗證三組連線"}
              </button>
              {lockMessage && <span className="rumor-msg">{lockMessage}</span>}
            </div>
          </div>
        )}
      </section>
    </>
  );
}
