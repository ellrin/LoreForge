import type { PedagogyMoveId } from "../../../contracts/types";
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

export interface LessonBeatV2 {
  id: string;
  heading: string;
  boardText: string;
  professorVoice: string;
  movePrimary: PedagogyMoveId;
  moveFallback: PedagogyMoveId;
  spotlightPassage?: string | null;
  whyReadFirsthand?: string | null;
  source?: SourceRef | null;
  workedExample?: string | null;
}

export interface LessonV2Content {
  programId: string;
  courseId: string;
  lessonId: string;
  title: string;
  facilityId: string;
  summary: string;
  beats: LessonBeatV2[];
  keyPoints: string[];
  concepts: ConceptCard[];
}

/** Adapt a Phase 2 `LessonV2Content` into the lecture board seminar format with constructive moves. */
export function lessonV2ToSeminar(
  l: LessonV2Content,
  prof: { id: string; name: string; title: string; accentHex: string },
): DocSeminarLesson {
  const hint = `${l.programId} ${l.courseId}`.toLowerCase();
  const packId: DocSeminarLesson["packId"] = hint.includes("kuberay")
    ? "kuberay-campaign"
    : hint.includes("k8s") || hint.includes("kubernetes")
      ? "k8s-campaign"
      : "frontier";
  const conceptTerms = l.concepts.map((c) => c.term).filter(Boolean);
  return {
    id: `doc-${l.lessonId}`,
    packId,
    shortTitle: l.title,
    title: l.title,
    chapterRef: l.courseId,
    summary: l.summary,
    professorId: prof.id,
    lecturer: prof.name,
    lecturerTitle: prof.title,
    accentHex: prof.accentHex,
    beats: l.beats.map((b, i) => ({
      id: b.id,
      speakerName: prof.name,
      nodeKind: `${i + 1} / ${l.beats.length}`,
      heading: b.heading,
      causalBridge: b.whyReadFirsthand ?? b.heading,
      takeaway: b.boardText,
      professorVoice: b.professorVoice,
      monitorTitle: b.heading,
      monitorCode: b.spotlightPassage ?? b.workedExample ?? b.boardText,
      highlightLines: [],
      introduces: i === 0 ? conceptTerms : [],
      source: b.source ?? null,
      movePrimary: b.movePrimary,
      moveFallback: b.moveFallback,
      whyReadFirsthand: b.whyReadFirsthand ?? undefined,
    })),
    quizzes: [],
    keyPoints: l.keyPoints,
  };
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
