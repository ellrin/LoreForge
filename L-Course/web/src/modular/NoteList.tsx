import { useId } from "react";
import { RichMathText } from "./DigitalLectureBoard";

export interface NotePoint { id: string; heading: string; summary: string }
export interface NoteQuestion { question: string; answer: string }

/** At most five points spread over a lesson: the name on the first line, what it means under it. */
export function pointsOf(notes: Array<{ heading: string; summary: string }>): string[] {
  const n = Math.min(5, notes.length);
  return Array.from({ length: n }, (_, i) => notes[Math.floor(i * notes.length / n)]).map((k) => `${k.heading}\n${k.summary}`);
}

/** A page of notes is a list of names; one opens at a time. */
export function NoteList({ points, asked }: { points: NotePoint[]; asked: NoteQuestion[] }) {
  const group = useId();
  const row = (key: string, name: string, text: string) => (
    <details key={key} name={group} className="note-row">
      <summary><RichMathText text={name} /></summary>
      <p><RichMathText text={text} /></p>
    </details>
  );
  return (
    <div className="note-list">
      {points.map((k) => row(k.id, k.heading, k.summary))}
      {asked.length > 0 && <h3>我問過的</h3>}
      {asked.map((q) => row(q.question, q.question, q.answer))}
    </div>
  );
}
