import { useEffect, useMemo, useState } from "react";
import { api, messageOf, openLink } from "./api";
import { linksOf, type ConceptLink } from "./links";
import { NO_REVIEW, type Command, type CourseLearning, type Review } from "./useWorld";

export interface ChronPlanResult {
  projectName: string;
  hasDeadline: boolean;
  targetDeadline: string | null;
  milestoneCount: number;
  schedule: Array<{ title: string; suggestedDate: string | null; kind: string }>;
}
export interface PlanStage { stageId: string; title: string; concepts?: string[] }

/** The plan L-Chron really made; throws what to do when it could not. */
export async function createChronPlan(districtId: string, title: string, stages: PlanStage[], targetDeadline: string | null): Promise<ChronPlanResult> {
  const r = await api<{ plan: ChronPlanResult }>("/api/lore/chron/create-plan", "POST", {
    districtId, title, stages: stages.map((s) => ({ concepts: [], ...s })), targetDeadline, brainDomain: districtId,
  });
  return r.plan;
}

interface Props {
  districtId: string;
  districtTitle: string;
  stages: PlanStage[];
  learning: CourseLearning | undefined;
  chronPlan: ChronPlanResult | null;
  /** Only what is due in this building (a dimmed one the learner walked up to). */
  buildingIds?: string[];
  /** Every course at once (from the home screen). */
  everywhere?: boolean;
  onSave: (commands: Command[]) => Promise<unknown>;
  onReviewed: () => void;
  onSaveChronPlan: (plan: ChronPlanResult) => void;
  onClose: () => void;
}

const RATINGS = [["forgot", "忘了"], ["unfamiliar", "不太熟"], ["remembered", "記得"]] as const;
const dayOf = (iso: string) => { const d = new Date(iso); return Number.isNaN(d.getTime()) ? "" : `${d.getMonth() + 1}/${d.getDate()}`; };

export function ReviewPanel(props: Props) {
  const { districtId, districtTitle, onClose } = props;
  const [tab, setTab] = useState<"review" | "analytics" | "links" | "lore">("review");
  const tabs = [["review", "複習"], ["links", "概念連線"], ["analytics", "學習分析"], ["lore", "Lore 連動"]] as const;
  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal review-modal" role="dialog" aria-modal="true" aria-label="複習與連動">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">複習 · {districtTitle}</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>×</button>
        </div>
        <div className="underline-tabs">
          {tabs.map(([id, label]) => (
            <button key={id} type="button" className="underline-tab" aria-pressed={tab === id} onClick={() => setTab(id)}>{label}</button>
          ))}
        </div>
        {tab === "review" && <Round {...props} />}
        {tab === "analytics" && <Analytics districtId={districtId} />}
        {tab === "links" && <Skeleton {...props} />}
        {tab === "lore" && <LoreBridges {...props} />}
      </section>
    </>
  );
}

function Round({ districtId, buildingIds, everywhere, onReviewed, onClose }: Props) {
  const [review, setReview] = useState<Review | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [at, setAt] = useState(0);
  const [revealed, setRevealed] = useState(false);
  const [feedback, setFeedback] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    api<Partial<Review>>(everywhere ? "/api/review" : `/api/review?district=${encodeURIComponent(districtId)}`)
      .then((r) => { if (alive) setReview({ ...NO_REVIEW, ...r }); }, (e) => { if (alive) setError(messageOf(e)); });
    return () => { alive = false; };
  }, [districtId]);

  if (error) return <div className="review-pane"><p className="panel-problem" role="alert">{error}</p></div>;
  if (!review) return <div className="review-pane" aria-busy="true" />;
  const here = buildingIds ? review.due.filter((d) => buildingIds.includes(d.buildingId)) : review.due;
  const due = here.length > 0 ? here : review.due;
  const card = due[at];

  const answer = async (outcome: string) => {
    setBusy(true);
    try {
      const r = await api<{ inBrain: boolean; nextCheckAt: string | null }>("/api/review/answer", "POST", { districtId: card.districtId, term: card.term, kind: card.kind, outcome });
      const day = r.nextCheckAt && dayOf(r.nextCheckAt);
      setFeedback(day ? `L-Brain 排在 ${day} 再問` : "記下來了");
      setAt((i) => i + 1);
      setRevealed(false);
      onReviewed();
    } catch (e) {
      setFeedback(messageOf(e));
    }
    setBusy(false);
  };

  return (
    <div className="review-pane">
      {card ? (
        <div className="review-card-box">
          <div className="review-meta-row">
            <span className="review-term">{card.term}</span>
            <span className="review-stat">{at + 1} / {due.length}</span>
          </div>
          <p className="review-question">{card.question}</p>
          {!revealed ? (
            <button type="button" className="primary-btn" onClick={() => { setRevealed(true); setFeedback(null); }}>想好了，看答案</button>
          ) : (
            <>
              <div className="review-answer">{card.answer}</div>
              <div className="rating-row">
                {RATINGS.map(([id, label]) => (
                  <button key={id} type="button" className="secondary-btn" disabled={busy} onClick={() => void answer(id)}>{label}</button>
                ))}
              </div>
            </>
          )}
        </div>
      ) : (
        <div className={`review-all-clear${review.problem ? " is-unread" : ""}`}>
          <h3>{at > 0 ? "這一輪複習完了" : review.problem ? "這次讀不到複習清單" : "現在沒有要複習的概念"}</h3>
          {review.pending > 0 && <p>{review.pending} 個新概念在 L-Brain 等你收下</p>}
          {at > 0 && <button type="button" className="primary-btn" onClick={onClose}>繼續學習</button>}
        </div>
      )}
      {feedback && <div className="review-feedback" role="status">{feedback}</div>}
      {review.problem && <p className="panel-problem">{review.problem}。打開 L-Brain 再試一次</p>}
    </div>
  );
}

interface LearningReply { axes: Array<{ id: string; name: string; pct: number | null }>; heat: Array<{ date: string; count: number }> }

function Analytics({ districtId }: { districtId: string }) {
  const [data, setData] = useState<LearningReply | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    api<LearningReply>(`/api/learning/${encodeURIComponent(districtId)}`).then((r) => { if (alive) setData(r); }, (e) => { if (alive) setError(messageOf(e)); });
    return () => { alive = false; };
  }, [districtId]);
  const weeks = useMemo(() => {
    const out: Array<Array<LearningReply["heat"][number] | null>> = [];
    for (const h of data?.heat ?? []) {
      const day = (new Date(`${h.date}T00:00:00`).getDay() + 6) % 7;
      if (out.length === 0 || day === 0) out.push(Array(7).fill(null));
      out[out.length - 1][day] = h;
    }
    return out;
  }, [data]);
  if (error) return <div className="review-pane"><p className="panel-problem" role="alert">{error}</p></div>;
  if (!data) return <div className="review-pane" aria-busy="true" />;
  const measured = data.axes.filter((a) => a.pct !== null);
  const weakest = measured.length > 1 ? measured.reduce((m, a) => (a.pct! < m.pct! ? a : m)) : null;
  return (
    <div className="analytics-split">
      <div className="analytics-col">
        <h3 className="manual-page-heading">五維能力</h3>
        <div className="leam-list">
          {data.axes.map((a) => (
            <div key={a.id} className="leam-row">
              <div className="leam-label-row"><span>{a.name}</span><strong>{a.pct === null ? "—" : `${a.pct}%`}</strong></div>
              <div className="leam-track"><div className="leam-fill" style={{ width: `${a.pct ?? 0}%` }} /></div>
            </div>
          ))}
        </div>
        {weakest && <div className="weakest-note">先補強：<strong>{weakest.name}</strong></div>}
      </div>
      <div className="analytics-col">
        <h3 className="manual-page-heading">近 12 週</h3>
        <div className="heatmap-wrap">
          <div className="heatmap-days" aria-hidden="true">{["一", "", "三", "", "五", "", "日"].map((d, i) => <span key={i}>{d}</span>)}</div>
          <div className="heatmap-cols">
            {weeks.map((w, i) => (
              <div key={i} className="heatmap-week">
                <span className="heatmap-date-tick">{i % 3 === 0 ? dayOf(w.find(Boolean)!.date) : ""}</span>
                <div className="heatmap-cells">
                  {w.map((h, d) => <span key={d} className={`hm-cell lvl-${h ? Math.min(4, h.count) : 0}`} title={h ? `${dayOf(h.date)}：${h.count} 次` : undefined} style={h ? undefined : { visibility: "hidden" }} />)}
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
}

/** 自己畫的知識骨架：點兩個概念，選它們的關係。對的留下來。 */
function Skeleton({ districtId, learning, onSave }: Props) {
  const links = useMemo(() => linksOf(districtId, learning), [districtId, learning]);
  const kept = learning?.links ?? [];
  const [redraw, setRedraw] = useState<Set<string> | null>(null);
  const [from, setFrom] = useState<string | null>(null);
  const [asking, setAsking] = useState<ConceptLink | null>(null);
  const [say, setSay] = useState<string | null>(null);
  const [fresh, setFresh] = useState<string[]>([]);
  const done = (id: string) => (redraw ? redraw.has(id) : kept.includes(id) || fresh.includes(id));
  const nodes = useMemo(() => [...new Set(links.flatMap((l) => [l.a, l.b]))], [links]);
  const place = useMemo(() => new Map(nodes.map((n, i) => {
    const t = (i / nodes.length) * Math.PI * 2 - Math.PI / 2;
    return [n, { x: 380 + Math.cos(t) * 270, y: 170 + Math.sin(t) * 128 }];
  })), [nodes]);

  if (links.length === 0) return <div className="review-pane"><div className="review-all-clear"><h3>先上一堂課，學到的概念會出現在這裡</h3></div></div>;

  const pick = (n: string) => {
    setSay(null);
    setAsking(null);
    if (!from || from === n) { setFrom(from === n ? null : n); return; }
    const link = links.find((l) => (l.a === from && l.b === n) || (l.a === n && l.b === from));
    setFrom(null);
    if (!link) setSay(`「${from}」和「${n}」之間沒有直接的關係`);
    else if (!done(link.id)) setAsking(link);
  };
  const choose = (i: number) => {
    if (!asking) return;
    const right = i === asking.answer;
    setSay(right ? null : "不是這個關係，再想想");
    if (right) {
      if (redraw) setRedraw(new Set([...redraw, asking.id]));
      setFresh((f) => [...f, asking.id]);
      setAsking(null);
    }
    void onSave([{ type: "TRY_LINK", districtId, linkId: asking.id, right }]);
  };
  const count = links.filter((l) => done(l.id)).length;

  return (
    <div className="rumor-pane">
      <svg className="skeleton-map" viewBox="0 0 760 340" role="group" aria-label="概念骨架">
        {links.filter((l) => done(l.id) || l === asking).map((l) => {
          const a = place.get(l.a)!; const b = place.get(l.b)!;
          return <line key={l.id} x1={a.x} y1={a.y} x2={b.x} y2={b.y} className={l === asking ? "is-asking" : ""}><title>{`${l.a} → ${l.b}：${l.options[l.answer]}`}</title></line>;
        })}
        {nodes.map((n) => {
          const p = place.get(n)!;
          const w = Math.max(64, [...n].reduce((s, c) => s + (c.charCodeAt(0) > 255 ? 14 : 7.6), 26));
          const on = from === n || asking?.a === n || asking?.b === n;
          return (
            <g key={n} role="button" tabIndex={0} aria-pressed={on} className={`skeleton-node${on ? " on" : ""}`} transform={`translate(${p.x} ${p.y})`}
              onClick={() => pick(n)} onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); pick(n); } }}>
              <rect x={-w / 2} y={-16} width={w} height={32} rx={8} /><text y={5} textAnchor="middle">{n}</text>
            </g>
          );
        })}
      </svg>
      {asking ? (
        <div className="skeleton-ask">
          <strong>{asking.a} → {asking.b}</strong>
          <div className="rumor-choices">
            {asking.options.map((o, i) => <button key={o} type="button" className="sub-pill" onClick={() => choose(i)}>{o}</button>)}
          </div>
        </div>
      ) : (
        <div className="rumor-footer">
          <span className="rumor-msg">{say ?? (count === links.length ? "整張骨架都接起來了" : from ? "再點一個和它有關的概念" : "點兩個有關的概念，把它們連起來")}</span>
          <span className="review-stat">{count} / {links.length}</span>
          {(kept.length > 0 || redraw) && (
            <button type="button" className="secondary-btn" onClick={() => { setRedraw(redraw ? null : new Set()); setFrom(null); setSay(null); }}>{redraw ? "看我的骨架" : "從空白重畫"}</button>
          )}
        </div>
      )}
      {asking && say && <span className="rumor-msg">{say}</span>}
    </div>
  );
}

function LoreBridges({ districtId, districtTitle, stages, chronPlan, onSaveChronPlan }: Props) {
  const [deadline, setDeadline] = useState(chronPlan?.targetDeadline ?? "");
  const [busy, setBusy] = useState<"chron" | "paper" | null>(null);
  const [chronError, setChronError] = useState<string | null>(null);
  const [paper, setPaper] = useState<{ open: string } | null>(null);
  const [paperError, setPaperError] = useState<string | null>(null);

  const plan = async () => {
    setBusy("chron"); setChronError(null);
    try { onSaveChronPlan(await createChronPlan(districtId, districtTitle, stages, deadline.trim() || null)); } catch (e) { setChronError(messageOf(e)); }
    setBusy(null);
  };
  const write = async () => {
    setBusy("paper"); setPaperError(null);
    try {
      const r = await api<{ open: string }>("/api/lore/paper/export-book", "POST", { title: `${districtTitle} 筆記`, districtId, keywords: [], readerPaperShas: [], manualMarkdownOutline: stages.map((s, i) => `## ${i + 1}. ${s.title}`).join("\n") });
      setPaper(r);
      await openLink(r.open).catch((e) => setPaperError(messageOf(e)));
    } catch (e) { setPaperError(messageOf(e)); }
    setBusy(null);
  };

  return (
    <div className="lore-bridge-grid">
      <section className="lore-card">
        <h3 className="lore-card-title">排進 L-Chron</h3>
        <div className="chron-form-row">
          <label htmlFor="chron-deadline" className="chron-label">截止日（選填）</label>
          <input id="chron-deadline" type="date" className="chron-date-input" value={deadline} onChange={(e) => setDeadline(e.target.value)} />
          <button type="button" className="primary-btn" disabled={busy !== null} onClick={() => void plan()}>{busy === "chron" ? "排入中" : "建立學習計畫"}</button>
        </div>
        {chronError && <p className="panel-problem" role="alert">{chronError}</p>}
        {chronPlan && (
          <div className="chron-preview">
            <div className="chron-preview-head">{chronPlan.projectName}{chronPlan.targetDeadline ? ` · ${chronPlan.targetDeadline}` : ""}</div>
            <ul className="chron-sched-list">
              {chronPlan.schedule.map((s, i) => <li key={i}><span>{s.title}</span><span className="chron-sched-date">{s.suggestedDate ?? "自訂進度"}</span></li>)}
            </ul>
          </div>
        )}
      </section>
      <section className="lore-card">
        <h3 className="lore-card-title">寫成 L-Paper 的書</h3>
        <div className="lore-inline-act">
          <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => void write()}>{busy === "paper" ? "送出中" : "帶著筆記開始寫"}</button>
          {paper && !paperError && <span className="lore-ok-text">已在 L-Paper 開好</span>}
        </div>
        {paperError && <p className="panel-problem" role="alert">{paperError}</p>}
      </section>
    </div>
  );
}
