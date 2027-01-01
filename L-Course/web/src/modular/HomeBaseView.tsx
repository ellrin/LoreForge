import { useEffect, useEffectEvent, useRef, useState } from "react";
import { api } from "./api";
import type { Telling } from "./DigitalLectureBoard";
import { NoteList, pointsOf, type NotePoint, type NoteQuestion } from "./NoteList";
import { PROFESSION_OUTFITS } from "./rpgData";
import { StudyScene, type StudySpot } from "./StudyScene";
import { TeachBack } from "./TeachBack";

interface Note {
  courseId: string; courseTitle: string; updatedAt: string;
  keyPoints: NotePoint[]; qaHistory: NoteQuestion[];
}

interface HomeBaseViewProps {
  darkMode: boolean;
  equippedOutfitId: string;
  /** The course a lesson belongs to, and how much of it Echo has heard (0–100). */
  lessonOf: (topicId: string) => { districtId: string; accent: string; told: number | null };
  /** Straight from class: Echo is waiting to hear this one. */
  telling: Telling | null;
  onSelfCheck: (districtId: string, topicId: string, covered: number, total: number) => void;
  /** Told, right after class. */
  onTold: () => void;
  dueReviewCount: number;
  /** A panel is open over the room. */
  covered: boolean;
  onSelectOutfit: (id: string) => void;
  onContinue: () => void;
  onOpenReview: () => void;
  onOpenInventory: () => void;
  onGoStreet: () => void;
  onGoMap: () => void;
  onOpenSettings: () => void;
  onToggleTheme: () => void;
}

export function HomeBaseView({
  darkMode,
  equippedOutfitId,
  lessonOf,
  telling,
  onSelfCheck,
  onTold,
  dueReviewCount,
  covered,
  onSelectOutfit,
  onContinue,
  onOpenReview,
  onOpenInventory,
  onGoStreet,
  onGoMap,
  onOpenSettings,
  onToggleTheme,
}: HomeBaseViewProps) {
  const [tab, setTab] = useState<"room" | "wardrobe" | "notes" | "echo">(telling ? "echo" : "room");
  const [notes, setNotes] = useState<Note[]>([]);
  const [open, setOpen] = useState<Note | null>(null);
  const [told, setTold] = useState<Telling | null>(telling);
  const hostRef = useRef<HTMLDivElement | null>(null);
  const [room, setRoom] = useState<StudyScene | null>(null);
  const spots: Array<[StudySpot, string, () => void]> = [
    ["desk", "繼續今天的學習", onContinue],
    ["shelf", `上課筆記 ${notes.length}`, () => { setOpen(null); setTab("notes"); }],
    ["notes", `待複習 ${dueReviewCount}`, onOpenReview],
    ["wardrobe", "衣櫃", () => setTab("wardrobe")],
  ];
  // Echo asks for what it has not heard yet, then for what was told worst; the oldest first.
  const next = [...notes].reverse().sort((a, b) => (lessonOf(a.courseId).told ?? -1) - (lessonOf(b.courseId).told ?? -1))[0];
  if (next) spots.push(["echo", "講給 Echo 聽", () => tell(next)]);
  const tell = (n: Note) => {
    setTold({ topicId: n.courseId, title: n.courseTitle, points: pointsOf(n.keyPoints) });
    setTab("echo");
  };
  const back = () => {
    if (told === telling && telling) onTold();
    setTold(null);
    setTab("room");
  };
  const loadNotes = () => { api<{ notes: Note[] }>("/api/lecture/notes").then((r) => setNotes(r.notes)).catch(() => { /* the shelf stays empty */ }); };
  useEffect(loadNotes, []);
  const pick = useEffectEvent((id: StudySpot) => spots.find(([s]) => s === id)?.[2]());

  useEffect(() => {
    if (!hostRef.current) return;
    const study = new StudyScene(hostRef.current, (id) => pick(id));
    setRoom(study);
    return () => { study.dispose(); setRoom(null); };
  }, []);
  useEffect(() => room?.applyTheme(darkMode), [room, darkMode]);
  useEffect(() => room?.wear(equippedOutfitId), [room, equippedOutfitId]);
  const books = notes.map((n) => lessonOf(n.courseId).accent).reverse();
  const shelf = books.join();
  useEffect(() => room?.furnish(books, dueReviewCount), [room, shelf, dueReviewCount]);
  useEffect(() => { if (room) room.listening = tab === "echo"; }, [room, tab]);
  useEffect(() => { if (room) room.paused = covered; }, [room, covered]);

  return (
    <main className="homebase-screen" aria-label="主角的家">
      <div ref={hostRef} className="study-room" inert={tab !== "room"}>
        {spots.map(([id, text, go]) => (
          <button key={id} type="button" ref={(el) => room?.label(id, el)}
            className={`study-label ${id === "desk" ? "primary-btn" : "hud-btn"}`} hidden={tab !== "room"} onClick={go}>
            {text}
          </button>
        ))}
      </div>
      <header className="homebase-top">
        <div className="hud-top-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={tab === "room" ? onGoStreet : back}>
            {tab === "room" ? "← 學院大道" : "← 書房"}
          </button>
          <h1 className="hud-location hud-location-inline">{{ room: "主角的家", wardrobe: "衣櫃", notes: "上課筆記", echo: "講給 Echo 聽" }[tab]}</h1>
        </div>
        <div className="hud-top-actions">
          <button type="button" className="hud-btn" onClick={onOpenInventory}>背包</button>
          <button type="button" className="hud-btn" onClick={onGoMap}>學院地圖</button>
          <button type="button" className="hud-btn" onClick={onOpenSettings}>設定</button>
          <span className="hud-divider" aria-hidden="true" />
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onToggleTheme}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>
      </header>

      {tab === "notes" && (
        <section className="study-panel is-right lore-reticle-panel" aria-label="上課筆記">
          {open ? (
            <>
              <div className="study-panel-head">
                <button type="button" className="hud-btn hud-btn-quiet" onClick={() => setOpen(null)}>← 全部</button>
                <button type="button" className="primary-btn" onClick={() => tell(open)}>講給 Echo 聽</button>
              </div>
              <h2>{open.courseTitle}</h2>
              <NoteList key={open.courseId} points={open.keyPoints} asked={open.qaHistory} />
            </>
          ) : notes.length === 0 ? <p>上完第一堂課，筆記會放在這裡</p> : notes.map((n) => {
            const { accent, told: heard } = lessonOf(n.courseId);
            return (
              <button key={n.courseId} type="button" className="study-book" style={{ borderLeftColor: accent }} onClick={() => setOpen(n)}>
                <strong>{n.courseTitle}</strong>
                {heard !== null && <span title="講給 Echo 聽時講到的重點">{heard}%</span>}
              </button>
            );
          })}
        </section>
      )}

      {tab === "echo" && told && (
        <section className="study-panel lore-reticle-panel" aria-label="講給 Echo 聽">
          <TeachBack key={told.topicId} districtId={lessonOf(told.topicId).districtId} topicId={told.topicId} title={told.title} keyPoints={told.points}
            onSelfCheck={(covered, total) => onSelfCheck(lessonOf(told.topicId).districtId, told.topicId, covered, total)} onDone={back} />
        </section>
      )}

      {tab === "wardrobe" && (
        <div className="wardrobe-grid">
          <button
            type="button"
            className="wardrobe-card"
            onClick={onOpenSettings}
          >
            <strong>3D 角色捏臉與造型工作坊</strong>
            <span>自由調整臉型、五官、20 款髮型、身材與服裝</span>
          </button>
          {PROFESSION_OUTFITS.map((outfit) => (
            <button
              key={outfit.id}
              type="button"
              className="wardrobe-card"
              aria-pressed={equippedOutfitId === outfit.id}
              onClick={() => onSelectOutfit(outfit.id)}
            >
              <img src={outfit.image} alt={outfit.name} className="wardrobe-img" />
              <strong>{outfit.name}</strong>
              <span>{outfit.role}</span>
            </button>
          ))}
        </div>
      )}
    </main>
  );
}
