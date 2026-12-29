import { useEffect, useRef, useState } from "react";
import { api, messageOf, openLink } from "./api";
import { actName, addPapers, byline, importFolderPapers, previewPdf, previewReference, type Paper, type Preview, type Syllabus } from "./frontier";

interface Props {
  /** Prefilled by a paste or a dropped file; looked up at once. */
  start?: { reference?: string; file?: File; field?: string; topic?: string };
  /** The street it was opened from: added papers go there unless they clearly belong elsewhere. */
  onAdded: (districtId: string, title: string) => void;
  onCourse: (syllabus: Syllabus) => void;
  /** 從範本建立 (on the map only). */
  onTemplate?: () => void;
  onClose: () => void;
}

/** ＋新增: one box for a paper or a topic; from there a station on the street, or a whole course. */
export function AddModal({ start, onAdded, onCourse, onTemplate, onClose }: Props) {
  const [text, setText] = useState(start?.reference ?? start?.field ?? "");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [found, setFound] = useState<Preview | null>(null);
  const [skip, setSkip] = useState<Set<string>>(new Set());
  const [reviews, setReviews] = useState<Paper[] | null>(null);
  const [picked, setPicked] = useState<string[]>([]);
  const [draft, setDraft] = useState<{ syllabus: Syllabus; searchWords: string[] } | null>(null);
  const [query, setQuery] = useState("");
  const [folderMode, setFolderMode] = useState(false);
  const [folderPath, setFolderPath] = useState("");
  const [folderTopic, setFolderTopic] = useState("");
  const [folderPack, setFolderPack] = useState<"full" | "quick">("full");
  const [folderRecursive, setFolderRecursive] = useState(true);
  const pdf = useRef<HTMLInputElement | null>(null);
  const alive = useRef(true);
  useEffect(() => { alive.current = true; return () => { alive.current = false; }; }, []);

  const run = async (label: string, job: () => Promise<void>) => {
    setBusy(label); setError(null);
    try { await job(); } catch (e) { if (alive.current) setError(messageOf(e)); }
    if (alive.current) setBusy(null);
  };
  const look = (reference: string) => run("正在找", async () => { const r = await previewReference(reference); if (alive.current) { setFound(r); setSkip(new Set()); } });
  const lookFile = (file: File) => run("正在讀 PDF", async () => { const r = await previewPdf(file); if (alive.current) setFound(r); });
  const course = (field: string) => run("正在找回顧論文", async () => {
    const r = await api<{ query: string; papers: Paper[] }>("/api/curriculum/find-reviews", "POST", { field });
    if (!alive.current) return;
    setQuery(r.query); setReviews(r.papers); setPicked(r.papers.slice(0, 1).map((p) => p.id)); setText(field);
  });
  useEffect(() => {
    if (start?.file) void lookFile(start.file);
    else if (start?.reference) void look(start.reference);
    else if (start?.field) void course(start.field);
  }, []);

  const add = (body: Parameters<typeof addPapers>[0]) => run("加入中", async () => {
    await addPapers(body);
    onAdded(found!.place.districtId, found!.place.title);
  });
  const importFolder = () => run("正在匯入資料夾論文", async () => {
    const folder = folderPath.trim();
    if (!folder) return;
    const r = await importFolderPapers({
      folder,
      topic: folderTopic.trim() || undefined,
      mode: folderPack,
      recursive: folderRecursive,
    });
    if (alive.current) onAdded(r.place.districtId, r.place.title);
  });
  const plan = () => run("正在排大綱，大約一分鐘", async () => {
    const r = await api<{ syllabus: Syllabus; searchWords: string[] }>("/api/curriculum/draft", "POST", { field: text, papers: reviews!.filter((p) => picked.includes(p.id)) });
    if (alive.current) setDraft(r);
  });
  const approve = () => run("開課中", async () => {
    await api("/api/curriculum/approve", "POST", { ...draft!, query, papers: reviews!.filter((p) => picked.includes(p.id)), topic: start?.topic });
    onCourse(draft!.syllabus);
  });
  const council = () => run("送去 L-Council", async () => {
    const r = await api<{ link: string }>("/api/curriculum/council", "POST", { syllabus: draft!.syllabus });
    await openLink(r.link);
  });

  const heading = draft ? draft.syllabus.title : reviews ? "選 1 到 3 篇回顧論文" : folderMode ? "從資料夾匯入論文" : "新增";
  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal add-modal" role="dialog" aria-modal="true" aria-label="新增論文或主題">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">{heading}</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>×</button>
        </div>

        {draft ? (
          <ol className="syllabus-list">
            {draft.syllabus.stages.map((s) => (
              <li key={s.id}><span className="syllabus-act">{actName(s.act)}</span><div><strong>{s.title}</strong><p>{s.painHook}</p></div></li>
            ))}
          </ol>
        ) : reviews ? (
          <ul className="paper-list">
            {reviews.map((p) => {
              const on = picked.includes(p.id);
              return (
                <li key={p.id}><label>
                  <input type="checkbox" checked={on} disabled={!on && picked.length >= 3} onChange={() => setPicked(on ? picked.filter((x) => x !== p.id) : [...picked, p.id])} />
                  <span><strong>{p.title}</strong><small>{byline(p)}{p.citations ? ` · 被引用 ${p.citations}` : ""}</small></span>
                </label></li>
              );
            })}
          </ul>
        ) : folderMode ? (
          <form className="folder-import-form" onSubmit={(e) => { e.preventDefault(); if (folderPath.trim() && busy === null) void importFolder(); }}>
            <input type="text" className="text-input" value={folderPath} autoFocus placeholder="資料夾完整路徑（例：~/Downloads/papers）" aria-label="資料夾路徑"
              onChange={(e) => setFolderPath(e.target.value)} />
            <input type="text" className="text-input" value={folderTopic} placeholder="主題名稱（可留空，預設使用資料夾名稱）" aria-label="主題名稱"
              onChange={(e) => setFolderTopic(e.target.value)} />
            <div className="folder-import-opts">
              <div className="folder-mode-seg" role="group" aria-label="排課方式">
                <button type="button" className={folderPack === "full" ? "sub-pill active" : "sub-pill"} aria-pressed={folderPack === "full"} onClick={() => setFolderPack("full")}>一篇一站</button>
                <button type="button" className={folderPack === "quick" ? "sub-pill active" : "sub-pill"} aria-pressed={folderPack === "quick"} onClick={() => setFolderPack("quick")}>一課看懂</button>
              </div>
              <label className="folder-check">
                <input type="checkbox" checked={folderRecursive} onChange={(e) => setFolderRecursive(e.target.checked)} />
                包含子資料夾
              </label>
            </div>
          </form>
        ) : (
          <>
            <form className="add-row" onSubmit={(e) => { e.preventDefault(); if (text.trim()) void look(text.trim()); }}>
              <input type="text" className="text-input" value={text} autoFocus placeholder="論文連結、標題，或一個主題" aria-label="論文連結、標題，或一個主題"
                onChange={(e) => { setText(e.target.value); setFound(null); }} />
              <button type="submit" className={found ? "secondary-btn" : "primary-btn"} disabled={!text.trim() || busy !== null}>找</button>
              <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => pdf.current?.click()}>選 PDF</button>
              <input ref={pdf} type="file" accept="application/pdf,.pdf" hidden onChange={(e) => { const f = e.target.files?.[0]; if (f) void lookFile(f); }} />
            </form>
            {found?.kind === "paper" && (
              <div className="found-card">
                <strong>{found.paper.title}</strong><small>{byline(found.paper)}</small>
                <span className="found-place">放在 {found.place.title}{found.place.roadTitle ? `，連到 ${found.place.roadTitle}` : ""}</span>
              </div>
            )}
            {found?.kind === "topic" && (
              <ol className="lineage">
                {found.papers.map((p) => (
                  <li key={p.id} className={skip.has(p.id) ? "off" : ""}><label>
                    <input type="checkbox" checked={!skip.has(p.id)} onChange={() => { const s = new Set(skip); if (!s.delete(p.id)) s.add(p.id); setSkip(s); }} />
                    <span className="lineage-year">{p.year ?? "—"}</span><span><strong>{p.title}</strong>{p.note && <small>{p.note}</small>}</span>
                  </label></li>
                ))}
              </ol>
            )}
          </>
        )}

        {error && <p className="panel-problem" role="alert">{error}</p>}
        {busy && <p className="panel-busy" role="status">{busy}…</p>}

        <div className="modal-footer-right">
          {draft ? (
            <>
              <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => void council()}>請 L-Council 審</button>
              <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => void plan()}>重排</button>
              <button type="button" className="primary-btn" disabled={busy !== null} onClick={() => void approve()}>就照這樣開課</button>
            </>
          ) : reviews ? (
            <>
              <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => setReviews(null)}>← 回去</button>
              <button type="button" className="primary-btn" disabled={busy !== null || picked.length === 0} onClick={() => void plan()}>排出大綱</button>
            </>
          ) : folderMode ? (
            <>
              <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => { setError(null); setFolderMode(false); }}>← 回去</button>
              <button type="button" className="primary-btn" disabled={busy !== null || !folderPath.trim()} onClick={() => void importFolder()}>匯入資料夾</button>
            </>
          ) : found?.kind === "paper" ? (
            <button type="button" className="primary-btn" disabled={busy !== null} onClick={() => void add({ paper: found.paper, districtId: found.place.districtId })}>{found.already ? "放回街上" : "加入"}</button>
          ) : found?.kind === "topic" ? (() => {
            const papers = found.papers.filter((p) => !skip.has(p.id));
            const off = busy !== null || papers.length === 0;
            return (
              <>
                <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => void course(found.topic)}>開成一門課</button>
                <button type="button" className="secondary-btn" disabled={off} onClick={() => void add({ topic: found.topic, papers, mode: "full" })}>一篇一站，完整學</button>
                <button type="button" className="primary-btn" disabled={off} onClick={() => void add({ topic: found.topic, papers, mode: "quick" })}>一課看懂</button>
              </>
            );
          })() : (
            <>
              <button type="button" className="secondary-btn" disabled={busy !== null} onClick={() => { setError(null); setFolderMode(true); }}>從資料夾匯入</button>
              {onTemplate && <button type="button" className="secondary-btn" onClick={onTemplate}>從範本建立特區</button>}
            </>
          )}
        </div>
      </section>
    </>
  );
}
