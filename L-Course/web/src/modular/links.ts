import type { CourseLearning } from "./useWorld";

export interface ConceptLink { id: string; a: string; b: string; options: string[]; answer: number }

type Def = [a: string, b: string, relation: string, wrong1: string, wrong2: string];
const LINKS: Record<string, Def[]> = {
  "k8s-campaign": [
    ["kubectl", "kube-apiserver", "把請求送到唯一入口", "直接啟動本機容器", "寫入磁碟快照"],
    ["kube-apiserver", "etcd", "驗證後保存期望狀態", "挑選工作節點", "轉發外部 HTTP 流量"],
    ["kube-apiserver", "kube-scheduler", "讓它看到還沒安排的 Pod", "命令它啟動容器", "把日誌傳給它"],
    ["kube-scheduler", "kubelet", "決定由哪台節點的它來啟動 Pod", "備份它的設定", "替它拉映像檔"],
    ["kubelet", "Pod", "在節點上啟動並回報狀態", "決定總共要幾個副本", "分配外網網域"],
    ["ReplicaSet", "Pod", "用標籤清點，多退少補", "替它解析名稱", "限制它的記憶體"],
    ["Service", "Pod", "用標籤找到健康的，分配流量", "決定它的副本數", "檢查它的 YAML 格式"],
    ["CoreDNS", "Service", "把名稱翻成它的 ClusterIP", "檢查它的 Pod 是否就緒", "替它擴充副本"],
  ],
  "kuberay-campaign": [
    ["CRD", "kube-apiserver", "教它認識新的物件和欄位", "替它備份狀態", "替它挑節點"],
    ["KubeRay Operator", "RayCluster", "監看規格，把現況補齊", "只負責檢查欄位格式", "提供網頁介面"],
    ["RayCluster", "Head Pod", "規格裡指定一個，負責協調", "每張 GPU 各要一個", "只在除錯時才建立"],
    ["Head Pod", "GPU Worker", "分派工作並追蹤狀態", "替它安裝作業系統", "複製一份自己過去"],
  ],
  "robotics-control": [
    ["正運動學", "末端姿態", "由關節角度算出來", "用試錯更新權重", "量測材料剛度"],
    ["微分阻尼", "過衝", "依速度反向出力來吸收", "累積誤差來放大", "直接鎖住關節"],
    ["重力前饋", "PID", "先抵銷重力，讓它只修小誤差", "完全取代它", "替它濾除雜訊"],
    ["ZMP", "MPC", "限制太死，促成了後者", "是後者的加速版", "兩者沒有關係"],
    ["MPC", "強化學習", "把即時求解換成事先訓練", "需要更精準的模型", "只差在程式語言"],
    ["Domain Randomization", "強化學習", "讓策略適應沒見過的世界", "加快推論速度", "減少感測器數量"],
  ],
};

/** Links the learner can draw: the authored ones, and any two learned concepts whose own
 *  relation question names the other. */
export function linksOf(districtId: string, learning: CourseLearning | undefined): ConceptLink[] {
  const make = (a: string, b: string, right: string, wrong: string[]): ConceptLink => {
    const answer = [...a, ...b].reduce((n, c) => n + c.charCodeAt(0), 0) % (wrong.length + 1);
    const options = [...wrong];
    options.splice(answer, 0, right);
    return { id: `${a}|${b}`, a, b, options, answer };
  };
  const out = (LINKS[districtId] ?? []).map(([a, b, r, w1, w2]) => make(a, b, r, [w1, w2]));
  const cards = (learning?.concepts ?? []).filter((c) => !c.supersededBy);
  const relation = (c: (typeof cards)[number]) => c.questions.find((q) => q.kind === "relation");
  const has = (text: string, term: string) => text.toLowerCase().includes(term.toLowerCase());
  for (const a of cards) for (const b of cards) {
    const q = relation(a);
    if (a === b || !q || !has(`${q.question} ${q.answer}`, b.term)) continue;
    if (out.some((l) => (l.a === a.term && l.b === b.term) || (l.a === b.term && l.b === a.term))) continue;
    const others = cards.filter((c) => c !== a && c !== b).map((c) => relation(c)?.answer).filter((x): x is string => !!x && x !== q.answer);
    if (others.length > 0) out.push(make(a.term, b.term, q.answer, others.slice(0, 2)));
  }
  return out.slice(0, 14);
}
