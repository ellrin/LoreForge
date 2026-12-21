import { useMemo, useState } from "react";
import katex from "katex";
import "katex/dist/katex.min.css";

interface FlowNodeDef {
  id: string;
  label: string;
  role: string;
  packetSummary: string;
  faultSymptom?: string;
}

interface FlowScenarioDef {
  id: string;
  shortTitle: string;
  title: string;
  lecturer: string;
  lecturerTitle: string;
  inputLabel: string;
  outputLabel: string;
  faultToggleLabel: string;
  faultNodeId: string;
  nodes: FlowNodeDef[];
}

interface FormulaTermDef {
  symbol: string;
  tex: string;
  name: string;
  intuition: string;
}

interface MathLessonDef {
  id: string;
  shortTitle: string;
  title: string;
  discipline: string;
  lecturer: string;
  lecturerTitle: string;
  steps: Array<{ label: string; tex: string; note: string }>;
  terms: FormulaTermDef[];
  simKind: "hpa" | "pid" | "attention" | "dynamics" | "beam" | "fluid" | "fuzzy";
}

const FLOW_SCENARIOS: FlowScenarioDef[] = [
  {
    id: "flow-k8s-control-plane",
    shortTitle: "K8s 宣告式指令流",
    title: "Kubernetes 宣告式指令流（kubectl apply → Pod）",
    lecturer: "Kelsey Hightower",
    lecturerTitle: "Kubernetes 控制平面架構大師",
    inputLabel: "輸入：kubectl apply -f deploy.yaml（replicas: 3）",
    outputLabel: "輸出：工作節點啟動 3 顆健康容器並持續回報心跳",
    faultToggleLabel: "注入故障：工作節點 kubelet 心跳失聯",
    faultNodeId: "kubelet",
    nodes: [
      {
        id: "kubectl",
        label: "kubectl",
        role: "工程師終端",
        packetSummary: "讀取本地 YAML 規格並簽署身分憑證，發送 HTTPS PATCH 請求。",
      },
      {
        id: "apiserver",
        label: "kube-apiserver",
        role: "唯一驗證入口",
        packetSummary: "完成身分認證（AuthN）、權限授權（AuthZ）與 YAML 格式檢查。",
      },
      {
        id: "etcd",
        label: "etcd",
        role: "叢集真相資料庫",
        packetSummary: "持久化寫入 Desired State：replicas = 3，並通知監聽中的控制器。",
      },
      {
        id: "scheduler",
        label: "kube-scheduler",
        role: "資源排程器",
        packetSummary: "掃描各工作節點剩餘 CPU / RAM，決定將新 Pod 綁定到最空閒的 worker-01。",
      },
      {
        id: "kubelet",
        label: "kubelet",
        role: "節點代理人",
        packetSummary: "領取指派清單、透過 Container Runtime 拉取映像檔並啟動容器、回報 Ready。",
        faultSymptom: "故障阻斷：worker-02 的 kubelet 心跳逾時（NotReady）！必須先 cordon 隔離，讓排程器把負載改派至健康節點。",
      },
    ],
  },
  {
    id: "flow-k8s-service-dns",
    shortTitle: "CoreDNS 與 Service 路由",
    title: "微服務跨區呼叫（CoreDNS → Service → Endpoints → Pod）",
    lecturer: "Kelsey Hightower",
    lecturerTitle: "Kubernetes 控制平面架構大師",
    inputLabel: "輸入：frontend 呼叫 http://db-svc.data.svc.cluster.local",
    outputLabel: "輸出：流量安全分流至健康後端 Pod（200 OK）",
    faultToggleLabel: "注入故障：Service Selector 標籤拼錯",
    faultNodeId: "endpoints",
    nodes: [
      {
        id: "client-pod",
        label: "前端 Pod",
        role: "請求發起者",
        packetSummary: "送出跨 Namespace 網域請求 db-svc.data.svc.cluster.local（不寫死任何 Pod IP）。",
      },
      {
        id: "coredns",
        label: "CoreDNS",
        role: "叢集名稱解析",
        packetSummary: "依服務名稱與 Namespace 解析出固定虛擬位址 ClusterIP 10.96.44.18。",
      },
      {
        id: "service",
        label: "Service (ClusterIP)",
        role: "固定虛擬入口",
        packetSummary: "提供永不漂移的穩定入口，透過 kube-proxy 規則將流量轉發至後端清單。",
      },
      {
        id: "endpoints",
        label: "Endpoints 清單",
        role: "健康目標表",
        packetSummary: "由 Label Selector 動態收集所有 ReadinessProbe 通過的 Pod IP。",
        faultSymptom: "故障阻斷：Service selector 與 Pod labels 不符 → Endpoints 為 <none>，所有連線直接逾時！",
      },
      {
        id: "backend-pod",
        label: "後端 Pod 群",
        role: "實際處理請求",
        packetSummary: "收到負載均衡轉發的請求，處理查詢並回傳 200 OK。",
      },
    ],
  },
  {
    id: "flow-pod-oom-cgroup",
    shortTitle: "Pod 資源隔離與 OOM",
    title: "容器資源隔離與 OOMKilled 觸發路徑（Pod → cgroups）",
    lecturer: "Brendan Burns",
    lecturerTitle: "容器與分散式架構大師",
    inputLabel: "輸入：Pod limits.memory = 256Mi，程式峰值衝到 620Mi",
    outputLabel: "輸出：合理設定 requests/limits 後容器穩定執行",
    faultToggleLabel: "注入故障：記憶體超過 limits.memory 上限",
    faultNodeId: "cgroups",
    nodes: [
      {
        id: "pod-spec",
        label: "Pod YAML",
        role: "資源宣告",
        packetSummary: "定義 requests（排程保底門檻）與 limits（執行期硬天花板）。",
      },
      {
        id: "sched-fit",
        label: "Scheduler 篩選",
        role: "節點適配",
        packetSummary: "只看 requests 挑選有足夠剩餘資源的工作節點，不看 limits。",
      },
      {
        id: "namespace",
        label: "Linux Namespace",
        role: "視線隔離",
        packetSummary: "替同 Pod 內容器建立獨立 PID 與共享 Network Namespace（localhost 互通）。",
      },
      {
        id: "cgroups",
        label: "Linux cgroups",
        role: "資源硬上限",
        packetSummary: "將 limits.memory 寫入核心 memory.max，即時監控容器實體記憶體。",
        faultSymptom: "故障阻斷：實際用量 620Mi > 256Mi，核心 OOM Killer 立刻終止容器（Exit Code 137 / OOMKilled）！",
      },
    ],
  },
  {
    id: "flow-robotics-control-loop",
    shortTitle: "機器人閉迴路控制流",
    title: "機器人即時閉迴路控制流（感測 → 世界模型／模糊控制 → 馬達 → 關節）",
    lecturer: "Russ Tedrake",
    lecturerTitle: "機器人控制理論與動力學教授",
    inputLabel: "輸入：目標步態軌跡 q_target + LiDAR / IMU 500Hz 感測回饋",
    outputLabel: "輸出：關節平滑無震盪落地，吸收地形衝擊並維持平衡",
    faultToggleLabel: "注入故障：感測器延遲過高導致相位落後振盪",
    faultNodeId: "controller",
    nodes: [
      {
        id: "sensor",
        label: "IMU / 編碼器",
        role: "姿態感知",
        packetSummary: "以 500 Hz 採樣機身傾角、角速度與各關節真實角度 q(t)。",
      },
      {
        id: "world-model",
        label: "世界模型 / 估測器",
        role: "狀態融合",
        packetSummary: "濾除雜訊並前瞻預判下一 0.3 秒足端接觸點與地面摩擦力。",
      },
      {
        id: "controller",
        label: "RL / 模糊 PID",
        role: "力矩決策",
        packetSummary: "結合誤差、誤差變化率與重力前饋計算目標關節力矩 τ。",
        faultSymptom: "故障阻斷：感測管線延遲達 45ms → 微分阻尼相位反轉，反而推波助瀾讓關節劇烈抖動！",
      },
      {
        id: "motor",
        label: "無刷馬達 FOC",
        role: "電能轉力矩",
        packetSummary: "依 τ = Kt·I 控制三相電流，同時監控繞組焦耳熱 I²R 安全上限。",
      },
      {
        id: "joint",
        label: "行星減速關節",
        role: "機械執行",
        packetSummary: "放大輸出扭力驅動空心碳纖連桿，並保留衝擊反驅保護能力。",
      },
    ],
  },
];

const MATH_LESSONS: MathLessonDef[] = [
  {
    id: "math-k8s-hpa",
    shortTitle: "HPA 自動擴容",
    title: "Kubernetes HPA 自動水平擴容公式",
    discipline: "K8s 自動伸縮",
    lecturer: "Brendan Burns",
    lecturerTitle: "容器與分散式架構大師",
    simKind: "hpa",
    steps: [
      {
        label: "步驟 1 · 計算目前負載倍率",
        tex: "r = \\frac{\\text{currentMetric}}{\\text{desiredMetric}}",
        note: "用目前所有 Pod 的平均 CPU 使用率，除以目標閾值（例如 50%），得出負載超標倍數。",
      },
      {
        label: "步驟 2 · 乘以現有副本數並無條件進位",
        tex: "\\text{desiredReplicas} = \\left\\lceil \\text{currentReplicas} \\times \\frac{\\text{currentMetric}}{\\text{desiredMetric}} \\right\\rceil",
        note: "採天花板函數（ceil）無條件進位，確保算出的目標副本數一定足以吸收尖峰流量。",
      },
    ],
    terms: [
      { symbol: "currentReplicas", tex: "N_{\\text{cur}}", name: "現有副本數", intuition: "此刻正在承接流量的健康 Pod 數量。" },
      { symbol: "currentMetric", tex: "M_{\\text{cur}}", name: "實際平均指標", intuition: "例如 Metrics Server 回報的平均 CPU 使用率（%）。" },
      { symbol: "desiredMetric", tex: "M_{\\text{target}}", name: "目標安全線", intuition: "希望單一 Pod 維持的理想負載水位（通常 50%–70%）。" },
      { symbol: "ceil", tex: "\\lceil x \\rceil", name: "無條件進位", intuition: "寧可多開 1 顆副本留餘裕，也絕不讓系統滿載雪崩。" },
    ],
  },
  {
    id: "math-robotics-pid",
    shortTitle: "關節 PID 阻尼",
    title: "機器人關節 PID 閉迴路與微分阻尼",
    discipline: "機器人控制",
    lecturer: "Russ Tedrake",
    lecturerTitle: "控制理論與動力學教授",
    simKind: "pid",
    steps: [
      {
        label: "步驟 1 · 定義關節角度誤差",
        tex: "e(t) = q_{\\text{target}}(t) - q(t)",
        note: "目標角度減去編碼器量到的實際角度，就是馬達需要追上的即時誤差。",
      },
      {
        label: "步驟 2 · 比例、積分、微分三項合成控制力矩",
        tex: "u(t) = K_p\\,e(t) + K_i\\int_0^t e(\\tau)\\,d\\tau + K_d\\,\\frac{de(t)}{dt}",
        note: "P 負責往目標拉、D 像虛擬阻尼器煞住過衝震盪、I 慢慢消除長期靜態垂頭誤差。",
      },
      {
        label: "步驟 3 · 補上剛體重力前饋補償",
        tex: "\\tau = u(t) + g(q)",
        note: "提早算出機械臂自身重量產生的重力矩 g(q) 直接抵銷，不必靠狂拉 Kp 硬撐。",
      },
    ],
    terms: [
      { symbol: "Kp", tex: "K_p", name: "比例增益（彈簧硬度）", intuition: "越大反應越快，但單獨拉太高會讓關節來回劇烈震盪。" },
      { symbol: "Kd", tex: "K_d", name: "微分阻尼（煞車阻力）", intuition: "與運動速度反向，吸收過多動能讓機械臂穩穩停在目標點。" },
      { symbol: "Ki", tex: "K_i", name: "積分增益（誤差累積）", intuition: "消除因摩擦或輕微負重造成的小幅靜態偏差。" },
      { symbol: "g(q)", tex: "g(q)", name: "重力力矩前饋", intuition: "隨關節姿態 q 改變的重力矩，提前抵銷避免垂頭。" },
    ],
  },
  {
    id: "math-llm-attention",
    shortTitle: "Transformer 注意力",
    title: "Transformer 縮放點積注意力機制",
    discipline: "大型語言模型",
    lecturer: "Andrej Karpathy",
    lecturerTitle: "深度學習與 LLM 教學大師",
    simKind: "attention",
    steps: [
      {
        label: "步驟 1 · 用 Query 與 Key 點積計算詞彙相關度",
        tex: "S = \\frac{QK^T}{\\sqrt{d_k}}",
        note: "除以維度平方根避免高維點積數值爆炸，讓 Softmax 梯度保持健康。",
      },
      {
        label: "步驟 2 · Softmax 轉權重並加權融合 Value",
        tex: "\\text{Attention}(Q, K, V) = \\text{softmax}\\!\\left(\\frac{QK^T}{\\sqrt{d_k}}\\right) V",
        note: "每個詞依照注意力權重，從上下文最相關的詞彙裡提取資訊組裝新表徵。",
      },
    ],
    terms: [
      { symbol: "Q", tex: "Q", name: "Query（查詢向量）", intuition: "當前這個詞「正在尋找什麼資訊」。" },
      { symbol: "K", tex: "K", name: "Key（索引向量）", intuition: "上下文每個詞「身上貼著什麼標籤供查詢比對」。" },
      { symbol: "V", tex: "V", name: "Value（內容向量）", intuition: "比對命中後「實際要搬運出來的語意內容」。" },
      { symbol: "sqrt(dk)", tex: "\\sqrt{d_k}", name: "維度縮放因子", intuition: "讓點積變異數維持在 1 附近，避免 Softmax 進入梯度消失飽和區。" },
    ],
  },
  {
    id: "math-robotics-dynamics",
    shortTitle: "剛體動力與銅損",
    title: "剛體動力學與馬達銅損能量物理",
    discipline: "機器人動力學",
    lecturer: "Marco Hutter",
    lecturerTitle: "足式機器人與高爆發驅動大師",
    simKind: "dynamics",
    steps: [
      {
        label: "步驟 1 · 多連桿剛體拉格朗日運動方程式",
        tex: "M(q)\\ddot{q} + C(q,\\dot{q})\\dot{q} + g(q) = \\tau",
        note: "關節馬達輸出總力矩 τ，必須同時負擔加速慣量、科氏離心力與自身重力矩。",
      },
      {
        label: "步驟 2 · 馬達電磁力矩與線圈焦耳發熱功率",
        tex: "\\tau = N \\cdot K_t \\cdot I, \\qquad P_{\\text{loss}} = I^2 R",
        note: "發熱功率隨電流平方暴增！適當導入減速比 N 能大幅降低相電流 I、避免馬達燒毀。",
      },
    ],
    terms: [
      { symbol: "M(q)", tex: "M(q)", name: "慣性矩陣", intuition: "把馬達移近軀幹、連桿輕量化，能直接縮小 M(q)，讓機器人反應倍增。" },
      { symbol: "g(q)", tex: "g(q)", name: "重力力矩向量", intuition: "手臂伸越長、自重越重，站著不動也得持續耗電對抗的重力負擔。" },
      { symbol: "Kt", tex: "K_t", name: "馬達力矩常數", intuition: "每輸入 1 安培電流能產生多少牛頓米的電磁力矩。" },
      { symbol: "I2R", tex: "I^2 R", name: "線圈銅損發熱", intuition: "電流翻倍、發熱變四倍——這就是馬達過熱跳脫的核心物理瓶頸。" },
    ],
  },
  {
    id: "math-materials-beam",
    shortTitle: "材料空心管抗彎",
    title: "連桿彎曲應力與空心管輕量化",
    discipline: "材料力學",
    lecturer: "Marco Hutter",
    lecturerTitle: "足式機器人與高爆發驅動大師",
    simKind: "beam",
    steps: [
      {
        label: "步驟 1 · 歐拉-伯努利梁最大彎曲應力公式",
        tex: "\\sigma_{\\max} = \\frac{M \\cdot r_{\\text{out}}}{I}",
        note: "相同彎矩 M 下，截面二次慣性矩 I 越大，材料承受的應力 σ 就越低、越不容易斷裂。",
      },
      {
        label: "步驟 2 · 空心圓管截面慣性矩（外徑四次方支配抗彎剛度）",
        tex: "I = \\frac{\\pi}{4}\\left(r_{\\text{out}}^4 - r_{\\text{in}}^4\\right)",
        note: "因為是四次方，管壁越靠外圍貢獻越大；把中心挖空能砍半重量卻幾乎不損抗彎強度！",
      },
    ],
    terms: [
      { symbol: "sigma", tex: "\\sigma_{\\max}", name: "最大彎曲應力", intuition: "超過材料降伏強度就會永久彎曲變形（鋁合金 6061 約 275 MPa）。" },
      { symbol: "M", tex: "M", name: "截面彎矩", intuition: "末端負重 × 力臂長度，通常在靠近肩／髖關節根部最大。" },
      { symbol: "I", tex: "I", name: "截面慣性矩", intuition: "衡量截面幾何形狀「多會抗彎」的關鍵指標，跟外半徑四次方成正比。" },
      { symbol: "rin", tex: "r_{\\text{in}}", name: "中空內半徑", intuition: "適度挖空能大幅減少遠端重量與慣量，同時保有極高剛性重量比。" },
    ],
  },
  {
    id: "math-fluid-drag",
    shortTitle: "流體三次方阻力",
    title: "流體運動阻力與高速三次方功率牆",
    discipline: "流體力學",
    lecturer: "Russ Tedrake",
    lecturerTitle: "機器人控制理論與動力學教授",
    simKind: "fluid",
    steps: [
      {
        label: "步驟 1 · 流體壓差阻力方程式",
        tex: "F_d = \\frac{1}{2}\\,\\rho\\,v^2\\,C_d\\,A",
        note: "在空氣或水中移動時，阻力隨速度平方成長；水密度 ρ 約是空氣 800 倍，水下機器人尤為關鍵。",
      },
      {
        label: "步驟 2 · 克服阻力所需推進功率（速度三次方！）",
        tex: "P_d = F_d \\cdot v = \\frac{1}{2}\\,\\rho\\,v^3\\,C_d\\,A",
        note: "巡航速度翻倍，所需電功率會暴增 8 倍！壓低外型阻力係數 Cd 往往比硬塞大電池划算。",
      },
    ],
    terms: [
      { symbol: "rho", tex: "\\rho", name: "流體密度", intuition: "空氣約 1.225 kg/m³，海水高達 1025 kg/m³。" },
      { symbol: "v3", tex: "v^3", name: "速度三次方定律", intuition: "速度增加 2 倍 → 阻力變 4 倍 → 耗電功率暴漲 8 倍。" },
      { symbol: "Cd", tex: "C_d", name: "阻力係數", intuition: "方正機箱約 1.05，流線整流罩可壓低到 0.25 以下。" },
      { symbol: "A", tex: "A", name: "迎風截面積", intuition: "垂直於前進方向的最大投影面積。" },
    ],
  },
  {
    id: "math-robotics-fuzzy",
    shortTitle: "模糊邏輯解模糊",
    title: "模糊邏輯控制 · 隸屬函數與重心法解模糊",
    discipline: "模糊控制",
    lecturer: "Russ Tedrake",
    lecturerTitle: "機器人控制理論與動力學教授",
    simKind: "fuzzy",
    steps: [
      {
        label: "步驟 1 · 連續誤差轉為重疊語言隸屬度",
        tex: "\\mu_A(e) \\in [0, 1]",
        note: "不再用生硬的 if/else 斷點，讓單一誤差值同時以不同權重屬於「微偏」與「正常」。",
      },
      {
        label: "步驟 2 · 重心法（Centroid）解模糊輸出平滑控制量",
        tex: "u^* = \\frac{\\sum_i u_i \\cdot \\mu(u_i)}{\\sum_i \\mu(u_i)}",
        note: "對所有觸發規則的輸出加權平均，算出平滑連續的阻尼調整量，避免關節抽搐。",
      },
    ],
    terms: [
      { symbol: "mu", tex: "\\mu_A(e)", name: "隸屬度函數", intuition: "0 代表完全不屬於，1 代表完全屬於，中間值代表模糊過渡地帶。" },
      { symbol: "u*", tex: "u^*", name: "解模糊控制輸出", intuition: "把專家經驗語句（例如「誤差大就大力拉回」）換算成精確馬達訊號。" },
    ],
  },
];

function renderLatexHtml(tex: string, displayMode = true): string {
  try {
    return katex.renderToString(tex, {
      displayMode,
      throwOnError: false,
      strict: false,
    });
  } catch {
    return tex;
  }
}

interface DigitalLectureBoardProps {
  initialTopicId?: string;
  returnLabel?: string;
  onReturnToBay: () => void;
}

export function DigitalLectureBoard({
  initialTopicId,
  returnLabel = "返回機櫃繼續實戰",
  onReturnToBay,
}: DigitalLectureBoardProps) {
  const initialIsMath = Boolean(initialTopicId?.startsWith("math-"));
  const [mode, setMode] = useState<"flow" | "math">(initialIsMath ? "math" : "flow");

  // Flow Mode State
  const [flowId, setFlowId] = useState<string>(() => {
    const found = FLOW_SCENARIOS.find((f) => f.id === initialTopicId);
    return found ? found.id : FLOW_SCENARIOS[0].id;
  });
  const [flowStep, setFlowStep] = useState<number>(0);
  const [injectFault, setInjectFault] = useState<boolean>(false);

  // Math Mode State
  const [mathId, setMathId] = useState<string>(() => {
    const found = MATH_LESSONS.find((m) => m.id === initialTopicId);
    return found ? found.id : MATH_LESSONS[0].id;
  });
  const [revealedSteps, setRevealedSteps] = useState<number>(2);
  const [selectedTermIdx, setSelectedTermIdx] = useState<number>(0);

  // Interactive Micro-Sim Sliders
  const [hpaCurPods, setHpaCurPods] = useState<number>(2);
  const [hpaCurCpu, setHpaCurCpu] = useState<number>(85);
  const [pidKp, setPidKp] = useState<number>(4.2);
  const [pidKd, setPidKd] = useState<number>(1.8);
  const [beamHollowRatio, setBeamHollowRatio] = useState<number>(0.78);
  const [fluidSpeed, setFluidSpeed] = useState<number>(8);
  const [fluidCd, setFluidCd] = useState<number>(0.35);
  const [fuzzyErr, setFuzzyErr] = useState<number>(0.35);
  const [motorGearRatio, setMotorGearRatio] = useState<number>(9);

  const flow = FLOW_SCENARIOS.find((f) => f.id === flowId) ?? FLOW_SCENARIOS[0];
  const mathLesson = MATH_LESSONS.find((m) => m.id === mathId) ?? MATH_LESSONS[0];
  const activeNode = flow.nodes[Math.min(flowStep, flow.nodes.length - 1)];
  const hitFault = injectFault && activeNode.id === flow.faultNodeId;

  const hpaDesiredPods = Math.max(1, Math.ceil(hpaCurPods * (hpaCurCpu / 50)));

  // Closed-loop 2nd-order step response SVG polyline for PID micro-sim
  const pidCurvePath = useMemo(() => {
    const pts: string[] = [];
    let pos = 0;
    let vel = 0;
    const dt = 0.04;
    for (let i = 0; i <= 80; i++) {
      const err = 1.0 - pos;
      const acc = pidKp * err - pidKd * vel;
      vel += acc * dt;
      pos += vel * dt;
      const x = 16 + (i / 80) * 320;
      const y = 132 - Math.max(-0.2, Math.min(1.65, pos)) * 74;
      pts.push(`${x.toFixed(1)},${y.toFixed(1)}`);
    }
    return pts.join(" ");
  }, [pidKp, pidKd]);

  const activeTerm = mathLesson.terms[selectedTermIdx] ?? mathLesson.terms[0];

  return (
    <main className="lecture-hall-screen" aria-label="數位講堂互動投影白板">
      <header className="academy-topbar">
        <div className="map-head-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onReturnToBay}>
            ← {returnLabel}
          </button>
          <h1 className="map-page-title">數位講堂 · 互動投影白板</h1>
        </div>

        <div className="lecture-mode-switch" role="tablist" aria-label="白板教學模式">
          <button
            type="button"
            role="tab"
            className="seg-btn"
            aria-pressed={mode === "flow"}
            onClick={() => setMode("flow")}
          >
            元件資料流
          </button>
          <button
            type="button"
            role="tab"
            className="seg-btn"
            aria-pressed={mode === "math"}
            onClick={() => setMode("math")}
          >
            LaTeX 數學推導
          </button>
        </div>
      </header>

      {mode === "flow" ? (
        <section className="lecture-body">
          <div className="lecture-topic-row">
            {FLOW_SCENARIOS.map((sc) => (
              <button
                key={sc.id}
                type="button"
                className="sub-pill"
                aria-pressed={flowId === sc.id}
                onClick={() => {
                  setFlowId(sc.id);
                  setFlowStep(0);
                  setInjectFault(false);
                }}
              >
                {sc.shortTitle}
              </button>
            ))}
          </div>

          {/* Giant Illuminated Classroom Projection Board */}
          <div className="projection-board">
            <div className="projection-head">
              <div>
                <h2 className="projection-title">{flow.title}</h2>
                <div className="projection-lecturer">
                  主講：{flow.lecturer}（{flow.lecturerTitle}）
                </div>
              </div>

              <label className="fault-toggle-row">
                <input
                  type="checkbox"
                  checked={injectFault}
                  onChange={(e) => setInjectFault(e.target.checked)}
                />
                <span>{flow.faultToggleLabel}</span>
              </label>
            </div>

            <div className="flow-io-banner">
              <span>{flow.inputLabel}</span>
            </div>

            <div className="flow-pipeline" role="list" aria-label="元件資料流向">
              {flow.nodes.map((node, idx) => {
                const reached = idx <= flowStep;
                const isCurrent = idx === flowStep;
                const isBrokenHere = injectFault && node.id === flow.faultNodeId && reached;
                return (
                  <div key={node.id} className="flow-stage-item" role="listitem">
                    <button
                      type="button"
                      className={`flow-node-box${isCurrent ? " current" : ""}${reached ? " reached" : ""}${
                        isBrokenHere ? " broken" : ""
                      }`}
                      onClick={() => setFlowStep(idx)}
                    >
                      <span className="flow-node-step">{idx + 1}</span>
                      <strong>{node.label}</strong>
                      <span className="flow-node-role">{node.role}</span>
                    </button>
                    {idx < flow.nodes.length - 1 && (
                      <span className={`flow-arrow${idx < flowStep ? " active" : ""}`} aria-hidden="true">
                        →
                      </span>
                    )}
                  </div>
                );
              })}
            </div>

            <div className={`flow-inspector-strip${hitFault ? " fault" : ""}`}>
              <div className="flow-insp-head">
                <strong>
                  步驟 {flowStep + 1} / {flow.nodes.length} · {activeNode.label}（{activeNode.role}）
                </strong>
              </div>
              <p className="flow-insp-text">
                {hitFault && activeNode.faultSymptom ? activeNode.faultSymptom : activeNode.packetSummary}
              </p>
              {!injectFault && flowStep === flow.nodes.length - 1 && (
                <div className="flow-output-ok">{flow.outputLabel}</div>
              )}
            </div>

            <div className="projection-controls">
              <button
                type="button"
                className="secondary-btn"
                disabled={flowStep <= 0}
                onClick={() => setFlowStep((s) => Math.max(0, s - 1))}
              >
                上一步
              </button>
              <button
                type="button"
                className="primary-btn"
                onClick={() => {
                  if (hitFault) {
                    setInjectFault(false);
                    return;
                  }
                  setFlowStep((s) => (s < flow.nodes.length - 1 ? s + 1 : 0));
                }}
              >
                {hitFault
                  ? "解除故障並驗證通過 →"
                  : flowStep < flow.nodes.length - 1
                    ? "送出封包至下一元件 →"
                    : "重新追蹤資料流"}
              </button>
            </div>
          </div>
        </section>
      ) : (
        <section className="lecture-body">
          <div className="lecture-topic-row">
            {MATH_LESSONS.map((m) => (
              <button
                key={m.id}
                type="button"
                className="sub-pill"
                aria-pressed={mathId === m.id}
                onClick={() => {
                  setMathId(m.id);
                  setRevealedSteps(m.steps.length);
                  setSelectedTermIdx(0);
                }}
              >
                {m.shortTitle}
              </button>
            ))}
          </div>

          <div className="projection-board math-board-grid">
            {/* Left: Step-by-Step Offline KaTeX Derivation */}
            <div className="math-left-col">
              <div className="projection-head">
                <div>
                  <h2 className="projection-title">{mathLesson.title}</h2>
                  <div className="projection-lecturer">
                    主講：{mathLesson.lecturer}（{mathLesson.lecturerTitle}）
                  </div>
                </div>
              </div>

              <div className="math-steps-list">
                {mathLesson.steps.slice(0, revealedSteps).map((st, idx) => (
                  <div key={idx} className="math-step-card">
                    <div className="math-step-label">{st.label}</div>
                    <div
                      className="katex-box"
                      dangerouslySetInnerHTML={{ __html: renderLatexHtml(st.tex, true) }}
                    />
                    <p className="math-step-note">{st.note}</p>
                  </div>
                ))}
              </div>

              <div className="projection-controls">
                {revealedSteps < mathLesson.steps.length ? (
                  <button
                    type="button"
                    className="primary-btn"
                    onClick={() => setRevealedSteps((n) => Math.min(mathLesson.steps.length, n + 1))}
                  >
                    展開下一步推導
                  </button>
                ) : (
                  <button type="button" className="secondary-btn" onClick={() => setRevealedSteps(1)}>
                    從頭逐步推導
                  </button>
                )}
              </div>
            </div>

            {/* Right: Clickable Formula Term Inspector + Live Interactive Micro-Sim */}
            <aside className="math-right-col">
              <div className="math-side-section">
                <div className="inspector-section-label">點擊公式符號看直覺意義</div>
                <div className="term-chip-row">
                  {mathLesson.terms.map((t, idx) => (
                    <button
                      key={t.symbol}
                      type="button"
                      className="sub-pill"
                      aria-pressed={selectedTermIdx === idx}
                      onClick={() => setSelectedTermIdx(idx)}
                      dangerouslySetInnerHTML={{ __html: renderLatexHtml(t.tex, false) }}
                    />
                  ))}
                </div>
                {activeTerm && (
                  <div className="term-detail-box">
                    <strong>{activeTerm.name}</strong>
                    <p>{activeTerm.intuition}</p>
                  </div>
                )}
              </div>

              {mathLesson.simKind === "hpa" && (
                <div className="math-side-section">
                  <div className="inspector-section-label">HPA 擴容即時驗算（目標 CPU 50%）</div>
                  <label className="slider-row">
                    <span>現有副本數：{hpaCurPods}</span>
                    <input
                      type="range"
                      min={1}
                      max={8}
                      value={hpaCurPods}
                      onChange={(e) => setHpaCurPods(Number(e.target.value))}
                    />
                  </label>
                  <label className="slider-row">
                    <span>實測平均 CPU：{hpaCurCpu}%</span>
                    <input
                      type="range"
                      min={15}
                      max={100}
                      step={5}
                      value={hpaCurCpu}
                      onChange={(e) => setHpaCurCpu(Number(e.target.value))}
                    />
                  </label>
                  <div className="sim-result-readout">
                    建議目標副本數：<strong>{hpaDesiredPods} 個 Pod</strong>
                  </div>
                </div>
              )}

              {mathLesson.simKind === "pid" && (
                <div className="math-side-section">
                  <div className="inspector-section-label">即時階躍響應模擬（調高 Kd 看阻尼壓平震盪）</div>
                  <svg className="pid-curve-svg" viewBox="0 0 352 152" aria-label="PID 階躍響應曲線">
                    <line x1="16" y1="58" x2="336" y2="58" stroke="var(--accent-text)" strokeDasharray="5 5" opacity="0.65" />
                    <line x1="16" y1="132" x2="336" y2="132" stroke="var(--line-strong)" />
                    <text x="20" y="50" fill="var(--accent-text)" fontSize="11">目標角度</text>
                    <text x="304" y="146" fill="var(--muted)" fontSize="11">時間 t</text>
                    <polyline
                      points={pidCurvePath}
                      fill="none"
                      stroke="var(--accent-text)"
                      strokeWidth="2.4"
                      strokeLinejoin="round"
                    />
                  </svg>
                  <label className="slider-row">
                    <span>比例 Kp（拉回力道）：{pidKp.toFixed(1)}</span>
                    <input
                      type="range"
                      min={1}
                      max={10}
                      step={0.2}
                      value={pidKp}
                      onChange={(e) => setPidKp(Number(e.target.value))}
                    />
                  </label>
                  <label className="slider-row">
                    <span>微分 Kd（抑制震盪阻尼）：{pidKd.toFixed(1)}</span>
                    <input
                      type="range"
                      min={0}
                      max={5}
                      step={0.2}
                      value={pidKd}
                      onChange={(e) => setPidKd(Number(e.target.value))}
                    />
                  </label>
                </div>
              )}

              {mathLesson.simKind === "dynamics" && (
                <div className="math-side-section">
                  <div className="inspector-section-label">馬達減速比 vs 繞組銅損 I²R 驗算（目標 36 Nm）</div>
                  <label className="slider-row">
                    <span>行星減速比 N：{motorGearRatio}:1</span>
                    <input
                      type="range"
                      min={1}
                      max={15}
                      step={1}
                      value={motorGearRatio}
                      onChange={(e) => setMotorGearRatio(Number(e.target.value))}
                    />
                  </label>
                  {(() => {
                    const currentA = 36 / (motorGearRatio * 0.28);
                    const heatW = currentA * currentA * 0.18;
                    return (
                      <div className="sim-result-readout">
                        所需相電流：<strong>{currentA.toFixed(1)} A</strong> · 銅損發熱：
                        <strong>{heatW.toFixed(0)} W</strong>
                        {heatW > 120 ? "（會過熱跳脫！）" : "（安全連續運轉）"}
                      </div>
                    );
                  })()}
                </div>
              )}

              {mathLesson.simKind === "beam" && (
                <div className="math-side-section">
                  <div className="inspector-section-label">空心管 vs 實心棒：減重比例與抗彎剛度保留率</div>
                  <label className="slider-row">
                    <span>中空內徑比例（r_in / r_out）：{(beamHollowRatio * 100).toFixed(0)}%</span>
                    <input
                      type="range"
                      min={0}
                      max={0.9}
                      step={0.02}
                      value={beamHollowRatio}
                      onChange={(e) => setBeamHollowRatio(Number(e.target.value))}
                    />
                  </label>
                  {(() => {
                    const weightSavedPct = beamHollowRatio * beamHollowRatio * 100;
                    const stiffnessRetainedPct = (1 - Math.pow(beamHollowRatio, 4)) * 100;
                    return (
                      <div className="sim-result-readout">
                        減輕重量：<strong>{weightSavedPct.toFixed(0)}%</strong> · 仍保留抗彎剛度：
                        <strong>{stiffnessRetainedPct.toFixed(0)}%</strong>
                      </div>
                    );
                  })()}
                </div>
              )}

              {mathLesson.simKind === "fluid" && (
                <div className="math-side-section">
                  <div className="inspector-section-label">流體三次方功率牆驗算（空氣 ρ=1.225, A=0.45 m²）</div>
                  <label className="slider-row">
                    <span>前進速度 v：{fluidSpeed} m/s</span>
                    <input
                      type="range"
                      min={2}
                      max={20}
                      step={1}
                      value={fluidSpeed}
                      onChange={(e) => setFluidSpeed(Number(e.target.value))}
                    />
                  </label>
                  <label className="slider-row">
                    <span>外型阻力係數 Cd：{fluidCd.toFixed(2)}</span>
                    <input
                      type="range"
                      min={0.2}
                      max={1.1}
                      step={0.05}
                      value={fluidCd}
                      onChange={(e) => setFluidCd(Number(e.target.value))}
                    />
                  </label>
                  {(() => {
                    const forceN = 0.5 * 1.225 * fluidSpeed * fluidSpeed * fluidCd * 0.45;
                    const powerW = forceN * fluidSpeed;
                    return (
                      <div className="sim-result-readout">
                        阻力：<strong>{forceN.toFixed(1)} N</strong> · 推進耗電：
                        <strong>{powerW.toFixed(0)} W</strong>
                      </div>
                    );
                  })()}
                </div>
              )}

              {mathLesson.simKind === "fuzzy" && (
                <div className="math-side-section">
                  <div className="inspector-section-label">模糊隸屬函數即時觸發權重（重心解模糊）</div>
                  <label className="slider-row">
                    <span>目前關節角度誤差 e：{fuzzyErr.toFixed(2)} rad</span>
                    <input
                      type="range"
                      min={-1}
                      max={1}
                      step={0.05}
                      value={fuzzyErr}
                      onChange={(e) => setFuzzyErr(Number(e.target.value))}
                    />
                  </label>
                  {(() => {
                    const muZero = Math.max(0, 1 - Math.abs(fuzzyErr) / 0.55);
                    const muPos = Math.max(0, Math.min(1, fuzzyErr / 0.7));
                    const muNeg = Math.max(0, Math.min(1, -fuzzyErr / 0.7));
                    const denom = muZero + muPos + muNeg || 1;
                    const kdAdj = (muZero * 2.8 + (muPos + muNeg) * 1.1) / denom;
                    return (
                      <div className="sim-result-readout">
                        隸屬度 [負 {muNeg.toFixed(2)} · 零 {muZero.toFixed(2)} · 正 {muPos.toFixed(2)}] → 解模糊建議阻尼 Kd = <strong>{kdAdj.toFixed(2)}</strong>
                      </div>
                    );
                  })()}
                </div>
              )}
            </aside>
          </div>
        </section>
      )}
    </main>
  );
}
