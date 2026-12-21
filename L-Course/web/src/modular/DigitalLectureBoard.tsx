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

function defaultParamsFor(lesson: LivingEquationLesson): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of lesson.params) out[p.key] = p.defaultValue;
  return out;
}

interface DigitalLectureBoardProps {
  initialTopicId?: string;
  returnLabel?: string;
  darkMode?: boolean;
  onToggleTheme?: () => void;
  onReturnToBay: () => void;
}

export function DigitalLectureBoard({
  initialTopicId,
  returnLabel = "返回學院大道",
  darkMode = true,
  onToggleTheme,
  onReturnToBay,
}: DigitalLectureBoardProps) {
  const initialIsFlow = Boolean(initialTopicId?.startsWith("flow-"));
  const [mode, setMode] = useState<"math" | "flow">(initialIsFlow ? "flow" : "math");
  const [dualSplit, setDualSplit] = useState<boolean>(true);
  const [auxTab, setAuxTab] = useState<"animate" | "notation" | "notes">("animate");

  // Flow Mode State (cleanly separates repair action vs post-repair verification!)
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

  const [params, setParams] = useState<Record<string, number>>(() => defaultParamsFor(lesson));
  const [referenceParams, setReferenceParams] = useState<Record<string, number>>(() => defaultParamsFor(lesson));
  const [probeX, setProbeX] = useState<number>(lesson.defaultProbeX);
  const [selectedSymbolId, setSelectedSymbolId] = useState<string>(lesson.symbols[0]?.id ?? "");
  const [prevSymbolId, setPrevSymbolId] = useState<string | null>(null);
  const [hoveredSymbolId, setHoveredSymbolId] = useState<string | null>(null);
  const [focusedStepIdx, setFocusedStepIdx] = useState<number>(lesson.steps.length - 1);
  const [revealedSteps, setRevealedSteps] = useState<number>(lesson.steps.length);
  const [derivationPlaying, setDerivationPlaying] = useState<boolean>(false);

  // Living Equation Plot Mode & Animation
  const [plotMode, setPlotMode] = useState<LivingPlotMode>("value");
  const [animating, setAnimating] = useState<boolean>(false);
  const [marbleDropSeed, setMarbleDropSeed] = useState<number>(0);
  const [highlightOvershoot, setHighlightOvershoot] = useState<boolean>(false);
  const animPhaseRef = useRef<number>(0);

  // Scratchpad notes persisted per lesson
  const [boardNotes, setBoardNotes] = useState<Record<string, string>>(() => {
    try {
      const raw = window.localStorage.getItem("lore-course-blackboard-notes");
      return raw ? JSON.parse(raw) : {};
    } catch {
      return {};
    }
  });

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
    setRevealedSteps(next.steps.length);
    setFocusedStepIdx(next.steps.length - 1);
    setDerivationPlaying(false);
    setAnimating(false);
    setPlotMode("value");
    setHighlightOvershoot(false);
  };

  // Step-by-step derivation playback
  useEffect(() => {
    if (!derivationPlaying) return;
    const id = window.setInterval(() => {
      setRevealedSteps((cur) => {
        if (cur >= lesson.steps.length) {
          setDerivationPlaying(false);
          return cur;
        }
        const nextStep = lesson.steps[cur];
        setFocusedStepIdx(cur);
        if (nextStep?.highlightSymbolIds[0]) {
          setSelectedSymbolId(nextStep.highlightSymbolIds[0]);
        }
        return cur + 1;
      });
    }, 1700);
    return () => window.clearInterval(id);
  }, [derivationPlaying, lesson]);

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

  // Check if current params differ from reference baseline so ghost curve activates automatically
  const paramsDiverged = useMemo(
    () => lesson.params.some((pd) => Math.abs((params[pd.key] ?? pd.defaultValue) - (referenceParams[pd.key] ?? pd.defaultValue)) > 1e-5),
    [lesson, params, referenceParams],
  );

  const handleSelectSymbol = (symId: string, openNotation: boolean) => {
    if (symId !== selectedSymbolId) {
      setPrevSymbolId(selectedSymbolId);
    }
    setSelectedSymbolId(symId);
    const stepIdx = lesson.steps.findIndex((st) => st.highlightSymbolIds.includes(symId));
    if (stepIdx >= 0 && stepIdx < revealedSteps) setFocusedStepIdx(stepIdx);
    if (openNotation) {
      setAuxTab("notation");
      if (!dualSplit) setDualSplit(true);
    }
  };

  const handleBoardNoteChange = (text: string) => {
    setBoardNotes((prev) => {
      const next = { ...prev, [lesson.id]: text };
      try {
        window.localStorage.setItem("lore-course-blackboard-notes", JSON.stringify(next));
      } catch {
        // ignore storage quota
      }
      return next;
    });
  };

  const flow = FLOW_SCENARIOS.find((f) => f.id === flowId) ?? FLOW_SCENARIOS[0];
  const faultIndex = flow.nodes.findIndex((n) => n.id === flow.faultNodeId);
  const activeNode = flow.nodes[Math.min(flowStep, flow.nodes.length - 1)];
  const hitFault = injectFault && activeNode.id === flow.faultNodeId;

  return (
    <main className="lecture-hall-screen" aria-label="數位講堂雙黑板互動教室">
      <header className="academy-topbar">
        <div className="map-head-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onReturnToBay}>
            ← {returnLabel}
          </button>
          <h1 className="map-page-title">數位講堂 · 雙黑板教室</h1>
        </div>

        <div className="lecture-topbar-right">
          <div className="lecture-mode-switch" role="tablist" aria-label="講堂模式">
            <button
              type="button"
              role="tab"
              className="seg-btn"
              aria-pressed={mode === "math"}
              onClick={() => setMode("math")}
            >
              雙黑板方程式
            </button>
            <button
              type="button"
              role="tab"
              className="seg-btn"
              aria-pressed={mode === "flow"}
              onClick={() => setMode("flow")}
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
                  setAwaitingVerify(false);
                  setFlowVerified(false);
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

            {/* Syntax-colored Input Banner (F05) */}
            <div className="flow-io-banner">
              <span className="flow-io-tag">輸入</span>
              <code className="flow-io-cmd">{flow.inputCmd}</code>
              <code className="flow-io-args">{flow.inputArgs}</code>
            </div>

            {/* Causal Pipeline with Completed / Current / Pending / Broken States (F01-F03) */}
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

            {/* Active Node Causal Inspector */}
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

            {/* Structured Diagnostic Matrix (Expected vs Observed vs Impact — F06) */}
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

            {/* Split Repair vs Re-Verify Controls (F04) */}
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
      ) : (
        <section className="lecture-body lecture-dual-body">
          {/* Compact Single-Row Topic Pills */}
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

          {/* Dual Blackboard Architecture: Natural Content Height (ZERO bottom dead voids!) */}
          <div className={`dual-board-grid${dualSplit ? "" : " single-focus"}`}>
            {/* ==================== 主黑板 MAIN BLACKBOARD ==================== */}
            <section
              className="blackboard-pane main-blackboard lore-glass-board lore-reticle-panel"
              aria-label="主黑板"
            >
              <div className="board-chrome-head">
                <div className="board-hairline-label">
                  <span className="board-dot" aria-hidden="true" />
                  <strong>主黑板</strong>
                  <span className="board-meta">
                    {lesson.lecturer} · {lesson.lecturerTitle}
                  </span>
                </div>
                <div className="board-chrome-actions">
                  <span className="board-step-counter">
                    推導 {revealedSteps} / {lesson.steps.length}
                  </span>
                  <button
                    type="button"
                    className="mini-board-btn"
                    onClick={() => {
                      if (derivationPlaying) {
                        setDerivationPlaying(false);
                      } else {
                        setRevealedSteps(1);
                        setFocusedStepIdx(0);
                        if (lesson.steps[0]?.highlightSymbolIds[0]) {
                          setSelectedSymbolId(lesson.steps[0].highlightSymbolIds[0]);
                        }
                        setDerivationPlaying(true);
                      }
                    }}
                  >
                    {derivationPlaying ? "⏸ 暫停" : "▶ 逐步推導"}
                  </button>
                  {revealedSteps < lesson.steps.length && (
                    <button
                      type="button"
                      className="mini-board-btn"
                      onClick={() => {
                        setDerivationPlaying(false);
                        setRevealedSteps(lesson.steps.length);
                        setFocusedStepIdx(lesson.steps.length - 1);
                      }}
                    >
                      全部展開
                    </button>
                  )}
                </div>
              </div>

              <div className="main-board-title-block">
                <h2 className="projection-title">{lesson.title}</h2>
                <p className="board-summary-line">{lesson.summary}</p>
              </div>

              {/* Derivation Chalk Steps with Single Clear Focus Hierarchy (Astra v3-05/v3-06b: zero double bright boxes!) */}
              <div className="chalk-steps-stack">
                {lesson.steps.slice(0, revealedSteps).map((st, idx) => {
                  const isFocused = idx === focusedStepIdx;
                  const linkedToActiveSym = Boolean(hoveredSymbolId && st.highlightSymbolIds.includes(hoveredSymbolId));
                  const linkedSymObj = linkedToActiveSym
                    ? lesson.symbols.find((s) => s.id === hoveredSymbolId)
                    : null;
                  return (
                    <div
                      key={idx}
                      className={`chalk-step-card${isFocused ? " active-chalk" : " quiet-chalk"}${
                        linkedToActiveSym ? " symbol-linked" : ""
                      }`}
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
                      <p className="math-step-note">{st.chalkNote}</p>
                    </div>
                  );
                })}
              </div>

              {/* Clean Color-Coded Interactive Symbol Bar (Synchronized directly with Auxiliary Board!) */}
              <div className="board-symbol-dock">
                <div className="term-chip-row" role="group" aria-label="公式符號">
                  {lesson.symbols.map((sym) => {
                    const isActive = selectedSymbolId === sym.id;
                    const isHovered = hoveredSymbolId === sym.id;
                    return (
                      <button
                        key={sym.id}
                        type="button"
                        className={`symbol-role-chip${isHovered ? " hovered" : ""}`}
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
                      aria-pressed={auxTab === "notes"}
                      onClick={() => setAuxTab("notes")}
                    >
                      隨堂筆記
                    </button>
                  </div>
                </div>

                {auxTab === "animate" && (
                  <div className="aux-animate-body">
                    {/* High-DPI 60fps Lore Living Equations Canvas (2D + 3D Surface + Marbles!) */}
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
                      onProbeXChange={setProbeX}
                    />

                    {/* Separated Time/Action Controls vs Display Mode Switcher (B12) */}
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

                    {/* Interactive Readout Strip (Hover metric highlights curve overshoot — B09) */}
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

                    {/* Color-Matched Sliders with Integrated Directional Sensitivity (B07 + B08 — ZERO duplicate bar box!) */}
                    <div className="living-sliders-stack">
                      {lesson.params.map((pd) => {
                        const sym = lesson.symbols.find((s) => s.id === pd.symbolId);
                        const col = sym?.color ?? "#5DDEFA";
                        const val = params[pd.key] ?? pd.defaultValue;
                        const sens = sensitivityByKey[pd.key];
                        const isLinked = hoveredSymbolId === pd.symbolId;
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
                                {pd.label}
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

                      {/* Warm separated engineering pitfall card (B16) */}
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

                    {/* Interactive Numerical Intuition Micro-Lab (B14 + B15 — ZERO dead bottom void!) */}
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

                    {/* Full Symbol Glossary Index */}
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
                      onChange={(e) => handleBoardNoteChange(e.target.value)}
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
