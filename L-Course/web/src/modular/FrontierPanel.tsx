import { useEffect, useState } from "react";
import { api, messageOf, openLink } from "./api";
import { addPapers, byline, openStation, type Opened, type Paper, type Street } from "./frontier";

const EFFECTS = { support: "補強", extend: "延伸", challenge: "挑戰", replace: "取代", none: "" } as const;

interface StationProps { id: string; onLesson: (o: Opened) => void; onClose: () => void }

/** Walking into a frontier station: today's lesson, or the paper itself and what is missing. */
export function StationPanel({ id, onLesson, onClose }: StationProps) {
  const [opened, setOpened] = useState<Opened | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let alive = true;
    setError(null); setOpened(null);
    openStation(id).then((o) => { if (alive) { if (o.lesson) onLesson(o); else setOpened(o); } }, (e) => { if (alive) setError(messageOf(e)); });
    return () => { alive = false; };
  }, [id, round]);
  const read = async () => {
    try { await openLink((await api<{ link: string }>(`/api/frontier/${encodeURIComponent(id)}/source`, "POST", {})).link); } catch (e) { setError(messageOf(e)); }
  };
  const p = opened?.paper;
  return (
    <aside className="bay-mission-drawer lore-reticle-panel" aria-label="新發現">
      <div className="bay-drawer-head"><h2 className="bay-drawer-title">{p?.title ?? "新發現"}</h2><button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>×</button></div>
      {!opened && !error && <p className="panel-busy" role="status">教授正在備課…</p>}
      {p && (
        <>
          <small>{byline(p)}</small>
          {p.abstract && <p className="station-abstract">{p.abstract}</p>}
          {opened.covers.length > 0 && <ul className="paper-list">{opened.covers.map((c) => <li key={c.id}><span><strong>{c.title}</strong><small>{byline(c)}</small></span></li>)}</ul>}
          {opened.problem && <p className="panel-problem" role="alert">{opened.problem}</p>}
        </>
      )}
      {error && <p className="panel-problem" role="alert">{error}</p>}
      {(opened || error) && (
        <div className="bay-drawer-footer">
          <button type="button" className="secondary-btn" onClick={() => setRound((n) => n + 1)}>再備一次課</button>
          {p && opened.covers.length === 0 && <button type="button" className="primary-btn" onClick={() => void read()}>在 L-Reader 讀</button>}
        </div>
      )}
    </aside>
  );
}

/** Three lines about what a new paper changes in the course; the learner says yes or not now. */
export function DecideCard({ paper, onDone }: { paper: Paper; onDone: () => void }) {
  const [error, setError] = useState<string | null>(null);
  const e = paper.effect!;
  const decide = async (merge: boolean) => {
    try { const r = await api<{ problem: string | null }>(`/api/frontier/${encodeURIComponent(paper.id)}/decide`, "POST", { merge }); if (r.problem) setError(r.problem); else onDone(); } catch (x) { setError(messageOf(x)); }
  };
  return (
    <section className="decide-card lore-reticle-panel" aria-label="要不要改課程">
      <strong>{EFFECTS[e.kind]} · {paper.title}</strong>
      <dl><dt>改了什麼</dt><dd>{e.change}</dd><dt>為什麼重要</dt><dd>{e.why}</dd><dt>影響哪一課</dt><dd>{e.concept}{e.kind === "replace" && e.by ? ` → ${e.by}` : ""}</dd></dl>
      {error && <p className="panel-problem" role="alert">{error}</p>}
      <div className="modal-footer-right">
        <button type="button" className="secondary-btn" onClick={() => void decide(false)}>先不要</button>
        <button type="button" className="primary-btn" onClick={() => void decide(true)}>加入課程</button>
      </div>
    </section>
  );
}

interface ArchiveProps { districtId: string; street: Street; onOpen: (id: string) => void; onChanged: () => void; onCourse: (topic: string) => void; onClose: () => void }

/** 檔案館 at the end of the street: everything read or set aside, to search. */
export function ArchivePanel({ districtId, street, onOpen, onChanged, onCourse, onClose }: ArchiveProps) {
  const [q, setQ] = useState("");
  const [papers, setPapers] = useState<Paper[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const load = () => api<{ papers: Paper[] }>(`/api/frontier/library?district=${encodeURIComponent(districtId)}&q=${encodeURIComponent(q)}`).then((r) => setPapers(r.papers), (e) => setError(messageOf(e)));
  useEffect(() => { const t = window.setTimeout(load, q ? 220 : 0); return () => window.clearTimeout(t); }, [q, districtId]);
  const act = async (job: () => Promise<unknown>) => { setError(null); try { await job(); onChanged(); await load(); } catch (e) { setError(messageOf(e)); } };
  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal add-modal" role="dialog" aria-modal="true" aria-label="檔案館">
        <div className="rpg-panel-head"><div className="rpg-panel-title">檔案館</div><button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>×</button></div>
        <input type="search" className="text-input" value={q} placeholder="找論文" aria-label="找論文" onChange={(e) => setQ(e.target.value)} />
        {street.merge.map((m) => (
          <div key={m.topic} className="archive-offer"><span>「{m.topic}」有 {m.count} 篇沒讀</span>
            <button type="button" className="secondary-btn" onClick={() => void act(() => api("/api/frontier/merge", "POST", { districtId: m.districtId, topic: m.topic }))}>合成一課</button></div>
        ))}
        {street.ripe.map((t) => <div key={t} className="archive-offer"><span>「{t}」累積到可以開一區了</span><button type="button" className="secondary-btn" onClick={() => onCourse(t)}>開一門課</button></div>)}
        {error && <p className="panel-problem" role="alert">{error}</p>}
        <ul className="paper-list">
          {papers?.map((p) => (
            <li key={p.id}>
              <span><strong>{p.title}</strong><small>{byline(p)}{p.effect && p.effect.kind !== "none" ? ` · ${EFFECTS[p.effect.kind]}「${p.effect.concept}」` : ""}</small></span>
              {p.effect?.merged && <button type="button" className="secondary-btn" onClick={() => void act(() => api(`/api/frontier/${encodeURIComponent(p.id)}/decide`, "POST", { merge: false }))}>復原</button>}
              <button type="button" className="secondary-btn" onClick={() => (p.state === "read" ? onOpen(p.id) : void act(() => addPapers({ paper: p, districtId })))}>{p.state === "read" ? "再看一次" : "放回街上"}</button>
            </li>
          ))}
        </ul>
        {papers?.length === 0 && <p className="panel-busy">{q ? "找不到" : "還沒有論文"}</p>}
      </section>
    </>
  );
}
