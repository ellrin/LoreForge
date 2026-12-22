import { useEffect, useRef, useState } from "react";
import { api, messageOf } from "./api";

type Notes = Record<string, string>;
/** Only what the server does not have yet; notes of earlier versions wait here too. */
const UNSAVED = "lore-course-margin-notes";
const unsaved = (): Notes => {
  try { return (JSON.parse(localStorage.getItem(UNSAVED) ?? "{}") as Notes | null) ?? {}; } catch { return {}; }
};
const keep = (notes: Notes) => { try { localStorage.setItem(UNSAVED, JSON.stringify(notes)); } catch { /* the server still gets it */ } };

/** The learner's own note per course, kept with the rest of their data. */
export function useMarginNotes(onProblem: (text: string) => void) {
  const [notes, setNotes] = useState<Notes>(unsaved);
  const waiting = useRef<Notes>(notes);
  const timer = useRef(0);

  const send = async () => {
    const sent = { ...waiting.current };
    if (Object.keys(sent).length === 0) return;
    try {
      await api("/api/courses/margin-notes", "PUT", { notes: sent });
      waiting.current = Object.fromEntries(Object.entries(waiting.current).filter(([id, text]) => sent[id] !== text));
      keep(waiting.current);
    } catch (e) { onProblem(`邊註先留在這裡，下次再存：${messageOf(e)}`); }
  };

  useEffect(() => {
    api<{ notes: Notes }>("/api/courses/margin-notes").then((r) => {
      setNotes({ ...r.notes, ...waiting.current });
      return send();
    }).catch(() => { /* away: what was typed here stays */ });
    return () => window.clearTimeout(timer.current);
  // once, when the app opens
  }, []);

  const change = (id: string, text: string) => {
    setNotes((all) => ({ ...all, [id]: text }));
    waiting.current = { ...waiting.current, [id]: text };
    keep(waiting.current);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void send(), 500);
  };
  return [notes, change] as const;
}
