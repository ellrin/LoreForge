import type { ConceptCard } from "./concepts";
import type { DocSeminarLesson } from "./lectureSeminars";
import type { Predict } from "./predictions";

export interface SourceRef { label: string; quote: string; page: number | null; sha: string | null; url: string | null }
export interface Lesson {
  id: string;
  districtId: string;
  title: string;
  basis: "full" | "abstract";
  answers: Array<{ key: string; title: string; text: string; source: SourceRef | null }>;
  keyPoints: string[];
  predict: { question: string; options: string[]; answer: number; explanation: string } | null;
  quiz: Array<{ question: string; options: string[]; answer: number; explanation: string }>;
  concepts: ConceptCard[];
  sources: SourceRef[];
  preprint: boolean;
}

/** A lesson the server wrote from papers, on the same blackboard as every other lecture. */
export function toSeminar(l: Lesson, prof: { id: string; name: string; title: string; accentHex: string }): DocSeminarLesson {
  const predict: Record<number, Predict> = {};
  const solved = l.answers.findIndex((a) => a.key === "solved");
  if (l.predict && solved >= 0) predict[solved] = { kind: "choice", id: `${l.id}-predict`, ...l.predict };
  return {
    id: `doc-${l.id}`,
    packId: "frontier",
    shortTitle: l.title,
    title: l.title,
    chapterRef: l.sources.map((s) => s.label).join("、"),
    summary: l.keyPoints[0] ?? l.title,
    professorId: prof.id,
    lecturer: prof.name,
    lecturerTitle: prof.title,
    accentHex: prof.accentHex,
    beats: l.answers.map((a, i) => ({
      id: `${l.id}-${a.key}`,
      speakerName: prof.name,
      nodeKind: `${i + 1} / ${l.answers.length}`,
      heading: a.title,
      causalBridge: a.title,
      takeaway: (a.text.match(/^[^。！？]+[。！？]?/) ?? [a.text])[0],
      professorVoice: a.text,
      monitorTitle: a.title,
      monitorCode: (a.text.match(/[^。！？]+[。！？]?/g) ?? [a.text]).map((s) => s.trim()).join("\n"),
      highlightLines: [],
      introduces: [],
      source: a.source,
    })),
    quizzes: l.quiz.map((q, i) => ({ id: `${l.id}-q${i}`, ...q })),
    predictions: predict,
    keyPoints: l.keyPoints,
    preprint: l.preprint,
    papers: l.sources.map((s) => s.label),
    abstractOnly: l.basis === "abstract",
  };
}
