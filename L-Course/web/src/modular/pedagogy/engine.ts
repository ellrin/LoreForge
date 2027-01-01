import type {
  AdaptiveScaffoldState,
  MoveCategory,
  MoveInteractionPayload,
  MoveMeta,
  PedagogyBeatSpec,
  PedagogyMoveId,
} from "./types";

/** All 14 constructive teaching moves powered by the 5 shared primitives (select/drag/fill/tune/speak). */
export const PEDAGOGY_MOVES: Record<PedagogyMoveId, MoveMeta> = {
  "keyword-decode": {
    id: "keyword-decode",
    labelZh: "關鍵詞解碼",
    primitive: "select",
    category: "explore",
    defaultFallback: "spotlight-reading",
    promptHintZh: "先辨識本段最核心的專有名詞與作用",
  },
  "variable-intro": {
    id: "variable-intro",
    labelZh: "認識變數",
    primitive: "select",
    category: "explore",
    defaultFallback: "living-equation-tune",
    promptHintZh: "對照符號、單位與物理意義",
  },
  "stepwise-derivation": {
    id: "stepwise-derivation",
    labelZh: "逐步理論推導",
    primitive: "fill",
    category: "read",
    defaultFallback: "faded-worked-example",
    promptHintZh: "每次只新增一行推導，補上關鍵轉折項",
  },
  "faded-worked-example": {
    id: "faded-worked-example",
    labelZh: "漸隱範例填空",
    primitive: "fill",
    category: "practice",
    defaultFallback: "causal-system-puzzle",
    promptHintZh: "依 I Do → We Do → You Do 逐步撤除提示",
  },
  "living-equation-tune": {
    id: "living-equation-tune",
    labelZh: "活公式調參",
    primitive: "tune",
    category: "practice",
    defaultFallback: "controlled-ab-experiment",
    promptHintZh: "拖動參數觀察曲線收斂與邊界變化",
  },
  "spotlight-reading": {
    id: "spotlight-reading",
    labelZh: "聚光跟著閱讀",
    primitive: "select",
    category: "read",
    defaultFallback: "keyword-decode",
    promptHintZh: "聚焦當前段落逐行精讀並抓出核心論點",
  },
  "predict-before-reveal": {
    id: "predict-before-reveal",
    labelZh: "先猜再看",
    primitive: "select",
    category: "explore",
    defaultFallback: "misconception-bug-hunt",
    promptHintZh: "揭曉答案前先做預測，暴露直覺落差",
  },
  "misconception-bug-hunt": {
    id: "misconception-bug-hunt",
    labelZh: "迷思捉錯",
    primitive: "select",
    category: "read",
    defaultFallback: "predict-before-reveal",
    promptHintZh: "抓出看似合理卻違反原理的說法",
  },
  "causal-system-puzzle": {
    id: "causal-system-puzzle",
    labelZh: "系統因果拼圖",
    primitive: "drag",
    category: "practice",
    defaultFallback: "faded-worked-example",
    promptHintZh: "把元件與狀態依真實因果順序排好",
  },
  "controlled-ab-experiment": {
    id: "controlled-ab-experiment",
    labelZh: "控制變因對照實驗",
    primitive: "tune",
    category: "practice",
    defaultFallback: "living-equation-tune",
    promptHintZh: "只調單一變因，對照基線與實驗組差異",
  },
  "architecture-tradeoff-debate": {
    id: "architecture-tradeoff-debate",
    labelZh: "架構權衡辯論",
    primitive: "speak",
    category: "express",
    defaultFallback: "feynman-teachback",
    promptHintZh: "說出兩種方案的適用邊界與取捨依據",
  },
  "fault-triage-triad": {
    id: "fault-triage-triad",
    labelZh: "故障排查三部曲",
    primitive: "drag",
    category: "practice",
    defaultFallback: "causal-system-puzzle",
    promptHintZh: "依「觀測訊號 → 定位根因 → 驗證修復」排定步驟",
  },
  "evolution-timeline": {
    id: "evolution-timeline",
    labelZh: "演化時間線",
    primitive: "drag",
    category: "explore",
    defaultFallback: "spotlight-reading",
    promptHintZh: "依「痛點出現 → 提出方案 → 暴露新極限」排序演化",
  },
  "feynman-teachback": {
    id: "feynman-teachback",
    labelZh: "費曼回授",
    primitive: "speak",
    category: "express",
    defaultFallback: "misconception-bug-hunt",
    promptHintZh: "用自己的話講給 Echo 聽，檢驗是否真懂",
  },
};

export const ALL_PEDAGOGY_MOVE_IDS: PedagogyMoveId[] = Object.keys(
  PEDAGOGY_MOVES,
) as PedagogyMoveId[];

/** Adaptive scaffolding state transition:
 * - 2 consecutive wrong -> automatically show worked example
 * - 2 consecutive right -> fade hints
 */
export function nextAdaptiveState(
  prev: AdaptiveScaffoldState,
  correct: boolean,
): AdaptiveScaffoldState {
  if (correct) {
    const correctStreak = prev.correctStreak + 1;
    return {
      wrongStreak: 0,
      correctStreak,
      showWorkedExample: false,
      hintsFaded: correctStreak >= 2,
    };
  }
  const wrongStreak = prev.wrongStreak + 1;
  return {
    wrongStreak,
    correctStreak: 0,
    showWorkedExample: wrongStreak >= 2,
    hintsFaded: false,
  };
}

/** Validate M3 rhythm rules for a sequence of beats inside one lesson. */
export function validateBeatRhythm(moves: PedagogyMoveId[]): {
  ok: boolean;
  reasons: string[];
} {
  const reasons: string[] = [];
  if (moves.length < 5 || moves.length > 7) {
    reasons.push(`段數需為 5–7 段（目前 ${moves.length}）`);
  }
  const distinct = new Set(moves).size;
  if (distinct < 4) {
    reasons.push(`至少需包含 4 種不同招式（目前 ${distinct}）`);
  }
  for (let i = 1; i < moves.length; i++) {
    if (moves[i] === moves[i - 1]) {
      reasons.push(`第 ${i} 與 ${i + 1} 段不可連續同招`);
      break;
    }
  }
  for (let i = 0; i <= moves.length - 3; i++) {
    const slice = moves.slice(i, i + 3);
    const hasPractice = slice.some(
      (id) => PEDAGOGY_MOVES[id]?.category === ("practice" as MoveCategory),
    );
    if (!hasPractice) {
      reasons.push(`第 ${i + 1}–${i + 3} 段缺少動手操作招式`);
      break;
    }
  }
  const spotlightCount = moves.filter((m) => m === "spotlight-reading").length;
  if (spotlightCount > 2) {
    reasons.push(`聚光跟著閱讀不可超過 2 段（目前 ${spotlightCount}）`);
  }
  return { ok: reasons.length === 0, reasons };
}

/** Distill a concise, complete Chinese clause (~16-26 chars) that NEVER slices mid-word or echoes raw speech. */
function distillOption(raw: string, kw: string, heading: string): string {
  const clean = raw.replace(/\s+/g, " ").trim();
  const clauses = clean
    .split(/[。！？；\n]/)
    .map((s) => s.trim())
    .filter((s) => s.length >= 8);
  const shortClause = clauses.find((c) => c.length <= 28);
  if (shortClause) return shortClause;
  return `以「${kw}」統一協調「${heading}」的核心運作`;
}

/** Synthesize a clean, domain-grounded payload for any of the 14 moves using the 5 shared primitives. */
export function buildMovePayload(
  moveId: PedagogyMoveId,
  heading: string,
  takeaway: string,
  keywords: string[],
): MoveInteractionPayload {
  const meta = PEDAGOGY_MOVES[moveId];
  const kw = keywords[0] ?? heading;
  const kw2 = keywords[1] ?? "系統狀態";
  const shortTakeaway = distillOption(takeaway, kw, heading);

  switch (meta.primitive) {
    case "select": {
      const isBugHunt = moveId === "misconception-bug-hunt";
      const baseOptions = isBugHunt
        ? [
            `只要記住「${kw}」名詞即可，無須驗證邊界條件`,
            shortTakeaway,
            `透過持續觀測與回授確認「${kw}」維持收斂`,
          ]
        : [
            shortTakeaway,
            `跳過「${kw}」直接人工逐台修改狀態更穩定`,
            `這段僅負責畫面呈現，不影響「${kw2}」運作`,
          ];
      // Deterministically rotate options so the right answer is NOT always option A and lengths stay balanced
      const shift = (heading.length + moveId.length) % baseOptions.length;
      const options = baseOptions.map(
        (_, i) => baseOptions[(i - shift + baseOptions.length) % baseOptions.length],
      );
      return {
        kind: "select",
        question: isBugHunt
          ? `關於「${heading}」，下列哪個說法屬於常見迷思？`
          : moveId === "predict-before-reveal"
            ? `先猜再看：若缺少「${kw}」，系統最可能發生什麼事？`
            : moveId === "variable-intro"
              ? `在「${heading}」中，核心符號「${kw}」扮演什麼角色？`
              : `關於「${heading}」，哪一句最精準抓住本段核心？`,
        options,
        answerIndex: shift,
        hint: meta.promptHintZh,
        explanation: `${heading}：${shortTakeaway}`,
      };
    }
    case "drag": {
      const steps =
        moveId === "fault-triage-triad"
          ? [
              `1. 觀測異常訊號與事件（${kw}）`,
              `2. 定位根因與受影響邊界（${kw2}）`,
              `3. 執行最小修復並驗證收斂`,
            ]
          : moveId === "evolution-timeline"
            ? [
                `1. 舊方案暴露痛點`,
                `2. 引入「${kw}」化解瓶頸`,
                `3. 規模放大後出現新權衡邊界`,
              ]
            : [
                `1. 定義期望狀態（${kw}）`,
                `2. 控制器持續比對落差`,
                `3. 驅動「${kw2}」收斂回穩`,
              ];
      return {
        kind: "drag",
        prompt: `${meta.labelZh}：把下列步驟排成正確的因果順序`,
        correctOrder: steps,
        initialOrder: [steps[1], steps[2], steps[0]],
        hint: meta.promptHintZh,
        explanation: `正確順序為：${steps.join(" → ")}`,
      };
    }
    case "fill": {
      const token = kw.replace(/\s+/g, " ").trim();
      const isDerive = moveId === "stepwise-derivation";
      return {
        kind: "fill",
        stageLabel: isDerive ? "We Do" : "You Do",
        derivationLines: isDerive
          ? [
              `第 1 行（前提）：釐清「${heading}」要解決的痛點與邊界條件`,
              `第 2 行（轉折）：引入「${token}」把輸入與期望狀態連起來`,
              `第 3 行（收斂）：驗證輸出是否滿足「${shortTakeaway}」`,
            ]
          : undefined,
        fadedSteps: !isDerive
          ? [
              { stage: "I Do", text: `完整示範：先觀察 ${kw2} 狀態，再以「${token}」統一調和。` },
              { stage: "We Do", text: `引導填空：當 ${kw2} 偏離期望時，負責修正落差的是「${token}」。` },
              { stage: "You Do", text: `換你完成：填入下面空格，驗證「${heading}」的核心不變量。` },
            ]
          : undefined,
        templateBefore: `在「${heading}」中，用來維持核心不變量的關鍵元件是 `,
        templateAfter: `（可填核心名詞或關鍵字）。`,
        acceptedAnswers: [token, heading, "閉迴路", "apiserver", "etcd", "reconcile", "k_d", "kd", "cluster"],
        placeholder: `輸入關鍵詞（例如：${token}）`,
        hint: `提示：本段聚焦「${token}」— ${shortTakeaway}`,
        explanation: `核心答案為「${token}」：${takeaway}`,
      };
    }
    case "tune":
      return {
        kind: "tune",
        prompt:
          moveId === "controlled-ab-experiment"
            ? `控制變因實驗：固定 A 組基線 0.25，只調 B 組「${kw}」進入穩定帶（0.60–0.85）`
            : `活公式調參：調整「${kw}」係數讓誤差收斂到安全區間（0.60–0.85）`,
        paramLabel: `${kw} 係數`,
        min: 0.1,
        max: 1.2,
        step: 0.05,
        initialValue: 0.25,
        targetMin: 0.6,
        targetMax: 0.85,
        unit: "",
        baselineValue: moveId === "controlled-ab-experiment" ? 0.25 : undefined,
        hint: "慢慢往右調高，觀察讀數落在 0.60–0.85 的穩定帶",
        explanation: `落在 0.60–0.85 時，系統兼顧收斂速度與穩定度：${shortTakeaway}`,
      };
    case "speak":
      return {
        kind: "speak",
        prompt:
          moveId === "architecture-tradeoff-debate"
            ? `請用 2–3 句話比較「${heading}」的架構取捨與適用邊界：`
            : `假裝 Echo 沒上過這堂課，用自己的話講一遍「${heading}」：`,
        keyPoints: [
          `說清楚「${kw}」解決什麼痛點`,
          `舉出「${kw}」在實務上的邊界或代價`,
          shortTakeaway,
        ],
        hint: meta.promptHintZh,
        explanation: `已記錄你的表達重點：${takeaway}`,
      };
  }
}

/** Pick a deterministic constructive move pair for a lecture beat index while preserving rhythm. */
const DEFAULT_RHYTHM_CYCLE: PedagogyMoveId[] = [
  "keyword-decode",
  "predict-before-reveal",
  "faded-worked-example",
  "spotlight-reading",
  "causal-system-puzzle",
  "misconception-bug-hunt",
  "feynman-teachback",
];

export function buildPedagogyBeatForCue(
  beatIdx: number,
  heading: string,
  takeaway: string,
  keywords: string[],
  overridePrimary?: PedagogyMoveId,
): PedagogyBeatSpec {
  const movePrimary =
    overridePrimary ?? DEFAULT_RHYTHM_CYCLE[beatIdx % DEFAULT_RHYTHM_CYCLE.length];
  const moveFallback = PEDAGOGY_MOVES[movePrimary].defaultFallback;
  return {
    id: `ped-${beatIdx}-${movePrimary}`,
    heading,
    movePrimary,
    moveFallback,
    workedExample: `完整示範（${heading}）：先確認前置條件，再抓住「${takeaway}」這條核心主線，最後驗證輸出是否符合預期。`,
    primaryPayload: buildMovePayload(movePrimary, heading, takeaway, keywords),
    fallbackPayload: buildMovePayload(moveFallback, heading, takeaway, keywords),
  };
}
