import { useEffect, useRef, useState } from "react";
import { api, messageOf } from "./api";
import { CampusStreetScene } from "./CampusStreetScene";
import { moodOf, setLook, type Look } from "./look";
import type { DistrictOption } from "./blueprintData";

/** Photograph the street once per look, off screen, one after the other. */
async function photograph(host: HTMLElement, looks: Look[], dark: boolean): Promise<string[]> {
  const shots: string[] = [];
  for (const look of looks) {
    setLook(look);
    const scene = new CampusStreetScene(host, { onEnterFacility: () => undefined, onClickEcho: () => undefined });
    scene.setInputEnabled(false);
    scene.applyTheme(dark);
    await new Promise((done) => setTimeout(done, 1400)); // sky and surfaces arrive
    shots.push(scene.snapshot());
    scene.dispose();
  }
  return shots;
}

export function LookModal({ district, dark, onApplied, onClose }: { district: DistrictOption; dark: boolean; onApplied: (look: Look) => void; onClose: () => void }) {
  const [wish, setWish] = useState("");
  const [now, setNow] = useState<Look | null>(null);
  const [undo, setUndo] = useState(false);
  const [next, setNext] = useState<Look | null>(null);
  const [shots, setShots] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const host = useRef<HTMLDivElement>(null);
  const path = `/api/courses/${encodeURIComponent(district.id)}/look`;

  useEffect(() => {
    api<{ look: Look | null; undo: boolean }>(path).then((r) => { setNow(r.look ?? moodOf(district)); setUndo(r.undo); }).catch((e) => setProblem(messageOf(e)));
  }, [path]);

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try { await work(); } catch (e) { setProblem(messageOf(e)); } finally { setBusy(false); }
  };
  const draft = () => run(async () => {
    const r = await api<{ look: Look }>(path, "POST", { title: district.title, wish });
    if (!host.current || !now) return;
    try { setShots(await photograph(host.current, [now, r.look], dark)); } finally { setLook(now); }
    setNext(r.look);
  });
  const apply = () => run(async () => { if (next) { await api(path, "PUT", next); onApplied(next); onClose(); } });
  const back = () => run(async () => { const r = await api<{ look: Look | null }>(path, "DELETE"); onApplied(r.look ?? moodOf(district)); onClose(); });

  return (
    <>
      <div className="panel-scrim" onClick={() => { if (!busy) onClose(); }} aria-hidden="true" />
      <section className="rpg-modal add-modal look-modal" role="dialog" aria-modal="true" aria-label="換個樣子">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">換個樣子</div>
          <button type="button" className="icon-close" aria-label="關閉" disabled={busy} onClick={onClose}>×</button>
        </div>
        {next && shots.length === 2 ? (
          <div className="look-pair">
            <figure><img src={shots[0]} alt="" /><figcaption>現在</figcaption></figure>
            <figure><img src={shots[1]} alt="" /><figcaption>換成這樣</figcaption></figure>
          </div>
        ) : (
          <input type="text" className="text-input" value={wish} autoFocus maxLength={200} placeholder="例如：雨後的黃昏，暖一點" aria-label="想要的樣子"
            onChange={(e) => setWish(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && wish.trim() && !busy) void draft(); }} />
        )}
        {problem && <p className="panel-problem" role="alert">{problem}</p>}
        <div className="modal-footer-right">
          {!next && undo && <button type="button" className="secondary-btn" disabled={busy} onClick={back}>回到上一個</button>}
          {next && <button type="button" className="secondary-btn" disabled={busy} onClick={() => { setNext(null); setShots([]); }}>再想一個</button>}
          {next ? <button type="button" className="primary-btn" disabled={busy} onClick={apply}>套用</button>
            : <button type="button" className="primary-btn" disabled={busy || !now || !wish.trim()} onClick={draft}>{busy ? "正在畫…" : "看看"}</button>}
        </div>
        <div className="look-camera" ref={host} aria-hidden="true" />
      </section>
    </>
  );
}
