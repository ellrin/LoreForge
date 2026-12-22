import type { SourceRef } from "./lessonAdapter";
import type { LivingEquationLesson } from "./livingEquationEngine";
import { guessesOf, type Predict } from "./predictions";

export interface SeminarQuizItem {
  id: string;
  question: string;
  options: string[];
  answer: number;
  explanation: string;
  /** Earliest beat index (0-based) that must be reached before this quiz appears */
  minBeatIdx?: number;
}

export interface SeminarChallenge {
  prompt: string;
  check: (params: Record<string, number>) => boolean;
  passFeedback: string;
  /** Reactive professor speech shown immediately once the student hits the target */
  passProfessorVoice?: string;
}

export interface EquationSeminarBeat {
  id: string;
  stageTag: string;
  heading: string;
  /** Distilled 1-sentence textbook takeaway saved into auto-notes (NEVER conversational filler!) */
  takeaway?: string;
  /** Optional conceptual intro card displayed on chalkboard before Beat 1 reveals formulas */
  conceptIntro?: {
    eyebrow: string;
    question: string;
    leftTitle: string;
    leftDesc: string;
    rightTitle: string;
    rightDesc: string;
  };
  /** Substantive multi-sentence lecture explanation covering origin, algebra, or engineering impact */
  professorVoice: string;
  originNote?: string;
  algebraNote?: string;
  impactNote?: string;
  focusStepIdx: number;
  focusSymbolIds: string[];
  /** Optional progressive intermediate formula for this beat before the full step equation is completed */
  progressiveStepOverride?: {
    stepIdx: number;
    label: string;
    tex: string;
    chalkNote: string;
  };
  challenge?: SeminarChallenge;
  suggestedQuestions: string[];
}

export interface EquationSeminarScript {
  lessonId: string;
  professorId: string;
  professorName: string;
  professorTitle: string;
  accentHex: string;
  /** High-level syllabus outline so student sees the arc of the whole lecture */
  syllabusSummary: string;
  beats: EquationSeminarBeat[];
  quizzes: SeminarQuizItem[];
}

export interface DocSeminarBeat {
  id: string;
  speakerName: string;
  nodeKind: string;
  heading: string;
  causalBridge: string;
  /** Distilled 1-sentence textbook takeaway saved into auto-notes */
  takeaway?: string;
  professorVoice: string;
  monitorTitle: string;
  monitorCode: string;
  highlightLines: number[];
  introduces: string[];
  /** The passage it comes from; a written lesson without one says 教授補充. */
  source?: SourceRef | null;
}

export interface DocSeminarLesson {
  id: string;
  packId: "k8s-campaign" | "kuberay-campaign" | "review-paper" | "frontier";
  shortTitle: string;
  title: string;
  chapterRef: string;
  summary: string;
  professorId: string;
  lecturer: string;
  lecturerTitle: string;
  accentHex: string;
  beats: DocSeminarBeat[];
  quizzes: SeminarQuizItem[];
  /** Asked before the beat of that index. */
  predictions?: Record<number, Predict>;
  keyPoints?: string[];
  preprint?: boolean;
  abstractOnly?: boolean;
  /** The papers this lesson tells, oldest first. */
  papers?: string[];
}

export interface ProfessorProfile {
  id: string;
  name: string;
  title: string;
  accentHex: string;
  initials: string;
}

export const PROFESSOR_PROFILES: Record<string, ProfessorProfile> = {
  kelsey: {
    id: "kelsey",
    name: "Kelsey Hightower",
    title: "Kubernetes 控制平面架構大師",
    accentHex: "#5DDEFA",
    initials: "KH",
  },
  ion: {
    id: "ion",
    name: "Ion Stoica",
    title: "Ray 與分散式運算系統教授",
    accentHex: "#A3E635",
    initials: "IS",
  },
  karpathy: {
    id: "karpathy",
    name: "Andrej Karpathy",
    title: "深度學習與論文精讀導師",
    accentHex: "#C084FC",
    initials: "AK",
  },
  tedrake: {
    id: "tedrake",
    name: "Russ Tedrake",
    title: "機器人控制與動力學教授",
    accentHex: "#F2BE78",
    initials: "RT",
  },
  hutter: {
    id: "hutter",
    name: "Marco Hutter",
    title: "足式機器人與高爆發驅動教授",
    accentHex: "#FB923C",
    initials: "MH",
  },
};

/** 論文寫成的課由學院自己的教授上，不借真人的名字。 */
const HOUSE: ProfessorProfile = { id: "house", name: "駐館教授", title: "", accentHex: "#5DDEFA", initials: "館" };

export function professorForName(name: string): ProfessorProfile {
  if (name === HOUSE.name) return HOUSE;
  const lower = name.toLowerCase();
  if (lower.includes("kelsey") || lower.includes("brendan")) return PROFESSOR_PROFILES.kelsey;
  if (lower.includes("ion")) return PROFESSOR_PROFILES.ion;
  if (lower.includes("karpathy")) return PROFESSOR_PROFILES.karpathy;
  if (lower.includes("hutter")) return PROFESSOR_PROFILES.hutter;
  return PROFESSOR_PROFILES.tedrake;
}

/**
 * Deep multi-paragraph seminar scripts for all 8 Equations in livingEquationEngine.ts.
 * Every seminar covers: Historical Origin -> Algebraic & Dimensional Structure -> Engineering Impact + Live Slider Lab -> Comprehension Check.
 */
export const EQUATION_SEMINARS: Record<string, EquationSeminarScript> = {
  "math-robotics-pid": {
    lessonId: "math-robotics-pid",
    professorId: "tedrake",
    professorName: "Russ Tedrake",
    professorTitle: "控制理論與動力學教授",
    accentHex: "#F2BE78",
    syllabusSummary: "從 1922 年船舶自動舵起源出發，逐項推導 PID 三項代數結構、重力前饋與實作阻尼調參。",
    beats: [
      {
        id: "pid-1-origin",
        stageTag: "起源與痛點",
        heading: "從開迴路痛點到閉迴路追蹤誤差 e(t)",
        takeaway: "真實機械存在摩擦與負載變化，必須透過閉迴路隨時比較目標角與感測角，算出誤差 e(t) = q_target(t) − q(t)。",
        conceptIntro: {
          eyebrow: "進入公式前 · 核心問題",
          question: "讓機械手臂從 0° 抬到 90°，為什麼不能直接送固定電流？",
          leftTitle: "開迴路 · 固定電流",
          leftDesc: "不看目前角度。只要遇到關節摩擦、抓取重物或重心偏移，手臂就會停錯位置卻渾然不知。",
          rightTitle: "閉迴路 · 誤差回授",
          rightDesc: "感測器隨時量測現在位置，拿「目標 − 現況」算出誤差，持續自動修正馬達力矩。",
        },
        professorVoice:
          "這一步先不急著背公式：試想如果只給馬達固定電流，手臂抓起東西時會怎樣？因為真實世界總有摩擦、負載變化與重心偏移，固定電流一定對不準目標。1922 年 Minorsky 觀察戰艦舵手，發現關鍵是隨時計算「目標與現況的差值」——也就是黑板第一步的追蹤誤差 e(t)。有了閉迴路誤差回授，控制器才具備自我校正能力。",
        originNote: "起源：1922 年 Nicolas Minorsky 觀察戰艦舵手操作，將「現在偏多少、偏了多久、偏得有多快」寫成最早的三項微分方程。",
        algebraNote: "代數符號：q(t) 是感測器量到的關節角（單位 rad），誤差 e(t) = q_target − q(t) 決定輸出修正力的正負方向。",
        impactNote: "若感測器正負號接反，負回授會瞬間變成正回授，馬達會朝反方向全力甩飛。",
        focusStepIdx: 0,
        focusSymbolIds: ["err"],
        suggestedQuestions: [
          "為什麼開迴路（不讀感測器）在機器人上一定會失敗？",
          "如果 e(t) 定義成 q(t) − q_target 會發生什麼事？",
          "取樣頻率太低會怎麼影響 e(t)？",
        ],
      },
      {
        id: "pid-2-proportional",
        stageTag: "代數拆解 · 比例項",
        heading: "第一項 K_p·e(t)：虛擬彈簧與過衝危機",
        takeaway: "比例項 K_p·e(t) 等效於虛擬彈簧，誤差越大拉力越強，但缺乏速度煞車會因慣性衝過目標並來回震盪。",
        professorVoice:
          "現在看第二步剛寫上的青色比例項 K_p·e(t)。物理上這就像綁了一條虛擬彈簧：離目標越遠，拉力越強。但理想彈簧衝到目標時雖誤差歸零，關節仍帶著慣性動能直接衝過頭，造成欠阻尼震盪。",
        algebraNote: "量綱檢查：[N·m / rad] × [rad] = [N·m]，直接輸出關節力矩。",
        impactNote: "單獨拉高 K_p 雖然會縮短上升時間，卻會把自然頻率 ω_n = √(K_p/I) 拉高，讓手臂劇烈來回抖動。",
        focusStepIdx: 1,
        focusSymbolIds: ["kp", "err"],
        progressiveStepOverride: {
          stepIdx: 1,
          label: "步驟 2a · 先寫入比例項（虛擬彈簧拉力）",
          tex: "u(t) = \\textcolor{#5CE1FF}{K_p}\\,\\textcolor{#C084FC}{e(t)}",
          chalkNote: "把誤差乘上青色比例增益 K_p，就像綁上一條虛擬彈簧拉回目標——還沒煞車，衝到目標會過頭震盪。",
        },
        suggestedQuestions: [
          "為什麼只有比例項 K_p 時關節一定會衝過頭？",
          "高 K_p 跟馬達過電流保護有什麼關係？",
          "如果負載變重一倍，同樣的 K_p 會有什麼現象？",
        ],
      },
      {
        id: "pid-3-derivative-integral",
        stageTag: "代數拆解 · 微分與積分",
        heading: "綠色 K_d 煞車與琥珀色 K_i 靜態補償",
        takeaway: "微分項 K_d·de/dt 與速度反向充當阻尼煞車壓平過衝；積分項 K_i·∫e(τ)dτ 隨時間累加消除微小殘餘誤差。",
        professorVoice:
          "為了壓平震盪，我們加上綠色微分項 K_d·de/dt，它永遠與角速度反向，像油壓煞車一樣吸收多餘動能。最後補上琥珀色積分項 K_i，默默累加手臂對抗重物時剩餘的微小靜態誤差，直到完全對準目標。",
        algebraNote: "阻尼比公式 ζ = K_d / (2√K_p)：ζ < 1 會震盪、ζ = 1 臨界最速無過衝、ζ > 1 過阻尼偏慢。",
        impactNote: "工程地雷：若關節卡死，積分項會無限膨脹（Integral Windup）；若編碼器雜訊大，微分項會把雜訊放大成高頻尖叫。",
        focusStepIdx: 1,
        focusSymbolIds: ["kd", "ki"],
        suggestedQuestions: [
          "如果把微分項 K_d 拿掉會發生什麼事？",
          "什麼是積分飽和（Integral Windup），實務怎麼防？",
          "為什麼編碼器有雜訊時不能把 K_d 開太大？",
        ],
      },
      {
        id: "pid-4-gravity",
        stageTag: "前饋補償 · g(q)",
        heading: "第三步剛體重力前饋 g(q)",
        takeaway: "疊加剛體重力前饋 g(q) 先依姿態抵銷手臂自重，讓 PID 專心處理動態追蹤並避免積分飽和。",
        professorVoice:
          "現代機器人不會只靠積分項硬撐自重，而是直接在第三步加上紅色重力前饋 g(q)。先依目前姿態算出抵銷重力的力矩送出，讓 PID 專心處理動態誤差。",
        originNote: "前饋＋回授混合控制（Computed Torque Control）是現代機械臂實現高精度柔順控制的標準架構。",
        focusStepIdx: 2,
        focusSymbolIds: ["gq"],
        suggestedQuestions: [
          "有了重力前饋 g(q) 後，還需要積分項 K_i 嗎？",
          "如果機器人突然抓起 5 公斤啞鈴，g(q) 會發生什麼問題？",
        ],
      },
      {
        id: "pid-5-kd-lab",
        stageTag: "動手調參 · 微分阻尼",
        heading: "回到步驟 2 的 K_d，親手把震盪壓平",
        takeaway: "調高微分阻尼 K_d 可拉高阻尼比 ζ，顯著壓低超調量並讓回應曲線平穩貼近目標線。",
        professorVoice:
          "回到黑板第二步的綠色 K_d：試著調高上方「微分阻尼 K_d」，把超調量壓到 10% 以下。",
        impactNote: "調參口訣：先找夠快的 K_p，再加 K_d 把阻尼比 ζ 拉近 0.7–1.0 消滅過衝，最後才微調 K_i。",
        focusStepIdx: 1,
        focusSymbolIds: ["kd"],
        challenge: {
          prompt: "向右拖動滑桿提高 K_d，讓上方曲線的超調量降到 10% 以下",
          check: (p) => {
            const zeta = (p.kd ?? 0) / (2 * Math.sqrt(Math.max(0.1, p.kp ?? 1)));
            return zeta >= 0.65;
          },
          passFeedback: "達成目標",
          passProfessorVoice: "很好！你看上方曲線，震盪已經壓平，穩穩貼近目標線 q = 1.0。",
        },
        suggestedQuestions: [
          "如果把微分項 K_d 拿掉會發生什麼事？",
          "為什麼阻尼比拉太高反而會變慢？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-pid-1",
        question: "根據剛才推導，當只提高比例增益 Kₚ 卻不增加微分阻尼 K_d 時，關節會出現哪種物理現象？",
        options: [
          "關節因虛擬彈簧變硬且缺乏動能耗散，衝過目標並產生劇烈過衝震盪",
          "關節完全不動，因為沒有積分項無法啟動馬達",
          "誤差會以指數平滑歸零，完全不會超過目標角度",
        ],
        answer: 0,
        explanation: "比例項等效於虛擬彈簧：K_p 越大加速越快；當阻尼不足時，關節抵達目標時仍具有動能，因能量耗散不夠迅速，容易產生過衝與衰減振盪。",
      },
      {
        id: "q-pid-2",
        question: "為何現代機械臂常在 PID 之外額外加上前饋項 g(q)？",
        options: [
          "為了刻意放大感測器高頻雜訊以加速收斂",
          "提前依姿態抵銷手臂自身重力矩，不必等出現下垂誤差才靠積分項慢慢補救",
          "用來取代所有感測器回授，讓控制器變成純開迴路",
        ],
        answer: 1,
        explanation: "g(q) 直接根據剛體動力學模型預先抵銷重力負載，大幅減輕回授誤差與積分飽和風險。",
      },
    ],
  },

  "math-focal-loss": {
    lessonId: "math-focal-loss",
    professorId: "karpathy",
    professorName: "Andrej Karpathy",
    professorTitle: "深度學習與論文精讀導師",
    accentHex: "#C084FC",
    syllabusSummary: "精讀 RetinaNet 經典論文（Lin et al., ICCV 2017）：拆解 1:1000 類別不平衡痛點與調製因子 (1−pₜ)ᵞ 的數學威力。",
    beats: [
      {
        id: "fl-1-origin",
        stageTag: "論文起源 · ICCV 2017",
        heading: "為什麼 One-Stage 偵測器原本總是打輸 Faster R-CNN？",
        professorVoice:
          "這篇 2017 年由何愷明與 Tsung-Yi Lin 發表的 RetinaNet 論文，當年解決了一個困擾電腦視覺界的大謎題：為什麼像 YOLO、SSD 這類單階段偵測器速度飛快，準確度卻始終輸給兩階段的 Faster R-CNN？作者抽絲剝繭後發現，真正元兇不是網路架構不夠深，而是「極度前景／背景不平衡」：一張圖撒出十萬個候選框，裡面 99.9% 都是無聊的天空和馬路背景！",
        originNote: "論文出處：Lin et al., 'Focal Loss for Dense Object Detection' (ICCV 2017 Best Student Paper)。",
        impactNote: "Two-Stage 靠 RPN 過濾掉大量背景，One-Stage 卻得在全部十萬個框上同時算損失，導致訓練梯度整個被背景淹沒。",
        focusStepIdx: 0,
        focusSymbolIds: ["pt"],
        suggestedQuestions: [
          "為什麼單純增加網路層數解決不了這個問題？",
          "什麼是兩階段偵測器（Two-Stage）的 RPN 過濾？",
          "pₜ = 0.9 的簡單背景框，損失很小為什麼還會淹沒梯度？",
        ],
      },
      {
        id: "fl-2-ce-failure",
        stageTag: "代數拆解 · 交叉熵盲點",
        heading: "步驟 1：標準交叉熵 −log(pₜ) 在高信心區域的致命長尾",
        professorVoice:
          "請看主黑板第一步：標準交叉熵 ℒ_CE = −log(pₜ)。把數字代進去感受一下：當一個簡單背景樣本的預測正確率已經高達 pₜ = 0.8，−log(0.8) 依然有 0.223！單看一個框好像很小，但如果一張圖有 10,000 個這種簡單背景框，累積損失就是 2,230——遠遠把少數 5 個困難前景物體的梯度給淹死，模型整個下午都在微調已經答對的馬路像素。",
        algebraNote: "導數視角：d(−log pₜ)/dpₜ = −1/pₜ；即使在 pₜ = 0.8，梯度大小仍有 1.25，衰減得遠遠不夠快。",
        focusStepIdx: 0,
        focusSymbolIds: ["pt"],
        suggestedQuestions: [
          "既然如此，為什麼不直接用 α 類別權重放大前景就好？",
          "pₜ 在正樣本和負樣本上分別怎麼定義？",
        ],
      },
      {
        id: "fl-3-modulating",
        stageTag: "代數拆解 · 調製因子",
        heading: "步驟 2：乘上 (1 − pₜ)ᵞ 如何用一行數學自動聚焦難題？",
        professorVoice:
          "論文的天才之處只動了一行代數：在 −log(pₜ) 前面乘上動態調製因子 (1 − pₜ)ᵞ。注意看它的雙重優雅特性：第一，當 γ = 0 時，(1 − pₜ)⁰ = 1，公式無縫退化回標準交叉熵；第二，當 γ = 2 時，對於模型答得很差的困難樣本（pₜ = 0.1），(1 − 0.1)² = 0.81，損失幾乎原封不動保留；但對於簡單背景（pₜ = 0.95），(1 − 0.95)² = 0.0025——權重瞬間被壓低 400 倍！這比只調線性類別權重 α_t 厲害得多，因為 α_t 只分正負類，分不出「簡單 vs 困難」。",
        algebraNote: "代數性質：因 0 ≤ (1 − pₜ) ≤ 1，指數 γ 越大，越靠近 1 的區域越呈指數級貼平歸零。",
        impactNote: "拖動上方「聚焦指數 γ」，觀察高信心背景區的損失如何被指數級壓平。",
        focusStepIdx: 1,
        focusSymbolIds: ["gamma", "alpha"],
        challenge: {
          prompt: "調高上方「聚焦指數 γ」至 2.5 以上，觀察簡單背景損失被壓貼近零軸",
          check: (p) => (p.gamma ?? 0) >= 2.5,
          passFeedback: "達成目標",
          passProfessorVoice: "沒錯！你看上方曲線右半段已緊貼零軸，訓練梯度現在全數集中在困難前景上。",
        },
        suggestedQuestions: [
          "如果把 γ 設成 10 會發生什麼副作用？",
          "論文最後為什麼同時保留 α_t = 0.25 與 γ = 2？",
          "如果把 (1−pₜ)ᵞ 拿掉會退化成什麼？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-fl-1",
        question: "在極端不平衡的密集物體偵測任務中，為什麼單靠類別權重 α_t 仍不足以取代聚焦指數 γ？",
        options: [
          "α_t 只區分正／負類別，無法區分「已經預測很準的簡單樣本」與「仍在猜錯的困難樣本」",
          "α_t 會讓損失值變成負數導致無法反向傳播",
          "γ 的作用是把簡單樣本的損失放大 100 倍",
        ],
        answer: 0,
        explanation: "α_t 對同類別內所有樣本一視同仁，唯有 (1 − pₜ)ᵞ 會根據模型當下信心 pₜ 動態壓低簡單樣本權重。",
      },
      {
        id: "q-fl-2",
        question: "當聚焦指數 γ = 2、模型對某背景框的預測正確率 pₜ = 0.95 時，調製因子 (1 − pₜ)ᵞ 將其損失權重壓低為原本的幾倍？",
        options: ["0.95 倍（幾乎沒變）", "0.05 倍（壓低 20 倍）", "0.0025 倍（壓低 400 倍）"],
        answer: 2,
        explanation: "(1 − 0.95)² = 0.05² = 0.0025，正是靠這指數級壓制讓上萬個簡單背景不再主導梯度。",
      },
    ],
  },

  "math-k8s-hpa": {
    lessonId: "math-k8s-hpa",
    professorId: "kelsey",
    professorName: "Kelsey Hightower",
    professorTitle: "Kubernetes 控制平面架構大師",
    accentHex: "#5DDEFA",
    syllabusSummary: "拆解 Kubernetes HorizontalPodAutoscaler 控制迴圈背後的比例縮放公式、無條件進位與防震盪機制。",
    beats: [
      {
        id: "hpa-1-origin",
        stageTag: "起源與動機",
        heading: "為什麼線上流量尖峰不能靠半夜人工改 replicas？",
        professorVoice:
          "想像你的電商 API 平常 3 顆 Pod 跑在 40% CPU 很舒服，突然大促開賣流量暴衝 3 倍。若等告警響起、工程師起床開筆電改 YAML，系統早在前 30 秒就雪崩了。Kubernetes HPA 控制器每 15 秒從 Metrics Server 拉回所有就緒 Pod 的平均負載，用一個極其直接的比例定律決定要開幾顆副本——但這裡面藏著兩個關鍵工程細節：目標安全水位與無條件進位。",
        originNote: "HPA 屬於標準的 Kubernetes 控制迴圈（Control Loop），預設每 15 秒執行一次期望副本數調和。",
        algebraNote: "核心比值 r = M_cur / M_target：量測「目前每顆容器承受的壓力是安全水位的幾倍」。",
        focusStepIdx: 0,
        focusSymbolIds: ["mcur", "mtgt"],
        suggestedQuestions: [
          "如果 Pod YAML 沒寫 requests.cpu，HPA 為什麼會失效？",
          "為什麼 M_target 通常設 50%–70% 而不是 95%？",
        ],
      },
      {
        id: "hpa-2-ceil",
        stageTag: "代數結構與無條件進位",
        heading: "為什麼必須用 ⌈ ⌉ 無條件進位，而不是四捨五入？",
        professorVoice:
          "看主黑板第二步公式外層的紅色括號 ⌈ ⌉（Ceiling）。假設目前 3 顆 Pod、目標水位 50%，實測衝到 70%：3 × (70 / 50) = 4.2 顆。Pod 不能開 0.2 顆！如果四捨五入變成 4 顆，每顆分攤下來會變成 52.5%——依然超過安全水位！因此 HPA 強制無條件進位開到 5 顆，寧可多給半顆餘裕，也絕不讓系統卡在臨界點。同時為了防止小幅抖動造成反覆開關，K8s 設了預設 10% 容忍區間與縮容冷卻視窗。",
        impactNote: "拖動上方「目標安全線 M_target」壓低到 40%，觀察階梯曲線提前觸發擴容。",
        focusStepIdx: 1,
        focusSymbolIds: ["ncur", "ceil"],
        challenge: {
          prompt: "將上方「目標安全線 M_target」調低至 40% 以下，觀察擴容副本數跳升",
          check: (p) => (p.targetCpu ?? 50) <= 40,
          passFeedback: "達成目標",
          passProfessorVoice: "正確！更保守的水位能提早預留緩衝空間，這就是延遲安全與算力成本的取捨。",
        },
        suggestedQuestions: [
          "縮容冷卻視窗（stabilizationWindowSeconds）在防什麼問題？",
          "剛啟動還沒過 ReadinessProbe 的 Pod 會算進分母嗎？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-hpa-1",
        question: "現有 3 顆健康 Pod，目標水位設 50%，當實測平均 CPU 來到 70% 時，HPA 公式計算出的目標副本數為何？",
        options: ["4 顆（4.2 四捨五入）", "5 顆（4.2 無條件進位）", "3 顆（維持不變）"],
        answer: 1,
        explanation: "3 × (70 / 50) = 4.2，經無條件進位 ⌈4.2⌉ = 5 顆，確保擴容後單顆負載低於 50% 安全水位。",
      },
    ],
  },

  "math-llm-attention": {
    lessonId: "math-llm-attention",
    professorId: "karpathy",
    professorName: "Andrej Karpathy",
    professorTitle: "深度學習與論文精讀導師",
    accentHex: "#C084FC",
    syllabusSummary: "精讀《Attention Is All You Need》(NeurIPS 2017)：徹底講清 Q/K/V 檢索隱喻與為何非除以 √d_k 不可。",
    beats: [
      {
        id: "att-1-origin",
        stageTag: "論文起源 · NeurIPS 2017",
        heading: "為什麼 Transformer 捨棄 RNN，改用 Q·Kᵀ 全局查表？",
        professorVoice:
          "2017 年之前，語言模型幾乎清一色用 RNN／LSTM 逐字接力傳遞記憶：第 1 個詞的資訊要傳到第 500 個詞，得連過 500 層矩陣乘法，不僅無法在 GPU 上平行運算，長距離資訊也早已衰減殆盡。Transformer 把「閱讀上下文」改寫成一次可完全平行化的向量資料庫查詢：每個詞同時產出三個投影向量——Query（我想找什麼）、Key（我身上貼著什麼標籤）、Value（如果選中我，我能貢獻什麼語意內容）。",
        originNote: "論文出處：Vaswani et al., 'Attention Is All You Need' (Google Brain, NeurIPS 2017)。",
        algebraNote: "矩陣維度：Q ∈ ℝ^(n×d_k)、Kᵀ ∈ ℝ^(d_k×n)，相乘一次算出全句 n×n 所有詞對的相關分數矩陣。",
        focusStepIdx: 0,
        focusSymbolIds: ["qvec", "kvec", "vvec"],
        suggestedQuestions: [
          "為什麼 Key 跟 Value 不能直接用同一個向量？",
          "為什麼 KV Cache 會成為長上下文推論的顯存瓶頸？",
        ],
      },
      {
        id: "att-2-scale",
        stageTag: "代數關鍵 · 為何除以 √d_k",
        heading: "最常被背卻最常沒懂的事：拿掉 √d_k 為什麼會梯度消失？",
        professorVoice:
          "看主黑板第一步的分母 √d_k。假設 Q 與 K 的每個維度都是均值 0、變異數 1 的獨立隨機數，兩個長度為 d_k 的向量做點積，總和的變異數會線性放大成 d_k（標準差就是 √d_k）！例如 d_k = 64 時，點積分數動輒衝到 ±20。把這麼大的數字送進第二步的 Softmax，指數 e²⁰ 會瞬間把最高分變成 0.999999、其餘全變 0——而 Softmax 在極端 0/1 飽和區的導數幾乎完全為零，深層網路立刻停止學習！除以 √d_k 正是把變異數精準拉回 1。",
        algebraNote: "機率論推導：Var(∑ᵢ qᵢkᵢ) = d_k ⇒ Var((q·k)/√d_k) = d_k / d_k = 1。",
        impactNote: "將上方「縮放溫度 τ」拉低到 0.45 以下，觀察曲線崩潰成垂直階躍懸崖。",
        focusStepIdx: 1,
        focusSymbolIds: ["dk", "vvec"],
        challenge: {
          prompt: "把上方「縮放溫度 τ」拉低至 0.45 以下，觀察 Softmax 尖峰飽和",
          check: (p) => (p.temp ?? 1.0) <= 0.45,
          passFeedback: "達成目標",
          passProfessorVoice: "看到了嗎？缺少 √d_k 縮放時，上方曲線瞬間變成 0/1 懸崖，這就是梯度消失的元兇。",
        },
        suggestedQuestions: [
          "如果把 √d_k 拿掉會發生什麼事？",
          "推論生成文字時的 Temperature 參數跟 √d_k 是同一回事嗎？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-att-1",
        question: "Scaled Dot-Product Attention 必須將 Q·Kᵀ 除以 √d_k 的嚴格數學原因為何？",
        options: [
          "高維點積的變異數隨 d_k 線性放大，除以 √d_k 把變異數歸一化回 1，避免 Softmax 進入梯度為零的飽和區",
          "為了把注意力權重壓成負數以消除多餘詞彙",
          "因為 GPU 硬體無法對大於 1 的數值做矩陣乘法",
        ],
        answer: 0,
        explanation: "獨立標準常態向量的點積變異數等於維度 d_k，除以 √d_k 才能讓進入 Softmax 前的輸入維持穩定尺度。",
      },
    ],
  },

  "math-robotics-dynamics": {
    lessonId: "math-robotics-dynamics",
    professorId: "hutter",
    professorName: "Marco Hutter",
    professorTitle: "足式機器人與高爆發驅動教授",
    accentHex: "#FB923C",
    syllabusSummary: "剖析無刷馬達電磁力矩與 I²R 焦耳銅損懸崖，推導為何足式機器人普遍採用 6:1–10:1 準直驅（QDD）。",
    beats: [
      {
        id: "dyn-1-lagrange",
        stageTag: "起源與剛體動力",
        heading: "第一步：多連桿機器人為什麼不能用高中 F=ma 直接算？",
        professorVoice:
          "多關節機械腿在奔跑時，大腿擺動會透過連桿對小腿產生強烈的耦合離心力與科氏力。拉格朗日力學把整台機器人的動能與位能統一寫成第一步的緊湊矩陣方程：M(q)q̈（慣性加速項）＋ C(q,q̇)q̇（科氏與離心項）＋ g(q)（重力項）＝ τ（馬達必須吐出的關節力矩）。只要知道腳要踩得多猛、擺得多快，這條式子立刻告訴你關節至少得輸出幾牛頓米。",
        algebraNote: "M(q) 是隨姿態改變的對稱正定慣性矩陣：馬達越靠近軀幹，遠端慣量越小、動作越靈敏。",
        focusStepIdx: 0,
        focusSymbolIds: ["mq", "tau"],
        suggestedQuestions: [
          "為什麼機器狗把大腿馬達全部集中在髖部而不是裝在腳踝？",
          "C(q, q̇)q̇ 科氏力在高速奔跑時有多重要？",
        ],
      },
      {
        id: "dyn-2-copper",
        stageTag: "電磁與 I²R 發熱懸崖",
        heading: "第二步：為什麼純直驅馬達站著不動都會燒毀？",
        professorVoice:
          "算出需要 36 N·m 力矩後，災難才剛開始。無刷馬達的輸出扭力正比於電流 τ = N·Kₜ·I，但線圈發熱功率卻是「電流的平方」P_loss = I²R！如果你硬用 1:1 純直驅去扛 36 N·m，電流衝破 140 安培，線圈發熱飆破 3,500 瓦直接冒煙！只要加上一組輕量化 9:1 行星減速箱（N = 9），電流立刻降成 1/9，焦耳熱竟然暴降為原來的 1/81——同時減速比仍低到允許落地時反向吸收衝擊，這就是改變足式機器人歷史的準直驅（QDD）設計哲學。",
        impactNote: "觀察上方 1/N² 懸崖曲線，感受小減速比區的焦耳熱如何呈平方暴衝。",
        focusStepIdx: 1,
        focusSymbolIds: ["kt", "ploss"],
        challenge: {
          prompt: "將上方「馬達力矩常數 Kt」拉高至 0.35 以上，觀察線圈銅損大幅下降",
          check: (p) => (p.kt ?? 0.25) >= 0.35,
          passFeedback: "達成目標",
          passProfessorVoice: "抓到重點了！提高馬達力矩常數或搭配適度減速比，是兼顧爆發力與散熱的黃金法則。",
        },
        suggestedQuestions: [
          "既然減速比越高越省電，為什麼不用 100:1 諧波減速機做機器狗？",
          "什麼是不可反驅（Non-backdrivable）？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-dyn-1",
        question: "在輸出相同關節力矩 τ 下，將行星減速比 N 從 3:1 提高到 9:1（放大 3 倍），線圈焦耳銅損 I²R 理論上會如何變化？",
        options: ["下降為原本的 1/3", "下降為原本的 1/9（平方反比）", "增加為原本的 3 倍"],
        answer: 1,
        explanation: "I = τ/(N·Kₜ)，N 變 3 倍使電流降為 1/3，而焦耳熱 P = I²R 隨電流平方縮小為 1/9！",
      },
    ],
  },

  "math-materials-beam": {
    lessonId: "math-materials-beam",
    professorId: "hutter",
    professorName: "Marco Hutter",
    professorTitle: "足式機器人與高爆發驅動教授",
    accentHex: "#FB923C",
    syllabusSummary: "透過歐拉-伯努利梁四次方定律，解開為何自然界鳥骨與機器人碳纖連桿全都採用空心薄壁管。",
    beats: [
      {
        id: "beam-1-euler",
        stageTag: "材料力學起源",
        heading: "為什麼機器人腿桿和鳥類骨骼全都是中空的？",
        professorVoice:
          "18 世紀歐拉與伯努利推導出經典梁彎曲公式 σ_max = M·r_out / I：連桿受力彎曲時，最外側上下表面拉壓應力最大，正中央的「中性軸」幾乎完全不受力！第二步的圓管截面慣性矩 I = (π/4)(r_out⁴ − r_in⁴) 更揭示了一個驚人的四次方紅利：把實心圓棒中心挖空 75%（r_in/r_out = 0.75），面積重量直接減掉 0.75² = 56%，但抗彎剛度卻只損失 0.75⁴ ≈ 31%，還保有將近七成強度！",
        algebraNote: "面積（重量）∝ r²，抗彎慣性矩 ∝ r⁴：這就是把材料推向最外緣效率極高的數學證明。",
        impactNote: "但壁厚也不能無限削薄：內徑比超過 0.92 後會發生「局部管壁屈曲皺折」，像易開罐一捏就扁。",
        focusStepIdx: 1,
        focusSymbolIds: ["icross", "rin"],
        challenge: {
          prompt: "將上方「管外半徑 r_out」調大至 22 mm 以上，觀察最大應力因四次方效應暴降",
          check: (p) => (p.rout ?? 18) >= 22,
          passFeedback: "達成目標",
          passProfessorVoice: "非常清楚！外徑稍微加粗幾毫米，因為四次方放大效應，結構安全係數立刻翻倍。",
        },
        suggestedQuestions: [
          "既然挖空很省重，為什麼不能挖到 99% 薄？",
          "空心管如果要開孔穿馬達線，應該開在上面還是側面？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-beam-1",
        question: "把實心圓桿中心挖空至內徑為外徑的 0.5 倍時，重量減少 25%，抗彎剛度（慣性矩 I）約損失多少？",
        options: ["損失 50%", "僅損失約 6.25%（0.5⁴）", "損失 25%"],
        answer: 1,
        explanation: "慣性矩與半徑四次方成正比，0.5⁴ = 0.0625，只需犧牲 6.25% 剛度就能省下 25% 重量！",
      },
    ],
  },

  "math-fluid-drag": {
    lessonId: "math-fluid-drag",
    professorId: "tedrake",
    professorName: "Russ Tedrake",
    professorTitle: "控制理論與動力學教授",
    accentHex: "#F2BE78",
    syllabusSummary: "從壓差阻力推導三次方功率牆 P_d = ½ρv³C_d A，掌握高速移動載具與水下機器人的續航物理極限。",
    beats: [
      {
        id: "drag-1-cubic",
        stageTag: "流體動力推導",
        heading: "為什麼速度翻倍，電池耗電卻暴衝整整 8 倍？",
        professorVoice:
          "第一步的壓差阻力 F_d = ½ρv²C_d A 來自流體動能撞擊迎風面：速度變 2 倍，單位時間撞上的空氣質量變 2 倍、每份氣體動量變化也變 2 倍，阻力因此成平方成長（4 倍）。但計算馬達電耗功率時還得再乘上一次速度 P_d = F_d · v，瞬間就撞上第二步可怕的「三次方功率牆」v³！速度只要加倍，推進耗電直接暴衝 2³ = 8 倍——這也是為什麼高速巡航無人機與自駕外殼對阻力係數 C_d 斤斤計較。",
        algebraNote: "量綱確認：[kg/m³]·[m³/s³]·[m²] = kg·m²/s³ = Watt（瓦特）。",
        focusStepIdx: 1,
        focusSymbolIds: ["v3", "cd"],
        challenge: {
          prompt: "將上方「外型阻力係數 Cd」壓低至 0.30 以下，觀察高速段耗電下降",
          check: (p) => (p.cd ?? 0.45) <= 0.3,
          passFeedback: "達成目標",
          passProfessorVoice: "漂亮！修飾流線外殼壓低阻力係數，在高速巡航下比硬塞兩倍重電池有效太多了。",
        },
        suggestedQuestions: [
          "為什麼水下機器人（ROV）比陸上機器人更怕高速度？",
          "高海拔稀薄空氣對無人機有什麼雙面影響？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-drag-1",
        question: "若流體密度與外型不變，將機器人前進巡航速度提高為原來的 2 倍，克服壓差阻力所需的推進功率會變成幾倍？",
        options: ["2 倍", "4 倍", "8 倍（2³）"],
        answer: 2,
        explanation: "阻力正比於 v²，功率 P = F·v 正比於 v³，速度翻倍使功率暴增 2³ = 8 倍。",
      },
    ],
  },

  "math-robotics-fuzzy": {
    lessonId: "math-robotics-fuzzy",
    professorId: "tedrake",
    professorName: "Russ Tedrake",
    professorTitle: "控制理論與動力學教授",
    accentHex: "#F2BE78",
    syllabusSummary: "從傳統 if/else 硬門檻跳變的機械頓挫出發，推導 Zadeh 模糊集合隸屬度與重心法平滑解模糊。",
    beats: [
      {
        id: "fuzzy-1-centroid",
        stageTag: "模糊集合起源 · 1965",
        heading: "為什麼機器人不能用 if (誤差 < 0.1) 直接硬切換阻尼？",
        professorVoice:
          "1965 年 Lotfi Zadeh 提出模糊集合論時，初衷就是處理真實工程裡「沒有非黑即白界線」的專家直覺。假設你寫了一行硬規則：誤差小於 0.1 時把煞車阻尼切換成 3.0，大於 0.1 時切成 1.0——當關節在 0.099 和 0.101 之間微小抖動，馬達力矩會劇烈跳變引發機械敲擊！透過第一步讓誤差同時以連續隸屬度 μ_A(e) ∈ [0, 1] 屬於「誤差很小」與「略偏正」，再經第二步重心法加權平均輸出 u*，增益就能如絲般平滑過渡。",
        algebraNote: "重心法核心：u* = (∑ uᵢ·μᵢ(e)) / (∑ μᵢ(e))；必須確保相鄰集合有重疊，避免分母歸零輸出 NaN。",
        focusStepIdx: 1,
        focusSymbolIds: ["mu", "ustar"],
        challenge: {
          prompt: "將上方「零區重疊寬度 σ_z」拉寬至 0.70 以上，觀察阻尼過渡曲線變得平滑",
          check: (p) => (p.width ?? 0.55) >= 0.7,
          passFeedback: "達成目標",
          passProfessorVoice: "太棒了！中間尖峰已拉開成平滑鐘型，關節定位區不再出現硬切換頓挫。",
        },
        suggestedQuestions: [
          "如果兩個相鄰模糊集合完全沒重疊，分母會發生什麼事？",
          "模糊控制跟傳統 PID 可以結合在一起用嗎？",
        ],
      },
    ],
    quizzes: [
      {
        id: "q-fuzzy-1",
        question: "設計模糊控制器的隸屬度函數時，為什麼相鄰語意集合之間必須保留重疊區域？",
        options: [
          "避免出現推論死區（所有隸屬度皆為 0 導致重心法分母歸零），同時確保輸出平滑無頓挫",
          "為了讓輸出變成不連續的階梯波",
          "只是為了畫圖美觀，對數值計算沒有影響",
        ],
        answer: 0,
        explanation: "重疊區讓規則權重平滑交接，同時防止分母 ∑μᵢ(e) = 0 造成數值崩潰。",
      },
    ],
  },
};

/**
 * Built-in rich Line-by-Line Original Docs & Review Paper Seminars (instant offline availability,
 * seamlessly augmented with ALL 24 live pack stages from GET /api/lecture/pack-lessons!).
 */
export const BUILTIN_DOC_SEMINARS: DocSeminarLesson[] = [
  {
    id: "doc-k8s-01-why-k8s-architecture",
    packId: "k8s-campaign",
    shortTitle: "K8s 01 · 控制平面原典",
    title: "為什麼需要 Kubernetes 與控制平面架構",
    chapterRef: "K8s 原典 · 第 1 課",
    summary: "一行一行讀懂多機維運痛點、Cluster、Control Plane、Worker Node 與完整指令流五元件職責。",
    professorId: "kelsey",
    lecturer: "Kelsey Hightower",
    lecturerTitle: "Kubernetes 控制平面架構大師",
    accentHex: "#5DDEFA",
    beats: [
      {
        id: "d1",
        speakerName: "Kelsey Hightower",
        nodeKind: "起源與痛點",
        heading: "第 1 段 · 從 10 台伺服器半夜救火到自動調度系統",
        causalBridge: "多台伺服器靠人工逐台排查無法擴展，需由自動調度系統統一監控與自癒。",
        takeaway: "Kubernetes（K8s）負責 24 小時監控多台伺服器，異常中止時自動補救並依資源空位自動調度。",
        professorVoice:
          "先看最真實的維運痛點：當伺服器擴大到十幾台，半夜節點異常中止，靠人逐台 SSH 登入重啟根本來不及。Kubernetes 的使命就是把「持續監控、異常自動補救、依空位自動調度」全數交給系統自動執行。",
        monitorTitle: "DEF · Kubernetes (K8s)",
        monitorCode:
          "# 單機手動：當掉 -> 人工登入 -> 重新啟動\n# 多機系統 (Kubernetes)：\n#   持續監控多台伺服器上的程式狀態\n#   異常中止時自動補救、依空位自動調度",
        highlightLines: [2, 3, 4],
        introduces: ["kubernetes"],
      },
      {
        id: "d2",
        speakerName: "Kelsey Hightower",
        nodeKind: "核心定義",
        heading: "第 2 段 · Cluster（叢集）：把多台機器抽象為統一算力池",
        causalBridge: "工程師不再對單一實體機器下指令，而是對整個叢集宣告期望狀態。",
        takeaway: "Cluster 將多台實體伺服器抽象為統一算力池，改由系統依資源空位決定程式落點。",
        professorVoice:
          "把伺服器 A、B、C 交給 Kubernetes 統一納管後，這整群機器就稱為一個「叢集（Cluster）」。從這一刻起，工程師不再指定單台 IP，而是對整個叢集宣告期望目標，讓系統自己挑機器。",
        monitorTitle: "DEF · Cluster (叢集)",
        monitorCode:
          "[ Cluster 叢集 ]\n  ├── 伺服器 A\n  ├── 伺服器 B\n  └── 伺服器 C\n# 對外視為一個整體，統一交由 K8s 調度",
        highlightLines: [1, 2, 3, 4, 5],
        introduces: ["cluster"],
      },
      {
        id: "d3",
        speakerName: "Kelsey Hightower",
        nodeKind: "架構分工",
        heading: "第 3 段 · Control Plane（控制平面）vs Worker Node（工作節點）",
        causalBridge: "控制平面專責決策排程、工作節點專責運行容器，避免業務塞爆拖垮大腦。",
        takeaway: "Control Plane 是決策大腦（接單、驗證、排程），Worker Node 是執行手腳（提供算力跑業務容器）。",
        professorVoice:
          "叢集裡的機器嚴格拆成兩種角色。控制平面（Control Plane）是決策大腦，只管接單、驗證與排程，不跑業務網站；工作節點（Worker Node）則提供 CPU 與記憶體，專心執行你的應用程式。",
        monitorTitle: "ROLE · Control Plane vs Worker Node",
        monitorCode:
          "[ Control Plane 控制平面 ]  --> 決策大腦（接收指令、記錄狀態、排程）\n[ Worker Node 1 工作節點 ]  --> 實際執行應用程式與容器\n[ Worker Node 2 工作節點 ]  --> 實際執行應用程式與容器\n# 職責分離：避免業務流量暴增拖垮叢集大腦",
        highlightLines: [1, 2, 4],
        introduces: ["control-plane", "worker-node"],
      },
      {
        id: "d4",
        speakerName: "Kelsey Hightower",
        nodeKind: "總入口與真相庫",
        heading: "第 4 段 · kubectl → kube-apiserver → etcd 三段核心鏈路",
        causalBridge: "所有指令必須經唯一入口 kube-apiserver 驗證後，才能寫入 etcd。",
        takeaway: "kube-apiserver 是控制平面唯一驗證授權總入口，也是唯一可直接讀寫狀態真相庫 etcd 的元件。",
        professorVoice:
          "逐行追蹤指令怎麼穿過控制平面：kubectl 送出的請求一律先進入唯一總入口 kube-apiserver 驗證權限與格式。通過後，只有 kube-apiserver 有權把期望狀態寫入叢集真相庫 etcd，絕不允許其他元件繞過偷改。",
        monitorTitle: "FLOW 1 · 唯一入口與真相寫入",
        monitorCode:
          "kubectl          -> 簽署憑證並發送 HTTPS 宣告請求\nkube-apiserver   -> 唯一驗證入口（AuthN / AuthZ / Schema）\netcd             -> 持久化寫入 Desired State（叢集唯一真相）\n# 鐵律：所有讀寫狀態一律經由 kube-apiserver 統一協調",
        highlightLines: [2, 3, 4],
        introduces: ["kubectl", "kube-apiserver", "etcd"],
      },
      {
        id: "d5",
        speakerName: "Kelsey Hightower",
        nodeKind: "排程與落地",
        heading: "第 5 段 · kube-scheduler 排程指派與 kubelet 實機啟動",
        causalBridge: "排程器挑出最適合的工作節點後，由該節點的 kubelet 落地啟動容器。",
        takeaway: "kube-scheduler 監看未排程 Pod 並綁定最佳工作節點；節點上的 kubelet 負責啟動容器並回報心跳。",
        professorVoice:
          "期望狀態存進 etcd 後，kube-scheduler 立刻掃描工作節點剩餘資源，把新 Pod 指派給最適合的節點。接著駐守在該節點的 kubelet 領取指派清單、啟動容器並定時回報心跳，串起完整五元件協作鏈。",
        monitorTitle: "FLOW 2 · 完整五元件宣告式協作鏈",
        monitorCode:
          "kubectl        -> 送出期望狀態 YAML\nkube-apiserver -> 驗證請求並協調全叢集\netcd           -> 寫入期望狀態真相\nkube-scheduler -> 掃描資源並綁定最佳工作節點\nkubelet        -> 在工作節點啟動容器並持續回報心跳",
        highlightLines: [4, 5],
        introduces: ["kube-scheduler", "kubelet"],
      },
    ],
    quizzes: [
      {
        id: "quiz-doc-k8s-0",
        minBeatIdx: 0,
        question: "把多台伺服器整合成 Kubernetes Cluster（叢集）後，工程師部署服務的核心思維有什麼改變？",
        options: [
          "對整個叢集宣告期望目標，交由系統統一調度與故障補救",
          "仍須手動記錄每台伺服器 IP，逐台 SSH 登入重啟程式",
          "把所有程式全部集中塞進單一台效能最強的實體主機",
        ],
        answer: 0,
        explanation: "Cluster 將多台機器抽象為統一算力池，讓工程師改用宣告式目標取代易出錯的手動單機維運。",
      },
      {
        id: "quiz-doc-k8s-1",
        minBeatIdx: 3,
        question: "在控制平面架構中，哪一個元件是唯一驗證總入口，且唯一能直接讀寫 etcd？",
        options: ["kube-scheduler", "kube-apiserver", "kubelet"],
        answer: 1,
        explanation: "kube-apiserver 負責所有請求的身分認證、授權與格式檢核，也是整個控制平面唯一直接對接 etcd 的總樞紐。",
      },
      {
        id: "quiz-doc-k8s-2",
        minBeatIdx: 4,
        question: "當你透過 kubectl 送出新部署後，完整指令流的正確先後順序為何？",
        options: [
          "kubectl → kubelet → etcd → kube-scheduler → kube-apiserver",
          "kubectl → kube-apiserver → etcd → kube-scheduler → kubelet",
          "kubectl → kube-scheduler → kubelet → kube-apiserver → etcd",
        ],
        answer: 1,
        explanation: "請求先經 kube-apiserver 驗證寫入 etcd，再由 kube-scheduler 綁定節點，最後由該節點的 kubelet 啟動容器。",
      },
    ],
  },
  {
    id: "doc-kr-01-operator-pattern-crd",
    packId: "kuberay-campaign",
    shortTitle: "KubeRay 01 · Operator 原典",
    title: "認識 Operator Pattern：CRD、控制迴圈與 KubeRay",
    chapterRef: "KubeRay 原典 · 第 1 課",
    summary: "一行一行讀懂為何原生 K8s 管不動分散式 AI 拓撲，以及 CRD + Custom Controller 如何組成 KubeRay Operator。",
    professorId: "ion",
    lecturer: "Ion Stoica",
    lecturerTitle: "Ray 與分散式運算系統教授",
    accentHex: "#A3E635",
    beats: [
      {
        id: "kr-d1",
        speakerName: "Ion Stoica",
        nodeKind: "問題起源",
        heading: "第 1 段 · 原生 K8s 物件為什麼管不動分散式 AI 叢集？",
        causalBridge: "從原生 Pod 與 Deployment 的能力邊界出發，帶出領域專屬控制需求。",
        professorVoice:
          "先看左邊第 1 到第 4 行：原生 Kubernetes 已經內建了 Pod、Service 與 Deployment，它們管理無狀態網頁伺服器非常順手。但現在你要跑一個分散式 Ray AI 訓練叢集——它有 1 顆負責全局調度與 GCS 的 Head 節點、N 組不同 GPU 規格的 Worker 群組、還有嚴格的啟動順序與零停機升級規則。原生 Deployment 根本不懂「Head 先起來、Worker 再連 6379 埠註冊」這種領域知識！",
        monitorTitle: "KUBERNETES · 通用內建資源的邊界",
        monitorCode:
          "原生 Kubernetes 內建物件：\n  - Pod          (最小部署單位)\n  - K8s Service  (穩定網路入口)\n  - Deployment   (只懂保持 N 顆同質副本)\n\n缺口：分散式 Ray 叢集需要 Head + 多組 GPU Worker 的專屬拓撲與生命週期",
        highlightLines: [4, 6],
        introduces: ["operator-gap"],
      },
      {
        id: "kr-d2",
        speakerName: "Ion Stoica",
        nodeKind: "API 擴充",
        heading: "第 2 段 · CRD（CustomResourceDefinition）：教 K8s 認識新名詞",
        causalBridge: "要讓工程師用宣告式 YAML 描述 RayCluster，第一步得先擴充 API 字典。",
        professorVoice:
          "於是我們分成兩層擴充。第一層看高亮的第 2 到第 5 行：透過提交一份 `CRD`（自訂資源定義），向 `kube-apiserver` 註冊一個全新資源種類 `kind: RayCluster` 與它的合法欄位結構（headGroupSpec、workerGroupSpecs）。但注意一個關鍵陷阱：**只裝 CRD 就像只在字典裡印了新單字，提交 RayCluster YAML 後 etcd 會存起來，但不會有任何一顆 Pod 被啟動！**",
        monitorTitle: "LAYER 1 · CRD 定義 RayCluster 欄位規格",
        monitorCode:
          "apiVersion: ray.io/v1\nkind: RayCluster\nspec:\n  headGroupSpec:   { serviceType: ClusterIP, ... }\n  workerGroupSpecs: [ { groupName: gpu-workers, replicas: 4 } ]\n# 注意：CRD 只負責讓 apiserver 驗證並存入 YAML，不會自己開 Pod！",
        highlightLines: [2, 4, 5, 6],
        introduces: ["crd"],
      },
      {
        id: "kr-d3",
        speakerName: "Ion Stoica",
        nodeKind: "控制迴圈",
        heading: "第 3 段 · Custom Controller 與 KubeRay Operator Reconcile 迴圈",
        causalBridge: "光有 CRD 規格不會動，必須配上一支持續調和實際狀態的程式。",
        professorVoice:
          "這就是第二層主角——「Operator Pattern」！我們把資深分散式系統工程師的維運手冊寫成 Go 程式 `kuberay-operator`，讓它常駐在叢集裡跑無限 Reconcile 控制迴圈（看高亮第 2–4 行）：一旦監看到有新的 `RayCluster` 物件寫入，Operator 就自動先建立 Head Pod 與五埠 Head Service，再依 `workerGroupSpecs` 拉起所有 GPU Worker Pod 並把位址串接起來。平常用 `helm install kuberay-operator` 就是一次把 CRD 跟這支控制器打包裝好！",
        monitorTitle: "LAYER 2 · kuberay-operator Reconcile 調和流程",
        monitorCode:
          "helm install kuberay-operator kuberay/kuberay-operator\n  ├── Watch RayCluster CRD 變更\n  ├── Diff 期望拓撲 vs 實際運行中的 Pod / Service\n  └── Reconcile：自動建立 Head Service + Head Pod + Worker Pods",
        highlightLines: [2, 3, 4],
        introduces: ["operator-pattern", "kuberay-operator", "helm"],
      },
    ],
    quizzes: [
      {
        id: "quiz-doc-kr-1",
        question: "如果只在 Kubernetes 叢集安裝了 RayCluster 的 CRD，卻沒有啟動 kuberay-operator 控制器，提交 RayCluster YAML 後會發生什麼事？",
        options: [
          "apiserver 會接受並存入該物件規格，但不會有任何 Ray Head 或 Worker Pod 被自動建立",
          "kube-scheduler 會自動讀懂 headGroupSpec 並直接建立所有 GPU Worker",
          "etcd 會立刻崩潰重啟",
        ],
        answer: 0,
        explanation: "CRD 僅擴充 API Schema 與儲存能力；真正負責將 RayCluster 期望拓撲轉化為底層 Pod 與 Service 的是 kuberay-operator 的 Reconcile 迴圈。",
      },
    ],
  },
  {
    id: "doc-paper-robotics-control-survey",
    packId: "review-paper",
    shortTitle: "論文綜述 · 機器人控制全棧",
    title: "現代足式與人形機器人控制架構綜述",
    chapterRef: "論文精讀 · 控制綜述",
    summary: "從傳統 ZMP 靜態步行、剛體動力學模型預測控制（MPC）到 Sim-to-Real 強化學習（RL）的演進脈絡與痛點。",
    professorId: "tedrake",
    lecturer: "Russ Tedrake",
    lecturerTitle: "機器人控制與動力學教授",
    accentHex: "#F2BE78",
    beats: [
      {
        id: "rob-p1",
        speakerName: "Russ Tedrake",
        nodeKind: "歷史演進",
        heading: "第 1 段 · 為什麼早期人形機器人走路總是彎膝像企鵝？",
        causalBridge: "先理解 2000 年代 ZMP 準靜態步行的根本限制，才能看懂現代動態控制。",
        professorVoice:
          "打開任何一本機器人控制 Review Paper 的第一章，都會先談 ASIMO 時代的 ZMP（零力矩點）準靜態控制。看左邊第 1–3 行：ZMP 要求機器人每一步的重心投影都不能跑出腳掌支撐多邊形，好處是數學上保證不摔倒；代價是膝蓋必須永遠微彎、步幅極小、而且只要地面多出一塊沒建圖的碎石頭立刻失去平衡。這逼著學界轉向真正的「動態平衡控制」。",
        monitorTitle: "SECTION 1 · ZMP 準靜態步行的數學邊界",
        monitorCode:
          "1. ZMP 約束：p_zmp ∈ SupportPolygon(腳底接觸面)\n2. 優點：將高維非線性動力學簡化為線性倒單擺（LIPM）\n3. 痛點：無法騰空奔跑、抗未知外力干擾極弱、能耗高",
        highlightLines: [1, 3],
        introduces: ["zmp", "lipm"],
      },
      {
        id: "rob-p2",
        speakerName: "Russ Tedrake",
        nodeKind: "模型控制",
        heading: "第 2 段 · 模型預測控制（MPC）＋ 全身動力學控制（WBC）",
        causalBridge: "為了跑跳與抗踢，控制界把剛體動力學寫進即時最佳化問題。",
        professorVoice:
          "2018 年 MIT Cheetah 3 與 ANYmal 掀起了 MPC＋WBC 的黃金時代。請盯緊高亮的第 2 與第 3 行：高層 MPC 以 50Hz 往前預測未來 0.5 秒的質心軌跡與足端反作用力，並明確寫進地面摩擦錐約束 |F_xy| ≤ μ·F_z 防止打滑；底層 WBC 則以 500Hz 解剛體方程 M(q)q̈ + Cq̇ + g = τ + JᵀF，把期望接觸力換算成每顆無刷馬達的精準電流！",
        monitorTitle: "SECTION 2 · 分層最佳化架構（MPC + WBC）",
        monitorCode:
          "1. 狀態估測器（500Hz）：融合 IMU + 關節編碼器估算機身姿態\n2. 高層 MPC（50Hz）：求解未來 0.5s 接觸力，滿足摩擦錐 |F_xy| ≤ μ F_z\n3. 底層 WBC（500Hz）：M(q)q̈ + C(q,q̇)q̇ + g(q) = τ + JᵀF\n4. 瓶頸：嚴重依賴精確物理建模，遇泥濘／柔軟地形易失效",
        highlightLines: [2, 3, 4],
        introduces: ["mpc", "wbc", "friction-cone"],
      },
      {
        id: "rob-p3",
        speakerName: "Russ Tedrake",
        nodeKind: "前沿融合",
        heading: "第 3 段 · 強化學習（RL）與 Sim-to-Real 如何跨越建模鴻溝？",
        causalBridge: "純數學模型在極端未知地形失效，開啟了 GPU 大規模並行模擬訓練。",
        professorVoice:
          "看高亮的第 2 到第 4 行：最近五年最大的範式轉移，是在 Isaac Gym／MJX 裡用單張 GPU 同時跑 4,096 隻機器狗，透過領域隨機化（Domain Randomization）隨機變動地面摩擦、馬達延遲與負載重量，訓練出端到端神經網路策略 π_θ(a|o) 直接輸出關節目標角給底層 1kHz PD 迴路！今天的實戰共識已經不再是「物理模型 vs RL 二選一」，而是把物理約束放進獎勵函數與安全濾波器，同時擁有 RL 的強悍泛化力與物理控制的安全保證。",
        monitorTitle: "SECTION 3 · Sim-to-Real 強化學習閉迴路",
        monitorCode:
          "1. 並行模擬：4,096 環境同步採樣 + Domain Randomization（摩擦/質量/延遲）\n2. 策略網路 π_θ(aₜ | oₜ)：50Hz 輸出目標關節角 q_target\n3. 底層執行：τ = Kₚ(q_target − q) − K_d·q̇  (1000Hz 高頻阻尼保護)\n4. 關鍵痛點：感測延遲與實機致動器飽和若未對齊模擬，上機即震盪",
        highlightLines: [2, 3, 4],
        introduces: ["sim-to-real", "domain-randomization", "pd-lowlevel"],
      },
    ],
    quizzes: [
      {
        id: "quiz-doc-rob-1",
        question: "在現代 Sim-to-Real 足式機器人架構中，50Hz 強化學習策略網路輸出目標關節角後，底層為什麼仍普遍保留 1000Hz 的 PD 控制迴路？",
        options: [
          "提供高頻率虛擬彈簧與阻尼煞車保護，讓關節在神經網路兩次推論間隔內依然穩定柔順",
          "因為神經網路無法輸出浮點數",
          "為了把機器人退回 ZMP 準靜態步行模式",
        ],
        answer: 0,
        explanation: "高層 RL 策略負責 50Hz 步態與地形適應決策，底層 1kHz PD 迴路負責即時力矩追蹤與衝擊阻尼穩定。",
      },
    ],
  },
];

/** Map backend /api/lecture/pack-lessons JSON into DocSeminarLesson[] cleanly */
export function parsePackLessonsPayload(payload: unknown): DocSeminarLesson[] {
  if (!payload || typeof payload !== "object") return [];
  const rawList = (payload as { lessons?: unknown[] }).lessons;
  if (!Array.isArray(rawList)) return [];

  const speakerMap: Record<string, string> = {
    kai: "阿凱 · 系統維運工程師",
    lin: "Kelsey Hightower",
    yu: "小羽 · 叢集架構工程師",
  };

  const out: DocSeminarLesson[] = [];
  for (const item of rawList) {
    if (!item || typeof item !== "object") continue;
    const obj = item as Record<string, unknown>;
    const rawDialogue = Array.isArray(obj.dialogue) ? obj.dialogue : [];
    if (rawDialogue.length === 0) continue;

    const lecturer = String(obj.lecturer ?? "Kelsey Hightower");
    const packId = obj.packId === "kuberay-campaign" ? "kuberay-campaign" : "k8s-campaign";
    const orderNum = Number(obj.order ?? 1);
    const shortPrefix = packId === "kuberay-campaign" ? `KubeRay ${String(orderNum).padStart(2, "0")}` : `K8s ${String(orderNum).padStart(2, "0")}`;
    const fullTitle = String(obj.title ?? "原典精讀");

    const beats: DocSeminarBeat[] = rawDialogue.map((d, idx) => {
      const turn = d as Record<string, unknown>;
      const spRaw = String(turn.speaker ?? "");
      const speakerName = speakerMap[spRaw] ?? lecturer;
      const monTitle = String(turn.monitorTitle ?? `第 ${idx + 1} 段`);
      const rawKind = String(turn.nodeKind ?? "逐段解說").trim();
      const kindMap: Record<string, string> = {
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
      return {
        id: String(turn.id ?? `turn-${idx + 1}`),
        speakerName,
        nodeKind: kindMap[rawKind.toLowerCase()] ?? rawKind,
        heading: `第 ${idx + 1} 段 · ${monTitle}`,
        causalBridge: String(turn.causalBridge ?? ""),
        // the way from one idea to the next is not a note
        takeaway: rawKind.toLowerCase() === "transition" || !turn.monitorTitle ? "" : String(turn.text ?? ""),
        professorVoice: String(turn.text ?? ""),
        monitorTitle: monTitle,
        monitorCode: String(turn.monitorCode ?? obj.initialMonitorCode ?? ""),
        highlightLines: Array.isArray(turn.highlightLines)
          ? turn.highlightLines.map((n) => Number(n)).filter((n) => Number.isFinite(n))
          : [],
        introduces: Array.isArray(turn.introduces) ? turn.introduces.map(String) : [],
      };
    });

    const rawQuiz = Array.isArray(obj.quiz) ? obj.quiz : [];
    const quizzes: SeminarQuizItem[] = rawQuiz
      .map((q, qIdx) => {
        const qq = q as Record<string, unknown>;
        const opts = Array.isArray(qq.options) ? qq.options.map(String) : [];
        if (opts.length < 2) return null;
        return {
          id: String(qq.id ?? `quiz-${qIdx}`),
          question: String(qq.question ?? ""),
          options: opts,
          answer: Number(qq.answer ?? 0),
          explanation: String(qq.explanation ?? ""),
        };
      })
      .filter((x): x is SeminarQuizItem => x !== null);

    out.push({
      id: String(obj.id ?? `doc-${out.length}`),
      packId,
      shortTitle: `${shortPrefix} · ${fullTitle.replace(/^第 \d+ 關：/, "")}`,
      title: fullTitle,
      chapterRef: String(obj.chapterRef ?? shortPrefix),
      summary: String(obj.summary ?? ""),
      professorId: String(obj.professorId ?? (packId === "kuberay-campaign" ? "ion" : "kelsey")),
      lecturer,
      lecturerTitle: String(obj.lecturerTitle ?? ""),
      accentHex: packId === "kuberay-campaign" ? "#A3E635" : "#5DDEFA",
      beats,
      quizzes,
      predictions: guessesOf(String(obj.id ?? ""), quizzes),
    });
  }
  return out;
}

export function fallbackEquationSeminar(lesson: LivingEquationLesson): EquationSeminarScript {
  const existing = EQUATION_SEMINARS[lesson.id];
  if (existing) return existing;
  const prof = professorForName(lesson.lecturer);
  return {
    lessonId: lesson.id,
    professorId: prof.id,
    professorName: lesson.lecturer,
    professorTitle: lesson.lecturerTitle,
    accentHex: prof.accentHex,
    syllabusSummary: lesson.summary,
    beats: lesson.steps.map((st, idx) => ({
      id: `${lesson.id}-beat-${idx + 1}`,
      stageTag: `第 ${idx + 1} 步`,
      heading: st.label,
      professorVoice: st.chalkNote,
      focusStepIdx: idx,
      focusSymbolIds: st.highlightSymbolIds,
      suggestedQuestions: ["這一步的代數結構為什麼這樣寫？", "如果拿掉其中一項會發生什麼事？"],
    })),
    quizzes: [],
  };
}
