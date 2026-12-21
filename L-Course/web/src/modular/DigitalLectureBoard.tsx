import { useEffect, useMemo, useRef, useState } from "react";
import katex from "katex";
import "katex/dist/katex.min.css";
import {
  LIVING_EQUATION_LESSONS,
  buildSymbolMicroLab,
  computeParamSensitivities,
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
  inputCmd: string;
  inputArgs: string;
  expectedState: string;
  faultObserved: string;
  faultImpact: string;
  repairActionLabel: string;
  outputLabel: string;
  faultToggleLabel: string;
  faultNodeId: string;
  nodes: FlowNodeDef[];
}

const FLOW_SCENARIOS: FlowScenarioDef[] = [
  {
    id: "flow-k8s-control-plane",
    shortTitle: "K8s 宣告式指令流",
    title: "Kubernetes 宣告式指令流（kubectl apply → Pod）",
    lecturer: "Kelsey Hightower",
    lecturerTitle: "Kubernetes 控制平面架構大師",
    inputCmd: "kubectl apply",
    inputArgs: "-f deploy.yaml  (replicas: 3)",
    expectedState: "3 顆容器在健康工作節點就緒並維持心跳",
    faultObserved: "worker-02 kubelet 心跳逾時，狀態轉為 NotReady",
    faultImpact: "新排程工作無法在該節點啟動，現有副本停留 Pending",
    repairActionLabel: "執行隔離（cordon）並重新排程",
    outputLabel: "驗證通過：3 顆健康容器已在備援工作節點啟動並回報 Ready",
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
        packetSummary: "持久化寫入期望狀態 replicas = 3，並通知監聽中的控制器。",
      },
      {
        id: "scheduler",
        label: "kube-scheduler",
        role: "資源排程器",
        packetSummary: "掃描各工作節點剩餘 CPU / RAM，決定將新 Pod 綁定到最空閒的健康節點。",
      },
      {
        id: "kubelet",
        label: "kubelet",
        role: "節點代理人",
        packetSummary: "領取指派清單、拉取容器映像檔並啟動容器，持續回報 Ready 心跳。",
        faultSymptom:
          "故障阻斷：worker-02 的 kubelet 心跳逾時（NotReady），無法啟動指派的新容器；須先執行 cordon 隔離異常節點。",
      },
    ],
  },
  {
    id: "flow-k8s-service-dns",
    shortTitle: "CoreDNS 與 Service 路由",
    title: "微服務跨區呼叫（CoreDNS → Service → Endpoints → Pod）",
    lecturer: "Kelsey Hightower",
    lecturerTitle: "Kubernetes 控制平面架構大師",
    inputCmd: "curl -sS",
    inputArgs: "http://db-svc.data.svc.cluster.local",
    expectedState: "Service Selector 精準對應後端 Pod 並均衡分流",
    faultObserved: "Endpoints 目標清單為 <none>，封包無處轉發",
    faultImpact: "所有前端資料庫請求連線逾時（504 / Connection Refused）",
    repairActionLabel: "修正 Service Selector 標籤並重整清單",
    outputLabel: "驗證通過：Endpoints 已自動補齊健康 Pod IP，請求回傳 200 OK",
    faultToggleLabel: "注入故障：Service Selector 標籤拼錯",
    faultNodeId: "endpoints",
    nodes: [
      {
        id: "client-pod",
        label: "前端 Pod",
        role: "請求發起者",
        packetSummary: "送出跨 Namespace 網域請求 db-svc.data.svc.cluster.local，不寫死任何 Pod IP。",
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
        packetSummary: "提供永不漂移的穩定入口，交由 kube-proxy 轉發至後端健康清單。",
      },
      {
        id: "endpoints",
        label: "Endpoints 清單",
        role: "健康目標表",
        packetSummary: "由 Label Selector 動態收集所有 ReadinessProbe 通過的 Pod IP。",
        faultSymptom:
          "故障阻斷：Service selector 與 Pod labels 不符，導致 Endpoints 清單為空（<none>），連線全數逾時。",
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
    inputCmd: "spec.resources",
    inputArgs: "limits.memory: 256Mi  (實際峰值 620Mi)",
    expectedState: "記憶體用量低於 limits.memory 安全上限並平穩運行",
    faultObserved: "核心 memory.max 觸發 OOM Killer（Exit Code 137）",
    faultImpact: "工作容器遭強制終止，反覆進入 CrashLoopBackOff",
    repairActionLabel: "調整記憶體上限至 768Mi 並重新部署",
    outputLabel: "驗證通過：容器峰值 620Mi 落於新配額內，穩定運行無重啟",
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
        packetSummary: "只依據 requests 挑選剩餘資源足夠的工作節點，不看 limits。",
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
        packetSummary: "將 limits.memory 寫入核心 memory.max，即時監控實體記憶體。",
        faultSymptom:
          "故障阻斷：實際用量 620Mi 超過 256Mi 上限，核心 OOM Killer 立刻終止容器（Exit Code 137）。",
      },
    ],
  },
  {
    id: "flow-robotics-control-loop",
    shortTitle: "機器人閉迴路控制流",
    title: "機器人即時閉迴路控制流（感測 → 估測 → 控制 → 馬達 → 關節）",
    lecturer: "Russ Tedrake",
    lecturerTitle: "機器人控制理論與動力學教授",
    inputCmd: "control_loop",
    inputArgs: "freq: 500Hz · q_target + IMU / 編碼器回饋",
    expectedState: "感測延遲 < 2ms，關節平滑落地並維持姿態平衡",
    faultObserved: "感測管線延遲 45ms，微分阻尼相位反轉引發振盪",
    faultImpact: "機械關節出現高頻抖動，力矩震盪觸發保護停機",
    repairActionLabel: "切換零拷貝即時匯流排降低延遲至 1.2ms",
    outputLabel: "驗證通過：控制迴路恢復 500Hz 低延遲收斂，關節無震盪落地",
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
        faultSymptom:
          "故障阻斷：感測延遲達 45ms，微分煞車項相位反轉，反而推波助瀾讓關節劇烈抖動。",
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

/**
 * Clean inline mathematical typography helper — eliminates raw LaTeX underscores (K_p, K_d, K_i, p_t, d_k, etc.)
 * across all professor prose, quick questions, quiz items, and slider labels.
 */
function RichMathText({ text }: { text: string }) {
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
    /((?:K|p|d|C|F|q|α|ω|π)_(?:target|xy|z|p|d|i|t|k|n|D|θ)|\(1\s*[−-]\s*p_t\)ᵞ)/g,
  );
  return (
    <>
      {parts.map((part, idx) => {
        if (!part) return null;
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

/** Cleanly extract the first 1-2 complete sentences (ending in a period/punctuation) so compact view NEVER truncates with "..." */
function leadCompleteSentence(raw: string, maxChars = 84): string {
  const sentences = raw.match(/[^。！？]+[。！？]/g);
  if (!sentences || sentences.length === 0) return raw;
  let out = sentences[0].trim();
  if (out.length < 48 && sentences[1] && (out + sentences[1]).length <= maxChars) {
    out += sentences[1].trim();
  }
  return out;
}

/** Strip redundant uppercase English prefixes like "DEF · ", "FLOW 1 · ", "PAIN · ", "SECTION 1 · " */
function cleanMonitorHeader(raw: string): string {
  return raw.replace(/^[A-Z0-9\s-]+\s*·\s*/, "").trim() || raw;
}

const DOC_TERM_GLOSSARY: Record<string, { label: string; note: string }> = {
  "multi-node-ops": { label: "多機維運痛點", note: "靠人工逐台登入在十台以上伺服器必然失控" },
  kubernetes: { label: "Kubernetes", note: "自動化容器調度與故障自癒的控制系統" },
  cluster: { label: "Cluster（叢集）", note: "多台伺服器抽象成的單一算力池" },
  "control-plane": { label: "Control Plane", note: "叢集大腦：驗證請求、存狀態與排程決策" },
  "worker-node": { label: "Worker Node", note: "實際執行應用程式容器的工作機群" },
  kubectl: { label: "kubectl", note: "工程師向控制平面提交宣告規格的命令列工具" },
  "kube-apiserver": { label: "kube-apiserver", note: "控制平面唯一對外總入口與權限驗證關口" },
  etcd: { label: "etcd", note: "保存整個叢集期望狀態的分散式鍵值資料庫" },
  "kube-scheduler": { label: "kube-scheduler", note: "為新工作負載挑選最適合工作節點的排程器" },
  kubelet: { label: "kubelet", note: "駐守每台工作節點、負責啟動容器與回報心跳的代理人" },
  "operator-gap": { label: "領域控制缺口", note: "原生 Deployment 不懂分散式 AI 拓撲依賴" },
  crd: { label: "CRD", note: "向 apiserver 註冊自訂資源欄位規格的 API 擴充" },
  "operator-pattern": { label: "Operator Pattern", note: "將維運專家知識寫進持續 Reconcile 的控制器" },
  "kuberay-operator": { label: "kuberay-operator", note: "監控 RayCluster 並自動建立 Head/Worker 的控制器" },
  helm: { label: "Helm", note: "一鍵打包安裝 CRD 與 Operator 控制器的套件工具" },
  zmp: { label: "ZMP 零力矩點", note: "傳統準靜態步行穩定判據，限制步幅與動態能力" },
  lipm: { label: "LIPM 倒單擺", note: "把高維人形簡化為線性倒單擺的經典步行模型" },
  mpc: { label: "MPC 模型預測控制", note: "前瞻預測未來軌跡並滿足地面摩擦錐約束" },
  wbc: { label: "WBC 全身動力學", note: "500Hz 解剛體方程換算各關節馬達目標電流" },
  "friction-cone": { label: "地面摩擦錐", note: "限制足端水平切力避免打滑摔倒的物理不等式" },
  "sim-to-real": { label: "Sim-to-Real", note: "在 GPU 並行模擬訓練策略再部署回真實硬體" },
  "domain-randomization": { label: "領域隨機化", note: "隨機變動摩擦、質量與延遲以逼出魯棒策略" },
  "pd-lowlevel": { label: "1kHz PD 底層保護", note: "在神經網路推論空檔提供高速彈簧阻尼穩定" },
};

function defaultParamsFor(lesson: LivingEquationLesson): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of lesson.params) out[p.key] = p.defaultValue;
  return out;
}

interface AskReplyState {
  question: string;
  answer: string;
  source: string;
  loading?: boolean;
}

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
  onActiveLectureChange?: (meta: {
    topicId: string;
    professorId: string;
    title: string;
    subtitle: string;
    mode: "doc" | "math" | "flow";
  }) => void;
}

export function DigitalLectureBoard({
  initialTopicId,
  topicRequest,
  visible = true,
  returnLabel = "回到 3D 教室",
  secondaryBackLabel,
  onSecondaryBack,
  darkMode = true,
  onToggleTheme,
  onReturnToBay,
  onActiveLectureChange,
}: DigitalLectureBoardProps) {
  const resolveInitialMode = (topic?: string): "doc" | "math" | "flow" => {
    if (topic?.startsWith("doc-")) return "doc";
    if (topic?.startsWith("flow-")) return "flow";
    return "math";
  };

  const [mode, setMode] = useState<"doc" | "math" | "flow">(() => resolveInitialMode(initialTopicId));
  const [dualSplit, setDualSplit] = useState<boolean>(true);
  const [auxTab, setAuxTab] = useState<"animate" | "notation" | "quiz" | "notes">("animate");
  const [docRightTab, setDocRightTab] = useState<"lecture" | "quiz" | "notes">("lecture");

  const resolveDocLessonId = (topic: string | undefined, list: DocSeminarLesson[]): string => {
    if (!topic || !topic.startsWith("doc-") || list.length === 0) return list[0]?.id ?? "";
    const exact = list.find((d) => d.id === topic);
    if (exact) return exact.id;
    const stripped = topic.replace(/^doc-/, "");
    const partial = list.find((d) => d.id.includes(stripped));
    if (partial) return partial.id;
    if (stripped.includes("kuberay") || stripped.includes("ray")) {
      const ray = list.find((d) => d.packId === "kuberay-campaign");
      if (ray) return ray.id;
    }
    if (stripped.includes("k8s")) {
      const k8s = list.find((d) => d.packId === "k8s-campaign");
      if (k8s) return k8s.id;
    }
    if (stripped.includes("paper") || stripped.includes("robotics")) {
      const paper = list.find((d) => d.packId === "review-paper");
      if (paper) return paper.id;
    }
    return list[0].id;
  };

  // Live Pack Lessons (real K8s & KubeRay line-by-line stage JSONs from backend + rich offline snapshots)
  const [docLessons, setDocLessons] = useState<DocSeminarLesson[]>(BUILTIN_DOC_SEMINARS);
  const [docId, setDocId] = useState<string>(() => resolveDocLessonId(initialTopicId, BUILTIN_DOC_SEMINARS));
  const [docBeatIdx, setDocBeatIdx] = useState<number>(0);

  useEffect(() => {
    let alive = true;
    fetch("/api/lecture/pack-lessons")
      .then((r) => (r.ok ? r.json() : null))
      .then((payload) => {
        if (!alive || !payload) return;
        const loaded = parsePackLessonsPayload(payload);
        if (loaded.length === 0) return;
        const reviewPapers = BUILTIN_DOC_SEMINARS.filter((d) => d.packId === "review-paper");
        // Prioritize K8s 01, 02, 04, 10, KubeRay 01, 02, 06 + review paper while keeping all loaded lessons accessible
        const merged = [...loaded, ...reviewPapers];
        setDocLessons(merged);
        if (initialTopicId?.startsWith("doc-")) {
          setDocId(resolveDocLessonId(initialTopicId, merged));
        }
      })
      .catch(() => {
        // Offline Vite static preview smoothly keeps BUILTIN_DOC_SEMINARS
      });
    return () => {
      alive = false;
    };
  }, [initialTopicId]);

  const docLesson = useMemo(
    () => docLessons.find((d) => d.id === docId) ?? docLessons[0],
    [docLessons, docId],
  );
  const activeDocBeat = docLesson.beats[Math.min(docBeatIdx, Math.max(0, docLesson.beats.length - 1))];

  // Flow Mode State
  const [flowId, setFlowId] = useState<string>(() => {
    const found = FLOW_SCENARIOS.find((f) => f.id === initialTopicId);
    return found ? found.id : FLOW_SCENARIOS[0].id;
  });
  const [flowStep, setFlowStep] = useState<number>(0);
  const [injectFault, setInjectFault] = useState<boolean>(false);
  const [awaitingVerify, setAwaitingVerify] = useState<boolean>(false);
  const [flowVerified, setFlowVerified] = useState<boolean>(false);

  // Dual-Blackboard Living Equation State
  const [mathId, setMathId] = useState<string>(() => {
    const found = LIVING_EQUATION_LESSONS.find((m) => m.id === initialTopicId);
    return found ? found.id : LIVING_EQUATION_LESSONS[0].id;
  });
  const lesson = useMemo(
    () => LIVING_EQUATION_LESSONS.find((m) => m.id === mathId) ?? LIVING_EQUATION_LESSONS[0],
    [mathId],
  );
  const seminar = useMemo(() => fallbackEquationSeminar(lesson), [lesson]);
  const [mathBeatIdx, setMathBeatIdx] = useState<number>(0);
  const activeMathBeat = seminar.beats[Math.min(mathBeatIdx, Math.max(0, seminar.beats.length - 1))];

  const [params, setParams] = useState<Record<string, number>>(() => defaultParamsFor(lesson));
  const [referenceParams, setReferenceParams] = useState<Record<string, number>>(() => defaultParamsFor(lesson));
  const [probeX, setProbeX] = useState<number>(lesson.defaultProbeX);
  const [selectedSymbolId, setSelectedSymbolId] = useState<string>(lesson.symbols[0]?.id ?? "");
  const [prevSymbolId, setPrevSymbolId] = useState<string | null>(null);
  const [hoveredSymbolId, setHoveredSymbolId] = useState<string | null>(null);
  const [focusedStepIdx, setFocusedStepIdx] = useState<number>(0);
  const [showAllSteps, setShowAllSteps] = useState<boolean>(false);

  // Living Equation Plot Mode & Animation
  const [plotMode, setPlotMode] = useState<LivingPlotMode>("value");
  const [animating, setAnimating] = useState<boolean>(false);
  const [marbleDropSeed, setMarbleDropSeed] = useState<number>(0);
  const [highlightOvershoot, setHighlightOvershoot] = useState<boolean>(false);
  const animPhaseRef = useRef<number>(0);

  // Comprehension Quiz state (keyed by quizId -> selected option index)
  const [quizAnswers, setQuizAnswers] = useState<Record<string, number>>({});

  // Raise-Hand Live Professor Q&A state & compact drawer toggle for Equation Main Blackboard
  const [askInput, setAskInput] = useState<string>("");
  const [askReply, setAskReply] = useState<AskReplyState | null>(null);
  const [mathPodiumExpanded, setMathPodiumExpanded] = useState<boolean>(false);
  const lastTopicSeqRef = useRef<number>(topicRequest?.seq ?? 0);

  // Honor explicit external topic switches (e.g. clicking a different 3D professor or jumping from a bay)
  // WITHOUT ever unmounting or losing lesson state when toggling 3D Classroom <-> Blackboard Focus!
  useEffect(() => {
    if (!topicRequest || topicRequest.seq === lastTopicSeqRef.current) return;
    lastTopicSeqRef.current = topicRequest.seq;
    const target = topicRequest.topicId;
    if (!target) return;
    const nextMode = resolveInitialMode(target);
    setMode(nextMode);
    setAskReply(null);
    if (nextMode === "doc") {
      setDocId(resolveDocLessonId(target, docLessons));
      setDocBeatIdx(0);
      setDocRightTab("lecture");
    } else if (nextMode === "flow") {
      const f = FLOW_SCENARIOS.find((x) => x.id === target);
      if (f) {
        setFlowId(f.id);
        setFlowStep(0);
        setInjectFault(false);
      }
    } else {
      const m = LIVING_EQUATION_LESSONS.find((x) => x.id === target);
      if (m) {
        selectMathLesson(m.id);
      }
    }
  }, [topicRequest, docLessons]);

  // Scratchpad notes persisted per lesson
  const [boardNotes, setBoardNotes] = useState<Record<string, string>>(() => {
    try {
      const raw = window.localStorage.getItem("lore-course-blackboard-notes");
      return raw ? JSON.parse(raw) : {};
    } catch {
      return {};
    }
  });

  // Notify 3D Lecture Hall scene whenever active lecture changes so wall boards & podium professor stay in sync!
  useEffect(() => {
    if (!onActiveLectureChange) return;
    if (mode === "doc") {
      onActiveLectureChange({
        topicId: docLesson.id,
        professorId: docLesson.professorId,
        title: docLesson.title,
        subtitle: activeDocBeat?.heading ?? docLesson.chapterRef,
        mode: "doc",
      });
    } else if (mode === "math") {
      onActiveLectureChange({
        topicId: lesson.id,
        professorId: seminar.professorId,
        title: lesson.title,
        subtitle: activeMathBeat?.heading ?? lesson.discipline,
        mode: "math",
      });
    } else {
      const sc = FLOW_SCENARIOS.find((f) => f.id === flowId) ?? FLOW_SCENARIOS[0];
      onActiveLectureChange({
        topicId: sc.id,
        professorId: professorForName(sc.lecturer).id,
        title: sc.title,
        subtitle: sc.shortTitle,
        mode: "flow",
      });
    }
  }, [mode, docLesson, activeDocBeat, seminar, lesson, activeMathBeat, flowId, onActiveLectureChange]);

  const selectMathLesson = (nextId: string) => {
    const next = LIVING_EQUATION_LESSONS.find((m) => m.id === nextId);
    if (!next) return;
    const defaults = defaultParamsFor(next);
    setMathId(next.id);
    setParams(defaults);
    setReferenceParams(defaults);
    setProbeX(next.defaultProbeX);
    setSelectedSymbolId(next.symbols[0]?.id ?? "");
    setPrevSymbolId(null);
    setHoveredSymbolId(null);
    setShowAllSteps(false);
    setMathBeatIdx(0);
    setFocusedStepIdx(0);
    setMathPodiumExpanded(false);
    setAnimating(false);
    setPlotMode("value");
    setHighlightOvershoot(false);
    setAskReply(null);
  };

  const selectDocLesson = (nextId: string) => {
    setDocId(nextId);
    setDocBeatIdx(0);
    setDocRightTab("lecture");
    setAskReply(null);
  };

  // Sync focused step & symbol on Main Blackboard whenever professor advances seminar beat
  useEffect(() => {
    if (mode !== "math" || !activeMathBeat) return;
    const stepIdx = Math.min(lesson.steps.length - 1, Math.max(0, activeMathBeat.focusStepIdx));
    setFocusedStepIdx(stepIdx);
    if (activeMathBeat.focusSymbolIds[0]) {
      setSelectedSymbolId(activeMathBeat.focusSymbolIds[0]);
    }
  }, [mode, mathBeatIdx, activeMathBeat, lesson.steps.length]);

  // Progressive blackboard reveal: write steps & unlock symbols strictly as the professor lectures
  const revealedStepCount = useMemo(() => {
    if (showAllSteps) return lesson.steps.length;
    let maxIdx = 0;
    for (let i = 0; i <= mathBeatIdx && i < seminar.beats.length; i++) {
      maxIdx = Math.max(maxIdx, seminar.beats[i].focusStepIdx);
    }
    return Math.min(lesson.steps.length, maxIdx + 1);
  }, [showAllSteps, mathBeatIdx, seminar.beats, lesson.steps.length]);

  const unlockedSymbolIds = useMemo(() => {
    if (showAllSteps) return new Set(lesson.symbols.map((s) => s.id));
    const set = new Set<string>();
    for (let i = 0; i <= mathBeatIdx && i < seminar.beats.length; i++) {
      for (const sid of seminar.beats[i].focusSymbolIds) set.add(sid);
    }
    if (set.size === 0) {
      for (const st of lesson.steps.slice(0, revealedStepCount)) {
        for (const sid of st.highlightSymbolIds) set.add(sid);
      }
    }
    return set;
  }, [showAllSteps, mathBeatIdx, seminar.beats, lesson.symbols, lesson.steps, revealedStepCount]);

  const visibleSymbols = useMemo(
    () => lesson.symbols.filter((s) => unlockedSymbolIds.has(s.id)),
    [lesson.symbols, unlockedSymbolIds],
  );

  // Smooth 60fps parameter sweep animation
  useEffect(() => {
    if (!animating || mode !== "math") return;
    const sweepDef = lesson.params.find((p) => p.key === lesson.animateParamKey) ?? lesson.params[0];
    if (!sweepDef) return;
    let raf = 0;
    let last = performance.now();
    const tick = (now: number) => {
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;
      animPhaseRef.current += dt * 1.15;
      const u = 0.5 - 0.5 * Math.cos(animPhaseRef.current);
      const val = sweepDef.min + u * (sweepDef.max - sweepDef.min);
      const snapped = Math.round(val / sweepDef.step) * sweepDef.step;
      setParams((prev) => ({ ...prev, [sweepDef.key]: Number(snapped.toFixed(4)) }));
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [animating, mode, lesson]);

  const sensitivities = useMemo(
    () => computeParamSensitivities(lesson, probeX, params),
    [lesson, probeX, params],
  );
  const sensitivityByKey = useMemo(
    () => Object.fromEntries(sensitivities.map((s) => [s.key, s])),
    [sensitivities],
  );
  const readouts = useMemo(() => lesson.readoutFn(probeX, params), [lesson, probeX, params]);
  const activeSymbol = lesson.symbols.find((s) => s.id === selectedSymbolId) ?? lesson.symbols[0];
  const microLab = useMemo(
    () => buildSymbolMicroLab(lesson, activeSymbol?.id ?? "", params),
    [lesson, activeSymbol, params],
  );
  const activeParamColor = useMemo(() => {
    if (!hoveredSymbolId) return undefined;
    return lesson.symbols.find((s) => s.id === hoveredSymbolId)?.color;
  }, [hoveredSymbolId, lesson]);

  const paramsDiverged = useMemo(
    () =>
      lesson.params.some(
        (pd) => Math.abs((params[pd.key] ?? pd.defaultValue) - (referenceParams[pd.key] ?? pd.defaultValue)) > 1e-5,
      ),
    [lesson, params, referenceParams],
  );

  const challengeSolved = Boolean(activeMathBeat?.challenge?.check(params));

  const handleSelectSymbol = (symId: string, openNotation: boolean) => {
    if (symId !== selectedSymbolId) {
      setPrevSymbolId(selectedSymbolId);
    }
    setSelectedSymbolId(symId);
    const stepIdx = lesson.steps.findIndex((st) => st.highlightSymbolIds.includes(symId));
    if (stepIdx >= 0 && stepIdx < revealedStepCount) setFocusedStepIdx(stepIdx);
    if (openNotation) {
      setAuxTab("notation");
      if (!dualSplit) setDualSplit(true);
    }
  };

  const handleBoardNoteChange = (key: string, text: string) => {
    setBoardNotes((prev) => {
      const next = { ...prev, [key]: text };
      try {
        window.localStorage.setItem("lore-course-blackboard-notes", JSON.stringify(next));
      } catch {
        // ignore storage quota
      }
      return next;
    });
  };

  const handleAskProfessor = async (rawQuestion: string) => {
    const q = rawQuestion.trim();
    if (!q) return;
    setAskInput("");

    const activeProf =
      mode === "doc"
        ? professorForName(docLesson.lecturer)
        : mode === "math"
          ? professorForName(seminar.professorName)
          : professorForName((FLOW_SCENARIOS.find((f) => f.id === flowId) ?? FLOW_SCENARIOS[0]).lecturer);

    const payload =
      mode === "doc"
        ? {
            lecturerName: activeProf.name,
            lecturerTitle: activeProf.title,
            courseTitle: docLesson.title,
            sectionHeading: activeDocBeat?.heading ?? docLesson.chapterRef,
            beatText: activeDocBeat?.professorVoice ?? docLesson.summary,
            currentDocLines: activeDocBeat?.monitorCode ?? "",
            currentEquationTex: "",
            glossaryHints: activeDocBeat?.introduces ?? [],
            question: q,
          }
        : mode === "math"
          ? {
              lecturerName: activeProf.name,
              lecturerTitle: activeProf.title,
              courseTitle: lesson.title,
              sectionHeading: activeMathBeat?.heading ?? lesson.discipline,
              beatText: activeMathBeat?.professorVoice ?? lesson.summary,
              currentDocLines: [activeMathBeat?.originNote, activeMathBeat?.algebraNote, activeMathBeat?.impactNote]
                .filter(Boolean)
                .join("\n"),
              currentEquationTex: lesson.steps[focusedStepIdx]?.tex ?? "",
              glossaryHints: lesson.symbols.map((s) => `${s.nameZh}：${s.intuition}（誤區：${s.pitfall}）`),
              question: q,
            }
          : {
              lecturerName: activeProf.name,
              lecturerTitle: activeProf.title,
              courseTitle: flow.title,
              sectionHeading: `${activeNode.label}（${activeNode.role}）`,
              beatText: activeNode.packetSummary,
              currentDocLines: `${flow.inputCmd} ${flow.inputArgs}`,
              currentEquationTex: "",
              glossaryHints: [flow.expectedState, flow.faultObserved],
              question: q,
            };

    setAskReply({ question: q, answer: "教授正在對照黑板脈絡思考回答…", source: "loading", loading: true });

    try {
      const res = await fetch("/api/lecture/ask", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(payload),
      });
      if (res.ok) {
        const data = (await res.json()) as { answer?: string; source?: string };
        if (data?.answer) {
          setAskReply({
            question: q,
            answer: data.answer,
            source: data.source === "local-llm" ? "本機 LLM 導師" : "黑板原典導師",
          });
          return;
        }
      }
    } catch {
      // Offline preview fallback below
    }

    // Domain-aware grounded offline professor tutor (zero verbatim copy-paste, zero nested quotes!)
    const lower = q.toLowerCase();
    const hiLines =
      mode === "doc" && activeDocBeat?.highlightLines.length
        ? `左方原典第 ${activeDocBeat.highlightLines.join("、")} 行`
        : `主黑板「${payload.sectionHeading}」`;
    const verifyCue =
      mode === "doc"
        ? "想親眼看斷鏈現場，可以切到上方「元件資料流」勾選故障注入驗證。"
        : mode === "math"
          ? "你可以直接在右方副黑板把對應滑桿拉向極端值，對照虛線殘影印證變化。"
          : "你可以直接勾選右上方的故障注入，一步步看封包在哪個節點卡住。";

    let fallbackAns = "";
    if (lower.includes("apiserver") || lower.includes("api-server") || lower.includes("直接連工作節點")) {
      fallbackAns =
        "切中要害！如果拿掉 kube-apiserver、讓工程師直接登入工作節點下指令，會立刻引發三個災難：第一，失去統一的身分驗證與權限審計（AuthN/AuthZ）；第二，寫進單機的變更沒有同步紀錄到 etcd，排程器與其他節點完全不知情；第三，該節點一旦當機，叢集無法得知原本期望副本數而徹底喪失自癒能力。想親眼看斷鏈現場，可切至上方「元件資料流」勾選故障注入。";
    } else if (lower.includes("etcd")) {
      fallbackAns =
        "etcd 是整個叢集唯一的狀態真相資料庫（Source of Truth）：它只安全持久化「期望狀態」，絕不直接去啟動容器。只有 kube-apiserver 能直接讀寫 etcd，其餘控制器都透過監聽事件協作。";
    } else if (lower.includes("crd") || lower.includes("operator")) {
      fallbackAns =
        "CRD 只是在 API 字典裡註冊新資源欄位結構（如 RayCluster），讓 apiserver 驗證並存入 etcd；真正把這份規格落地成 Head 與 Worker Pod 的，是持續跑 Reconcile 迴圈的 kuberay-operator 控制器。";
    } else if (lower.includes("kd") || lower.includes("k_d") || lower.includes("微分")) {
      fallbackAns =
        "拿掉微分阻尼項後，控制器只剩下虛擬彈簧比例項：關節抵達目標時雖誤差歸零，慣性動能卻無處消散，必然衝過頭並來回震盪。試著把右方副黑板的微分阻尼拉低到 0.2，就能立刻看見劇烈過衝。";
    } else if (lower.includes("ki") || lower.includes("k_i") || lower.includes("積分")) {
      fallbackAns =
        "即使加上重力前饋 g(q)，現實中仍會有未建模的摩擦阻力或抓取未知重物造成的微小穩態偏差；適度保留小幅積分項能慢慢把最後這點誤差歸零，但必須搭配限幅防止卡死時積分飽和（Windup）。";
    } else if (lower.includes("啞鈴") || lower.includes("負重") || lower.includes("g(q)")) {
      fallbackAns =
        "當末端突然抓起 5 公斤未知負載，原本只依手臂自身質量計算的 g(q) 會低估實際重力矩，導致關節輕微下垂；這時需要靠積分項補償殘餘重力，或透過力矩感測器線上估測新負載質量。";
    } else if (lower.includes("因果") || lower.includes("上一段")) {
      fallbackAns = `這一段的關鍵承接點是「${activeDocBeat?.causalBridge || payload.sectionHeading}」：正是因為前一段暴露出人工與單機管理的規模瓶頸，系統才必須引進${hiLines}的抽象層把職責拆開。`;
    } else if (lower.includes("拿掉") || lower.includes("刪掉") || lower.includes("沒有")) {
      fallbackAns = `很好的反面驗證思考！如果把${hiLines}拿掉，系統就會失去這層保護與權責邊界，導致上下游耦合或動態失穩。${verifyCue}`;
    } else if (lower.includes("踩雷") || lower.includes("線上") || lower.includes("實務")) {
      fallbackAns = `線上最常見的踩雷就是把${hiLines}當成靜態設定卻忘了追蹤實際狀態回報——例如只改單機環境沒走宣告式流程，導致滾動重啟後設定瞬間蒸發。${verifyCue}`;
    } else {
      fallbackAns = `好問題！針對你提到的重點，核心在於先確認${hiLines}承擔的單一職責與上下游邊界，再驗證當負載或故障發生時系統如何收斂。${verifyCue}`;
    }
    setAskReply({ question: q, answer: fallbackAns, source: "黑板原典導師" });
  };

  const renderQuizBlock = (quizzes: SeminarQuizItem[], profName: string) => {
    if (quizzes.length === 0) {
      return <p className="board-summary-line">本單元暫無隨堂測驗題，請直接操作互動實驗或向老師舉手提問。</p>;
    }
    return (
      <div className="seminar-quiz-stack">
        {quizzes.map((qz, idx) => {
          const picked = quizAnswers[qz.id];
          const answered = typeof picked === "number";
          const isCorrect = answered && picked === qz.answer;
          return (
            <div key={qz.id} className="seminar-quiz-card">
              <div className="seminar-quiz-q">
                <strong>隨堂測驗 {idx + 1}</strong> · <RichMathText text={qz.question} />
              </div>
              <div className="seminar-quiz-opts">
                {qz.options.map((opt, oIdx) => {
                  const chosen = picked === oIdx;
                  const stateCls = !answered
                    ? ""
                    : oIdx === qz.answer
                      ? " correct"
                      : chosen
                        ? " wrong"
                        : "";
                  const statusMark = !answered
                    ? null
                    : oIdx === qz.answer
                      ? "✓"
                      : chosen
                        ? "✕"
                        : null;
                  return (
                    <button
                      key={oIdx}
                      type="button"
                      className={`seminar-quiz-opt${stateCls}`}
                      aria-pressed={chosen}
                      onClick={() => setQuizAnswers((prev) => ({ ...prev, [qz.id]: oIdx }))}
                    >
                      <span className="quiz-opt-idx">{String.fromCharCode(65 + oIdx)}.</span>
                      <span className="quiz-opt-text">
                        <RichMathText text={opt} />
                      </span>
                      {statusMark && <span className="quiz-opt-mark">{statusMark}</span>}
                    </button>
                  );
                })}
              </div>
              {answered && (
                <div className={`seminar-quiz-feedback${isCorrect ? " ok" : " retry"}`}>
                  <strong>{profName} 講評：</strong>
                  {isCorrect ? "答對了！" : "差一點，我們回到剛才講的段落再核對一次——"}
                  <RichMathText text={qz.explanation} />
                </div>
              )}
            </div>
          );
        })}
      </div>
    );
  };

  const flow = FLOW_SCENARIOS.find((f) => f.id === flowId) ?? FLOW_SCENARIOS[0];
  const faultIndex = flow.nodes.findIndex((n) => n.id === flow.faultNodeId);
  const activeNode = flow.nodes[Math.min(flowStep, flow.nodes.length - 1)];
  const hitFault = injectFault && activeNode.id === flow.faultNodeId;

  const activeDocProf = professorForName(docLesson.lecturer);
  const activeMathProf = professorForName(seminar.professorName);

  // Show up to 8 concise topic tabs in Doc mode + full selector dropdown if 24 pack lessons loaded
  const visibleDocPills = docLessons.slice(0, 6);

  return (
    <main className="lecture-hall-screen" aria-label="數位講堂雙黑板互動教室">
      <header className="academy-topbar">
        <div className="map-head-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onReturnToBay}>
            ← {returnLabel}
          </button>
          {secondaryBackLabel && onSecondaryBack && (
            <button type="button" className="hud-btn hud-btn-quiet" onClick={onSecondaryBack}>
              {secondaryBackLabel}
            </button>
          )}
          <h1 className="map-page-title">數位講堂 · 雙黑板教室</h1>
        </div>

        <div className="lecture-topbar-right">
          <div className="lecture-mode-switch" role="tablist" aria-label="講堂課程模式">
            <button
              type="button"
              role="tab"
              className="seg-btn"
              aria-pressed={mode === "doc"}
              onClick={() => {
                setMode("doc");
                setAskReply(null);
              }}
            >
              原典逐行精讀
            </button>
            <button
              type="button"
              role="tab"
              className="seg-btn"
              aria-pressed={mode === "math"}
              onClick={() => {
                setMode("math");
                setAskReply(null);
              }}
            >
              雙黑板方程式
            </button>
            <button
              type="button"
              role="tab"
              className="seg-btn"
              aria-pressed={mode === "flow"}
              onClick={() => {
                setMode("flow");
                setAskReply(null);
              }}
            >
              元件資料流
            </button>
          </div>
          <span className="hud-divider" aria-hidden="true" />
          {mode === "math" && (
            <button
              type="button"
              className="hud-btn hud-btn-quiet"
              aria-pressed={!dualSplit}
              onClick={() => setDualSplit((v) => !v)}
            >
              {dualSplit ? "單板專注" : "展開雙黑板"}
            </button>
          )}
          {onToggleTheme && (
            <button type="button" className="hud-btn hud-btn-quiet" onClick={onToggleTheme}>
              {darkMode ? "切換淺色" : "切換深色"}
            </button>
          )}
        </div>
      </header>

      {/* ==================== MODE 1: 原典逐行精讀 (K8s / KubeRay / Review Paper) ==================== */}
      {mode === "doc" && (
        <section className="lecture-body lecture-dual-body">
          <div className="lecture-topic-row" role="tablist" aria-label="原典與論文精讀清單">
            {visibleDocPills.map((d) => (
              <button
                key={d.id}
                type="button"
                role="tab"
                className="sub-pill"
                aria-pressed={docLesson.id === d.id}
                onClick={() => selectDocLesson(d.id)}
              >
                {d.shortTitle}
              </button>
            ))}
            {docLessons.length > visibleDocPills.length && (
              <select
                className="doc-catalog-select"
                aria-label="選擇完整課程目錄"
                value={docLesson.id}
                onChange={(e) => selectDocLesson(e.target.value)}
              >
                {docLessons.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.chapterRef} · {d.title}
                  </option>
                ))}
              </select>
            )}
          </div>

          <div className="dual-board-grid">
            {/* 左主黑板：帶行號的原始教學文件／論文段＋逐行高亮 */}
            <section
              className="blackboard-pane main-blackboard lore-glass-board lore-reticle-panel"
              aria-label="主黑板原典逐行文件"
            >
              <div className="board-chrome-head">
                <div className="board-hairline-label">
                  <span className="board-dot" style={{ background: docLesson.accentHex }} aria-hidden="true" />
                  <strong>主黑板 · 原典逐行教材</strong>
                  <span className="board-meta">{docLesson.chapterRef}</span>
                </div>
                <span className="board-step-counter">
                  第 {docBeatIdx + 1} / {docLesson.beats.length} 段
                </span>
              </div>

              <div className="main-board-title-block">
                <h2 className="projection-title">{docLesson.title}</h2>
                <p className="board-summary-line">{docLesson.summary}</p>
              </div>

              {/* Line-Numbered Highlighted Document / Code Block */}
              {activeDocBeat && (
                <div className="doc-code-slate">
                  <div className="doc-code-head">
                    <strong>{cleanMonitorHeader(activeDocBeat.monitorTitle)}</strong>
                    <span className="doc-node-tag">{activeDocBeat.nodeKind}</span>
                  </div>
                  <div className="doc-lines-list" role="region" aria-label="逐行高亮原典內容">
                    {activeDocBeat.monitorCode.split("\n").map((lineText, idx) => {
                      const lineNo = idx + 1;
                      const isHi = activeDocBeat.highlightLines.includes(lineNo);
                      return (
                        <div
                          key={`${docLesson.id}-${docBeatIdx}-${lineNo}`}
                          className={`doc-line-row doc-line-reveal${isHi ? " highlighted" : ""}`}
                          style={{ animationDelay: `${Math.min(idx, 10) * 65}ms` }}
                        >
                          <span className="doc-line-num">{lineNo}</span>
                          <code className="doc-line-code">{lineText || " "}</code>
                        </div>
                      );
                    })}
                  </div>
                  {activeDocBeat.causalBridge && (
                    <div className="doc-causal-bridge">
                      <strong>段落因果脈絡：</strong>
                      <span>{activeDocBeat.causalBridge}</span>
                    </div>
                  )}
                </div>
              )}

              {/* Clickable Syllabus Timeline (Jump to any paragraph freely) */}
              <div className="doc-beat-rail" role="tablist" aria-label="本堂講授段落進度">
                {docLesson.beats.map((bt, idx) => (
                  <button
                    key={bt.id}
                    type="button"
                    role="tab"
                    className={`doc-beat-pill${idx === docBeatIdx ? " active" : idx < docBeatIdx ? " done" : ""}`}
                    aria-pressed={idx === docBeatIdx}
                    onClick={() => {
                      setDocBeatIdx(idx);
                      setAskReply(null);
                    }}
                  >
                    {idx + 1}.{" "}
                    {cleanMonitorHeader(bt.monitorTitle)
                      .replace(/[（(][^）)]*[）)]/g, "")
                      .trim()
                      .slice(0, 14)}
                  </button>
                ))}
              </div>

              {/* Contextual Key Terms Strip for Current Paragraph (balances left column cleanly!) */}
              {activeDocBeat && activeDocBeat.introduces.length > 0 && (
                <div className="doc-terms-strip" aria-label="本段核心詞彙">
                  <div className="doc-terms-label">本段關鍵概念</div>
                  <div className="doc-terms-grid">
                    {activeDocBeat.introduces.map((termKey) => {
                      const entry = DOC_TERM_GLOSSARY[termKey];
                      return (
                        <div key={termKey} className="doc-term-chip">
                          <strong>{entry?.label ?? termKey}</strong>
                          <span>{entry?.note ?? "結合本段高亮原典一起對照記憶"}</span>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
            </section>

            {/* 右副黑板：駐場教授逐段親授＋隨堂原典測驗＋舉手提問 */}
            <aside
              className="blackboard-pane aux-blackboard lore-glass-board lore-reticle-panel"
              aria-label="副黑板教授講台"
            >
              <div className="board-chrome-head">
                <div className="board-hairline-label">
                  <span className="board-dot aux-dot" style={{ background: activeDocProf.accentHex }} aria-hidden="true" />
                  <strong>講台導師</strong>
                </div>
                <div className="aux-tab-strip" role="tablist" aria-label="導師講台工具">
                  <button
                    type="button"
                    role="tab"
                    className="aux-tab-btn"
                    aria-pressed={docRightTab === "lecture"}
                    onClick={() => setDocRightTab("lecture")}
                  >
                    導師逐段講解
                  </button>
                  <button
                    type="button"
                    role="tab"
                    className="aux-tab-btn"
                    aria-pressed={docRightTab === "quiz"}
                    onClick={() => setDocRightTab("quiz")}
                  >
                    隨堂測驗（{docLesson.quizzes.length}）
                  </button>
                  <button
                    type="button"
                    role="tab"
                    className="aux-tab-btn"
                    aria-pressed={docRightTab === "notes"}
                    onClick={() => setDocRightTab("notes")}
                  >
                    隨堂筆記
                  </button>
                </div>
              </div>

              {docRightTab === "lecture" && activeDocBeat && (
                <div className="podium-teach-body">
                  {/* Live Professor Presence Header */}
                  <div className="professor-podium-card" style={{ borderLeftColor: activeDocProf.accentHex }}>
                    <div className="professor-identity-row">
                      <span
                        className="professor-avatar-badge"
                        style={{ borderColor: activeDocProf.accentHex, color: activeDocProf.accentHex }}
                        aria-hidden="true"
                      >
                        {activeDocProf.initials}
                      </span>
                      <div className="professor-id-meta">
                        <strong>{activeDocBeat.speakerName}</strong>
                        <span>{docLesson.lecturerTitle}</span>
                      </div>
                    </div>
                    <h3 className="professor-beat-heading">
                      <RichMathText text={activeDocBeat.heading} />
                    </h3>
                    <p className="professor-speech-text">
                      <RichMathText text={activeDocBeat.professorVoice} />
                    </p>

                    <div className="professor-step-nav">
                      <button
                        type="button"
                        className="secondary-btn"
                        disabled={docBeatIdx <= 0}
                        onClick={() => {
                          setDocBeatIdx((i) => Math.max(0, i - 1));
                          setAskReply(null);
                        }}
                      >
                        ← 上一段
                      </button>
                      {docBeatIdx < docLesson.beats.length - 1 ? (
                        <button
                          type="button"
                          className="primary-btn"
                          onClick={() => {
                            setDocBeatIdx((i) => Math.min(docLesson.beats.length - 1, i + 1));
                            setAskReply(null);
                          }}
                        >
                          下一段講解 →
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="primary-btn"
                          onClick={() => setDocRightTab("quiz")}
                        >
                          進入本課隨堂測驗 →
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Raise Hand Anytime Q&A Box */}
                  <div className="professor-ask-box">
                    <div className="professor-ask-head">隨時舉手向 {activeDocProf.name} 發問</div>
                    <div className="ask-quick-chips">
                      {["這幾行如果拿掉會發生什麼事？", "這一段跟上一段的因果關係是什麼？", "有沒有實務線上踩雷案例？"].map(
                        (q) => (
                          <button
                            key={q}
                            type="button"
                            className="mini-board-btn"
                            onClick={() => void handleAskProfessor(q)}
                          >
                            {q}
                          </button>
                        ),
                      )}
                    </div>
                    <form
                      className="professor-ask-form"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void handleAskProfessor(askInput);
                      }}
                    >
                      <input
                        type="text"
                        className="text-input professor-ask-input"
                        placeholder="輸入針對這幾行文件的任何疑問…"
                        value={askInput}
                        onChange={(e) => setAskInput(e.target.value)}
                      />
                      <button type="submit" className="secondary-btn" disabled={!askInput.trim()}>
                        發問
                      </button>
                    </form>
                    {askReply && (
                      <div className="professor-qa-reply">
                        <div className="professor-qa-meta">
                          <strong>你問：</strong>
                          {askReply.question}
                        </div>
                        <p className="professor-qa-ans">
                          <strong>{activeDocProf.name}：</strong>
                          {askReply.answer}
                        </p>
                      </div>
                    )}
                  </div>
                </div>
              )}

              {docRightTab === "quiz" && renderQuizBlock(docLesson.quizzes, activeDocProf.name)}

              {docRightTab === "notes" && (
                <div className="aux-notes-body">
                  <label className="notes-label" htmlFor="doc-scratchpad">
                    原典精讀筆記（自動保存於本機）
                  </label>
                  <textarea
                    id="doc-scratchpad"
                    className="blackboard-notes-area"
                    rows={11}
                    placeholder="記下這幾行原典文件裡最關鍵的設計取捨與問題…"
                    value={boardNotes[docLesson.id] ?? ""}
                    onChange={(e) => handleBoardNoteChange(docLesson.id, e.target.value)}
                  />
                </div>
              )}
            </aside>
          </div>
        </section>
      )}

      {/* ==================== MODE 2: 元件資料流 ==================== */}
      {mode === "flow" && (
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
                  setAwaitingVerify(false);
                  setFlowVerified(false);
                  setAskReply(null);
                }}
              >
                {sc.shortTitle}
              </button>
            ))}
          </div>

          <div className="projection-board lore-glass-board lore-reticle-panel">
            <div className="projection-head">
              <div>
                <h2 className="projection-title">{flow.title}</h2>
                <div className="projection-lecturer">
                  主講：{flow.lecturer} · {flow.lecturerTitle}
                </div>
              </div>

              <label className="fault-toggle-row">
                <input
                  type="checkbox"
                  checked={injectFault}
                  onChange={(e) => {
                    setInjectFault(e.target.checked);
                    setAwaitingVerify(false);
                    setFlowVerified(false);
                  }}
                />
                <span>{flow.faultToggleLabel}</span>
              </label>
            </div>

            <div className="flow-io-banner">
              <span className="flow-io-tag">輸入</span>
              <code className="flow-io-cmd">{flow.inputCmd}</code>
              <code className="flow-io-args">{flow.inputArgs}</code>
            </div>

            <div className="flow-pipeline" role="list" aria-label="元件資料流向">
              {flow.nodes.map((node, idx) => {
                const isBrokenHere = injectFault && node.id === flow.faultNodeId && idx <= flowStep;
                const isBlockedAfterFault = injectFault && faultIndex >= 0 && idx > faultIndex;
                const isCompleted = !isBrokenHere && !isBlockedAfterFault && idx < flowStep;
                const isCurrent = idx === flowStep;
                const isPending = idx > flowStep || isBlockedAfterFault;
                const linkBroken = injectFault && idx === faultIndex - 1 && flowStep >= faultIndex;
                const linkActive = !linkBroken && !isBlockedAfterFault && idx < flowStep;
                return (
                  <div key={node.id} className="flow-stage-item" role="listitem">
                    <button
                      type="button"
                      className={`flow-node-box${isCurrent ? " current" : ""}${isCompleted ? " completed" : ""}${
                        isPending && !isCurrent ? " pending" : ""
                      }${isBrokenHere ? " broken" : ""}`}
                      onClick={() => {
                        setFlowStep(idx);
                        setFlowVerified(false);
                      }}
                    >
                      <div className="flow-node-top">
                        <span className="flow-node-step">
                          {isBrokenHere ? "✕" : isCompleted ? "✓" : idx + 1}
                        </span>
                        <span className="flow-node-state">
                          {isBrokenHere ? "中斷" : isCurrent ? "執行中" : isCompleted ? "已完成" : "等待"}
                        </span>
                      </div>
                      <strong>{node.label}</strong>
                      <span className="flow-node-role">{node.role}</span>
                    </button>
                    {idx < flow.nodes.length - 1 && (
                      <div
                        className={`flow-connector${linkActive ? " active" : ""}${linkBroken ? " broken" : ""}`}
                        aria-hidden="true"
                      >
                        <span className="flow-connector-line" />
                        {linkActive && idx === flowStep - 1 && <span className="flow-packet-dot" />}
                        <span className="flow-connector-tip">{linkBroken ? "✕" : "→"}</span>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>

            <div className={`flow-inspector-strip${hitFault ? " fault" : flowVerified ? " verified" : ""}`}>
              <div className="flow-insp-head">
                <strong>
                  步驟 {flowStep + 1} / {flow.nodes.length} · {activeNode.label}（{activeNode.role}）
                </strong>
              </div>
              <p className="flow-insp-text">
                {hitFault && activeNode.faultSymptom ? activeNode.faultSymptom : activeNode.packetSummary}
              </p>
              {flowVerified && !injectFault && <div className="flow-output-ok">{flow.outputLabel}</div>}
            </div>

            <div className="flow-diag-grid">
              <div className="flow-diag-card">
                <span className="flow-diag-label">預期狀態</span>
                <p>{flow.expectedState}</p>
              </div>
              <div className={`flow-diag-card${injectFault ? " warn" : ""}`}>
                <span className="flow-diag-label">目前觀測</span>
                <p>{injectFault ? flow.faultObserved : awaitingVerify ? "故障已移除，等待重新驗證管線" : "各節點回報正常"}</p>
              </div>
              <div className={`flow-diag-card${injectFault ? " warn" : ""}`}>
                <span className="flow-diag-label">影響範圍</span>
                <p>{injectFault ? flow.faultImpact : "服務路徑完整，無阻斷風險"}</p>
              </div>
            </div>

            <div className="projection-controls">
              <button
                type="button"
                className="secondary-btn"
                disabled={flowStep <= 0}
                onClick={() => {
                  setFlowStep((s) => Math.max(0, s - 1));
                  setFlowVerified(false);
                }}
              >
                上一步
              </button>
              <button
                type="button"
                className="primary-btn"
                onClick={() => {
                  if (hitFault) {
                    setInjectFault(false);
                    setAwaitingVerify(true);
                    setFlowVerified(false);
                    return;
                  }
                  if (awaitingVerify) {
                    setAwaitingVerify(false);
                    setFlowStep(flow.nodes.length - 1);
                    setFlowVerified(true);
                    return;
                  }
                  if (flowStep < flow.nodes.length - 1) {
                    const next = flowStep + 1;
                    setFlowStep(next);
                    if (next === flow.nodes.length - 1 && !injectFault) setFlowVerified(true);
                  } else {
                    setFlowStep(0);
                    setFlowVerified(false);
                  }
                }}
              >
                {hitFault
                  ? flow.repairActionLabel
                  : awaitingVerify
                    ? "重新驗證資料流 →"
                    : flowStep < flow.nodes.length - 1
                      ? "送出封包至下一元件 →"
                      : "重新追蹤資料流"}
              </button>
            </div>
          </div>
        </section>
      )}

      {/* ==================== MODE 3: 雙黑板方程式（含教授逐段深講＋起源代數＋動手驗證＋隨時提問） ==================== */}
      {mode === "math" && (
        <section className="lecture-body lecture-dual-body">
          <div className="lecture-topic-row" role="tablist" aria-label="數學與物理主題">
            {LIVING_EQUATION_LESSONS.map((m) => (
              <button
                key={m.id}
                type="button"
                role="tab"
                className="sub-pill"
                aria-pressed={mathId === m.id}
                onClick={() => selectMathLesson(m.id)}
              >
                {m.shortTitle}
              </button>
            ))}
          </div>

          <div className={`dual-board-grid${dualSplit ? "" : " single-focus"}`}>
            {/* ==================== 主黑板 MAIN BLACKBOARD + LIVE PROFESSOR PODIUM ==================== */}
            <section
              className="blackboard-pane main-blackboard lore-glass-board lore-reticle-panel"
              aria-label="主黑板"
            >
              <div className="board-chrome-head">
                <div className="board-hairline-label">
                  <span className="board-dot" style={{ background: activeMathProf.accentHex }} aria-hidden="true" />
                  <strong>主黑板</strong>
                  <span className="board-meta">
                    {lesson.lecturer} · {lesson.lecturerTitle}
                  </span>
                </div>
                <div className="board-chrome-actions">
                  <span className="board-step-counter">
                    講授 {mathBeatIdx + 1} / {seminar.beats.length}
                  </span>
                  {showAllSteps ? (
                    <button
                      type="button"
                      className="mini-board-btn"
                      aria-pressed={true}
                      onClick={() => setShowAllSteps(false)}
                    >
                      切回逐段板書
                    </button>
                  ) : revealedStepCount < lesson.steps.length ? (
                    <button
                      type="button"
                      className="mini-board-btn"
                      aria-pressed={false}
                      onClick={() => setShowAllSteps(true)}
                    >
                      展開全部公式
                    </button>
                  ) : null}
                </div>
              </div>

              <div className="main-board-title-block">
                <h2 className="projection-title">{lesson.title}</h2>
              </div>

              {/* Compact Live Professor Podium Strip (keeps ALL 3 derivation steps + symbol bar visible above fold on 1440x900!) */}
              {activeMathBeat && (
                <div className="professor-podium-card compact" style={{ borderLeftColor: activeMathProf.accentHex }}>
                  <div className="professor-identity-row">
                    <span
                      className="professor-avatar-badge"
                      style={{ borderColor: activeMathProf.accentHex, color: activeMathProf.accentHex }}
                      aria-hidden="true"
                    >
                      {activeMathProf.initials}
                    </span>
                    <div className="professor-id-meta">
                      <strong>
                        {activeMathProf.name} · {activeMathBeat.stageTag}
                      </strong>
                      <span>
                        <RichMathText text={activeMathBeat.heading} />
                      </span>
                    </div>
                    <div className="professor-mini-nav">
                      <button
                        type="button"
                        className="mini-board-btn"
                        aria-expanded={mathPodiumExpanded}
                        onClick={() => setMathPodiumExpanded((v) => !v)}
                      >
                        {mathPodiumExpanded ? "收合詳解" : "詳解與發問"}
                      </button>
                      <button
                        type="button"
                        className="mini-board-btn"
                        disabled={mathBeatIdx <= 0}
                        onClick={() => {
                          setMathBeatIdx((i) => Math.max(0, i - 1));
                          setAskReply(null);
                        }}
                      >
                        ← 上段
                      </button>
                      {mathBeatIdx < seminar.beats.length - 1 ? (
                        <button
                          type="button"
                          className="mini-board-btn accent"
                          onClick={() => {
                            setMathBeatIdx((i) => Math.min(seminar.beats.length - 1, i + 1));
                            setAskReply(null);
                          }}
                        >
                          下一段 →
                        </button>
                      ) : auxTab === "quiz" ? (
                        <button
                          type="button"
                          className="mini-board-btn"
                          onClick={() => setAuxTab("animate")}
                        >
                          ← 曲線模擬
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="mini-board-btn accent"
                          onClick={() => {
                            setAuxTab("quiz");
                            if (!dualSplit) setDualSplit(true);
                          }}
                        >
                          隨堂測驗 →
                        </button>
                      )}
                    </div>
                  </div>

                  <p className={`professor-speech-text${revealedStepCount >= 3 && !mathPodiumExpanded ? " compact-voice" : ""}`}>
                    <RichMathText
                      text={
                        mathPodiumExpanded || revealedStepCount < 3
                          ? activeMathBeat.professorVoice
                          : leadCompleteSentence(activeMathBeat.professorVoice)
                      }
                    />
                  </p>

                  {activeMathBeat.challenge && (
                    <div className={`professor-challenge-bar${challengeSolved ? " passed" : ""}`}>
                      <strong>{challengeSolved ? "✓ 驗收通過：" : "◎ 隨堂動手挑戰："}</strong>
                      <span>
                        <RichMathText
                          text={
                            challengeSolved ? activeMathBeat.challenge.passFeedback : activeMathBeat.challenge.prompt
                          }
                        />
                      </span>
                    </div>
                  )}

                  {mathPodiumExpanded && (
                    <>
                      {(activeMathBeat.originNote || activeMathBeat.algebraNote || activeMathBeat.impactNote) && (
                        <div className="professor-pillars-list">
                          {activeMathBeat.originNote && (
                            <div className="pillar-line">
                              <RichMathText text={activeMathBeat.originNote} />
                            </div>
                          )}
                          {activeMathBeat.algebraNote && (
                            <div className="pillar-line">
                              <RichMathText text={activeMathBeat.algebraNote} />
                            </div>
                          )}
                          {activeMathBeat.impactNote && (
                            <div className="pillar-line">
                              <RichMathText text={activeMathBeat.impactNote} />
                            </div>
                          )}
                        </div>
                      )}

                      <div className="professor-ask-inline">
                        <div className="ask-quick-chips">
                          {activeMathBeat.suggestedQuestions.slice(0, 2).map((q) => (
                            <button
                              key={q}
                              type="button"
                              className="mini-board-btn"
                              onClick={() => void handleAskProfessor(q)}
                            >
                              <RichMathText text={q} />
                            </button>
                          ))}
                        </div>
                        <form
                          className="professor-ask-form"
                          onSubmit={(e) => {
                            e.preventDefault();
                            void handleAskProfessor(askInput);
                          }}
                        >
                          <input
                            type="text"
                            className="text-input professor-ask-input"
                            placeholder={`舉手問 ${activeMathProf.name} 關於起源、代數或邊界條件…`}
                            value={askInput}
                            onChange={(e) => setAskInput(e.target.value)}
                          />
                          <button type="submit" className="mini-board-btn accent" disabled={!askInput.trim()}>
                            發問
                          </button>
                        </form>
                        {askReply && (
                          <div className="professor-qa-reply">
                            <p className="professor-qa-ans">
                              <strong>{activeMathProf.name} 回覆：</strong>
                              <RichMathText text={askReply.answer} />
                            </p>
                          </div>
                        )}
                      </div>
                    </>
                  )}
                </div>
              )}

              {/* Progressive Chalk Derivation Steps (revealed line-by-line as professor lectures!) */}
              <div className="chalk-steps-stack">
                {lesson.steps.slice(0, revealedStepCount).map((rawSt, idx) => {
                  const override =
                    !showAllSteps && activeMathBeat?.progressiveStepOverride?.stepIdx === idx
                      ? activeMathBeat.progressiveStepOverride
                      : null;
                  const st = override
                    ? { ...rawSt, label: override.label, tex: override.tex, chalkNote: override.chalkNote }
                    : rawSt;
                  const isFocused = idx === focusedStepIdx;
                  const linkedToActiveSym = Boolean(hoveredSymbolId && st.highlightSymbolIds.includes(hoveredSymbolId));
                  const linkedSymObj = linkedToActiveSym
                    ? lesson.symbols.find((s) => s.id === hoveredSymbolId)
                    : null;
                  return (
                    <div
                      key={`${lesson.id}-step-${idx}-${override ? "part" : "full"}`}
                      className={`chalk-step-card${idx > 0 || mathBeatIdx > 0 ? " chalk-step-reveal" : ""}${
                        isFocused ? " active-chalk" : " quiet-chalk"
                      }${linkedToActiveSym ? " symbol-linked" : ""}`}
                      style={
                        linkedSymObj
                          ? ({ "--step-link-accent": linkedSymObj.color } as React.CSSProperties)
                          : undefined
                      }
                      onClick={() => setFocusedStepIdx(idx)}
                    >
                      <div className="chalk-step-head">
                        <span className="math-step-label">{st.label}</span>
                      </div>
                      <div
                        className="katex-box"
                        dangerouslySetInnerHTML={{ __html: renderLatexHtml(st.tex, true) }}
                      />
                      <p className="math-step-note">
                        <RichMathText text={st.chalkNote} />
                      </p>
                    </div>
                  );
                })}
              </div>

              {/* Color-Coded Interactive Symbol Bar (unlocks progressively with each lecture beat!) */}
              <div className="board-symbol-dock">
                <div className="term-chip-row" role="group" aria-label="公式符號">
                  {visibleSymbols.map((sym) => {
                    const isActive = selectedSymbolId === sym.id;
                    const isHovered = hoveredSymbolId === sym.id;
                    return (
                      <button
                        key={sym.id}
                        type="button"
                        className={`symbol-role-chip${mathBeatIdx > 0 ? " symbol-chip-reveal" : ""}${
                          isHovered ? " hovered" : ""
                        }`}
                        aria-pressed={isActive}
                        style={{
                          borderColor: isActive || isHovered ? sym.color : undefined,
                          boxShadow: isHovered ? `0 0 0 1px ${sym.color}` : undefined,
                        }}
                        onMouseEnter={() => setHoveredSymbolId(sym.id)}
                        onMouseLeave={() => setHoveredSymbolId(null)}
                        onFocus={() => setHoveredSymbolId(sym.id)}
                        onBlur={() => setHoveredSymbolId(null)}
                        onClick={() => handleSelectSymbol(sym.id, true)}
                      >
                        <span className="symbol-role-dot" style={{ background: sym.color }} aria-hidden="true" />
                        <span dangerouslySetInnerHTML={{ __html: renderLatexHtml(sym.tex, false) }} />
                        <span className="symbol-role-name">{sym.nameZh}</span>
                      </button>
                    );
                  })}
                </div>
              </div>
            </section>

            {/* ==================== 副黑板 AUXILIARY BLACKBOARD ==================== */}
            {dualSplit && (
              <aside
                className="blackboard-pane aux-blackboard lore-glass-board lore-reticle-panel"
                aria-label="副黑板"
              >
                <div className="board-chrome-head">
                  <div className="board-hairline-label">
                    <span className="board-dot aux-dot" aria-hidden="true" />
                    <strong>副黑板</strong>
                  </div>
                  <div className="aux-tab-strip" role="tablist" aria-label="副黑板工具">
                    <button
                      type="button"
                      role="tab"
                      className="aux-tab-btn"
                      aria-pressed={auxTab === "animate"}
                      onClick={() => setAuxTab("animate")}
                    >
                      會動的方程式
                    </button>
                    <button
                      type="button"
                      role="tab"
                      className="aux-tab-btn"
                      aria-pressed={auxTab === "notation"}
                      onClick={() => setAuxTab("notation")}
                    >
                      符號與詞彙
                    </button>
                    <button
                      type="button"
                      role="tab"
                      className="aux-tab-btn"
                      aria-pressed={auxTab === "quiz"}
                      onClick={() => setAuxTab("quiz")}
                    >
                      隨堂測驗
                    </button>
                    <button
                      type="button"
                      role="tab"
                      className="aux-tab-btn"
                      aria-pressed={auxTab === "notes"}
                      onClick={() => setAuxTab("notes")}
                    >
                      筆記
                    </button>
                  </div>
                </div>

                {auxTab === "animate" && (
                  <div className="aux-animate-body">
                    <LivingEquationCanvas
                      lesson={lesson}
                      params={params}
                      referenceParams={referenceParams}
                      showGhost={paramsDiverged}
                      probeX={probeX}
                      plotMode={plotMode}
                      darkMode={darkMode}
                      marbleDropSeed={marbleDropSeed}
                      highlightOvershoot={highlightOvershoot}
                      activeParamColor={activeParamColor}
                      visible={visible}
                      onProbeXChange={setProbeX}
                    />

                    <div className="living-ctrl-bar">
                      {plotMode === "surface3d" ? (
                        <button
                          type="button"
                          className="primary-btn living-play-btn"
                          onClick={() => setMarbleDropSeed((n) => n + 1)}
                        >
                          ● 丟下滾珠
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="primary-btn living-play-btn"
                          onClick={() => setAnimating((v) => !v)}
                        >
                          {animating ? "⏸ 暫停" : "▶ 動起來"}
                        </button>
                      )}
                      <div className="living-mode-group" role="group" aria-label="圖形檢視模式">
                        <button
                          type="button"
                          className="mini-board-btn"
                          aria-pressed={plotMode === "value"}
                          onClick={() => setPlotMode("value")}
                        >
                          函數曲線
                        </button>
                        <button
                          type="button"
                          className="mini-board-btn"
                          aria-pressed={plotMode === "derivative"}
                          onClick={() => setPlotMode("derivative")}
                        >
                          變化率
                        </button>
                        <button
                          type="button"
                          className="mini-board-btn"
                          aria-pressed={plotMode === "family"}
                          onClick={() => setPlotMode("family")}
                        >
                          曲線族
                        </button>
                        <button
                          type="button"
                          className="mini-board-btn"
                          aria-pressed={plotMode === "surface3d"}
                          onClick={() => {
                            setAnimating(false);
                            setPlotMode("surface3d");
                          }}
                        >
                          3D 曲面
                        </button>
                      </div>
                      <button
                        type="button"
                        className="mini-board-btn"
                        onClick={() => {
                          const d = defaultParamsFor(lesson);
                          setAnimating(false);
                          setParams(d);
                          setReferenceParams(d);
                          setProbeX(lesson.defaultProbeX);
                        }}
                      >
                        重設
                      </button>
                    </div>

                    <div className="living-readout-strip">
                      {readouts.map((r, rIdx) => (
                        <div
                          key={r.label}
                          className={`living-metric${r.warn ? " warn" : ""}`}
                          onMouseEnter={() => {
                            if (rIdx === 0 && lesson.targetY) setHighlightOvershoot(true);
                          }}
                          onMouseLeave={() => setHighlightOvershoot(false)}
                        >
                          <span>{r.label}</span>
                          <strong>{r.value}</strong>
                        </div>
                      ))}
                    </div>

                    <div className="living-sliders-stack">
                      {lesson.params.map((pd) => {
                        const sym = lesson.symbols.find((s) => s.id === pd.symbolId);
                        const col = sym?.color ?? "#5DDEFA";
                        const val = params[pd.key] ?? pd.defaultValue;
                        const sens = sensitivityByKey[pd.key];
                        const isLinked =
                          hoveredSymbolId === pd.symbolId ||
                          Boolean(activeMathBeat?.focusSymbolIds.includes(pd.symbolId));
                        const sensDir = !sens
                          ? ""
                          : Math.abs(sens.rawDelta) < 0.01
                            ? "持平"
                            : sens.signedNorm > 0
                              ? "↑ 正向拉升"
                              : "↓ 反向壓低";
                        return (
                          <label
                            key={pd.key}
                            className={`living-slider-row${isLinked ? " linked" : ""}`}
                            style={{ "--slider-accent": col } as React.CSSProperties}
                            onMouseEnter={() => setHoveredSymbolId(pd.symbolId)}
                            onMouseLeave={() => setHoveredSymbolId(null)}
                          >
                            <div className="living-slider-head">
                              <span className="living-slider-name">
                                <span className="symbol-role-dot" style={{ background: col }} aria-hidden="true" />
                                <RichMathText text={pd.label} />
                              </span>
                              <span className="living-slider-right">
                                {sensDir && (
                                  <span className="living-sens-badge" style={{ color: col }}>
                                    {sensDir}
                                  </span>
                                )}
                                <strong className="living-slider-val" style={{ color: col }}>
                                  {val.toFixed(pd.step >= 1 ? 0 : pd.step >= 0.1 ? 1 : 2)}
                                  {pd.unit ? ` ${pd.unit}` : ""}
                                </strong>
                              </span>
                            </div>
                            <input
                              id={`param-${pd.key}`}
                              type="range"
                              className="living-range-input"
                              min={pd.min}
                              max={pd.max}
                              step={pd.step}
                              value={val}
                              onFocus={() => setHoveredSymbolId(pd.symbolId)}
                              onBlur={() => setHoveredSymbolId(null)}
                              onChange={(e) => {
                                setAnimating(false);
                                setParams((prev) => ({ ...prev, [pd.key]: Number(e.target.value) }));
                              }}
                            />
                          </label>
                        );
                      })}
                    </div>
                  </div>
                )}

                {auxTab === "notation" && activeSymbol && (
                  <div className="aux-notation-body">
                    <div className="notation-hero-card" style={{ borderLeftColor: activeSymbol.color }}>
                      <div className="notation-hero-head">
                        <div
                          className="notation-hero-sym"
                          dangerouslySetInnerHTML={{ __html: renderLatexHtml(activeSymbol.tex, false) }}
                        />
                        <div className="notation-hero-meta">
                          <strong>{activeSymbol.nameZh}</strong>
                          <span>
                            {activeSymbol.fullNameEn} · 單位：{activeSymbol.unit}
                          </span>
                        </div>
                        {prevSymbolId && prevSymbolId !== activeSymbol.id && (
                          <button
                            type="button"
                            className="mini-board-btn"
                            onClick={() => {
                              const back = prevSymbolId;
                              setPrevSymbolId(null);
                              setSelectedSymbolId(back);
                            }}
                          >
                            ← 上一個
                          </button>
                        )}
                      </div>

                      <p className="notation-intuition">{activeSymbol.intuition}</p>

                      <div className="notation-pitfall">
                        <strong>工程常見誤區</strong>
                        <p>{activeSymbol.pitfall}</p>
                      </div>

                      {activeSymbol.relatedIds.length > 0 && (
                        <div className="notation-related-row">
                          <span>關聯詞彙</span>
                          {activeSymbol.relatedIds.map((rid) => {
                            const rel = lesson.symbols.find((s) => s.id === rid);
                            if (!rel) return null;
                            return (
                              <button
                                key={rid}
                                type="button"
                                className="mini-board-btn"
                                onClick={() => handleSelectSymbol(rid, true)}
                              >
                                {rel.nameZh}
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </div>

                    <div className="notation-microlab">
                      <div className="notation-microlab-head">
                        <strong>{microLab.heading}</strong>
                        {microLab.paramKey &&
                          (() => {
                            const pd = lesson.params.find((p) => p.key === microLab.paramKey);
                            if (!pd) return null;
                            const sym = lesson.symbols.find((s) => s.id === pd.symbolId);
                            const col = sym?.color ?? "#5DDEFA";
                            const val = params[pd.key] ?? pd.defaultValue;
                            return (
                              <label
                                className="microlab-inline-slider"
                                style={{ "--slider-accent": col } as React.CSSProperties}
                              >
                                <span>
                                  {pd.label.split(" ")[0]} = {val.toFixed(pd.step >= 1 ? 0 : 1)}
                                </span>
                                <input
                                  type="range"
                                  className="living-range-input"
                                  min={pd.min}
                                  max={pd.max}
                                  step={pd.step}
                                  value={val}
                                  onChange={(e) => {
                                    setAnimating(false);
                                    setParams((prev) => ({ ...prev, [pd.key]: Number(e.target.value) }));
                                  }}
                                />
                              </label>
                            );
                          })()}
                      </div>
                      <div className="notation-microlab-rows">
                        {microLab.rows.map((row) => (
                          <div key={row.label} className="microlab-row">
                            <span className="microlab-label">{row.label}</span>
                            <div className="microlab-track">
                              <div
                                className="microlab-fill"
                                style={{ width: `${row.barPct}%`, background: row.accent ?? "#5DDEFA" }}
                              />
                            </div>
                            <strong className="microlab-val">{row.valueText}</strong>
                            <span className="microlab-note">{row.note}</span>
                          </div>
                        ))}
                      </div>
                    </div>

                    <div className="notation-index-list" role="list" aria-label="本式所有符號">
                      {lesson.symbols.map((sym) => (
                        <button
                          key={sym.id}
                          type="button"
                          className="notation-index-item"
                          aria-pressed={sym.id === activeSymbol.id}
                          onMouseEnter={() => setHoveredSymbolId(sym.id)}
                          onMouseLeave={() => setHoveredSymbolId(null)}
                          onClick={() => handleSelectSymbol(sym.id, true)}
                        >
                          <span className="symbol-role-dot" style={{ background: sym.color }} aria-hidden="true" />
                          <span
                            className="notation-index-sym"
                            dangerouslySetInnerHTML={{ __html: renderLatexHtml(sym.tex, false) }}
                          />
                          <span className="notation-index-name">{sym.nameZh}</span>
                          <span className="notation-index-unit">{sym.unit}</span>
                        </button>
                      ))}
                    </div>
                  </div>
                )}

                {auxTab === "quiz" && renderQuizBlock(seminar.quizzes, activeMathProf.name)}

                {auxTab === "notes" && (
                  <div className="aux-notes-body">
                    <label className="notes-label" htmlFor="blackboard-scratchpad">
                      本堂推導心得（自動保存於本機）
                    </label>
                    <textarea
                      id="blackboard-scratchpad"
                      className="blackboard-notes-area"
                      rows={11}
                      placeholder="記下自己的直覺類比、調參觀察或卡關疑問…"
                      value={boardNotes[lesson.id] ?? ""}
                      onChange={(e) => handleBoardNoteChange(lesson.id, e.target.value)}
                    />
                  </div>
                )}
              </aside>
            )}
          </div>
        </section>
      )}
    </main>
  );
}
