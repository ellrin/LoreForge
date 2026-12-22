import { useCallback, useEffect, useRef, useState } from "react";
import { api, ApiError, messageOf } from "./api";
import type { ConceptCard } from "./concepts";

/** What the learner did; the server's reducer is the only place progress lives. */
export type Command =
  | { type: "COMPLETE_LECTURE"; districtId: string; lectureId: string; title: string }
  | { type: "COMPLETE_STAGE"; districtId: string; stageId: string; buildingId?: string; baseCredits: number }
  | { type: "CONFIRM_REPORT"; districtId: string; npcId: string }
  | { type: "LEARN_CONCEPTS"; districtId: string; concepts: ConceptCard[] }
  | { type: "TRY_LINK"; districtId: string; linkId: string; right: boolean }
  | { type: "RECORD_PREDICTION"; districtId: string; predictionId: string; closeness: number }
  | { type: "RECORD_TEACH_BACK"; districtId: string; topicId: string; covered: number; total: number }
  | { type: "RECORD_DIAGNOSIS"; districtId: string; stageId: string; right: number; total: number }
  | { type: "SET_NEXT_STEP"; step: { districtId: string; courseTitle: string; label: string } | null };

export interface CourseLearning {
  completedLectures?: string[];
  confirmedReports?: string[];
  links?: string[];
  /** Best telling per lesson: key points covered of all. */
  teachBacks?: Record<string, { right: number; total: number }>;
  concepts?: Array<ConceptCard & { cardId?: string | null; supersededBy?: string | null }>;
}
export interface Road { from: string; to: string; terms: string[] }
export interface ReviewItem {
  districtId: string; buildingId: string; term: string; kind: string;
  question: string; answer: string; source: string; cardId: string | null;
}
export interface Review {
  due: ReviewItem[];
  total: number;
  dim: Array<{ districtId: string; buildingId: string }>;
  pending: number;
  problem: string | null;
}
interface WorldReply {
  player: {
    learning?: Record<string, CourseLearning>;
    districtProgress?: Record<string, { completedStages?: string[] }>;
  };
  roads: Road[];
}
interface Queued { command: Command; minutes?: number }

const OUTBOX = "lcourse.outbox.v1";
const readOutbox = (): Queued[] => {
  try { const v = JSON.parse(localStorage.getItem(OUTBOX) ?? "[]"); return Array.isArray(v) ? v : []; } catch { return []; }
};
const writeOutbox = (list: Queued[]) => { try { localStorage.setItem(OUTBOX, JSON.stringify(list.slice(-300))); } catch { /* memory only */ } };
export const NO_REVIEW: Review = { due: [], total: 0, dim: [], pending: 0, problem: null };

/** Progress on this computer. A step that could not be saved waits here and is sent again, in order. */
export function useWorld() {
  const [learning, setLearning] = useState<Record<string, CourseLearning>>({});
  const [stages, setStages] = useState<Record<string, string[]>>({});
  const [roads, setRoads] = useState<Road[]>([]);
  const [review, setReview] = useState<Review>(NO_REVIEW);
  const [loaded, setLoaded] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const line = useRef<Promise<unknown>>(Promise.resolve());

  const refresh = useCallback(async () => {
    const w = await api<WorldReply>("/api/world");
    setLearning(w.player.learning ?? {});
    setStages(Object.fromEntries(Object.entries(w.player.districtProgress ?? {}).map(([k, v]) => [k, v.completedStages ?? []])));
    setRoads(w.roads ?? []);
    setLoaded(true);
  }, []);
  const refreshReview = useCallback(async () => {
    try { setReview({ ...NO_REVIEW, ...(await api<Partial<Review>>("/api/review")) }); } catch { /* shown when the panel opens */ }
  }, []);

  const flush = useCallback(async () => {
    let list = readOutbox();
    while (list.length > 0) {
      const { command, minutes } = list[0];
      try {
        await api("/api/cmd", "POST", { ...command, minutes });
      } catch (e) {
        // the server is away or could not write: keep it. A command it refuses would block the rest.
        if (!(e instanceof ApiError) || e.status === 0 || e.status === 409 || e.status >= 500) {
          setNotice("進度先記在這裡，連上 L-Course 後會自動存好");
          return false;
        }
        console.warn("L-Course refused a command", command.type, messageOf(e));
      }
      list = readOutbox().slice(1);
      writeOutbox(list);
    }
    setNotice(null);
    return true;
  }, []);

  const enqueue = useCallback((job: () => Promise<unknown>) => {
    const next = line.current.then(job, job);
    line.current = next.catch(() => undefined);
    return next;
  }, []);

  /** Save steps of one action together. */
  const save = useCallback((commands: Command[], minutes?: number) => enqueue(async () => {
    writeOutbox([...readOutbox(), ...commands.map((command, i) => ({ command, minutes: i === 0 ? minutes : undefined }))]);
    if (await flush()) {
      await refresh();
      if (commands.some((c) => c.type === "LEARN_CONCEPTS")) await refreshReview();
    }
  }).catch(() => undefined), [enqueue, flush, refresh, refreshReview]);

  useEffect(() => {
    const go = () => enqueue(async () => { if (await flush()) { await refresh(); await refreshReview(); } }).catch(() => undefined);
    void go();
    const timer = window.setInterval(() => { if (readOutbox().length > 0) void go(); }, 20_000);
    window.addEventListener("focus", refreshReview);
    return () => { window.clearInterval(timer); window.removeEventListener("focus", refreshReview); };
  }, [enqueue, flush, refresh, refreshReview]);

  return { learning, stages, roads, review, loaded, notice, save, refresh, refreshReview };
}
