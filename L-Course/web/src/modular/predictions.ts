/** 先猜再看：老師講答案之前，先讓學習者押一個答案。猜錯的地方記得最牢。 */
export interface PredictChoice { kind: "choice"; id: string; question: string; options: string[]; answer: number; explanation: string }
export interface PredictSketch {
  kind: "sketch";
  id: string;
  question: string;
  explanation: string;
  xLabel: string;
  yLabel: string;
  /** x、y 都在 0..1；y = 1 是畫面頂端。 */
  truth: (x: number) => number;
  /** 參考線（例如目標值）。 */
  guide?: { y: number; label: string };
}
export type Predict = PredictChoice | PredictSketch;

const choice = (id: string, question: string, options: string[], answer: number, explanation: string): Predict => ({ kind: "choice", id, question, options, answer, explanation });

/** 課 → 第幾段開講之前先猜。 */
export const PREDICTIONS: Record<string, Record<number, Predict>> = {
  "math-robotics-pid": {
    1: {
      kind: "sketch", id: "pid-kp", question: "只用比例增益 Kp 推，關節角度會怎麼變化？畫畫看。",
      xLabel: "時間", yLabel: "關節角度", guide: { y: 0.55, label: "目標" },
      truth: (x) => 0.55 * (1 - Math.exp(-2.4 * x) * Math.cos(20 * x)),
      explanation: "它會衝過頭再被拉回來。比例項像彈簧，到達目標時還帶著速度，沒有東西把動能吃掉。",
    },
  },
  "math-fluid-drag": {
    1: {
      kind: "sketch", id: "drag-power", question: "速度越來越快，克服阻力要的功率會怎麼增加？",
      xLabel: "速度", yLabel: "功率",
      truth: (x) => 0.95 * x ** 3,
      explanation: "是三次方。一半速度時只要八分之一的功率，最後那一段才突然變貴。",
    },
  },
  "math-focal-loss": {
    2: {
      kind: "sketch", id: "focal-curve", question: "模型越有把握，那個樣本還該算多少損失？畫出你希望的樣子。",
      xLabel: "把握程度 p_t", yLabel: "損失",
      truth: (x) => Math.min(0.96, (-Math.log(Math.max(0.03, x)) * (1 - x) ** 2) / 3.3),
      explanation: "一有把握就快速貼近零。簡單樣本太多，每個只算一點點，加起來還是會淹沒難的樣本。",
    },
  },
  "math-llm-attention": {
    1: choice("attn-scale", "向量的維度從 64 變成 1024，Q·K 直接丟進 softmax 會怎樣？",
      ["幾乎所有注意力集中到一個位置", "注意力變得更平均", "沒有差別"], 0,
      "維度越高，點積散得越開，softmax 會變成只選最大的那個，其他位置拿不到梯度。"),
  },
  "math-k8s-hpa": {
    1: choice("hpa-ceil", "3 個副本、用量 70%、目標 60%，算出來是 3.5 個。該開幾個？", ["3 個", "4 個", "等到 4.0 再加"], 1,
      "開 4 個。少一個，每個副本都會超過目標；無條件進位是刻意偏向安全。"),
  },
  "math-robotics-dynamics": {
    1: choice("motor-hold", "機器人蹲著不動十分鐘，沒有做功，馬達會怎樣？", ["會涼下來", "會發燙", "和走路時一樣"], 1,
      "會發燙。撐住重力要持續出力矩，就要持續通電流，I²R 全部變成熱。"),
  },
  "doc-k8s-01": {
    3: choice("k8s-entry", "kubectl 送出一個新部署，最先收到的是誰？", ["要執行它的那台工作節點", "kube-scheduler", "kube-apiserver"], 2,
      "一律是 kube-apiserver。先驗證、寫進 etcd，其他元件才各自看到並動手。"),
    4: choice("k8s-start", "排程器選好節點之後，是誰把容器啟動起來？", ["kube-scheduler 自己", "那台節點上的 kubelet", "etcd"], 1,
      "kubelet。排程器只做決定並寫下來，每台節點的 kubelet 看到指派給自己的 Pod 才動手。"),
  },
  "doc-kr-01": {
    2: choice("kr-crd", "只裝了 RayCluster 的 CRD，提交 YAML 之後會出現幾個 Pod？", ["Head 和所有 Worker", "只有 Head", "一個都沒有"], 2,
      "一個都沒有。CRD 只讓叢集認得這個名詞，還需要一個控制器去實現它。"),
  },
  "doc-paper-robotics-control-survey": {
    1: choice("rob-kick", "ZMP 機器人走路時被用力踢一腳，會怎樣？", ["立刻跨一步站穩", "多半會倒", "停下來等待"], 1,
      "多半會倒。軌跡是事先算好的，沒有重新規劃落腳點的能力；這正是 MPC 要解決的。"),
    2: choice("rob-slip", "MPC 依賴模型。踩上看不見的冰面時，最先出錯的是哪裡？", ["計算速度", "模型裡假設的摩擦力", "馬達的力矩"], 1,
      "摩擦假設。模型不知道地面變滑，算出來的接觸力在真實世界做不到；RL 靠見過大量地形來補這個洞。"),
  },
};

/** 課程包的課：第一課在講到答案的那一段前問；其餘從自己的測驗拿最後一題，開頭先猜。 */
export function guessesOf(id: string, quizzes: Array<Omit<PredictChoice, "kind">>): Record<number, Predict> {
  if (/^doc-k8s-01/.test(id)) return { 5: PREDICTIONS["doc-k8s-01"][3], 8: PREDICTIONS["doc-k8s-01"][4] };
  if (/^doc-kr-01/.test(id)) return PREDICTIONS["doc-kr-01"];
  const last = quizzes[quizzes.length - 1];
  return last ? { 1: { kind: "choice", ...last } } : {};
}

/** 畫的線和真正的曲線有多接近：0..1。 */
export function sketchCloseness(points: Array<{ x: number; y: number }>, truth: (x: number) => number): number {
  if (points.length < 2) return 0;
  const sorted = [...points].sort((a, b) => a.x - b.x);
  let sum = 0;
  let n = 0;
  for (let i = 0; i <= 40; i++) {
    const x = i / 40;
    const after = sorted.findIndex((p) => p.x >= x);
    const y = after < 0 ? sorted[sorted.length - 1].y : after === 0 ? sorted[0].y
      : sorted[after - 1].y + ((x - sorted[after - 1].x) / Math.max(1e-6, sorted[after].x - sorted[after - 1].x)) * (sorted[after].y - sorted[after - 1].y);
    sum += Math.abs(y - truth(x));
    n++;
  }
  return Math.max(0, 1 - (sum / n) / 0.4);
}
