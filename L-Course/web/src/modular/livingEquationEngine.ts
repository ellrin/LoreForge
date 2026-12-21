/**
 * Lore Living Equations Core Engine (aligned with LoreForge docs/living-equations.md & commons/ui/plot/)
 * Pure deterministic math evaluator supporting:
 *   - Color-coded notation roles (matching lore-notation)
 *   - Live curve f(x; θ), numerical derivative ∂f/∂x, family-of-curves overlay, and ghost baseline
 *   - Normalized first-order parameter sensitivity bars (∂f/∂θ_i)
 *   - Smooth parameter-sweep animation specs
 */

export interface NotationSymbolDef {
  id: string;
  symbol: string;
  tex: string;
  color: string;
  nameZh: string;
  fullNameEn: string;
  unit: string;
  intuition: string;
  pitfall: string;
  relatedIds: string[];
}

export interface EquationParamDef {
  key: string;
  symbolId: string;
  label: string;
  min: number;
  max: number;
  step: number;
  defaultValue: number;
  unit?: string;
}

export interface DerivationStepDef {
  label: string;
  /** KaTeX source with semantic \textcolor{#hex}{...} matching NotationSymbolDef.color */
  tex: string;
  /** Lecturer blackboard commentary spoken/shown during derivation playback */
  chalkNote: string;
  /** Symbol IDs newly emphasized in this step */
  highlightSymbolIds: string[];
}

export interface LivingEquationLesson {
  id: string;
  shortTitle: string;
  title: string;
  discipline: string;
  lecturer: string;
  lecturerTitle: string;
  summary: string;
  xLabel: string;
  yLabel: string;
  /** Accurate label for the derivative/rate-of-change mode matching this lesson's variables */
  derivativeLabel: string;
  xMin: number;
  xMax: number;
  yMin: number;
  yMax: number;
  /** Default operating point X where tangent & sensitivity are measured */
  defaultProbeX: number;
  /** Optional horizontal reference target line (e.g. PID target = 1.0) */
  targetY?: { value: number; label: string };
  /** Parameter swept when user presses "動起來 ▶" */
  animateParamKey: string;
  /** Curve family values for the sweep parameter */
  familyValues: number[];
  params: EquationParamDef[];
  symbols: NotationSymbolDef[];
  steps: DerivationStepDef[];
  /** Evaluate y = f(x, params) cleanly without eval */
  evalFn: (x: number, p: Record<string, number>) => number;
  /** Crisp human-readable engineering metric strip for current params */
  readoutFn: (probeX: number, p: Record<string, number>) => Array<{ label: string; value: string; warn?: boolean }>;
}

/** Semantic Lore Notation Palette (accessible on dark slate & ivory paper) */
export const ROLE_COLORS = {
  cyan: "#5CE1FF",
  emerald: "#4ADE80",
  amber: "#FCD34D",
  rose: "#FB7185",
  violet: "#C084FC",
} as const;

function simulatePidResponse(t: number, kp: number, kd: number, ki: number): number {
  const steps = Math.max(1, Math.min(180, Math.round(t / 0.025)));
  const dt = t / steps;
  let pos = 0;
  let vel = 0;
  let integ = 0;
  for (let i = 0; i < steps; i++) {
    const err = 1.0 - pos;
    integ = Math.max(-2, Math.min(2, integ + err * dt));
    const acc = kp * err + ki * integ - kd * vel;
    vel += acc * dt;
    pos += vel * dt;
  }
  return Math.max(-0.25, Math.min(1.75, pos));
}

export const LIVING_EQUATION_LESSONS: LivingEquationLesson[] = [
  // 1. Robotics PID Control
  {
    id: "math-robotics-pid",
    shortTitle: "關節 PID 阻尼",
    title: "機器人關節 PID 閉迴路與微分阻尼",
    discipline: "機器人控制",
    lecturer: "Russ Tedrake",
    lecturerTitle: "控制理論與動力學教授",
    summary: "觀察比例彈簧力 Kp、微分煞車阻尼 Kd 與積分消除靜態誤差 Ki 如何共同雕塑關節到達目標角度的軌跡。",
    xLabel: "時間 t (s)",
    yLabel: "關節角度 q(t)",
    derivativeLabel: "角速度 dq/dt",
    xMin: 0,
    xMax: 3.5,
    yMin: 0,
    yMax: 1.6,
    defaultProbeX: 1.1,
    targetY: { value: 1.0, label: "目標角度 q = 1.0" },
    animateParamKey: "kd",
    familyValues: [0.4, 1.2, 2.4, 4.0],
    params: [
      { key: "kp", symbolId: "kp", label: "比例增益 Kp", min: 1.0, max: 12.0, step: 0.2, defaultValue: 5.2 },
      { key: "kd", symbolId: "kd", label: "微分阻尼 Kd", min: 0.2, max: 5.0, step: 0.1, defaultValue: 1.8 },
      { key: "ki", symbolId: "ki", label: "積分增益 Ki", min: 0.0, max: 2.0, step: 0.1, defaultValue: 0.2 },
    ],
    symbols: [
      {
        id: "kp",
        symbol: "K_p",
        tex: "\\textcolor{#5CE1FF}{K_p}",
        color: ROLE_COLORS.cyan,
        nameZh: "比例增益",
        fullNameEn: "Proportional Gain",
        unit: "N·m / rad",
        intuition: "把關節拉回目標的「虛擬彈簧硬度」。越大反應越快，但單獨拉太高會讓機械臂來回劇烈震盪。",
        pitfall: "新手常只調高 Kp 想消誤差，結果造成高頻抖動甚至觸發過電流保護。",
        relatedIds: ["kd", "err"],
      },
      {
        id: "kd",
        symbol: "K_d",
        tex: "\\textcolor{#4ADE80}{K_d}",
        color: ROLE_COLORS.emerald,
        nameZh: "微分阻尼",
        fullNameEn: "Derivative Damping Gain",
        unit: "N·m·s / rad",
        intuition: "與角速度反向的「虛擬油壓煞車」，吸收多餘動能，把過衝震盪壓平。",
        pitfall: "若編碼器雜訊大或取樣延遲高，過大的 Kd 會放大雜訊造成高頻嗡鳴。",
        relatedIds: ["kp", "err"],
      },
      {
        id: "ki",
        symbol: "K_i",
        tex: "\\textcolor{#FCD34D}{K_i}",
        color: ROLE_COLORS.amber,
        nameZh: "積分增益",
        fullNameEn: "Integral Gain",
        unit: "N·m / (rad·s)",
        intuition: "隨時間累積殘餘誤差，慢慢把靜摩擦或輕微負重造成的「差一點點」補滿。",
        pitfall: "若手臂被卡住無法移動，積分項會持續暴衝（積分飽和 Windup），脫困瞬間暴衝傷機。",
        relatedIds: ["err", "gq"],
      },
      {
        id: "err",
        symbol: "e(t)",
        tex: "\\textcolor{#C084FC}{e(t)}",
        color: ROLE_COLORS.violet,
        nameZh: "角度誤差",
        fullNameEn: "Tracking Error",
        unit: "rad",
        intuition: "目標角度減去感測器量到的實際角度，也就是此刻馬達還要追上的距離。",
        pitfall: "若關節正負號座標系定義反了，負回授會變正回授，手臂立刻往反方向甩飛。",
        relatedIds: ["kp", "kd"],
      },
      {
        id: "gq",
        symbol: "g(q)",
        tex: "\\textcolor{#FB7185}{g(q)}",
        color: ROLE_COLORS.rose,
        nameZh: "重力前饋項",
        fullNameEn: "Gravity Feedforward Torque",
        unit: "N·m",
        intuition: "依據目前手臂伸展姿態，提前算出抵銷自身重量所需的力矩，不必等垂頭才靠誤差補救。",
        pitfall: "手抓重物時若未更新末端負載質量，g(q) 會低估重力矩而出現靜態下垂。",
        relatedIds: ["kp", "ki"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 定義即時關節角度誤差",
        tex: "\\textcolor{#C084FC}{e(t)} = q_{\\text{target}}(t) - q(t)",
        chalkNote: "先把「想去的目標」減掉「現在的位置」，得到控制器唯一的依據：誤差訊號 e(t)。",
        highlightSymbolIds: ["err"],
      },
      {
        label: "步驟 2 · 比例、積分、微分三項合成閉迴路力矩",
        tex: "u(t) = \\textcolor{#5CE1FF}{K_p}\\,\\textcolor{#C084FC}{e(t)} + \\textcolor{#FCD34D}{K_i}\\int_0^t \\textcolor{#C084FC}{e(\\tau)}\\,d\\tau + \\textcolor{#4ADE80}{K_d}\\,\\frac{d\\textcolor{#C084FC}{e(t)}}{dt}",
        chalkNote: "青色 Kp 負責猛拉、綠色 Kd 當阻尼煞車壓平震盪、琥珀色 Ki 慢慢消掉殘餘靜態誤差。",
        highlightSymbolIds: ["kp", "kd", "ki"],
      },
      {
        label: "步驟 3 · 疊加剛體重力前饋補償",
        tex: "\\tau = u(t) + \\textcolor{#FB7185}{g(q)}",
        chalkNote: "加上紅色的重力前饋 g(q) 先把手臂重量撐住，讓 PID 專心處理動態追蹤而非苦撐重力。",
        highlightSymbolIds: ["gq"],
      },
    ],
    evalFn: (x, p) => (x <= 0.001 ? 0 : simulatePidResponse(x, p.kp, p.kd, p.ki)),
    readoutFn: (_probeX, p) => {
      let peak = 0;
      for (let t = 0.05; t <= 3.5; t += 0.07) {
        peak = Math.max(peak, simulatePidResponse(t, p.kp, p.kd, p.ki));
      }
      const overshootPct = Math.max(0, (peak - 1.0) * 100);
      const zeta = p.kd / (2 * Math.sqrt(Math.max(0.1, p.kp)));
      return [
        { label: "超調量", value: `${overshootPct.toFixed(1)}%`, warn: overshootPct > 18 },
        { label: "阻尼比 ζ", value: zeta.toFixed(2), warn: zeta < 0.45 },
        {
          label: "狀態",
          value:
            zeta < 0.55
              ? "欠阻尼震盪"
              : zeta < 0.95
                ? "低超調欠阻尼收斂"
                : zeta <= 1.15
                  ? "臨界阻尼收斂"
                  : "過阻尼偏慢",
        },
      ];
    },
  },

  // 2. Focal Loss
  {
    id: "math-focal-loss",
    shortTitle: "Focal Loss 聚焦",
    title: "Focal Loss 困難樣本聚焦損失",
    discipline: "深度學習",
    lecturer: "Andrej Karpathy",
    lecturerTitle: "深度學習與模型訓練大師",
    summary: "透過調製因子 (1 − pₜ)ᵞ 自動壓低簡單樣本的損失與梯度，逼迫模型專注學習難分類前景樣本。",
    xLabel: "目標預測機率 pₜ",
    yLabel: "損失值 L_FL",
    derivativeLabel: "梯度變化 dL/dpₜ",
    xMin: 0.02,
    xMax: 0.99,
    yMin: 0,
    yMax: 2.2,
    defaultProbeX: 0.65,
    animateParamKey: "gamma",
    familyValues: [0, 0.5, 1, 2, 5],
    params: [
      { key: "gamma", symbolId: "gamma", label: "聚焦指數 γ", min: 0, max: 5, step: 0.1, defaultValue: 2.0 },
      { key: "alpha", symbolId: "alpha", label: "類別平衡係數 α", min: 0.1, max: 1.0, step: 0.05, defaultValue: 0.5 },
    ],
    symbols: [
      {
        id: "pt",
        symbol: "p_t",
        tex: "\\textcolor{#5CE1FF}{p_t}",
        color: ROLE_COLORS.cyan,
        nameZh: "目標類別預測機率",
        fullNameEn: "Predicted Target Probability",
        unit: "無因次 [0, 1]",
        intuition: "模型對正確答案有多有把握。越接近 1 代表這是「已經很會的簡單樣本」。",
        pitfall: "資料極度不平衡時，大量簡單背景樣本（pₜ > 0.8）的微小誤差總和會淹沒少數困難前景樣本。",
        relatedIds: ["gamma", "alpha"],
      },
      {
        id: "gamma",
        symbol: "\\gamma",
        tex: "\\textcolor{#4ADE80}{\\gamma}",
        color: ROLE_COLORS.emerald,
        nameZh: "聚焦指數",
        fullNameEn: "Focusing Parameter",
        unit: "無因次 ≥ 0",
        intuition: "γ = 0 時退化為標準交叉熵；γ 越大，簡單樣本（高 pₜ）的權重被指數級壓成接近零。",
        pitfall: "γ 設太高（如 > 5）容易讓訓練過度追逐標註錯誤的離群雜訊樣本。",
        relatedIds: ["pt", "alpha"],
      },
      {
        id: "alpha",
        symbol: "\\alpha_t",
        tex: "\\textcolor{#FCD34D}{\\alpha_t}",
        color: ROLE_COLORS.amber,
        nameZh: "類別平衡係數",
        fullNameEn: "Class Balance Factor",
        unit: "無因次 (0, 1]",
        intuition: "線性放大稀有正樣本的話語權，與 γ 的難易度調權相輔相成。",
        pitfall: "只調 α 不調 γ，依然無法區分「簡單背景」與「困難邊界」。",
        relatedIds: ["gamma", "pt"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 標準交叉熵損失",
        tex: "\\mathcal{L}_{\\mathrm{CE}} = -\\log(\\textcolor{#5CE1FF}{p_t})",
        chalkNote: "標準交叉熵對所有樣本一視同仁；即使 pₜ = 0.8，累積上萬個簡單背景像素依然會主導梯度。",
        highlightSymbolIds: ["pt"],
      },
      {
        label: "步驟 2 · 乘上動態聚焦調製因子",
        tex: "\\mathcal{L}_{\\mathrm{FL}} = -\\textcolor{#FCD34D}{\\alpha_t}\\,(1 - \\textcolor{#5CE1FF}{p_t})^{\\textcolor{#4ADE80}{\\gamma}}\\log(\\textcolor{#5CE1FF}{p_t})",
        chalkNote: "當 pₜ > 0.6 時，調製因子 (1 − pₜ)ᵞ 會迅速將簡單樣本的損失與梯度壓近歸零，只留困難邊界驅動更新。",
        highlightSymbolIds: ["gamma", "alpha"],
      },
    ],
    evalFn: (x, p) => {
      const clamped = Math.max(0.005, Math.min(0.999, x));
      return -p.alpha * Math.pow(1 - clamped, p.gamma) * Math.log(clamped);
    },
    readoutFn: (probeX, p) => {
      const ce = -p.alpha * Math.log(Math.max(0.005, probeX));
      const fl = -p.alpha * Math.pow(1 - probeX, p.gamma) * Math.log(Math.max(0.005, probeX));
      const ratio = ce > 1e-6 ? (fl / ce) * 100 : 100;
      return [
        { label: `在 pₜ=${probeX.toFixed(2)} 損失`, value: fl.toFixed(3) },
        { label: "相對交叉熵保留", value: `${ratio.toFixed(1)}%` },
        { label: "聚焦強度", value: p.gamma < 0.2 ? "等同標準交叉熵" : p.gamma > 3.5 ? "強聚焦困難樣本" : "平衡聚焦" },
      ];
    },
  },

  // 3. K8s HPA Auto-Scaling
  {
    id: "math-k8s-hpa",
    shortTitle: "HPA 自動擴容",
    title: "Kubernetes HPA 自動水平擴容公式",
    discipline: "K8s 自動伸縮",
    lecturer: "Brendan Burns",
    lecturerTitle: "容器與分散式架構大師",
    summary: "檢視實測平均 CPU 負載與安全目標線的比值如何經過無條件進位（ceil），產生階梯式彈升的 Pod 副本數量。",
    xLabel: "實測平均 CPU 使用率 (%)",
    yLabel: "建議目標副本數 (Pods)",
    derivativeLabel: "擴容敏感率",
    xMin: 10,
    xMax: 100,
    yMin: 0,
    yMax: 12,
    defaultProbeX: 82,
    animateParamKey: "curPods",
    familyValues: [1, 2, 4, 6],
    params: [
      { key: "curPods", symbolId: "ncur", label: "現有副本數 N_cur", min: 1, max: 6, step: 1, defaultValue: 3, unit: "個" },
      { key: "targetCpu", symbolId: "mtgt", label: "目標安全線 M_target", min: 30, max: 80, step: 5, defaultValue: 50, unit: "%" },
    ],
    symbols: [
      {
        id: "ncur",
        symbol: "N_{\\text{cur}}",
        tex: "\\textcolor{#5CE1FF}{N_{\\text{cur}}}",
        color: ROLE_COLORS.cyan,
        nameZh: "現有副本數",
        fullNameEn: "Current Ready Replicas",
        unit: "Pods",
        intuition: "此刻正在承接線上流量的健康 Pod 數量。",
        pitfall: "尚未通過 ReadinessProbe 的新 Pod 不計入就緒分母，以免誤判而過度擴容。",
        relatedIds: ["mcur", "mtgt"],
      },
      {
        id: "mcur",
        symbol: "M_{\\text{cur}}",
        tex: "\\textcolor{#FCD34D}{M_{\\text{cur}}}",
        color: ROLE_COLORS.amber,
        nameZh: "實測平均指標",
        fullNameEn: "Current Metric Value",
        unit: "% CPU",
        intuition: "Metrics Server 每 15 秒彙整一次所有就緒 Pod 的平均資源負載。",
        pitfall: "若 Pod 沒寫 requests.cpu，HPA 無法換算百分比會直接拒絕擴容。",
        relatedIds: ["mtgt", "ncur"],
      },
      {
        id: "mtgt",
        symbol: "M_{\\text{target}}",
        tex: "\\textcolor{#4ADE80}{M_{\\text{target}}}",
        color: ROLE_COLORS.emerald,
        nameZh: "目標安全水位",
        fullNameEn: "Desired Target Utilization",
        unit: "% CPU",
        intuition: "希望單顆 Pod 維持的理想負載天花板（線上服務通常設 50%–70% 留緩衝）。",
        pitfall: "設成 95% 等快爆才擴容，等新容器啟動完早就雪崩了。",
        relatedIds: ["mcur", "ceil"],
      },
      {
        id: "ceil",
        symbol: "\\lceil x \\rceil",
        tex: "\\textcolor{#FB7185}{\\lceil x \\rceil}",
        color: ROLE_COLORS.rose,
        nameZh: "無條件進位",
        fullNameEn: "Ceiling Function",
        unit: "整數",
        intuition: "寧可多開 1 顆副本留餘裕，也絕不四捨五入讓系統滿載。",
        pitfall: "搭配 stabilizationWindow 避免流量小抖動造成副本反覆開關（Thrashing）。",
        relatedIds: ["ncur", "mtgt"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 計算目前負載超標倍率",
        tex: "r = \\frac{\\textcolor{#FCD34D}{M_{\\text{cur}}}}{\\textcolor{#4ADE80}{M_{\\text{target}}}}",
        chalkNote: "如果目標安全線是 50%，實測衝到 85%，代表目前每顆 Pod 扛了 1.7 倍負載。",
        highlightSymbolIds: ["mcur", "mtgt"],
      },
      {
        label: "步驟 2 · 乘以現有副本數並無條件進位",
        tex: "N_{\\text{desired}} = \\textcolor{#FB7185}{\\left\\lceil} \\textcolor{#5CE1FF}{N_{\\text{cur}}} \\times \\frac{\\textcolor{#FCD34D}{M_{\\text{cur}}}}{\\textcolor{#4ADE80}{M_{\\text{target}}}} \\textcolor{#FB7185}{\\right\\rceil}",
        chalkNote: "注意右側階梯曲線的跳升門檻：一跨過臨界值立刻整數進位補齊副本！",
        highlightSymbolIds: ["ncur", "ceil"],
      },
    ],
    evalFn: (x, p) => Math.max(1, Math.min(12, Math.ceil(p.curPods * (x / Math.max(10, p.targetCpu))))),
    readoutFn: (probeX, p) => {
      const desired = Math.max(1, Math.ceil(p.curPods * (probeX / p.targetCpu)));
      const delta = desired - p.curPods;
      return [
        { label: `CPU ${probeX.toFixed(0)}% 目標副本`, value: `${desired} Pods` },
        { label: "副本變動", value: delta > 0 ? `+${delta} 擴容` : delta < 0 ? `${delta} 縮容` : "維持不變", warn: delta >= 4 },
        { label: "負載倍率", value: `${(probeX / p.targetCpu).toFixed(2)}×` },
      ];
    },
  },

  // 4. Transformer Scaled Dot-Product Attention & Softmax Temperature
  {
    id: "math-llm-attention",
    shortTitle: "Transformer 注意力",
    title: "Transformer 縮放點積注意力與溫度集中度",
    discipline: "大型語言模型",
    lecturer: "Andrej Karpathy",
    lecturerTitle: "深度學習與模型訓練大師",
    summary: "觀察維度縮放 √dk 與溫度參數 τ 如何決定 Softmax 注意力是「銳利鎖定單一關鍵詞」還是「均勻分散掃描全句」。",
    xLabel: "目標詞分數差 Δ(q·k)",
    yLabel: "主目標注意力權重 w*",
    derivativeLabel: "注意力斜率 dw*/dΔ",
    xMin: -3,
    xMax: 5,
    yMin: 0,
    yMax: 1.05,
    defaultProbeX: 1.8,
    animateParamKey: "temp",
    familyValues: [0.35, 0.75, 1.4, 3.0],
    params: [
      { key: "temp", symbolId: "dk", label: "縮放溫度 τ (∝ √dk)", min: 0.25, max: 3.5, step: 0.05, defaultValue: 1.0 },
      { key: "others", symbolId: "kvec", label: "上下文干擾詞數", min: 2, max: 16, step: 1, defaultValue: 5, unit: "個" },
    ],
    symbols: [
      {
        id: "qvec",
        symbol: "Q",
        tex: "\\textcolor{#5CE1FF}{Q}",
        color: ROLE_COLORS.cyan,
        nameZh: "查詢向量",
        fullNameEn: "Query Matrix",
        unit: "ℝ^(n×dk)",
        intuition: "當前正在解讀的詞「正在向整句話打聽什麼線索」。",
        pitfall: "忘記乘上投影矩陣 W_Q 而直接拿詞嵌入點積，會讓注意力只能對稱匹配相同詞。",
        relatedIds: ["kvec", "vvec"],
      },
      {
        id: "kvec",
        symbol: "K",
        tex: "\\textcolor{#4ADE80}{K}",
        color: ROLE_COLORS.emerald,
        nameZh: "索引向量",
        fullNameEn: "Key Matrix",
        unit: "ℝ^(n×dk)",
        intuition: "上下文每個詞身上貼的「可被檢索的語意標籤」。",
        pitfall: "KV Cache 隨序列長度線性膨脹，是長上下文推論最先撞到的 GPU 顯存牆。",
        relatedIds: ["qvec", "dk"],
      },
      {
        id: "vvec",
        symbol: "V",
        tex: "\\textcolor{#FCD34D}{V}",
        color: ROLE_COLORS.amber,
        nameZh: "內容向量",
        fullNameEn: "Value Matrix",
        unit: "ℝ^(n×dv)",
        intuition: "比對命中後真正要搬過來加權融合的語意資訊本身。",
        pitfall: "別把 Key 和 Value 混為一談：Key 決定「要不要看它」，Value 決定「看它之後帶走什麼」。",
        relatedIds: ["qvec", "kvec"],
      },
      {
        id: "dk",
        symbol: "\\sqrt{d_k}",
        tex: "\\textcolor{#FB7185}{\\sqrt{d_k}}",
        color: ROLE_COLORS.rose,
        nameZh: "維度縮放因子",
        fullNameEn: "Dimension Scaling Factor",
        unit: "無因次",
        intuition: "高維點積方差會隨 dk 線性變大；除以 √dk 把方差拉回 1，避免 Softmax 飽和梯度歸零。",
        pitfall: "拿掉 √dk 後，Softmax 會瞬間極端化成 0/1 單點尖峰，導致深層網路梯度消失。",
        relatedIds: ["qvec", "kvec"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 計算縮放後的詞彙相關分數",
        tex: "S = \\frac{\\textcolor{#5CE1FF}{Q}\\,\\textcolor{#4ADE80}{K}^T}{\\textcolor{#FB7185}{\\sqrt{d_k}}}",
        chalkNote: "點積量出每個查詢詞與上下文的契合度，再除以紅色 √dk 防止高維數值爆炸。",
        highlightSymbolIds: ["qvec", "kvec", "dk"],
      },
      {
        label: "步驟 2 · Softmax 歸一化並加權匯聚語意內容",
        tex: "\\text{Attention}(\\textcolor{#5CE1FF}{Q},\\textcolor{#4ADE80}{K},\\textcolor{#FCD34D}{V}) = \\text{softmax}\\!\\left(\\frac{\\textcolor{#5CE1FF}{Q}\\,\\textcolor{#4ADE80}{K}^T}{\\textcolor{#FB7185}{\\sqrt{d_k}}}\\right)\\textcolor{#FCD34D}{V}",
        chalkNote: "溫度 τ 越低，曲線越陡峭並鎖定單一關鍵詞；溫度 τ 越高，權重越平緩分散於整句上下文。",
        highlightSymbolIds: ["vvec", "dk"],
      },
    ],
    evalFn: (x, p) => {
      const z = x / Math.max(0.15, p.temp);
      const eTarget = Math.exp(Math.min(20, z));
      return eTarget / (eTarget + Math.max(1, p.others));
    },
    readoutFn: (probeX, p) => {
      const w = Math.exp(probeX / p.temp) / (Math.exp(probeX / p.temp) + p.others);
      return [
        { label: "主目標注意力佔比", value: `${(w * 100).toFixed(1)}%` },
        { label: "分佈形態", value: p.temp < 0.55 ? "極度尖銳（易梯度飽和）" : p.temp > 2.2 ? "過度分散（缺乏焦點）" : "健康平滑聚焦", warn: p.temp < 0.45 },
      ];
    },
  },

  // 5. Rigid-Body Dynamics & Motor Copper Loss I²R
  {
    id: "math-robotics-dynamics",
    shortTitle: "剛體動力與銅損",
    title: "剛體動力學與馬達線圈銅損物理",
    discipline: "馬達與能源物理",
    lecturer: "Marco Hutter",
    lecturerTitle: "足式機器人與高爆發驅動大師",
    summary: "用減速比 N 對抗 I²R 平方級發熱懸崖：理解為何足式機器人多採 6:1–10:1 準直驅（QDD）而非純直驅。",
    xLabel: "行星減速比 N (:1)",
    yLabel: "線圈焦耳熱功率 P_loss (W)",
    derivativeLabel: "發熱降幅 dP/dN",
    xMin: 1,
    xMax: 15,
    yMin: 0,
    yMax: 420,
    defaultProbeX: 9,
    targetY: { value: 110, label: "連續散熱安全上限 110 W" },
    animateParamKey: "torque",
    familyValues: [18, 28, 38, 48],
    params: [
      { key: "torque", symbolId: "tau", label: "目標關節力矩 τ", min: 10, max: 55, step: 1, defaultValue: 36, unit: "N·m" },
      { key: "kt", symbolId: "kt", label: "馬達力矩常數 Kt", min: 0.12, max: 0.45, step: 0.01, defaultValue: 0.25, unit: "N·m/A" },
    ],
    symbols: [
      {
        id: "mq",
        symbol: "M(q)",
        tex: "\\textcolor{#5CE1FF}{M(q)}",
        color: ROLE_COLORS.cyan,
        nameZh: "廣義慣性矩陣",
        fullNameEn: "Generalized Inertia Matrix",
        unit: "kg·m²",
        intuition: "決定加速肢體有多費力；把重馬達集中在肩髖近端可大幅縮小遠端慣量。",
        pitfall: "把馬達直接裝在腳踝或腕部會讓 M(q) 暴增，動態擺動瞬間吃光力矩。",
        relatedIds: ["tau", "kt"],
      },
      {
        id: "tau",
        symbol: "\\tau",
        tex: "\\textcolor{#FCD34D}{\\tau}",
        color: ROLE_COLORS.amber,
        nameZh: "關節輸出力矩",
        fullNameEn: "Joint Output Torque",
        unit: "N·m",
        intuition: "關節軸實際輸出用來對抗重力、慣性與地面衝擊的旋轉力量。",
        pitfall: "混淆瞬時峰值力矩與連續散熱力矩，是無刷馬達燒毀的第一主因。",
        relatedIds: ["kt", "ploss"],
      },
      {
        id: "kt",
        symbol: "K_t",
        tex: "\\textcolor{#4ADE80}{K_t}",
        color: ROLE_COLORS.emerald,
        nameZh: "馬達力矩常數",
        fullNameEn: "Motor Torque Constant",
        unit: "N·m / A",
        intuition: "每輸入 1 安培電流能換得多少牛頓米電磁力矩（高 Kt 代表低轉速大扭力）。",
        pitfall: "只看 KV 值不看相電阻 R，容易忽略繞組發熱效率（馬達常數 Km = Kt / √R 才是關鍵）。",
        relatedIds: ["tau", "ploss"],
      },
      {
        id: "ploss",
        symbol: "I^2 R",
        tex: "\\textcolor{#FB7185}{I^2 R}",
        color: ROLE_COLORS.rose,
        nameZh: "線圈焦耳銅損",
        fullNameEn: "Joule Copper Loss",
        unit: "W (瓦特)",
        intuition: "電流翻倍、發熱直接暴增 4 倍！靠適度減速比把電流降下來，發熱就能呈平方級雪崩下降。",
        pitfall: "減速比也不是越大越好：超過 20:1 會喪失落地反向緩衝能力（不可反驅），衝擊會直接打崩齒輪。",
        relatedIds: ["tau", "kt"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 多連桿剛體拉格朗日運動方程式",
        tex: "\\textcolor{#5CE1FF}{M(q)}\\ddot{q} + C(q,\\dot{q})\\dot{q} + g(q) = \\textcolor{#FCD34D}{\\tau}",
        chalkNote: "馬達輸出力矩 τ 必須同時克服慣性加速、科氏力與重力負擔。",
        highlightSymbolIds: ["mq", "tau"],
      },
      {
        label: "步驟 2 · 電磁力矩與平方級銅損發熱",
        tex: "I = \\frac{\\textcolor{#FCD34D}{\\tau}}{N\\,\\textcolor{#4ADE80}{K_t}}, \\qquad P_{\\text{loss}} = \\textcolor{#FB7185}{I^2 R}",
        chalkNote: "線圈焦耳熱呈 1/N² 陡崖下降：減速比從 2:1 提升到 9:1，同樣 36 N·m 出力下發熱能驟降逾 90%。",
        highlightSymbolIds: ["kt", "ploss"],
      },
    ],
    evalFn: (x, p) => {
      const i = p.torque / Math.max(0.1, x * p.kt);
      return Math.min(420, i * i * 0.18);
    },
    readoutFn: (probeX, p) => {
      const cur = p.torque / (probeX * p.kt);
      const heat = cur * cur * 0.18;
      return [
        { label: `${probeX.toFixed(0)}:1 相電流`, value: `${cur.toFixed(1)} A` },
        { label: "線圈發熱功率", value: `${heat.toFixed(0)} W`, warn: heat > 110 },
        { label: "熱安全", value: heat > 110 ? "過熱跳脫風險" : "可穩定連續運轉", warn: heat > 110 },
      ];
    },
  },

  // 6. Materials Mechanics — Hollow Beam Bending Stress
  {
    id: "math-materials-beam",
    shortTitle: "材料空心管抗彎",
    title: "連桿彎曲應力與空心薄壁管輕量化",
    discipline: "材料力學",
    lecturer: "Marco Hutter",
    lecturerTitle: "足式機器人與高爆發驅動大師",
    summary: "驗證歐拉-伯努利梁四次方定律：把圓軸中心挖空 75%，重量直接砍半以上，但抗彎剛度仍保有約 68%！",
    xLabel: "中空內徑比例 r_in / r_out",
    yLabel: "剛度保留率 (%)",
    derivativeLabel: "剛度變化率",
    xMin: 0,
    xMax: 0.92,
    yMin: 0,
    yMax: 105,
    defaultProbeX: 0.76,
    animateParamKey: "moment",
    familyValues: [25, 45, 70, 95],
    params: [
      { key: "moment", symbolId: "m_bend", label: "末端彎矩 M", min: 15, max: 120, step: 5, defaultValue: 50, unit: "N·m" },
      { key: "rout", symbolId: "icross", label: "管外半徑 r_out", min: 12, max: 30, step: 1, defaultValue: 18, unit: "mm" },
    ],
    symbols: [
      {
        id: "sigma",
        symbol: "\\sigma_{\\max}",
        tex: "\\textcolor{#FB7185}{\\sigma_{\\max}}",
        color: ROLE_COLORS.rose,
        nameZh: "最大彎曲應力",
        fullNameEn: "Peak Bending Stress",
        unit: "MPa",
        intuition: "出現在連桿最外側表面；超過材料降伏強度（6061 鋁合金約 275 MPa）就會永久彎折。",
        pitfall: "忽略圓角應力集中係數（尖角開孔處實際應力可能是公式值的 2–3 倍）。",
        relatedIds: ["m_bend", "icross"],
      },
      {
        id: "m_bend",
        symbol: "M",
        tex: "\\textcolor{#FCD34D}{M}",
        color: ROLE_COLORS.amber,
        nameZh: "截面彎矩",
        fullNameEn: "Bending Moment",
        unit: "N·m",
        intuition: "負重 × 力臂長度，根部關節旁承受的彎矩永遠最大。",
        pitfall: "衝擊落地瞬間的動態彎矩可達靜止站立時的 3–5 倍。",
        relatedIds: ["sigma", "icross"],
      },
      {
        id: "icross",
        symbol: "I",
        tex: "\\textcolor{#5CE1FF}{I}",
        color: ROLE_COLORS.cyan,
        nameZh: "截面二次慣性矩",
        fullNameEn: "Second Moment of Area",
        unit: "m⁴",
        intuition: "幾何形狀對抗彎曲的能力，跟外半徑「四次方」成正比——把材料推向外緣效率最高。",
        pitfall: "圓管壁過薄（r_in/r_out > 0.92）雖省重卻容易發生「局部管壁皺折屈曲（Local Buckling）」。",
        relatedIds: ["sigma", "rin"],
      },
      {
        id: "rin",
        symbol: "r_{\\text{in}}",
        tex: "\\textcolor{#4ADE80}{r_{\\text{in}}}",
        color: ROLE_COLORS.emerald,
        nameZh: "中空內半徑",
        fullNameEn: "Inner Hollow Radius",
        unit: "mm",
        intuition: "圓軸核心接近中性軸幾乎不受力，挖空最划算，大幅降低遠端慣量。",
        pitfall: "中空管穿線很方便，但穿線孔要開在中性軸側面而非上下最大拉壓面。",
        relatedIds: ["icross", "sigma"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 歐拉-伯努利梁最大表面應力",
        tex: "\\textcolor{#FB7185}{\\sigma_{\\max}} = \\frac{\\textcolor{#FCD34D}{M} \\cdot r_{\\text{out}}}{\\textcolor{#5CE1FF}{I}}",
        chalkNote: "同樣負重彎矩 M 下，截面慣性矩 I 越大，結構承受的最大應力就越安全。",
        highlightSymbolIds: ["sigma", "m_bend", "icross"],
      },
      {
        label: "步驟 2 · 空心圓管四次方慣性矩",
        tex: "\\textcolor{#5CE1FF}{I} = \\frac{\\pi}{4}\\left(r_{\\text{out}}^4 - \\textcolor{#4ADE80}{r_{\\text{in}}}^4\\right)",
        chalkNote: "因慣性矩呈四次方關係，內徑比例挖到 0.75 可減重 56%，卻仍保留將近 70% 的抗彎剛度。",
        highlightSymbolIds: ["icross", "rin"],
      },
    ],
    evalFn: (x, _p) => (1 - Math.pow(Math.max(0, Math.min(0.98, x)), 4)) * 100,
    readoutFn: (probeX, p) => {
      const rOutM = p.rout / 1000;
      const rInM = rOutM * probeX;
      const I = (Math.PI / 4) * (Math.pow(rOutM, 4) - Math.pow(rInM, 4));
      const stressMPa = (p.moment * rOutM) / Math.max(1e-12, I) / 1e6;
      const weightSaved = probeX * probeX * 100;
      return [
        { label: "減重比例", value: `${weightSaved.toFixed(0)}%` },
        { label: "最大應力 σ", value: `${stressMPa.toFixed(1)} MPa`, warn: stressMPa > 180 },
        { label: "6061 鋁安全係數", value: `${(275 / Math.max(1, stressMPa)).toFixed(1)}×`, warn: stressMPa > 180 },
      ];
    },
  },

  // 7. Fluid Mechanics — Cubic Drag Power Wall
  {
    id: "math-fluid-drag",
    shortTitle: "流體三次方阻力",
    title: "流體運動阻力與高速三次方功率牆",
    discipline: "流體力學",
    lecturer: "Russ Tedrake",
    lecturerTitle: "控制理論與動力學教授",
    summary: "速度變 2 倍、阻力變 4 倍、耗電功率直接暴衝 8 倍！比較方箱外型與流線整流罩對高速巡航電耗的巨大差距。",
    xLabel: "前進速度 v (m/s)",
    yLabel: "推進阻力功率 P_d (W)",
    derivativeLabel: "功率成長率 dP/dv",
    xMin: 0,
    xMax: 20,
    yMin: 0,
    yMax: 1600,
    defaultProbeX: 14,
    animateParamKey: "cd",
    familyValues: [0.22, 0.45, 0.75, 1.05],
    params: [
      { key: "cd", symbolId: "cd", label: "外型阻力係數 Cd", min: 0.18, max: 1.1, step: 0.02, defaultValue: 0.45 },
      { key: "area", symbolId: "area", label: "迎風面積 A", min: 0.15, max: 0.85, step: 0.05, defaultValue: 0.42, unit: "m²" },
    ],
    symbols: [
      {
        id: "rho",
        symbol: "\\rho",
        tex: "\\textcolor{#5CE1FF}{\\rho}",
        color: ROLE_COLORS.cyan,
        nameZh: "流體密度",
        fullNameEn: "Fluid Density",
        unit: "kg / m³",
        intuition: "海平面空氣約 1.225，海水高達 1025（差 830 倍）——這就是水下機器人更在意流線的原因。",
        pitfall: "高海拔山區空氣稀薄，無人機旋翼升力與冷卻效率都會同步下降。",
        relatedIds: ["cd", "v3"],
      },
      {
        id: "v3",
        symbol: "v^3",
        tex: "\\textcolor{#FB7185}{v^3}",
        color: ROLE_COLORS.rose,
        nameZh: "速度三次方定律",
        fullNameEn: "Cubic Velocity Power Law",
        unit: "m³/s³",
        intuition: "巡航速度拉快一倍，克服流體阻力要付出的電功率會暴漲整整 8 倍。",
        pitfall: "高速移動機器人硬塞更大電池常越背越重，壓低巡航速或修飾外型反而省電得多。",
        relatedIds: ["cd", "area"],
      },
      {
        id: "cd",
        symbol: "C_d",
        tex: "\\textcolor{#4ADE80}{C_d}",
        color: ROLE_COLORS.emerald,
        nameZh: "阻力係數",
        fullNameEn: "Drag Coefficient",
        unit: "無因次",
        intuition: "方正外殼約 1.05，水滴流線外殼可降到 0.2 以下，直接省下 80% 高速風阻耗電。",
        pitfall: "背上亂插外露線材與方形感測盒會大幅拉高局部亂流，讓整體 Cd 瞬間破表。",
        relatedIds: ["v3", "area"],
      },
      {
        id: "area",
        symbol: "A",
        tex: "\\textcolor{#FCD34D}{A}",
        color: ROLE_COLORS.amber,
        nameZh: "迎風截面積",
        fullNameEn: "Frontal Cross-Section Area",
        unit: "m²",
        intuition: "從正前方看過去機器人擋住氣流的最大投影面積。",
        pitfall: "縮小機身寬度同時別忘了把頂部 LiDAR 塔做流線收斂。",
        relatedIds: ["cd", "v3"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 流體壓差阻力方程式",
        tex: "F_d = \\frac{1}{2}\\,\\textcolor{#5CE1FF}{\\rho}\\,v^2\\,\\textcolor{#4ADE80}{C_d}\\,\\textcolor{#FCD34D}{A}",
        chalkNote: "阻力隨速度平方成長，且正比於阻力係數 Cd 與迎風截面積 A。",
        highlightSymbolIds: ["rho", "cd", "area"],
      },
      {
        label: "步驟 2 · 乘以速度得到推進功率牆",
        tex: "P_d = F_d \\cdot v = \\frac{1}{2}\\,\\textcolor{#5CE1FF}{\\rho}\\,\\textcolor{#FB7185}{v^3}\\,\\textcolor{#4ADE80}{C_d}\\,\\textcolor{#FCD34D}{A}",
        chalkNote: "阻力功率與速度三次方成正比：超過 12 m/s 後，外型阻力係數 C_d 的微小差距會造成數百瓦電耗懸殊。",
        highlightSymbolIds: ["v3", "cd"],
      },
    ],
    evalFn: (x, p) => Math.min(1600, 0.5 * 1.225 * x * x * x * p.cd * p.area),
    readoutFn: (probeX, p) => {
      const f = 0.5 * 1.225 * probeX * probeX * p.cd * p.area;
      const pw = f * probeX;
      return [
        { label: `在 ${probeX.toFixed(0)} m/s 阻力`, value: `${f.toFixed(1)} N` },
        { label: "推進耗電", value: `${pw.toFixed(0)} W`, warn: pw > 800 },
        { label: "外型評估", value: p.cd < 0.35 ? "優異流線外型" : p.cd > 0.8 ? "方箱高風阻" : "一般工程外型" },
      ];
    },
  },

  // 8. Fuzzy Logic Control & Centroid Defuzzification
  {
    id: "math-robotics-fuzzy",
    shortTitle: "模糊邏輯解模糊",
    title: "模糊邏輯控制 · 隸屬度與重心法解模糊",
    discipline: "模糊控制",
    lecturer: "Russ Tedrake",
    lecturerTitle: "控制理論與動力學教授",
    summary: "告別生硬的 if/else 斷崖切換：透過重疊模糊集合與重心加權平均，在未知負載下平滑調整關節阻尼。",
    xLabel: "關節角度誤差 e (rad)",
    yLabel: "建議自適應阻尼 Kd*",
    derivativeLabel: "阻尼斜率 dK/de",
    xMin: -1.0,
    xMax: 1.0,
    yMin: 0.5,
    yMax: 3.6,
    defaultProbeX: 0.25,
    animateParamKey: "width",
    familyValues: [0.25, 0.45, 0.7, 0.95],
    params: [
      { key: "width", symbolId: "mu", label: "零區重疊寬度 σ_z", min: 0.2, max: 0.95, step: 0.05, defaultValue: 0.55 },
      { key: "kdZero", symbolId: "ustar", label: "定位區高阻尼 Kd_0", min: 1.8, max: 3.4, step: 0.1, defaultValue: 2.9 },
    ],
    symbols: [
      {
        id: "mu",
        symbol: "\\mu_A(e)",
        tex: "\\textcolor{#5CE1FF}{\\mu_A(e)}",
        color: ROLE_COLORS.cyan,
        nameZh: "模糊隸屬度函數",
        fullNameEn: "Fuzzy Membership Function",
        unit: "[0, 1]",
        intuition: "允許單一感測值同時「60% 屬於誤差很小、40% 屬於略偏正」，消除門檻切換頓挫。",
        pitfall: "相鄰模糊集合若沒重疊會出現「推論死區（分母歸零）」，造成控制器瞬間輸出 NaN。",
        relatedIds: ["ustar"],
      },
      {
        id: "ustar",
        symbol: "u^*",
        tex: "\\textcolor{#4ADE80}{u^*}",
        color: ROLE_COLORS.emerald,
        nameZh: "重心法解模糊輸出",
        fullNameEn: "Centroid Defuzzified Output",
        unit: "N·m·s/rad",
        intuition: "對所有被觸發的專家語意規則做加權重心平均，算出連續柔順的實體控制訊號。",
        pitfall: "規則表太大時（例如 7×7×7）調參會變黑箱，實務上常採 3–5 階搭配專家物理直覺。",
        relatedIds: ["mu"],
      },
    ],
    steps: [
      {
        label: "步驟 1 · 連續誤差映射為重疊隸屬度",
        tex: "\\textcolor{#5CE1FF}{\\mu_A(e)} \\in [0, 1]",
        chalkNote: "誤差靠近 0 時提高煞車阻尼定住不晃；誤差大時放鬆阻尼加速趕路。",
        highlightSymbolIds: ["mu"],
      },
      {
        label: "步驟 2 · 重心法（Centroid）輸出平滑阻尼增益",
        tex: "\\textcolor{#4ADE80}{u^*} = \\frac{\\sum_i u_i \\cdot \\textcolor{#5CE1FF}{\\mu_i(e)}}{\\sum_i \\textcolor{#5CE1FF}{\\mu_i(e)}}",
        chalkNote: "重疊寬度 σ_z 越大，定位高阻尼與快速移動低阻尼之間的切換就越連續平順，徹底消滅頓挫。",
        highlightSymbolIds: ["ustar", "mu"],
      },
    ],
    evalFn: (x, p) => {
      const w = Math.max(0.15, p.width);
      const muZ = Math.max(0, 1 - Math.abs(x) / w);
      const muP = Math.max(0, Math.min(1, x / 0.75));
      const muN = Math.max(0, Math.min(1, -x / 0.75));
      const denom = muZ + muP + muN || 1;
      return (muZ * p.kdZero + (muP + muN) * 1.05) / denom;
    },
    readoutFn: (probeX, p) => {
      const w = Math.max(0.15, p.width);
      const muZ = Math.max(0, 1 - Math.abs(probeX) / w);
      const muSide = Math.max(0, Math.min(1, Math.abs(probeX) / 0.75));
      const kd = (muZ * p.kdZero + muSide * 1.05) / Math.max(0.001, muZ + muSide);
      return [
        { label: "零區隸屬度 μ_Z", value: muZ.toFixed(2) },
        { label: "解模糊阻尼 Kd*", value: kd.toFixed(2) },
        { label: "平順度", value: p.width < 0.32 ? "切換偏急促" : "連續平滑過渡" },
      ];
    },
  },
];

/** Sample N points along [xMin, xMax] cleanly */
export function sampleCurve(
  lesson: LivingEquationLesson,
  params: Record<string, number>,
  mode: "value" | "derivative",
  count = 120,
): Array<{ x: number; y: number }> {
  const pts: Array<{ x: number; y: number }> = [];
  const span = lesson.xMax - lesson.xMin;
  const eps = span * 0.004;
  for (let i = 0; i <= count; i++) {
    const x = lesson.xMin + (i / count) * span;
    if (mode === "value") {
      const y = lesson.evalFn(x, params);
      pts.push({ x, y: Number.isFinite(y) ? y : 0 });
    } else {
      const x0 = Math.max(lesson.xMin, x - eps);
      const x1 = Math.min(lesson.xMax, x + eps);
      const dy = (lesson.evalFn(x1, params) - lesson.evalFn(x0, params)) / Math.max(1e-6, x1 - x0);
      pts.push({ x, y: Number.isFinite(dy) ? dy : 0 });
    }
  }
  return pts;
}

/** First-order normalized parameter sensitivity bars at probeX (docs/living-equations.md Layer 1!) */
export function computeParamSensitivities(
  lesson: LivingEquationLesson,
  probeX: number,
  params: Record<string, number>,
): Array<{ key: string; symbolId: string; label: string; color: string; signedNorm: number; rawDelta: number }> {
  const raw = lesson.params.map((pd) => {
    const span = pd.max - pd.min;
    const h = Math.max(pd.step * 0.5, span * 0.02);
    const pPlus = { ...params, [pd.key]: Math.min(pd.max, params[pd.key] + h) };
    const pMinus = { ...params, [pd.key]: Math.max(pd.min, params[pd.key] - h) };
    const denom = Math.max(1e-6, pPlus[pd.key] - pMinus[pd.key]);
    const deriv = (lesson.evalFn(probeX, pPlus) - lesson.evalFn(probeX, pMinus)) / denom;
    // Scale by parameter range so different units are fairly comparable!
    const scaled = deriv * span;
    const sym = lesson.symbols.find((s) => s.id === pd.symbolId);
    return {
      key: pd.key,
      symbolId: pd.symbolId,
      label: pd.label,
      color: sym?.color ?? ROLE_COLORS.cyan,
      scaled: Number.isFinite(scaled) ? scaled : 0,
    };
  });
  const maxAbs = Math.max(1e-6, ...raw.map((r) => Math.abs(r.scaled)));
  return raw.map((r) => ({
    key: r.key,
    symbolId: r.symbolId,
    label: r.label,
    color: r.color,
    signedNorm: r.scaled / maxAbs,
    rawDelta: r.scaled,
  }));
}

export interface MicroLabRow {
  label: string;
  valueText: string;
  barPct: number;
  note: string;
  accent?: string;
}

export interface SymbolMicroLab {
  heading: string;
  paramKey?: string;
  rows: MicroLabRow[];
}

/** Deterministic live numerical intuition micro-lab for the selected symbol (zero static filler!) */
export function buildSymbolMicroLab(
  lesson: LivingEquationLesson,
  symbolId: string,
  params: Record<string, number>,
): SymbolMicroLab {
  if (lesson.id === "math-focal-loss") {
    const gamma = params.gamma ?? 2;
    const alpha = params.alpha ?? 0.5;
    const pts = [0.2, 0.5, 0.8, 0.95];
    const labels = ["pₜ = 0.20（困難）", "pₜ = 0.50（模糊）", "pₜ = 0.80（偏易）", "pₜ = 0.95（簡單）"];
    const notes = ["保留高權重", "中度衰減", "大幅抑制", "幾乎歸零"];
    return {
      heading: symbolId === "alpha" ? "類別平衡係數 α 即時損失對照" : "調製權重 (1 − pₜ)ᵞ 即時比較",
      paramKey: symbolId === "alpha" ? "alpha" : "gamma",
      rows: pts.map((pt, i) => {
        const mod = Math.pow(1 - pt, gamma);
        const loss = -alpha * mod * Math.log(pt);
        return {
          label: labels[i],
          valueText: symbolId === "alpha" ? `L = ${loss.toFixed(3)}` : `×${mod.toFixed(4)}`,
          barPct: Math.max(2, Math.min(100, (symbolId === "alpha" ? loss / 1.6 : mod) * 100)),
          note: notes[i],
          accent: i === 0 ? ROLE_COLORS.rose : i === 3 ? ROLE_COLORS.emerald : ROLE_COLORS.cyan,
        };
      }),
    };
  }

  if (lesson.id === "math-robotics-pid") {
    const kp = params.kp ?? 5.2;
    const kd = params.kd ?? 1.8;
    const ki = params.ki ?? 0.2;
    const regimes = [
      { label: "低阻尼（0.5×Kd）", kp, kd: Math.max(0.2, kd * 0.5), ki },
      { label: "目前設定", kp, kd, ki },
      { label: "強煞車（1.8×Kd）", kp, kd: Math.min(5.0, kd * 1.8), ki },
    ];
    return {
      heading: "不同阻尼配比下的超調量與收斂對照",
      paramKey: symbolId === "kp" ? "kp" : symbolId === "ki" ? "ki" : "kd",
      rows: regimes.map((r, i) => {
        let peak = 0;
        for (let t = 0.05; t <= 3.5; t += 0.08) peak = Math.max(peak, simulatePidResponse(t, r.kp, r.kd, r.ki));
        const over = Math.max(0, (peak - 1) * 100);
        const zeta = r.kd / (2 * Math.sqrt(Math.max(0.1, r.kp)));
        return {
          label: r.label,
          valueText: `超調 ${over.toFixed(1)}% · ζ=${zeta.toFixed(2)}`,
          barPct: Math.max(6, Math.min(100, over * 2.1 + 8)),
          note: over > 18 ? "劇烈過衝震盪" : zeta > 1.1 ? "穩健但響應偏慢" : "平滑收斂",
          accent: over > 18 ? ROLE_COLORS.rose : i === 1 ? ROLE_COLORS.cyan : ROLE_COLORS.emerald,
        };
      }),
    };
  }

  if (lesson.id === "math-k8s-hpa") {
    const cur = params.curPods ?? 3;
    const tgt = params.targetCpu ?? 50;
    const loads = [35, 60, 85, 100];
    return {
      heading: `目標水位 ${tgt}% · 現有 ${cur} Pods 的擴容階梯`,
      paramKey: symbolId === "mtgt" ? "targetCpu" : "curPods",
      rows: loads.map((cpu) => {
        const desired = Math.max(1, Math.ceil(cur * (cpu / tgt)));
        return {
          label: `平均 CPU ${cpu}%`,
          valueText: `${desired} Pods`,
          barPct: Math.min(100, (desired / 12) * 100),
          note: desired > cur ? `觸發擴容 +${desired - cur}` : desired < cur ? `可縮容 ${desired - cur}` : "維持穩態",
          accent: desired > cur + 2 ? ROLE_COLORS.amber : ROLE_COLORS.cyan,
        };
      }),
    };
  }

  if (lesson.id === "math-robotics-dynamics") {
    const tau = params.torque ?? 36;
    const kt = params.kt ?? 0.25;
    const ratios = [2, 6, 9, 14];
    return {
      heading: `輸出 ${tau} N·m 時，不同減速比 N 的線圈銅損`,
      paramKey: symbolId === "kt" ? "kt" : "torque",
      rows: ratios.map((n) => {
        const amp = tau / (n * kt);
        const heat = Math.min(999, amp * amp * 0.18);
        return {
          label: `減速比 ${n}:1`,
          valueText: `${amp.toFixed(0)}A · ${heat.toFixed(0)}W`,
          barPct: Math.max(4, Math.min(100, (heat / 420) * 100)),
          note: heat > 110 ? "超出連續散熱上限" : n >= 12 ? "安全但反驅阻尼偏高" : "QDD 黃金工作區",
          accent: heat > 110 ? ROLE_COLORS.rose : ROLE_COLORS.emerald,
        };
      }),
    };
  }

  // Universal deterministic comparison across 4 operating points along [xMin, xMax]
  const samples = [0.15, 0.42, 0.7, 0.92];
  const vals = samples.map((u) => {
    const x = lesson.xMin + u * (lesson.xMax - lesson.xMin);
    const y = lesson.evalFn(x, params);
    return { x, y: Number.isFinite(y) ? y : 0 };
  });
  const maxY = Math.max(1e-6, ...vals.map((v) => Math.abs(v.y)));
  return {
    heading: "關鍵工作點即時數值代入",
    paramKey: lesson.params[0]?.key,
    rows: vals.map((v, idx) => ({
      label: `${lesson.xLabel.split(" ")[0]} = ${v.x.toFixed(2)}`,
      valueText: v.y.toFixed(2),
      barPct: Math.max(6, Math.min(100, (Math.abs(v.y) / maxY) * 100)),
      note: idx === 0 ? "低區間" : idx === 3 ? "高區間" : "中段工作點",
      accent: idx === 3 ? ROLE_COLORS.amber : ROLE_COLORS.cyan,
    })),
  };
}

export interface SurfaceGridData {
  gridN: number;
  xs: number[];
  ps: number[];
  zn: number[][];
  minZ: number;
  maxZ: number;
  paramLabel: string;
  paramColor: string;
}

/** Parametric 3D surface grid f(x, param) for Lore Living Equations 3D Marble Mode (eqlive.js) */
export function evaluateSurfaceGrid(
  lesson: LivingEquationLesson,
  params: Record<string, number>,
  gridN = 28,
): SurfaceGridData {
  const pv = lesson.params.find((p) => p.key === lesson.animateParamKey) ?? lesson.params[0];
  const xs: number[] = [];
  const ps: number[] = [];
  for (let i = 0; i < gridN; i++) {
    const u = i / (gridN - 1);
    xs.push(lesson.xMin + u * (lesson.xMax - lesson.xMin));
    ps.push(pv.min + u * (pv.max - pv.min));
  }
  const raw: number[][] = [];
  let minZ = Infinity;
  let maxZ = -Infinity;
  for (let j = 0; j < gridN; j++) {
    const row: number[] = [];
    const pRow = { ...params, [pv.key]: ps[j] };
    for (let i = 0; i < gridN; i++) {
      const y = lesson.evalFn(xs[i], pRow);
      const clamped = Number.isFinite(y) ? Math.max(lesson.yMin, Math.min(lesson.yMax, y)) : lesson.yMin;
      row.push(clamped);
      if (clamped < minZ) minZ = clamped;
      if (clamped > maxZ) maxZ = clamped;
    }
    raw.push(row);
  }
  const span = Math.max(1e-6, maxZ - minZ);
  const zn = raw.map((row) => row.map((v) => (v - minZ) / span));
  const sym = lesson.symbols.find((s) => s.id === pv.symbolId);
  return {
    gridN,
    xs,
    ps,
    zn,
    minZ,
    maxZ,
    paramLabel: pv.label,
    paramColor: sym?.color ?? ROLE_COLORS.emerald,
  };
}
