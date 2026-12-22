import type { DocSeminarLesson } from "./lectureSeminars";

interface DocSchematicVisualProps {
  lesson: DocSeminarLesson;
  beatIdx: number;
  darkMode: boolean;
}

/**
 * Serene, animated architectural diagram rendered in the Golden Ratio Top-Right Zone
 * when teaching Original Documents or Review Papers (K8s, KubeRay, Robotics Survey).
 * Zero toolbars, zero box clutter — purely illustrates the exact concept circled on the left blackboard.
 */
export function DocSchematicVisual({ lesson, beatIdx, darkMode }: DocSchematicVisualProps) {
  const strokeMain = darkMode ? "#7DD3FC" : "#1D4ED8";
  const strokeSub = darkMode ? "rgba(180, 212, 228, 0.34)" : "#CBD5E1";
  const textMain = darkMode ? "#edf5fa" : "#172033";
  const textDim = darkMode ? "rgba(218, 232, 242, 0.72)" : "#475569";
  const warnCol = darkMode ? "#f59e0b" : "#B45309";
  const okCol = darkMode ? "#4ade80" : "#047857";
  const fillSoft = darkMode ? "rgba(18, 36, 52, 0.65)" : "#F8FAFC";
  const fillHi = darkMode ? "rgba(92, 225, 255, 0.11)" : "#EFF6FF";

  if (lesson.packId === "frontier") return <Lineage lesson={lesson} beatIdx={beatIdx} />;

  // 1. KubeRay Operator / CRD diagrams
  if (lesson.packId === "kuberay-campaign") {
    const stage = Math.min(2, beatIdx);
    return (
      <svg className="zen-doc-svg" viewBox="0 0 520 320" role="img" aria-label="KubeRay Operator 架構動態圖">
        <defs>
          <marker id="arr-kr" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
            <path d="M 0 1 L 10 5 L 0 9 z" fill={strokeMain} />
          </marker>
        </defs>

        {stage === 0 && (
          <g className="zen-svg-fade">
            <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
              原生 Deployment 只懂複製同質副本，不懂分散式 AI 角色拓撲
            </text>
            <rect x="42" y="74" width="180" height="170" rx="10" fill={fillSoft} stroke={strokeSub} strokeDasharray="5 5" />
            <text x="132" y="102" textAnchor="middle" fill={textDim} fontSize="13">原生 Deployment</text>
            {[0, 1, 2].map((i) => (
              <rect key={i} x={68 + i * 48} y="132" width="34" height="58" rx="5" fill={fillSoft} stroke={strokeSub} />
            ))}
            <text x="132" y="218" textAnchor="middle" fill={textDim} fontSize="12">同質 Web 副本</text>

            <text x="260" y="164" textAnchor="middle" fill={warnCol} fontSize="22" fontWeight="700">≠</text>

            <rect x="296" y="74" width="184" height="170" rx="10" fill={fillHi} stroke={strokeMain} strokeWidth="1.5" />
            <text x="388" y="102" textAnchor="middle" fill={strokeMain} fontSize="13" fontWeight="600">RayCluster 異質拓撲</text>
            <rect x="348" y="118" width="80" height="36" rx="6" fill={fillSoft} stroke={okCol} strokeWidth="1.5" />
            <text x="388" y="140" textAnchor="middle" fill={textMain} fontSize="12">Head (6379)</text>
            <line x1="388" y1="154" x2="344" y2="188" stroke={strokeMain} strokeWidth="1.4" />
            <line x1="388" y1="154" x2="432" y2="188" stroke={strokeMain} strokeWidth="1.4" />
            <rect x="312" y="188" width="64" height="36" rx="6" fill={fillSoft} stroke={strokeMain} />
            <text x="344" y="210" textAnchor="middle" fill={textMain} fontSize="11.5">GPU W1</text>
            <rect x="400" y="188" width="64" height="36" rx="6" fill={fillSoft} stroke={strokeMain} />
            <text x="432" y="210" textAnchor="middle" fill={textMain} fontSize="11.5">GPU W2</text>
          </g>
        )}

        {stage === 1 && (
          <g className="zen-svg-fade">
            <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
              第一層 CRD：只擴充 API 字典並存入 YAML，尚未啟動任何 Pod
            </text>
            <rect x="36" y="114" width="128" height="72" rx="8" fill={fillHi} stroke={strokeMain} strokeWidth="1.6" />
            <text x="100" y="144" textAnchor="middle" fill={textMain} fontSize="13.5" fontWeight="600">RayCluster</text>
            <text x="100" y="166" textAnchor="middle" fill={strokeMain} fontSize="11.5">CRD Schema</text>
            <line x1="164" y1="150" x2="218" y2="150" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-kr)" className="zen-flow-dash" />
            <rect x="224" y="114" width="124" height="72" rx="8" fill={fillSoft} stroke={strokeMain} />
            <text x="286" y="144" textAnchor="middle" fill={textMain} fontSize="13">apiserver</text>
            <text x="286" y="166" textAnchor="middle" fill={textDim} fontSize="11.5">驗證欄位格式</text>
            <line x1="348" y1="150" x2="394" y2="150" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-kr)" className="zen-flow-dash" />
            <rect x="400" y="114" width="84" height="72" rx="8" fill={fillSoft} stroke={okCol} />
            <text x="442" y="146" textAnchor="middle" fill={textMain} fontSize="13">etcd</text>
            <text x="442" y="166" textAnchor="middle" fill={okCol} fontSize="11">僅存規格</text>
            <text x="260" y="236" textAnchor="middle" fill={warnCol} fontSize="13">
              尚未部署 Operator 控制器 → 工作節點上 Pod 數 = 0
            </text>
          </g>
        )}

        {stage >= 2 && (
          <g className="zen-svg-fade">
            <text x="260" y="32" textAnchor="middle" fill={textDim} fontSize="14">
              第二層 kuberay-operator：持續 Watch → Diff → Reconcile 自動拉起叢集
            </text>
            <rect x="44" y="66" width="160" height="58" rx="8" fill={fillSoft} stroke={strokeSub} />
            <text x="124" y="92" textAnchor="middle" fill={textMain} fontSize="13">RayCluster 規格</text>
            <text x="124" y="110" textAnchor="middle" fill={textDim} fontSize="11">期望：1 Head + 4 GPU</text>

            <line x1="204" y1="95" x2="278" y2="95" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-kr)" className="zen-flow-dash" />

            <rect x="284" y="62" width="192" height="68" rx="10" fill={fillHi} stroke={okCol} strokeWidth="1.8" />
            <text x="380" y="90" textAnchor="middle" fill={okCol} fontSize="13.5" fontWeight="700">kuberay-operator</text>
            <text x="380" y="112" textAnchor="middle" fill={textMain} fontSize="11.5">Reconcile 控制迴圈運行中</text>

            <path d="M 380 130 L 380 180 L 145 180 L 145 202" fill="none" stroke={strokeMain} strokeWidth="1.6" markerEnd="url(#arr-kr)" className="zen-flow-dash" />
            <path d="M 380 130 L 380 202" fill="none" stroke={strokeMain} strokeWidth="1.6" markerEnd="url(#arr-kr)" className="zen-flow-dash" />

            <rect x="78" y="208" width="134" height="56" rx="8" fill={fillSoft} stroke={okCol} />
            <text x="145" y="233" textAnchor="middle" fill={textMain} fontSize="12.5">Head Pod + 5 埠</text>
            <text x="145" y="252" textAnchor="middle" fill={okCol} fontSize="11">GCS / Dashboard Ready</text>

            <rect x="292" y="208" width="176" height="56" rx="8" fill={fillSoft} stroke={strokeMain} />
            <text x="380" y="233" textAnchor="middle" fill={textMain} fontSize="12.5">GPU Worker Pods × 4</text>
            <text x="380" y="252" textAnchor="middle" fill={strokeMain} fontSize="11">自動連線至 Head:6379</text>
          </g>
        )}
      </svg>
    );
  }

  // 2. Robotics Control Survey Review Paper
  if (lesson.packId === "review-paper") {
    const stage = Math.min(2, beatIdx);
    return (
      <svg className="zen-doc-svg" viewBox="0 0 520 320" role="img" aria-label="機器人控制演進動態圖">
        <defs>
          <marker id="arr-rb" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
            <path d="M 0 1 L 10 5 L 0 9 z" fill={strokeMain} />
          </marker>
        </defs>
        {stage === 0 && (
          <g className="zen-svg-fade">
            <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
              ZMP 準靜態步行：重心投影必須死守腳底支撐面內
            </text>
            <line x1="70" y1="252" x2="450" y2="252" stroke={strokeSub} strokeWidth="2" />
            <rect x="190" y="242" width="140" height="12" rx="4" fill={fillHi} stroke={strokeMain} />
            <text x="260" y="278" textAnchor="middle" fill={strokeMain} fontSize="12.5">Support Polygon（腳底支撐區）</text>
            <circle cx="260" cy="112" r="18" fill={fillHi} stroke={warnCol} strokeWidth="2" />
            <text x="260" y="117" textAnchor="middle" fill={textMain} fontSize="12">CoM</text>
            <line x1="260" y1="130" x2="260" y2="242" stroke={warnCol} strokeWidth="1.8" strokeDasharray="5 4" />
            <circle cx="260" cy="248" r="5" fill={warnCol} />
            <text x="342" y="176" fill={textDim} fontSize="12">一旦超出支撐區即失衡</text>
          </g>
        )}
        {stage === 1 && (
          <g className="zen-svg-fade">
            <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
              分層最佳化：50Hz 前瞻規劃 ＋ 500Hz 剛體力矩求解
            </text>
            <rect x="52" y="88" width="166" height="90" rx="10" fill={fillHi} stroke={strokeMain} strokeWidth="1.6" />
            <text x="135" y="122" textAnchor="middle" fill={strokeMain} fontSize="14" fontWeight="700">高層 MPC · 50Hz</text>
            <text x="135" y="148" textAnchor="middle" fill={textMain} fontSize="12">預測未來 0.5s 接觸力</text>
            <text x="135" y="166" textAnchor="middle" fill={textDim} fontSize="11">約束 |Fxy| ≤ μ Fz</text>
            <line x1="218" y1="133" x2="294" y2="133" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-rb)" className="zen-flow-dash" />
            <rect x="300" y="88" width="168" height="90" rx="10" fill={fillSoft} stroke={okCol} strokeWidth="1.6" />
            <text x="384" y="122" textAnchor="middle" fill={okCol} fontSize="14" fontWeight="700">底層 WBC · 500Hz</text>
            <text x="384" y="148" textAnchor="middle" fill={textMain} fontSize="12">求解剛體動力學方程</text>
            <text x="384" y="166" textAnchor="middle" fill={textDim} fontSize="11">輸出各關節精準力矩 τ</text>
          </g>
        )}
        {stage >= 2 && (
          <g className="zen-svg-fade">
            <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
              Sim-to-Real：GPU 並行訓練策略 ＋ 1kHz 底層 PD 阻尼護航
            </text>
            <rect x="36" y="110" width="128" height="78" rx="8" fill={fillSoft} stroke={strokeMain} />
            <text x="100" y="140" textAnchor="middle" fill={textMain} fontSize="13">4,096 模擬</text>
            <text x="100" y="162" textAnchor="middle" fill={textDim} fontSize="11">領域隨機化</text>
            <line x1="164" y1="149" x2="198" y2="149" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-rb)" className="zen-flow-dash" />
            <rect x="204" y="110" width="126" height="78" rx="8" fill={fillHi} stroke={strokeMain} strokeWidth="1.6" />
            <text x="267" y="140" textAnchor="middle" fill={strokeMain} fontSize="13" fontWeight="700">RL 策略 50Hz</text>
            <text x="267" y="162" textAnchor="middle" fill={textMain} fontSize="11">輸出目標角 q*</text>
            <line x1="330" y1="149" x2="364" y2="149" stroke={okCol} strokeWidth="2" markerEnd="url(#arr-rb)" className="zen-flow-dash" />
            <rect x="370" y="110" width="116" height="78" rx="8" fill={fillSoft} stroke={okCol} strokeWidth="1.6" />
            <text x="428" y="140" textAnchor="middle" fill={okCol} fontSize="13" fontWeight="700">PD 1000Hz</text>
            <text x="428" y="162" textAnchor="middle" fill={textMain} fontSize="11">高頻阻尼保護</text>
          </g>
        )}
      </svg>
    );
  }

  // 3. Default K8s Control Plane & Declarative Flow (adapts across beats 0..4!)
  const stage = Math.min(4, beatIdx);
  return (
    <svg className="zen-doc-svg" viewBox="0 0 520 320" role="img" aria-label="Kubernetes 架構動態示意圖">
      <defs>
        <marker id="arr-k8s" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto">
          <path d="M 0 1 L 10 5 L 0 9 z" fill={strokeMain} />
        </marker>
      </defs>

      {stage === 0 && (
        <g className="zen-svg-fade">
          <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
            無統一調度時：每台機器各自為政，故障全靠半夜人工排查
          </text>
          {[0, 1, 2, 3].map((i) => {
            const x = 58 + i * 108;
            const bad = i === 1;
            return (
              <g key={i}>
                <rect
                  x={x}
                  y="98"
                  width="84"
                  height="112"
                  rx="8"
                  fill={bad ? "rgba(245, 158, 11, 0.14)" : fillSoft}
                  stroke={bad ? warnCol : strokeSub}
                  strokeWidth={bad ? 1.8 : 1.2}
                />
                <text x={x + 42} y="138" textAnchor="middle" fill={textMain} fontSize="12.5">
                  node-0{i + 1}
                </text>
                <text x={x + 42} y="168" textAnchor="middle" fill={bad ? warnCol : okCol} fontSize="11.5">
                  {bad ? "程式中止" : "獨立運行"}
                </text>
              </g>
            );
          })}
          <text x="260" y="254" textAnchor="middle" fill={warnCol} fontSize="13">
            缺乏統一協調層 → 機器一多立即失控
          </text>
        </g>
      )}

      {stage === 1 && (
        <g className="zen-svg-fade">
          <rect
            x="52"
            y="48"
            width="416"
            height="218"
            rx="16"
            fill={fillHi}
            stroke={strokeMain}
            strokeWidth="1.8"
            strokeDasharray="8 5"
          />
          <text x="260" y="84" textAnchor="middle" fill={strokeMain} fontSize="15.5" fontWeight="700">
            Cluster（統一算力池）
          </text>
          {["伺服器 A", "伺服器 B", "伺服器 C"].map((lbl, i) => (
            <g key={lbl}>
              <rect x={84 + i * 128} y="114" width="98" height="114" rx="10" fill={fillSoft} stroke={strokeMain} strokeWidth="1.3" />
              <line x1={104 + i * 128} y1="142" x2={162 + i * 128} y2="142" stroke={strokeSub} strokeWidth="2" />
              <line x1={104 + i * 128} y1="156" x2={148 + i * 128} y2="156" stroke={strokeSub} strokeWidth="2" />
              <circle cx={158 + i * 128} cy="156" r="3" fill={okCol} />
              <text x={133 + i * 128} y="198" textAnchor="middle" fill={textMain} fontSize="13.5" fontWeight="600">
                {lbl}
              </text>
            </g>
          ))}
        </g>
      )}

      {stage === 2 && (
        <g className="zen-svg-fade">
          <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
            權責分離：控制平面做決策，工作節點只負責執行程式
          </text>
          <rect x="44" y="78" width="176" height="172" rx="12" fill={fillHi} stroke={strokeMain} strokeWidth="1.8" />
          <text x="132" y="114" textAnchor="middle" fill={strokeMain} fontSize="14.5" fontWeight="700">Control Plane</text>
          <text x="132" y="146" textAnchor="middle" fill={textMain} fontSize="12.5">接單 · 驗權 · 排程</text>
          <text x="132" y="172" textAnchor="middle" fill={textDim} fontSize="12">不跑業務應用程式</text>

          <line x1="220" y1="164" x2="294" y2="164" stroke={strokeMain} strokeWidth="2.2" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />

          <rect x="300" y="78" width="176" height="172" rx="12" fill={fillSoft} stroke={okCol} strokeWidth="1.6" />
          <text x="388" y="114" textAnchor="middle" fill={okCol} fontSize="14.5" fontWeight="700">Worker Nodes</text>
          <rect x="324" y="138" width="128" height="36" rx="6" fill={fillSoft} stroke={strokeSub} />
          <text x="388" y="161" textAnchor="middle" fill={textMain} fontSize="12">Pod · 網站 / AI 服務</text>
          <rect x="324" y="186" width="128" height="36" rx="6" fill={fillSoft} stroke={strokeSub} />
          <text x="388" y="209" textAnchor="middle" fill={textMain} fontSize="12">kubelet 定時回報心跳</text>
        </g>
      )}

      {stage === 3 && (
        <g className="zen-svg-fade">
          <text x="260" y="34" textAnchor="middle" fill={textDim} fontSize="14">
            鐵律：所有請求唯一進入 kube-apiserver，持久化寫入 etcd
          </text>
          <rect x="36" y="124" width="106" height="68" rx="8" fill={fillSoft} stroke={strokeSub} />
          <text x="89" y="162" textAnchor="middle" fill={textMain} fontSize="13.5">kubectl</text>
          <line x1="142" y1="158" x2="196" y2="158" stroke={strokeMain} strokeWidth="2.2" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />
          <rect x="202" y="114" width="144" height="88" rx="10" fill={fillHi} stroke={strokeMain} strokeWidth="2" />
          <text x="274" y="152" textAnchor="middle" fill={strokeMain} fontSize="14" fontWeight="700">kube-apiserver</text>
          <text x="274" y="176" textAnchor="middle" fill={textMain} fontSize="11.5">唯一總入口 · AuthN/Z</text>
          <line x1="346" y1="158" x2="394" y2="158" stroke={okCol} strokeWidth="2.2" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />
          <rect x="400" y="124" width="88" height="68" rx="8" fill={fillSoft} stroke={okCol} strokeWidth="1.6" />
          <text x="444" y="154" textAnchor="middle" fill={okCol} fontSize="13.5" fontWeight="700">etcd</text>
          <text x="444" y="175" textAnchor="middle" fill={textDim} fontSize="11">真相資料庫</text>
        </g>
      )}

      {stage >= 4 && (
        <g className="zen-svg-fade">
          <text x="260" y="30" textAnchor="middle" fill={textDim} fontSize="14">
            完整五元件宣告式協作鏈：排程器選點 → kubelet 落地啟動
          </text>
          {[
            { x: 46, y: 74, w: 92, label: "kubectl", sub: "送出規格", col: strokeSub },
            { x: 186, y: 74, w: 138, label: "apiserver", sub: "驗證協調", col: strokeMain },
            { x: 374, y: 74, w: 100, label: "etcd", sub: "存期望狀態", col: strokeMain },
          ].map((n) => (
            <g key={n.label}>
              <rect x={n.x} y={n.y} width={n.w} height="58" rx="8" fill={fillSoft} stroke={n.col} strokeWidth="1.5" />
              <text x={n.x + n.w / 2} y={n.y + 26} textAnchor="middle" fill={textMain} fontSize="13">{n.label}</text>
              <text x={n.x + n.w / 2} y={n.y + 45} textAnchor="middle" fill={textDim} fontSize="11">{n.sub}</text>
            </g>
          ))}
          <line x1="138" y1="103" x2="180" y2="103" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />
          <line x1="324" y1="103" x2="368" y2="103" stroke={strokeMain} strokeWidth="2" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />
          <path d="M 255 132 L 255 166 L 152 166 L 152 192" fill="none" stroke={strokeMain} strokeWidth="1.8" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />
          <path d="M 255 132 L 255 166 L 368 166 L 368 192" fill="none" stroke={okCol} strokeWidth="1.8" markerEnd="url(#arr-k8s)" className="zen-flow-dash" />

          <rect x="78" y="198" width="148" height="64" rx="9" fill={fillHi} stroke={strokeMain} strokeWidth="1.8" />
          <text x="152" y="226" textAnchor="middle" fill={strokeMain} fontSize="13.5" fontWeight="700">kube-scheduler</text>
          <text x="152" y="247" textAnchor="middle" fill={textMain} fontSize="11.5">挑出最佳工作節點</text>

          <rect x="294" y="198" width="148" height="64" rx="9" fill={fillHi} stroke={okCol} strokeWidth="1.8" />
          <text x="368" y="226" textAnchor="middle" fill={okCol} fontSize="13.5" fontWeight="700">kubelet</text>
          <text x="368" y="247" textAnchor="middle" fill={textMain} fontSize="11.5">啟動容器 · 回報心跳</text>
        </g>
      )}
    </svg>
  );
}

/** How this came to be: paper after paper, or question after question when there is only one paper. */
function Lineage({ lesson, beatIdx }: { lesson: DocSeminarLesson; beatIdx: number }) {
  const papers = lesson.papers ?? [];
  const told = lesson.beats.slice(0, beatIdx + 1).map((b) => papers.indexOf(b.source?.label ?? ""));
  const story = papers.length > 1;
  const steps = story ? [...papers, "未解問題"] : lesson.beats.map((b) => b.heading);
  const last = beatIdx === lesson.beats.length - 1;
  const now = !story ? beatIdx : last ? papers.length : told[beatIdx];
  const reached = !story ? beatIdx : last ? papers.length : Math.max(...told);
  return (
    <ol className="lesson-line" aria-label="這條研究線">
      {steps.map((s, i) => (
        <li key={s} className={`${i <= reached ? "is-told" : ""}${i === now ? " is-now" : ""}${i === steps.length - 1 ? " is-open" : ""}`} aria-current={i === now ? "step" : undefined}>
          <span>{s}</span>
        </li>
      ))}
    </ol>
  );
}
