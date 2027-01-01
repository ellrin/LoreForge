import { NoteList, pointsOf } from "./NoteList";
import { useEffect, useMemo, useRef, useState } from "react";
import katex from "katex";
import "katex/dist/katex.min.css";
import {
  LIVING_EQUATION_LESSONS,
  type LivingEquationLesson,
} from "./livingEquationEngine";
import { LivingEquationCanvas, type LivingPlotMode } from "./LivingEquationCanvas";
import {
  BUILTIN_DOC_SEMINARS,
  fallbackEquationSeminar,
  parsePackLessonsPayload,
  professorForName,
  type DocSeminarLesson,
  type SeminarQuizItem,
} from "./lectureSeminars";
import { ProfessorPortrait3D } from "./ProfessorPortrait3D";
import { DocSchematicVisual } from "./DocSchematicVisual";
import { invokeEcho, openLink } from "./api";
import { lectureKey } from "./concepts";
import { lessonV2ToSeminar, type LessonV2Content, type SourceRef } from "./lessonAdapter";
import { PredictCard } from "./PredictCard";
import { PREDICTIONS, type Predict } from "./predictions";
import { MasterTocPanel, PedagogyStage, buildPedagogyBeatForCue } from "./pedagogy";
import { loreVoice } from "./voicePlayer";

const STAGE_TAG_ZH: Record<string, string> = {
  definition: "核心定義",
  transition: "脈絡銜接",
  lemma: "關鍵機制",
  theorem: "核心結論",
  command: "實戰指令",
  architecture: "架構分工",
  example: "實例解析",
  warning: "常見陷阱",
  pitfall: "常見陷阱",
  summary: "本節小結",
  motivation: "起源與痛點",
};

function localizeStageTag(raw: string): string {
  const key = raw.trim().toLowerCase();
  return STAGE_TAG_ZH[key] ?? raw;
}

type BoardLineKind = "subhead" | "tree" | "code" | "note";

function parseBoardLine(raw: string): { kind: BoardLineKind; text: string } | null {
  const trimmed = raw.trim();
  // a line that only draws (an arrow, a rule) says nothing
  if (!/[\p{L}\p{N}]/u.test(trimmed)) return null;
  if (/^\[.+\]$/.test(trimmed)) {
    return { kind: "subhead", text: trimmed.slice(1, -1).trim() };
  }
  if (/[├└│]/.test(raw)) {
    return { kind: "tree", text: raw.replace(/\s*-+>\s*/g, " → ") };
  }
  if (trimmed.startsWith("#")) {
    const cleaned = trimmed.replace(/^#+\s*/, "").replace(/\s*-+>\s*/g, " → ");
    return cleaned ? { kind: "note", text: cleaned } : null;
  }
  if (
    /^(\$\s|kubectl\b|ray\b|docker\b|helm\b|curl\b|apiVersion:|kind:|metadata:|spec:|status:|replicas:|containers:|image:|name:|ports:|resources:|limits:|requests:|selector:|template:|type:|clusterIP:|targetPort:|nodePort:|-\s+[a-zA-Z])/.test(
      trimmed,
    )
  ) {
    return { kind: "code", text: raw };
  }
  return { kind: "note", text: trimmed.replace(/\s*-+>\s*/g, " → ") };
}

function remapLatexColorsForLight(tex: string): string {
  return tex
    .replace(/#5CE1FF|#5DDEFA/gi, "#0891B2")
    .replace(/#C084FC/gi, "#6D28D9")
    .replace(/#4ADE80/gi, "#047857")
    .replace(/#FCD34D|#F2BE78|#F59E0B/gi, "#B45309")
    .replace(/#FB7185|#FF7183/gi, "#BE123C")
    .replace(/#FB923C/gi, "#C2410C")
    .replace(/#A3E635/gi, "#3F6212");
}

function renderLatexHtml(tex: string, displayMode = true, darkMode = true): string {
  const prepared = darkMode ? tex : remapLatexColorsForLight(tex);
  try {
    return katex.renderToString(prepared, {
      displayMode,
      throwOnError: false,
      strict: false,
    });
  } catch {
    return tex;
  }
}

/** Crisp inline mathematical subscript/superscript renderer — zero raw underscores anywhere */
export function RichMathText({ text }: { text: string }) {
  const normalized = text
    .replace(/Kₚ/g, "K_p")
    .replace(/Kᵢ/g, "K_i")
    .replace(/pₜ/g, "p_t")
    .replace(/dₖ/g, "d_k")
    .replace(/αₜ/g, "α_t")
    .replace(/ωₙ/g, "ω_n")
    .replace(/Cᴅ/g, "C_D")
    .replace(/\b(Kp|Kd|Ki)\b/g, (_, m: string) => `K_${m.slice(1)}`);

  const parts = normalized.split(
    /(`[^`]+`|(?:K|p|d|C|F|q|α|ω|π)_(?:target|xy|z|p|d|i|t|k|n|D|θ)|\(1\s*[−-]\s*p_t\)ᵞ)/g,
  );
  return (
    <>
      {parts.map((part, idx) => {
        if (!part) return null;
        if (part.length > 2 && part.startsWith("`")) return <code key={idx} className="inline-code">{part.slice(1, -1)}</code>;
        if (/^\(1\s*[−-]\s*p_t\)ᵞ$/.test(part)) {
          return (
            <span key={idx} className="inline-math-tok">
              (1 − <i>p</i>
              <sub>t</sub>)<sup>γ</sup>
            </span>
          );
        }
        const m = /^([A-Za-zαωπ])_([A-Za-zθ]+)$/.exec(part);
        if (m) {
          return (
            <span key={idx} className="inline-math-tok">
              <i>{m[1]}</i>
              <sub>{m[2]}</sub>
            </span>
          );
        }
        return <span key={idx}>{part}</span>;
      })}
    </>
  );
}

function cleanMonitorHeader(raw: string): string {
  return raw.replace(/^[A-Z0-9\s-]+\s*·\s*/, "").trim() || raw;
}

/** Split a professor paragraph into bite-sized 1-2 short spoken sentences (max ~46 chars per cue) */
function splitSpokenLines(raw: string): string[] {
  const rawSentences = raw.match(/[^。！？]+[。！？]?/g)?.map((s) => s.trim()).filter(Boolean) ?? [raw];
  const chunks: string[] = [];
  let buf = "";
  for (const s of rawSentences) {
    if (!buf) {
      buf = s;
    } else if ((buf + s).length <= 46) {
      buf += s;
    } else {
      chunks.push(buf);
      buf = s;
    }
  }
  if (buf) chunks.push(buf);
  return chunks.length > 0 ? chunks : [raw];
}

function defaultParamsFor(lesson: LivingEquationLesson): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of lesson.params) out[p.key] = p.defaultValue;
  return out;
}

interface RecordedKeyPoint {
  id: string;
  heading: string;
  summary: string;
}

interface RecordedQa {
  question: string;
  answer: string;
  concept: string;
}

interface LectureCue {
  id: string;
  beatIdx: number;
  lineInBeat: number;
  stageTag: string;
  heading: string;
  /** Distilled textbook takeaway saved into auto-notes (NEVER conversational filler!) */
  takeaway: string;
  spokenLine: string;
  /** "wide" circles an entire equation/paragraph; "tight" zooms tightly onto 1 key clause/line */
  focusScope: "wide" | "tight";
  /** -1 renders the conceptual pre-formula intro card; >= 0 spotlights that exact equation/doc section */
  focusStepIdx: number;
  /** Optional single interactive parameter key unlocked ONLY on a hands-on beat */
  interactiveParamKey?: string;
  challengePrompt?: string;
  challengePassFeedback?: string;
  challengePassProfessorVoice?: string;
  challengeCheck?: (params: Record<string, number>) => boolean;
  suggestedPlotMode?: LivingPlotMode;
  /** 先猜再看: asked before the next part is told. */
  predict?: Predict;
}

/** What is told to Echo, and the points it listens for. */
export interface Telling { topicId: string; title: string; points: string[] }

interface DigitalLectureBoardProps {
  initialTopicId?: string;
  topicRequest?: { topicId: string; seq: number };
  visible?: boolean;
  returnLabel?: string;
  secondaryBackLabel?: string;
  onSecondaryBack?: () => void;
  darkMode?: boolean;
  onToggleTheme?: () => void;
  onReturnToBay: () => void;
  districtId: string;
  /** A lesson written from papers, beside the shipped ones. */
  guest?: DocSeminarLesson | null;
  onPredict?: (predictionId: string, closeness: number) => void;
  /** After class: tell Echo, in the study. */
  onTeach: (lesson: Telling) => void;
  onCompleteCourse?: (courseId: string, lesson: DocSeminarLesson | null) => void;
  onActiveLectureChange?: (meta: {
    topicId: string;
    professorId: string;
    title: string;
    subtitle: string;
    mode: "doc" | "math" | "flow";
  }) => void;
}

// Web Speech API minimal type
interface BrowserSpeechRecognition {
  lang: string;
  interimResults: boolean;
  maxAlternatives: number;
  onresult: ((ev: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
}

export function getSpeechRecognitionCtor(): (new () => BrowserSpeechRecognition) | null {
  const w = window as unknown as Record<string, unknown>;
  const ctor = w.SpeechRecognition ?? w.webkitSpeechRecognition;
  return typeof ctor === "function" ? (ctor as new () => BrowserSpeechRecognition) : null;
}

/**
 * Synthesize domain-authentic, length-balanced adaptive quiz questions from the student's OWN asked Q&A!
 * STRICT RULE: Zero cross-domain distractors (never mention control theory in K8s!) and zero verbatim 3x copy-paste!
 */
function buildAdaptiveQaQuiz(qa: RecordedQa, courseId: string, idx: number): (SeminarQuizItem & { fromUserQa: true }) | null {
  const lower = `${qa.question} ${qa.answer}`.toLowerCase();

  if (lower.includes("apiserver") || lower.includes("api-server") || lower.includes("直接連工作節點")) {
    return {
      id: `qa-quiz-${courseId}-${idx}`,
      fromUserQa: true,
      question: "若繞過 kube-apiserver 直接要求工作節點啟動容器，最核心的風險是什麼？",
      options: [
        "kubelet 會自動把本地啟動紀錄同步回寫進 etcd",
        "叢集記錄的期望狀態與實機脫節，失去驗證與自癒能力",
        "排程器會立即接管該容器並補發安全憑證",
      ],
      answer: 1,
      explanation: "所有元件只能透過 kube-apiserver 讀寫 etcd；繞過總入口會讓控制器無從感知該容器，也無法在故障時自動重建。",
    };
  }
  if (lower.includes("etcd")) {
    return {
      id: `qa-quiz-${courseId}-${idx}`,
      fromUserQa: true,
      question: "在 Kubernetes 控制平面中，etcd 的嚴格職責邊界為何？",
      options: [
        "直接連線至各工作節點拉取映像檔並啟動容器",
        "作為唯一狀態真相庫持久保存期望狀態，僅由 apiserver 讀寫",
        "只存放短期除錯日誌，節點重啟後會自動清空",
      ],
      answer: 1,
      explanation: "etcd 專職一致化儲存叢集真相，絕不直接執行容器；所有元件皆透過 apiserver 訂閱其狀態變更。",
    };
  }
  if (lower.includes("crd") || lower.includes("operator")) {
    return {
      id: `qa-quiz-${courseId}-${idx}`,
      fromUserQa: true,
      question: "只安裝 CRD 而尚未部署 Operator 控制器時，提交自訂資源 YAML 會發生什麼？",
      options: [
        "kube-scheduler 會自動讀懂自訂規格並啟動所有節點",
        "apiserver 會驗證並寫入 etcd，但不會自動建立底層 Pod",
        "kubelet 會直接解析 CRD 並配置網路與儲存",
      ],
      answer: 1,
      explanation: "CRD 僅擴充 API 欄位字典，真正監看落差並調和實際資源的是持續執行 Reconcile 的 Operator 控制器。",
    };
  }
  if (lower.includes("kd") || lower.includes("k_d") || lower.includes("微分") || lower.includes("阻尼")) {
    return {
      id: `qa-quiz-${courseId}-${idx}`,
      fromUserQa: true,
      question: "若把 PID 控制器中的微分阻尼項 K_d 拿掉，關節抵達目標時會出現什麼現象？",
      options: [
        "關節立即鎖死不動，完全無法對誤差產生推力",
        "缺乏速度煞車耗散動能，關節衝過目標並反覆震盪",
        "響應曲線以最快無過衝方式一次貼平目標線",
      ],
      answer: 1,
      explanation: "純比例項等效於無阻力彈簧，抵達目標瞬間仍帶慣性動能；微分項提供與速度反向的阻尼力矩來吸收過衝。",
    };
  }
  if (lower.includes("kp") || lower.includes("k_p") || lower.includes("比例")) {
    return {
      id: `qa-quiz-${courseId}-${idx}`,
      fromUserQa: true,
      question: "若單獨大幅拉高比例增益 K_p 而阻尼未同步提高，會帶來什麼副作用？",
      options: [
        "自然頻率升高且動能過大，引發劇烈過衝與電流尖峰",
        "系統上升速度變慢，永遠無法越過目標角度",
        "完全消除穩態誤差且無須任何重力前饋補償",
      ],
      answer: 0,
      explanation: "提高 K_p 雖縮短上升時間，但同時推高無阻尼自然頻率 ω_n，使阻尼比 ζ 下降而加劇震盪。",
    };
  }
  if (lower.includes("ki") || lower.includes("k_i") || lower.includes("積分")) {
    return {
      id: `qa-quiz-${courseId}-${idx}`,
      fromUserQa: true,
      question: "即使有重力前饋補償，為什麼實機仍常保留小幅積分項 K_i？",
      options: [
        "隨時間累加並歸零未建模摩擦或未知負載造成的殘餘誤差",
        "用來抑制編碼器高頻量測雜訊，避免馬達尖叫",
        "加快初始瞬間加速度並完全取代比例增益",
      ],
      answer: 0,
      explanation: "實機存在模型外摩擦與負載偏差，小幅積分項能消除微小靜態落差，並需配合限幅避免積分飽和。",
    };
  }

  return null;
}

export function DigitalLectureBoard({
  initialTopicId,
  topicRequest,
  visible = true,
  returnLabel = "回到數位講堂",
  darkMode = true,
  onToggleTheme,
  districtId,
  guest = null,
  onReturnToBay,
  onPredict,
  onTeach,
  onCompleteCourse,
  onActiveLectureChange,
}: DigitalLectureBoardProps) {
  const resolveKind = (topic?: string): "doc" | "math" => {
    if (topic?.startsWith("doc-") || topic?.startsWith("flow-")) return "doc";
    return "math";
  };

  const resolveDocLessonId = (topic: string | undefined, list: DocSeminarLesson[]): string => {
    if (!topic || list.length === 0) return list[0]?.id ?? "";
    const exact = list.find((d) => d.id === topic);
    if (exact) return exact.id;
    const stripped = topic.replace(/^(doc|flow)-/, "");
    const partial = list.find((d) => d.id.includes(stripped));
    if (partial) return partial.id;
    if (stripped.includes("kuberay") || stripped.includes("ray")) {
      return list.find((d) => d.packId === "kuberay-campaign")?.id ?? list[0].id;
    }
    if (stripped.includes("paper") || stripped.includes("robotics")) {
      return list.find((d) => d.packId === "review-paper")?.id ?? list[0].id;
    }
    return list.find((d) => d.packId === "k8s-campaign")?.id ?? list[0].id;
  };

  const [courseKind, setCourseKind] = useState<"doc" | "math">(() => resolveKind(initialTopicId));
  const [shipped, setDocLessons] = useState<DocSeminarLesson[]>(BUILTIN_DOC_SEMINARS);
  const [v2Guest, setV2Guest] = useState<DocSeminarLesson | null>(null);
  const docLessons = useMemo(() => {
    const extras = [guest, v2Guest].filter((x): x is DocSeminarLesson => Boolean(x));
    return extras.length > 0 ? [...shipped, ...extras] : shipped;
  }, [guest, v2Guest, shipped]);
  const [docId, setDocId] = useState<string>(() => resolveDocLessonId(initialTopicId, docLessons));
  const [mathId, setMathId] = useState<string>(() => {
    const found = LIVING_EQUATION_LESSONS.find((m) => m.id === initialTopicId);
    return found ? found.id : LIVING_EQUATION_LESSONS[0].id;
  });

  // Single linear cue cursor ("一行一行出現")
  const [cueIdx, setCueIdx] = useState<number>(0);
  // Spotlight reading blur toggle (can be clicked off at any time)
  const [spotlightBlurOn, setSpotlightBlurOn] = useState<boolean>(true);
  // Optional constructive pedagogy move drill drawer in Zone 2 (14 moves / 5 primitives)
  const [pedagogyOpen, setPedagogyOpen] = useState<boolean>(false);
  // Textbook-grade Master TOC + Phase 2 Sliding Window drawer
  const [tocOpen, setTocOpen] = useState<boolean>(false);
  // Post-class summary & adaptive exam ONLY shown after class ends (zero in-class clutter!)
  const [phase, setPhase] = useState<"class" | "afterclass">("class");
  // Quiet lesson switcher popover
  const [pickerOpen, setPickerOpen] = useState<boolean>(false);

  // Math live params
  const mathLesson = useMemo(
    () => LIVING_EQUATION_LESSONS.find((m) => m.id === mathId) ?? LIVING_EQUATION_LESSONS[0],
    [mathId],
  );
  const mathSeminar = useMemo(() => fallbackEquationSeminar(mathLesson), [mathLesson]);
  const docLesson = useMemo(
    () => docLessons.find((d) => d.id === docId) ?? docLessons[0],
    [docLessons, docId],
  );

  const [params, setParams] = useState<Record<string, number>>(() => defaultParamsFor(mathLesson));
  const [referenceParams, setReferenceParams] = useState<Record<string, number>>(() => defaultParamsFor(mathLesson));
  const [probeX, setProbeX] = useState<number>(mathLesson.defaultProbeX);

  // Voice narration (native lore-voice + browser fallback) & optional hands-free auto-lecture
  const [voiceEnabled, setVoiceEnabled] = useState<boolean>(() => {
    try {
      const saved = window.localStorage.getItem("lcourse.lecture.voice.v1");
      return saved === null ? true : saved === "1";
    } catch {
      return true;
    }
  });
  const [autoAdvance, setAutoAdvance] = useState<boolean>(false);
  const [isSpeaking, setIsSpeaking] = useState<boolean>(false);
  const autoAdvanceTimerRef = useRef<number | null>(null);

  // Voice & Raise-Hand Q&A state (inside Bottom-Right Professor Zone)
  const [askOpen, setAskOpen] = useState<boolean>(false);
  const [micListening, setMicListening] = useState<boolean>(false);
  const [askInput, setAskInput] = useState<string>("");
  const [askPending, setAskPending] = useState<boolean>(false);
  const [liveAnswer, setLiveAnswer] = useState<{ question: string; answer: string } | null>(null);
  const recognitionRef = useRef<BrowserSpeechRecognition | null>(null);
  const askAbortRef = useRef<AbortController | null>(null);
  const askDraftRef = useRef<string>("");
  const recordedBeatsRef = useRef<Set<string>>(new Set());
  const focusDocRef = useRef<{ doc: string; title: string; state: Record<string, string> } | null>(null);
  const lastFocusKeyRef = useRef<string>("");

  // Silent Background Auto-Notes (key points + student Q&A, persisted to Lore backend + localStorage)
  const [autoNotesByCourse, setAutoNotesByCourse] = useState<
    Record<string, { keyPoints: RecordedKeyPoint[]; qaHistory: RecordedQa[]; savedPath?: string }>
  >({});
  const [quizAnswers, setQuizAnswers] = useState<Record<string, number>>({});
  const [guessed, setGuessed] = useState<Record<string, number>>({});

  const lastTopicSeqRef = useRef<number>(topicRequest?.seq ?? 0);
  const blackboardFocusRef = useRef<HTMLDivElement | null>(null);

  // Load 24 real K8s & KubeRay pack lessons in background
  useEffect(() => {
    let alive = true;
    fetch("/api/lecture/pack-lessons")
      .then((r) => (r.ok ? r.json() : null))
      .then((payload) => {
        if (!alive || !payload) return;
        const loaded = parsePackLessonsPayload(payload);
        if (loaded.length === 0) return;
        const reviewPapers = BUILTIN_DOC_SEMINARS.filter((d) => d.packId === "review-paper");
        const merged = [...loaded, ...reviewPapers];
        setDocLessons(merged);
        if (initialTopicId?.startsWith("doc-") || initialTopicId?.startsWith("flow-")) {
          setDocId((cur) => (guest && cur === guest.id ? cur : resolveDocLessonId(initialTopicId, merged)));
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [initialTopicId]);

  const cancelQuestion = () => {
    const ctrl = askAbortRef.current;
    if (!ctrl) return;
    askAbortRef.current = null;
    ctrl.abort();
    setAskPending(false);
    setLiveAnswer(null);
    if (askDraftRef.current) {
      setAskInput((cur) => (cur.trim() ? cur : askDraftRef.current));
    }
  };

  useEffect(() => () => {
    askAbortRef.current?.abort();
    askAbortRef.current = null;
  }, []);

  const switchToTopic = (nextTopicId: string) => {
    askAbortRef.current?.abort();
    askAbortRef.current = null;
    setAskPending(false);
    const nextKind = resolveKind(nextTopicId);
    setCourseKind(nextKind);
    setPhase("class");
    setCueIdx(0);
    setLiveAnswer(null);
    setAskOpen(false);
    setPickerOpen(false);
    if (nextKind === "doc") {
      setDocId(resolveDocLessonId(nextTopicId, docLessons));
    } else {
      const m = LIVING_EQUATION_LESSONS.find((x) => x.id === nextTopicId) ?? LIVING_EQUATION_LESSONS[0];
      setMathId(m.id);
      const d = defaultParamsFor(m);
      setParams(d);
      setReferenceParams(d);
      setProbeX(m.defaultProbeX);
    }
  };

  // Honor external 3D professor clicks WITHOUT resetting state on simple 3D <-> Board toggle
  useEffect(() => {
    if (!topicRequest || topicRequest.seq === lastTopicSeqRef.current) return;
    lastTopicSeqRef.current = topicRequest.seq;
    if (topicRequest.topicId) {
      switchToTopic(topicRequest.topicId);
    }
  }, [topicRequest, docLessons]);

  // Build linear one-line-at-a-time lecture cues (each spoken sentence = 1 calm step!)
  const cues: LectureCue[] = useMemo(() => {
    const asks = (courseKind === "doc" ? docLesson.predictions : undefined) ?? PREDICTIONS[lectureKey(courseKind === "doc" ? docLesson.id : mathLesson.id)] ?? {};
    // the guess stays on the part before, so the answer is not on the board yet
    const ask = (out: LectureCue[], bIdx: number) => {
      const before = out[out.length - 1];
      if (asks[bIdx] && before) out.push({ ...before, id: `ask-${asks[bIdx].id}`, spokenLine: "先猜猜看，猜完再往下聽。", predict: asks[bIdx], interactiveParamKey: undefined, challengePrompt: undefined, challengeCheck: undefined });
    };
    if (courseKind === "doc") {
      const out: LectureCue[] = [];
      docLesson.beats.forEach((bt, bIdx) => {
        ask(out, bIdx);
        const lines = splitSpokenLines(bt.professorVoice);
        const beatTakeaway = bt.takeaway ?? bt.causalBridge;
        lines.forEach((spokenLine, lIdx) => {
          out.push({
            id: `${bt.id}-l${lIdx}`,
            beatIdx: bIdx,
            lineInBeat: lIdx,
            stageTag: bt.nodeKind,
            heading: cleanMonitorHeader(bt.monitorTitle),
            takeaway: beatTakeaway,
            spokenLine,
            // First sentence spotlights the whole paragraph; follow-up sentences subtly emphasize key lines WITHOUT blurring middle lines!
            focusScope: lIdx === 0 || bt.highlightLines.length === 0 ? "wide" : "tight",
            focusStepIdx: bIdx,
          });
        });
      });
      return out;
    }

    const out: LectureCue[] = [];
    mathSeminar.beats.forEach((bt, bIdx) => {
      ask(out, bIdx);
      const lines = splitSpokenLines(bt.professorVoice);
      const stepIdxClamped = Math.min(mathLesson.steps.length - 1, Math.max(0, bt.focusStepIdx));
      const beatTakeaway =
        bt.takeaway ||
        bt.algebraNote ||
        bt.originNote ||
        mathLesson.steps[stepIdxClamped]?.chalkNote ||
        bt.heading;

      lines.forEach((spokenLine, lIdx) => {
        const isLastLineOfBeat = lIdx === lines.length - 1;
        const hasChallenge = Boolean(bt.challenge && isLastLineOfBeat);
        // Before the professor actually introduces Step 1 / e(t) in Beat 0, show conceptual intro card (-1) instead of spoiling Step 1!
        const isConceptIntroLine =
          bIdx === 0 &&
          Boolean(bt.conceptIntro) &&
          !spokenLine.includes("e(t)") &&
          !spokenLine.includes("第一步");

        const challengeParamKey = hasChallenge
          ? mathLesson.animateParamKey || mathLesson.params[0]?.key
          : undefined;
        out.push({
          id: `${bt.id}-l${lIdx}`,
          beatIdx: bIdx,
          lineInBeat: lIdx,
          stageTag: bt.stageTag,
          heading: bt.heading,
          takeaway: beatTakeaway,
          spokenLine,
          focusScope: isConceptIntroLine ? "wide" : lIdx === 0 ? "wide" : "tight",
          focusStepIdx: isConceptIntroLine ? -1 : stepIdxClamped,
          interactiveParamKey: challengeParamKey,
          challengePrompt: hasChallenge ? bt.challenge?.prompt : undefined,
          challengePassFeedback: hasChallenge ? bt.challenge?.passFeedback : undefined,
          challengePassProfessorVoice: hasChallenge ? bt.challenge?.passProfessorVoice : undefined,
          challengeCheck: hasChallenge ? bt.challenge?.check : undefined,
          suggestedPlotMode: "value",
        });
      });
    });
    return out;
  }, [courseKind, docLesson, mathSeminar, mathLesson]);

  const safeCueIdx = Math.min(cueIdx, Math.max(0, cues.length - 1));
  const activeCue = cues[safeCueIdx] ?? cues[0];
  const isLastCue = safeCueIdx >= cues.length - 1;

  const predict = activeCue?.predict;
  const predictOpen = Boolean(predict && guessed[predict.id] === undefined);

  const activeCourseId = courseKind === "doc" ? docLesson.id : mathLesson.id;
  const activeCourseTitle = courseKind === "doc" ? docLesson.title : mathLesson.title;
  const activeProf =
    courseKind === "doc"
      ? professorForName(docLesson.lecturer)
      : professorForName(mathSeminar.professorName);

  // Sync 3D Lecture Hall physical wall boards & active professor
  useEffect(() => {
    if (!onActiveLectureChange || !activeCue) return;
    onActiveLectureChange({
      topicId: activeCourseId,
      professorId: activeProf.id,
      title: activeCourseTitle,
      subtitle: activeCue.heading,
      mode: courseKind,
    });
  }, [activeCourseId, activeProf.id, activeCourseTitle, activeCue, courseKind, onActiveLectureChange]);

  // Smoothly scroll the circled chalkboard spotlight into center view whenever cue advances
  useEffect(() => {
    if (!visible || phase !== "class") return;
    blackboardFocusRef.current?.scrollIntoView({ behavior: "smooth", block: "center" });
  }, [safeCueIdx, visible, phase, activeCourseId]);

  // Silent background auto-note recorder (ZERO distraction during class!)
  const recordNoteSilently = (opts: { keyPoint?: RecordedKeyPoint; qa?: RecordedQa }) => {
    setAutoNotesByCourse((prev) => {
      const cur = prev[activeCourseId] ?? { keyPoints: [], qaHistory: [] };
      const nextKps = opts.keyPoint
        ? cur.keyPoints.some((x) => x.id === opts.keyPoint!.id)
          ? cur.keyPoints
          : [...cur.keyPoints, opts.keyPoint]
        : cur.keyPoints;
      const nextQa = opts.qa
        ? cur.qaHistory.some((x) => x.question === opts.qa!.question)
          ? cur.qaHistory
          : [...cur.qaHistory, opts.qa]
        : cur.qaHistory;
      return { ...prev, [activeCourseId]: { ...cur, keyPoints: nextKps, qaHistory: nextQa } };
    });

    void fetch("/api/lecture/notes/record", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        courseId: activeCourseId,
        courseTitle: activeCourseTitle,
        lecturer: activeProf.name,
        keyPoint: opts.keyPoint,
        qa: opts.qa,
      }),
    })
      .then((r) => (r.ok ? r.json() : null))
      .then((data: { markdownRelPath?: string } | null) => {
        if (!data?.markdownRelPath) return;
        setAutoNotesByCourse((prev) => {
          const cur = prev[activeCourseId] ?? { keyPoints: [], qaHistory: [] };
          return { ...prev, [activeCourseId]: { ...cur, savedPath: data.markdownRelPath } };
        });
      })
      .catch(() => {});
  };

  // Automatically log each visited beat's DISTILLED TAKEAWAY (never conversational filler!) into background notes
  useEffect(() => {
    if (!visible || !activeCue?.takeaway || phase !== "class") return;
    const beatKey = `${activeCourseId}-beat-${activeCue.beatIdx}`;
    if (recordedBeatsRef.current.has(beatKey)) return;
    recordedBeatsRef.current.add(beatKey);
    recordNoteSilently({
      keyPoint: {
        id: beatKey,
        heading: activeCue.heading,
        summary: activeCue.takeaway,
      },
    });
  }, [visible, activeCourseId, activeCue?.beatIdx, phase]);

  // Keyboard Space / ArrowRight / ArrowLeft pacing (when not typing in Q&A input)
  useEffect(() => {
    if (!visible || phase !== "class") return;
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat) return;
      if (e.code === "Escape" && askPending) {
        e.preventDefault();
        cancelQuestion();
        return;
      }
      if (e.target instanceof HTMLElement && e.target.closest("input,textarea,select")) return;
      if (e.code === "Space" || e.code === "ArrowRight") {
        e.preventDefault();
        if (document.activeElement instanceof HTMLElement && document.activeElement.tagName === "BUTTON") {
          document.activeElement.blur();
        }
        // a guess is made or skipped on purpose, never by the pacing key
        if (!predictOpen) handleAdvance();
      } else if (e.code === "ArrowLeft") {
        e.preventDefault();
        setLiveAnswer(null);
        setCueIdx((i) => Math.max(0, i - 1));
      } else if (e.code === "Escape" && pickerOpen) {
        setPickerOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [visible, phase, safeCueIdx, cues.length, pickerOpen, activeCourseId, onCompleteCourse, predictOpen, askPending]);

  // Ask Professor (via Mic speech-to-text OR keyboard) -> also silently records into auto-notes for post-class exam!
  const submitQuestion = async (rawQ: string) => {
    const q = rawQ.trim();
    if (!q || askAbortRef.current) return;
    const ctrl = new AbortController();
    askAbortRef.current = ctrl;
    askDraftRef.current = q;
    setAskPending(true);
    setAskInput("");
    setLiveAnswer({ question: q, answer: "思考中…" });

    let answer = "";
    try {
      const res = await fetch("/api/lecture/ask", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        signal: ctrl.signal,
        body: JSON.stringify({
          lecturerName: activeProf.name,
          lecturerTitle: activeProf.title,
          courseTitle: activeCourseTitle,
          sectionHeading: activeCue?.heading ?? "",
          beatText: activeCue?.spokenLine ?? "",
          currentDocLines:
            courseKind === "doc" ? (docLesson.beats[activeCue?.beatIdx ?? 0]?.monitorCode ?? "") : "",
          currentEquationTex:
            courseKind === "math" ? (mathLesson.steps[activeCue?.focusStepIdx ?? 0]?.tex ?? "") : "",
          question: q,
        }),
      });
      if (res.ok) {
        const data = (await res.json()) as { answer?: string };
        if (data?.answer) answer = data.answer;
      }
    } catch {
      if (ctrl.signal.aborted) return;
      // no answer: said below
    } finally {
      if (askAbortRef.current === ctrl) {
        askAbortRef.current = null;
        setAskPending(false);
      }
    }
    if (ctrl.signal.aborted) return;
    // his question stays in the field, and nothing goes into the notes
    if (!answer) {
      setAskInput(q);
      setLiveAnswer({ question: q, answer: "這題沒有收到回答，請再送出一次。" });
      return;
    }

    setLiveAnswer({ question: q, answer });
    recordNoteSilently({
      qa: { question: q, answer, concept: activeCue?.heading ?? activeCourseTitle },
    });
  };

  // L-Echo is the assistant in class: register once on mount so advancing cues never fires a
  // spurious empty cleanup focus POST (CRS-04).
  useEffect(() => {
    const focus = (window as unknown as { LoreFocus?: { set(o: object): void; now(): void } }).LoreFocus;
    if (!focus) return;
    focus.set({ doc: () => focusDocRef.current });
    return () => {
      focusDocRef.current = null;
      lastFocusKeyRef.current = "";
      focus.set({ doc: () => null });
      focus.now();
    };
  }, []);

  useEffect(() => {
    const focus = (window as unknown as { LoreFocus?: { set(o: object): void; now(): void } }).LoreFocus;
    if (!focus) return;
    const board =
      courseKind === "doc"
        ? (docLesson.beats[activeCue?.beatIdx ?? 0]?.monitorCode ?? "")
        : (mathLesson.steps[activeCue?.focusStepIdx ?? 0]?.tex ?? "");
    const nextDoc = visible
      ? {
          doc: activeCourseId,
          title: activeCourseTitle,
          state: {
            scene: "lecture",
            facility: "digital-lecture-hall",
            course: activeCourseTitle,
            lesson: activeCourseId,
            section: activeCue?.heading ?? "",
            step: activeCue?.id ?? "",
            objective: activeCue?.takeaway ?? activeCue?.heading ?? "",
            said: activeCue?.spokenLine ?? "",
            board,
          },
        }
      : null;
    const nextKey = nextDoc ? `${nextDoc.doc}|${activeCue?.id ?? ""}|${nextDoc.state.said}` : "";
    focusDocRef.current = nextDoc;
    if (nextKey === lastFocusKeyRef.current) return;
    lastFocusKeyRef.current = nextKey;
    focus.now();
  }, [visible, activeCourseId, activeCourseTitle, activeCue?.id, activeCue?.beatIdx, activeCue?.focusStepIdx, activeCue?.heading, activeCue?.spokenLine, courseKind, docLesson, mathLesson]);

  const handleToggleMic = () => {
    if (micListening) {
      recognitionRef.current?.stop();
      setMicListening(false);
      return;
    }
    setAskOpen(true);
    const Ctor = getSpeechRecognitionCtor();
    if (!Ctor) return;
    try {
      const rec = new Ctor();
      rec.lang = "zh-TW";
      rec.interimResults = false;
      rec.maxAlternatives = 1;
      rec.onresult = (ev) => {
        const transcript = ev.results?.[0]?.[0]?.transcript ?? "";
        if (transcript.trim()) {
          void submitQuestion(transcript);
        }
      };
      rec.onerror = () => setMicListening(false);
      rec.onend = () => setMicListening(false);
      recognitionRef.current = rec;
      setMicListening(true);
      rec.start();
    } catch {
      setMicListening(false);
    }
  };

  // Current math readouts & single interactive challenge parameter (ONLY shown when professor calls for it!)
  const mathReadouts = useMemo(
    () => mathLesson.readoutFn(probeX, params),
    [mathLesson, probeX, params],
  );
  const activeParamDef = useMemo(() => {
    if (courseKind !== "math" || !activeCue?.interactiveParamKey) return null;
    return mathLesson.params.find((p) => p.key === activeCue.interactiveParamKey) ?? null;
  }, [courseKind, activeCue, mathLesson.params]);
  const activeParamSym = useMemo(
    () => (activeParamDef ? mathLesson.symbols.find((s) => s.id === activeParamDef.symbolId) ?? null : null),
    [activeParamDef, mathLesson.symbols],
  );
  const paramsDiverged = useMemo(
    () =>
      mathLesson.params.some(
        (pd) => Math.abs((params[pd.key] ?? pd.defaultValue) - (referenceParams[pd.key] ?? pd.defaultValue)) > 1e-5,
      ),
    [mathLesson.params, params, referenceParams],
  );
  const challengeSolved = Boolean(activeCue?.challengeCheck?.(params));

  // Build post-class adaptive quiz: student's OWN asked questions first + ONLY quizzes matching visited progress!
  const courseNotes = autoNotesByCourse[activeCourseId] ?? { keyPoints: [], qaHistory: [] };
  const maxVisitedBeatIdx = activeCue?.beatIdx ?? 0;
  const afterClassQuizzes: Array<SeminarQuizItem & { fromUserQa?: boolean }> = useMemo(() => {
    // what was already guessed in class is not asked a second time
    const guessedIds = new Set(Object.values(docLesson.predictions ?? {}).map((p) => p.id));
    const allBase = courseKind === "doc" ? docLesson.quizzes.filter((q) => !guessedIds.has(q.id)) : mathSeminar.quizzes;
    const progressEligible = allBase.filter(
      (q) => q.minBeatIdx === undefined || q.minBeatIdx <= maxVisitedBeatIdx,
    );
    const chosenBase = (progressEligible.length > 0 ? progressEligible : allBase.slice(0, 1)).slice(0, 2);
    const qaGenerated: Array<SeminarQuizItem & { fromUserQa?: boolean }> = courseNotes.qaHistory
      .slice(-2)
      .reverse()
      .flatMap((qa, i) => buildAdaptiveQaQuiz(qa, activeCourseId, i) ?? []);
    return [...qaGenerated, ...chosenBase];
  }, [courseKind, docLesson, mathSeminar.quizzes, courseNotes.qaHistory, activeCourseId, maxVisitedBeatIdx]);

  // Progressive blackboard visibility for BOTH math steps AND document sections!
  // Unreached document beats NEVER appear early (progressive disclosure).
  const revealedDocBeats = useMemo(() => {
    if (!activeCue) return 1;
    let maxIdx = 0;
    for (let i = 0; i <= safeCueIdx && i < cues.length; i++) {
      maxIdx = Math.max(maxIdx, cues[i].beatIdx);
    }
    return Math.min(docLesson.beats.length, maxIdx + 1);
  }, [activeCue, safeCueIdx, cues, docLesson.beats.length]);

  const activePedagogyBeat = useMemo(() => {
    if (!activeCue) return null;
    const bt = courseKind === "doc" ? docLesson.beats[activeCue.beatIdx] : undefined;
    const kws = bt?.introduces?.length ? bt.introduces : [activeCue.heading];
    const conciseSummary =
      courseKind === "doc" && bt?.causalBridge
        ? bt.causalBridge
        : activeCue.takeaway;
    return buildPedagogyBeatForCue(
      activeCue.beatIdx,
      activeCue.heading,
      conciseSummary,
      kws,
      bt?.movePrimary,
    );
  }, [activeCue, courseKind, docLesson.beats]);

  // Progressive blackboard visibility for math steps (0 during conceptual pre-formula intro!)
  const revealedMathSteps = useMemo(() => {
    if (!activeCue) return 0;
    let maxIdx = -1;
    for (let i = 0; i <= safeCueIdx && i < cues.length; i++) {
      maxIdx = Math.max(maxIdx, cues[i].focusStepIdx);
    }
    return maxIdx < 0 ? 0 : Math.min(mathLesson.steps.length, maxIdx + 1);
  }, [activeCue, safeCueIdx, cues, mathLesson.steps.length]);

  const isConceptIntro = courseKind === "math" && activeCue?.focusStepIdx === -1 && Boolean(mathSeminar.beats[0]?.conceptIntro);

  // Slider percentage for crisp high-contrast track fill
  const activeParamPct = useMemo(() => {
    if (!activeParamDef) return 50;
    const val = params[activeParamDef.key] ?? activeParamDef.defaultValue;
    return Math.max(0, Math.min(100, ((val - activeParamDef.min) / Math.max(1e-6, activeParamDef.max - activeParamDef.min)) * 100));
  }, [activeParamDef, params]);

  // Reactive professor spoken line citing the student's actual tuned numbers!
  const displayedProfessorLine = useMemo(() => {
    if (challengeSolved && activeParamDef) {
      const tunedVal = (params[activeParamDef.key] ?? activeParamDef.defaultValue).toFixed(
        activeParamDef.step >= 1 ? 0 : 1,
      );
      if (mathLesson.id === "math-robotics-pid" && mathReadouts[0]) {
        return `成功了！${mathReadouts[0].label}降到 ${mathReadouts[0].value}。你把 K_d 調到 ${tunedVal}，阻尼吃掉多餘動能，手臂穩穩貼近目標線。`;
      }
      return activeCue?.challengePassProfessorVoice ?? "成功了！上方曲線已達到目標收斂狀態。";
    }
    return activeCue?.spokenLine ?? "";
  }, [challengeSolved, activeParamDef, params, mathLesson.id, mathReadouts, activeCue]);

  const answeredQuizCount = useMemo(
    () => Object.keys(quizAnswers).filter((id) => afterClassQuizzes.some((q) => q.id === id)).length,
    [quizAnswers, afterClassQuizzes],
  );
  const allQuizzesAnswered = answeredQuizCount >= afterClassQuizzes.length;
  const firstUnansweredQuizId = useMemo(
    () => afterClassQuizzes.find((q) => typeof quizAnswers[q.id] !== "number")?.id ?? null,
    [afterClassQuizzes, quizAnswers],
  );

  // Persist voice preference and observe real speaking state
  useEffect(() => {
    try {
      window.localStorage.setItem("lcourse.lecture.voice.v1", voiceEnabled ? "1" : "0");
    } catch {
      // ignore storage failure
    }
    if (!voiceEnabled) loreVoice.stop();
  }, [voiceEnabled]);

  useEffect(() => {
    return loreVoice.onSpeakingChange(setIsSpeaking);
  }, []);

  // Speak professor's current line (or live Q&A reply) automatically whenever voice narration is enabled
  useEffect(() => {
    if (autoAdvanceTimerRef.current !== null) {
      window.clearTimeout(autoAdvanceTimerRef.current);
      autoAdvanceTimerRef.current = null;
    }
    if (!visible || phase !== "class" || !voiceEnabled || micListening) {
      loreVoice.stop();
      return;
    }
    const textToSpeak = liveAnswer
      ? liveAnswer.answer === "思考中…"
        ? ""
        : liveAnswer.answer
      : displayedProfessorLine;
    if (!textToSpeak) return;

    void loreVoice.speak(textToSpeak, activeProf.id, {
      onEnd: () => {
        if (!liveAnswer && autoAdvance && safeCueIdx < cues.length - 1) {
          autoAdvanceTimerRef.current = window.setTimeout(() => {
            setCueIdx((i) => Math.min(cues.length - 1, i + 1));
          }, 750);
        }
      },
    });
    return () => {
      if (autoAdvanceTimerRef.current !== null) {
        window.clearTimeout(autoAdvanceTimerRef.current);
        autoAdvanceTimerRef.current = null;
      }
    };
  }, [
    visible,
    phase,
    voiceEnabled,
    micListening,
    liveAnswer,
    displayedProfessorLine,
    activeProf.id,
    autoAdvance,
    safeCueIdx,
    cues.length,
  ]);

  useEffect(() => () => loreVoice.stop(), []);

  const teachPoints = docLesson.keyPoints && courseKind === "doc" ? docLesson.keyPoints.slice(0, 5)
    : pointsOf((courseKind === "doc" ? docLesson.beats.map((b) => ({ heading: cleanMonitorHeader(b.monitorTitle), summary: b.takeaway ?? b.causalBridge }))
      : mathSeminar.beats.map((b) => ({ heading: b.heading, summary: b.takeaway ?? "" }))).filter((k) => k.summary));
  const handleAdvance = () => {
    setLiveAnswer(null);
    if (!isLastCue) setCueIdx((i) => Math.min(cues.length - 1, i + 1));
    else {
      onCompleteCourse?.(activeCourseId, courseKind === "doc" ? docLesson : null);
      setPhase("afterclass");
    }
  };

  const handleOpenV2Lesson = (lesson: LessonV2Content) => {
    const sem = lessonV2ToSeminar(lesson, activeProf);
    setV2Guest(sem);
    setCourseKind("doc");
    setDocId(sem.id);
    setPhase("class");
    setCueIdx(0);
    setPedagogyOpen(true);
    setLiveAnswer(null);
  };

  return (
    <main className="zen-classroom" aria-label="數位講堂上課畫面">
      {/* Whisper-quiet hairline top bar — explicit affordance, clear verb labels, ZERO duplicate exits! */}
      <header className="zen-topbar">
        <div className="zen-topbar-left">
          {phase === "class" ? (
            <>
              <button type="button" className="zen-top-btn" onClick={onReturnToBay}>
                ← {returnLabel}
              </button>
              <div className="zen-course-picker-wrap">
                <button
                  type="button"
                  className="zen-course-title-btn"
                  aria-expanded={pickerOpen}
                  onClick={() => setPickerOpen((v) => !v)}
                >
                  <span>{activeCourseTitle}</span>
                  <span className="zen-caret" aria-hidden="true">▾</span>
                </button>
                {pickerOpen && (
                  <div className="zen-course-menu" role="menu" aria-label="切換課程">
                    <div className="zen-menu-group">方程式與原理推導</div>
                    {LIVING_EQUATION_LESSONS.map((m) => (
                      <button
                        key={m.id}
                        type="button"
                        role="menuitem"
                        className={`zen-menu-item${courseKind === "math" && mathId === m.id ? " active" : ""}`}
                        onClick={() => switchToTopic(m.id)}
                      >
                        {m.shortTitle}
                      </button>
                    ))}
                    <div className="zen-menu-group">原典文獻與論文精讀</div>
                    {docLessons.map((d) => (
                      <button
                        key={d.id}
                        type="button"
                        role="menuitem"
                        className={`zen-menu-item${courseKind === "doc" && docId === d.id ? " active" : ""}`}
                        onClick={() => switchToTopic(d.id)}
                      >
                        {d.shortTitle}
                      </button>
                    ))}
                  </div>
                )}
              </div>
            </>
          ) : (
            <div className="zen-after-crumb">
              <span className="zen-after-crumb-tag">課後複習</span>
              <span className="zen-dot-sep" aria-hidden="true">·</span>
              <strong className="zen-after-crumb-title">{activeCourseTitle}</strong>
            </div>
          )}
        </div>

        <div className="zen-topbar-right">
          {phase === "class" && (
            <>
              <button
                type="button"
                className={`zen-top-btn zen-voice-btn${voiceEnabled ? " is-on" : ""}`}
                aria-pressed={voiceEnabled}
                onClick={() => setVoiceEnabled((v) => !v)}
              >
                {voiceEnabled ? "語音：開" : "語音：關"}
              </button>
              {activePedagogyBeat && (
                <button
                  type="button"
                  className={`zen-top-btn${pedagogyOpen ? " is-on" : ""}`}
                  aria-pressed={pedagogyOpen}
                  onClick={() => setPedagogyOpen((v) => !v)}
                >
                  {pedagogyOpen ? "切回圖解" : "建構演練"}
                </button>
              )}
              <button
                type="button"
                className={`zen-top-btn${tocOpen ? " is-on" : ""}`}
                aria-pressed={tocOpen}
                onClick={() => setTocOpen((v) => !v)}
              >
                總目錄
              </button>
              {safeCueIdx > 0 && !isLastCue && (
                <button
                  type="button"
                  className="zen-top-btn"
                  onClick={() => setPhase("afterclass")}
                >
                  課後複習
                </button>
              )}
            </>
          )}
          {onToggleTheme && (
            <button type="button" className="zen-top-btn" onClick={onToggleTheme}>
              {darkMode ? "淺色" : "深色"}
            </button>
          )}
        </div>
      </header>

      {/* ==================== IN-CLASS GOLDEN RATIO 3-ZONE STAGE ==================== */}
      {phase === "class" && activeCue && (
        <section className="zen-golden-stage" aria-label="黃金比例三區課堂">
          {/* ZONE 1 (LEFT GOLDEN SQUARE ~61.8% width × 100% height): PURE CHALKBOARD WITH KEYNOTE SPOTLIGHT */}
          <div
            className={`zen-blackboard-square${courseKind === "doc" ? " is-doc-board" : ""}${
              courseKind === "doc" && revealedDocBeats <= 1 ? " is-single-beat" : ""
            }`}
            style={{ "--spot-accent": activeProf.accentHex } as React.CSSProperties}
            aria-label="主黑板"
          >
            {courseKind === "doc" ? (
              <div className="zen-doc-manuscript">
                <div className="zen-board-eyebrow">
                  <span>黑板講義</span>
                  <span className="zen-dot-sep" aria-hidden="true">·</span>
                  <span>第 {safeCueIdx + 1} / {cues.length} 句</span>
                  {docLesson.preprint && <span className="zen-origin-tag">預印本</span>}
                  {docLesson.abstractOnly && <span className="zen-origin-tag">只讀到摘要</span>}
                  <button
                    type="button"
                    className="zen-blur-toggle"
                    aria-pressed={spotlightBlurOn}
                    onClick={() => setSpotlightBlurOn((v) => !v)}
                  >
                    {spotlightBlurOn ? "關閉聚光模糊" : "開啟聚光模糊"}
                  </button>
                </div>
                {!voiceEnabled && (
                  <p className="zen-spotlight-why" role="note">
                    {docLesson.beats[activeCue.beatIdx]?.whyReadFirsthand ||
                      `為何值得親讀：這段點出「${activeCue.heading}」的關鍵動機與邊界條件，逐行對照最不容易誤解。`}
                  </p>
                )}
                {docLesson.beats.slice(0, revealedDocBeats).map((bt, bIdx) => {
                  const isActiveBeat = bIdx === activeCue.beatIdx;
                  const rawLines = bt.monitorCode.split("\n");
                  const isTight =
                    isActiveBeat &&
                    activeCue.focusScope === "tight" &&
                    bt.highlightLines.length > 0 &&
                    bt.highlightLines.length < rawLines.length;
                  const dimCls = isActiveBeat
                    ? " is-circled-wide"
                    : spotlightBlurOn
                      ? " is-blurred"
                      : " is-blur-off";
                  return (
                    <article
                      key={bt.id}
                      ref={isActiveBeat ? blackboardFocusRef : undefined}
                      className={`zen-doc-section${dimCls}`}
                      onClick={() => {
                        if (!isActiveBeat && spotlightBlurOn) {
                          setSpotlightBlurOn(false);
                        }
                        const firstCue = cues.findIndex((c) => c.beatIdx === bIdx);
                        if (firstCue >= 0) {
                          setCueIdx(firstCue);
                          setLiveAnswer(null);
                        }
                      }}
                    >
                      <div className="zen-section-heading">
                        <span className="zen-section-idx">{String(bIdx + 1).padStart(2, "0")}</span>
                        <span>{cleanMonitorHeader(bt.monitorTitle)}</span>
                      </div>
                      <div className="zen-manuscript-lines">
                        {rawLines.map((lineText, lIdx) => {
                          const parsed = parseBoardLine(lineText);
                          if (!parsed) return null;
                          const lineNo = lIdx + 1;
                          const isHiLine = bt.highlightLines.includes(lineNo);
                          const lineCls = !isActiveBeat
                            ? ""
                            : isTight
                              ? isHiLine
                                ? " is-line-focus"
                                : " is-line-soft"
                              : isHiLine
                                ? " is-line-accent"
                                : "";
                          return (
                            <div key={lineNo} className={`zen-manuscript-row is-kind-${parsed.kind}${lineCls}`}>
                              {parsed.kind === "note" && <span className="zen-note-bullet" aria-hidden="true">•</span>}
                              {parsed.kind === "code" ? (
                                <code className="zen-line-text is-code">{parsed.text}</code>
                              ) : (
                                <span className={`zen-line-text is-${parsed.kind}`}>
                                  <RichMathText text={parsed.text} />
                                </span>
                              )}
                            </div>
                          );
                        })}
                      </div>
                      {isActiveBeat && bt.source !== undefined && <Source source={bt.source} />}
                    </article>
                  );
                })}
                {revealedDocBeats <= 1 && (
                  <aside className="zen-board-focus-foot" aria-label="本節聚焦脈絡">
                    <div className="zen-focus-foot-label">本節脈絡</div>
                    <p className="zen-focus-foot-text">
                      {docLesson.beats[activeCue.beatIdx]?.causalBridge || docLesson.summary}
                    </p>
                    {(docLesson.beats[activeCue.beatIdx]?.introduces?.length ?? 0) > 0 && (
                      <div className="zen-focus-foot-terms">
                        {docLesson.beats[activeCue.beatIdx].introduces.map((term) => (
                          <span key={term} className="zen-focus-term-pill">{term}</span>
                        ))}
                      </div>
                    )}
                  </aside>
                )}
              </div>
            ) : isConceptIntro && mathSeminar.beats[0]?.conceptIntro ? (
              <div className="zen-concept-card" ref={blackboardFocusRef}>
                <div className="zen-concept-eyebrow">{mathSeminar.beats[0].conceptIntro.eyebrow}</div>
                <h2 className="zen-concept-q">{mathSeminar.beats[0].conceptIntro.question}</h2>
                <div className="zen-concept-compare">
                  <div className="zen-concept-col">
                    <strong>{mathSeminar.beats[0].conceptIntro.leftTitle}</strong>
                    <p>{mathSeminar.beats[0].conceptIntro.leftDesc}</p>
                  </div>
                  <div className="zen-concept-col is-highlight">
                    <strong>{mathSeminar.beats[0].conceptIntro.rightTitle}</strong>
                    <p>{mathSeminar.beats[0].conceptIntro.rightDesc}</p>
                  </div>
                </div>
              </div>
            ) : (
              <div className="zen-equation-slate">
                {mathLesson.steps.map((rawSt, sIdx) => {
                  const isRevealed = sIdx < revealedMathSteps;
                  const isFocused = sIdx === activeCue.focusStepIdx;
                  const isTight = isFocused && activeCue.focusScope === "tight";
                  const beatMeta = mathSeminar.beats[activeCue.beatIdx];
                  const override =
                    isFocused && beatMeta?.progressiveStepOverride?.stepIdx === sIdx
                      ? beatMeta.progressiveStepOverride
                      : null;
                  const st = override
                    ? { ...rawSt, label: override.label, tex: override.tex, chalkNote: override.chalkNote }
                    : rawSt;

                  return (
                    <div
                      key={`${mathLesson.id}-eq-${sIdx}-${override ? "part" : "full"}`}
                      ref={isFocused ? blackboardFocusRef : undefined}
                      className={`zen-eq-block${
                        !isRevealed
                          ? " is-unreached"
                          : isFocused
                            ? isTight
                              ? " is-circled-tight"
                              : " is-circled-wide"
                            : " is-blurred"
                      }`}
                      onClick={() => {
                        if (!isRevealed) return;
                        const hitCue = cues.findIndex((c) => c.focusStepIdx === sIdx);
                        if (hitCue >= 0) {
                          setCueIdx(hitCue);
                          setLiveAnswer(null);
                        }
                      }}
                    >
                      <div className="zen-eq-label">{st.label}</div>
                      <div
                        className="zen-eq-formula"
                        dangerouslySetInnerHTML={{ __html: renderLatexHtml(st.tex, true, darkMode) }}
                      />
                      <p className="zen-eq-caption">
                        <RichMathText text={st.chalkNote} />
                      </p>
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {/* RIGHT GOLDEN COLUMN (~38.2% width): TOP 61.8% VISUAL AID + BOTTOM 38.2% PROFESSOR & Q&A */}
          <div className="zen-right-column">
            {/* ZONE 2 (TOP-RIGHT SECONDARY GOLDEN RECTANGLE): PURE LIVING VISUAL OR CONSTRUCTIVE DRILL */}
            <div className="zen-visual-zone" aria-label="輔助動態視覺">
              {predict ? (
                <PredictCard key={predict.id} predict={predict} answered={guessed[predict.id] !== undefined}
                  onAnswer={(closeness) => {
                    if (guessed[predict.id] !== undefined) return;
                    setGuessed((g) => ({ ...g, [predict.id]: closeness }));
                    onPredict?.(predict.id, closeness);
                  }} />
              ) : pedagogyOpen && activePedagogyBeat ? (
                <PedagogyStage
                  key={activePedagogyBeat.id}
                  beat={activePedagogyBeat}
                  takeaway={
                    courseKind === "doc" && docLesson.beats[activeCue.beatIdx]?.causalBridge
                      ? docLesson.beats[activeCue.beatIdx].causalBridge
                      : activeCue.takeaway
                  }
                  keywords={
                    courseKind === "doc" && docLesson.beats[activeCue.beatIdx]?.introduces?.length
                      ? docLesson.beats[activeCue.beatIdx].introduces
                      : [activeCue.heading]
                  }
                />
              ) : courseKind === "doc" ? (
                <div className="zen-visual-canvas-box">
                  <DocSchematicVisual
                    lesson={docLesson}
                    beatIdx={activeCue.beatIdx}
                    darkMode={darkMode}
                  />
                </div>
              ) : (
                <div className="zen-visual-canvas-box">
                  <LivingEquationCanvas
                    lesson={mathLesson}
                    params={params}
                    referenceParams={referenceParams}
                    showGhost={paramsDiverged}
                    probeX={probeX}
                    plotMode={activeCue.suggestedPlotMode ?? "value"}
                    darkMode={darkMode}
                    marbleDropSeed={0}
                    highlightOvershoot={false}
                    activeParamColor={darkMode ? (activeParamSym?.color ?? activeProf.accentHex) : "#1D4ED8"}
                    visible={visible && phase === "class"}
                    showProbe={!isConceptIntro}
                    onProbeXChange={setProbeX}
                  />
                </div>
              )}

              {/* Quiet contextual caption OR single sleek hands-on slider ONLY when professor invites it */}
              {!predict && <div className="zen-visual-footer">
                {courseKind === "math" && activeParamDef ? (
                  <div className="zen-single-lab">
                    <div className="zen-slider-row-head">
                      <span className="zen-slider-label">
                        <RichMathText text={activeParamDef.label} />
                      </span>
                      <span className={`zen-slider-val${challengeSolved ? " passed" : ""}`}>
                        {(params[activeParamDef.key] ?? activeParamDef.defaultValue).toFixed(
                          activeParamDef.step >= 1 ? 0 : 1,
                        )}
                      </span>
                    </div>
                    <input
                      id={`param-${activeParamDef.key}`}
                      type="range"
                      className={`zen-sleek-range${challengeSolved ? " passed" : ""}`}
                      style={{ "--pct": `${activeParamPct}%` } as React.CSSProperties}
                      min={activeParamDef.min}
                      max={activeParamDef.max}
                      step={activeParamDef.step}
                      value={params[activeParamDef.key] ?? activeParamDef.defaultValue}
                      onChange={(e) =>
                        setParams((prev) => ({ ...prev, [activeParamDef.key]: Number(e.target.value) }))
                      }
                    />
                    <div className={`zen-lab-cue${challengeSolved ? " passed" : ""}`}>
                      {challengeSolved ? (
                        <span>
                          ✓ {mathReadouts[0] ? `${mathReadouts[0].label} ${mathReadouts[0].value}` : ""}
                          {mathReadouts[1] ? ` · ${mathReadouts[1].label} ${mathReadouts[1].value}` : ""}
                          {` · ${activeCue.challengePassFeedback ?? "達成目標"}`}
                        </span>
                      ) : (
                        <RichMathText text={activeCue.challengePrompt ?? ""} />
                      )}
                    </div>
                  </div>
                ) : courseKind === "math" ? (
                  <p className="zen-visual-whisper">
                    {isConceptIntro
                      ? "目標虛線 q = 1.0（已正規化，代表目標 90°）· 觀察關節角度如何收斂"
                      : mathReadouts.map((r) => `${r.label} ${r.value}`).join(" · ")}
                  </p>
                ) : (
                  <p className="zen-visual-whisper">
                    {docLesson.beats[activeCue.beatIdx]?.causalBridge || activeCue.heading}
                  </p>
                )}
              </div>}
            </div>

            {/* ZONE 3 (BOTTOM-RIGHT COMPACT GOLDEN SQUARE): REAL 3D PROFESSOR + 1-LINE VOICE + EXPLICIT ASK */}
            <div className={`zen-professor-zone${askOpen ? " has-ask" : ""}`} aria-label="授課老師講台">
              <div className="zen-prof-head">
                <ProfessorPortrait3D
                  professorId={activeProf.id}
                  name={activeProf.name}
                  initials={activeProf.initials}
                  accentHex={activeProf.accentHex}
                  listening={micListening}
                  speaking={isSpeaking || (!liveAnswer && voiceEnabled)}
                />
                <div className="zen-prof-meta">
                  <strong className="zen-prof-name">{activeProf.name}</strong>
                  <span className="zen-prof-tag">
                    {localizeStageTag(activeCue.stageTag)}
                    {isSpeaking ? " · 語音講課中" : ""}
                  </span>
                </div>
                {voiceEnabled && !askOpen && (
                  <button
                    type="button"
                    className="zen-replay-btn"
                    title="重聽這一句"
                    onClick={() => {
                      const txt = liveAnswer ? liveAnswer.answer : displayedProfessorLine;
                      void loreVoice.speak(txt, activeProf.id);
                    }}
                  >
                    重聽
                  </button>
                )}
                <button
                  type="button"
                  className={`zen-mic-btn${micListening ? " listening" : ""}${askOpen ? " active" : ""}`}
                  aria-label="向教授語音或文字提問"
                  onClick={() => {
                    if (askOpen) {
                      cancelQuestion();
                      if (micListening) {
                        recognitionRef.current?.stop();
                        setMicListening(false);
                      }
                      setAskOpen(false);
                      setLiveAnswer(null);
                    } else {
                      setAskOpen(true);
                    }
                  }}
                >
                  {!askOpen && (
                    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                      <rect x="9" y="2" width="6" height="12" rx="3" />
                      <path d="M5 10a7 7 0 0 0 14 0" />
                      <line x1="12" y1="19" x2="12" y2="22" />
                    </svg>
                  )}
                  <span>{askOpen ? "收起提問" : "提問"}</span>
                </button>
              </div>

              {/* Spoken Dialogue Area: instant crisp 1-2 sentences, OR live answer (closing 提問 restores lecture!) */}
              <div className="zen-speech-stage">
                {liveAnswer ? (
                  <div className="zen-live-answer">
                    <div className="zen-asked-q">問：{liveAnswer.question}</div>
                    <p className="zen-spoken-line">
                      <RichMathText text={liveAnswer.answer} />
                    </p>
                  </div>
                ) : (
                  <p key={`${activeCue.id}-${challengeSolved ? "ok" : "go"}`} className="zen-spoken-line">
                    <RichMathText text={displayedProfessorLine} />
                  </p>
                )}
              </div>

              {/* Inline Voice / Text Ask Bar with explicit inline Mic button! */}
              {askOpen && (
                <form
                  className="zen-ask-inline-bar"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void submitQuestion(askInput);
                  }}
                >
                  <button
                    type="button"
                    className={`zen-ask-mic-inline${micListening ? " listening" : ""}`}
                    aria-label={micListening ? "停止語音收音" : "啟動麥克風語音提問"}
                    title={micListening ? "正在收音，點擊停止" : "點擊用麥克風說話"}
                    onClick={handleToggleMic}
                  >
                    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                      <rect x="9" y="2" width="6" height="12" rx="3" />
                      <path d="M5 10a7 7 0 0 0 14 0" />
                      <line x1="12" y1="19" x2="12" y2="22" />
                    </svg>
                  </button>
                  <input
                    type="text"
                    className="zen-ask-input"
                    placeholder={askPending ? "教授正在思考中…" : micListening ? "正在聆聽你的提問，說完自動送出…" : "輸入提問，或點左側麥克風說話…"}
                    value={askInput}
                    disabled={askPending}
                    onChange={(e) => setAskInput(e.target.value)}
                    autoFocus
                  />
                  {askPending ? (
                    <button type="button" className="zen-ask-send" onClick={cancelQuestion}>
                      取消
                    </button>
                  ) : (
                    <>
                      <button type="submit" className="zen-ask-send" disabled={!askInput.trim()}>
                        送出
                      </button>
                      <button
                        type="button"
                        className="zen-ask-echo"
                        title="開啟 L-Echo 助教討論這一段"
                        onClick={() => void invokeEcho({ function: "ask", prompt: askInput.trim() || undefined })}
                      >
                        問 Echo
                      </button>
                    </>
                  )}
                </form>
              )}

              {/* Quiet single-focus pacing footer: demote 繼續 when Q&A drawer is active! */}
              <div className="zen-pace-footer">
                {safeCueIdx > 0 ? (
                  <button
                    type="button"
                    className="zen-ghost-link"
                    onClick={() => {
                      setLiveAnswer(null);
                      setCueIdx((i) => Math.max(0, i - 1));
                    }}
                  >
                    ← 上一句
                  </button>
                ) : (
                  <span />
                )}
                <button
                  type="button"
                  className={askOpen || predictOpen ? "zen-top-btn" : "zen-next-btn"}
                  onClick={handleAdvance}
                >
                  {predictOpen ? "略過這題 →" : isLastCue ? "完成講課 · 課後複習 →" : "下一句（空白鍵）→"}
                </button>
              </div>
            </div>
          </div>
        </section>
      )}

      {/* ==================== POST-CLASS NOTES & ADAPTIVE EXAM (STATE-AWARE CTA, ZERO OVERFLOW!) ==================== */}
      {phase === "afterclass" && (
        <section className="zen-afterclass-stage" aria-label="課堂筆記與隨堂測驗">
          <div className="zen-afterclass-col">
            <div className="zen-after-head">
              <h2>課堂筆記</h2>
              <span className="zen-saved-badge">{courseNotes.keyPoints.length} 個重點</span>
            </div>
            <div className="zen-after-scroll">
              <NoteList points={courseNotes.keyPoints} asked={courseNotes.qaHistory} />
            </div>
            {courseNotes.savedPath && <div className="zen-note-foot-meta">筆記存在 {courseNotes.savedPath}</div>}
          </div>

          <div className="zen-afterclass-col">
            <div className="zen-after-head">
              <h2>隨堂測驗</h2>
              <span className="zen-saved-badge">
                已答 {answeredQuizCount} / {afterClassQuizzes.length} 題 · 依已學進度與提問出題
              </span>
            </div>
            <div className="zen-after-scroll">
              <div className="zen-quiz-list">
                {afterClassQuizzes.map((qz, idx) => {
                  const picked = quizAnswers[qz.id];
                  const answered = typeof picked === "number";
                  const isCorrect = answered && picked === qz.answer;
                  const isNextFocus = qz.id === firstUnansweredQuizId;
                  return (
                    <div
                      key={qz.id}
                      className={`zen-quiz-block${answered ? " is-answered" : ""}${isNextFocus ? " is-next-focus" : ""}`}
                    >
                      <div className="zen-quiz-q">
                        {qz.fromUserQa && <span className="zen-qa-origin-tag">出自你的提問</span>}
                        <strong>
                          {idx + 1}. <RichMathText text={qz.question} />
                        </strong>
                      </div>
                      <div className="zen-quiz-opts">
                        {qz.options.map((opt, oIdx) => {
                          const chosen = picked === oIdx;
                          const cls = !answered
                            ? ""
                            : oIdx === qz.answer
                              ? " correct"
                              : chosen
                                ? " wrong"
                                : "";
                          return (
                            <button
                              key={oIdx}
                              type="button"
                              className={`zen-quiz-opt${cls}`}
                              aria-pressed={chosen}
                              onClick={() => setQuizAnswers((prev) => ({ ...prev, [qz.id]: oIdx }))}
                            >
                              <span className="zen-opt-letter">{String.fromCharCode(65 + oIdx)}.</span>
                              <span className="zen-opt-body">
                                <RichMathText text={opt} />
                              </span>
                              {answered && oIdx === qz.answer && <span className="zen-opt-mark">✓</span>}
                            </button>
                          );
                        })}
                      </div>
                      {answered && (
                        <p className={`zen-quiz-explain${isCorrect ? " ok" : " retry"}`}>
                          <strong>{activeProf.name}：</strong>
                          <RichMathText text={qz.explanation} />
                        </p>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
            <div className="zen-after-actions">
              {!isLastCue ? (
                <>
                  <button type="button" className="zen-top-btn" onClick={onReturnToBay}>
                    暫時離開 · {returnLabel}
                  </button>
                  <button type="button" className="zen-next-btn" onClick={() => setPhase("class")}>
                    繼續上課（第 {safeCueIdx + 2} / {cues.length} 句）→
                  </button>
                </>
              ) : !allQuizzesAnswered ? (
                <>
                  <button type="button" className="zen-top-btn" onClick={() => setPhase("class")}>
                    ← 回到黑板
                  </button>
                  <button type="button" className="zen-top-btn" onClick={onReturnToBay}>
                    儲存進度並離開
                  </button>
                </>
              ) : (
                <>
                  <button type="button" className="zen-top-btn" onClick={() => setPhase("class")}>
                    ← 回到黑板
                  </button>
                  <button type="button" className="zen-next-btn" onClick={() => onTeach({ topicId: activeCourseId, title: activeCourseTitle, points: teachPoints })}>
                    講給 Echo 聽 →
                  </button>
                </>
              )}
            </div>
          </div>
        </section>
      )}
      {tocOpen && (
        <MasterTocPanel
          initialDomain={districtId}
          onClose={() => setTocOpen(false)}
          onOpenLesson={handleOpenV2Lesson}
        />
      )}
    </main>
  );
}

/** Where a passage comes from: a click opens the paper in L-Reader (or its page). */
function Source({ source }: { source: SourceRef | null }) {
  if (!source) return <p className="zen-source">教授補充</p>;
  const link = source.sha ? `lore-lr://paper/${source.sha}` : source.url;
  const label = `出處：${source.label}${source.page ? ` · 第 ${source.page} 頁` : ""}`;
  return link
    ? <button type="button" className="zen-source is-link" title={source.quote} onClick={(e) => { e.stopPropagation(); void openLink(link).catch(() => { if (source.url) void openLink(source.url); }); }}>{label} ↗</button>
    : <p className="zen-source" title={source.quote}>{label}</p>;
}
