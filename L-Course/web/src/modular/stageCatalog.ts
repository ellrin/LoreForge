import type { NpcDialogueScenario } from "./rpgData";

export interface TacticalStepDef {
  id: string;
  label: string;
  activeNode: "control" | "workers" | "both";
  prereqHint?: string;
  socraticQuestion: string;
  output: string;
}

export interface BuildingStageContent {
  buildingTitle: string;
  stageId: string;
  stageTitle: string;
  concepts: string[];
  dialogue: NpcDialogueScenario;
  steps: TacticalStepDef[];
}

export interface ReviewCardDef {
  id: string;
  districtId: string;
  term: string;
  question: string;
  answer: string;
  stabilityDays: number;
  retrievability: number;
}

export interface TripleLockItem {
  id: string;
  left: string;
  right: string;
  options: string[];
  correctIndex: number;
}

export const BUILDING_STAGES: Record<string, BuildingStageContent> = {
  // K8s Stage 2 — 宣告工坊 (from packs/k8s-campaign/stages/02-yaml-declarative-apply.json)
  宣告工坊: {
    buildingTitle: "宣告工坊",
    stageId: "k8s-02-yaml-declarative-apply",
    stageTitle: "宣告式 YAML 與 kubectl apply",
    concepts: ["宣告式設定", "kubectl apply", "Desired State"],
    dialogue: {
      districtId: "k8s-campaign",
      scholarId: "lin-architect",
      speakerName: "林深",
      speakerRole: "控制平面架構師",
      openingPrompt:
        "寫設定檔時，為什麼 Kubernetes 鼓勵用 `kubectl apply -f` 宣告「你要的最終狀態」，而不是一步一步下指令叫機器手動建立？",
      contextBoardTitle: "指令式 vs 宣告式比對",
      contextBoardLines: [
        "指令式：逐條手動下 create / scale，檔案與實際叢集容易飄移",
        "宣告式：把目標規格寫在 YAML，交由控制迴圈持續對齊現況",
      ],
      options: [
        {
          id: "opt-yaml-apply",
          label: "宣告式把目標寫進可版控的 YAML，重複執行 apply 能收斂到一致狀態",
          outcome: "correct",
          reply:
            "完全正確。宣告式讓 Git 裡的 YAML 成為唯一真相來源，任何成員或控制迴圈都能重現相同叢集狀態。",
          decodesTerms: ["kube-apiserver", "etcd"],
          grantsItemId: "blueprint-holo-scroll",
        },
        {
          id: "opt-yaml-fast",
          label: "只是因為 YAML 檔案字數比較少、不用背指令",
          outcome: "wrong",
          reply:
            "字數不是重點。真正關鍵在於「可重複收斂」與「版本控制」——當叢集偏離規格時，控制平面知道該拉回哪裡。",
        },
      ],
    },
    steps: [
      {
        id: "yaml-diff",
        label: "檢視宣告規格差異",
        activeNode: "control",
        socraticQuestion: "套用 YAML 之前，先看 diff 能避免什麼意外覆蓋？",
        output: "$ kubectl diff -f deploy.yaml\n+ replicas: 3（目前線上為 1，將自動補齊 2 個副本）",
      },
      {
        id: "yaml-apply",
        label: "套用宣告式 YAML",
        activeNode: "both",
        prereqHint: "請先檢視規格差異，再執行 apply。",
        socraticQuestion: "apply 送出後，規格會先寫進控制平面的哪個元件？",
        output: "$ kubectl apply -f deploy.yaml\ndeployment.apps/web configured（期望狀態已寫入 etcd）",
      },
      {
        id: "yaml-verify",
        label: "確認現況收斂至期望狀態",
        activeNode: "workers",
        prereqHint: "請先執行 apply 送出宣告規格。",
        socraticQuestion: "如何確認工作節點已真正把新副本跑起來？",
        output: "$ kubectl get deploy web\nREADY 3/3 · 實際狀態已完全對齊 YAML 期望規格。",
      },
    ],
  },

  // K8s Stage 4 — 容器機房 (from packs/k8s-campaign/stages/04-pod-anatomy.json)
  容器機房: {
    buildingTitle: "容器機房",
    stageId: "k8s-04-pod-anatomy",
    stageTitle: "Pod 最小調度單位與共享網路",
    concepts: ["Pod", "Shared localhost", "Volume"],
    dialogue: {
      districtId: "k8s-campaign",
      scholarId: "yu-engineer",
      speakerName: "小羽",
      speakerRole: "節點與容器工程師",
      openingPrompt:
        "Kubernetes 調度的最小單位不是單一 Container，而是 Pod。同一個 Pod 裡的兩個容器（例如主程式與 Sidecar 日誌收集器）怎麼彼此通訊？",
      contextBoardTitle: "Pod 內部結構",
      contextBoardLines: [
        "同一個 Pod 內所有容器共用同一個 Pod IP 與 Network Namespace",
        "透過掛載同一個 Volume 共享暫存目錄與日誌檔",
      ],
      options: [
        {
          id: "opt-pod-localhost",
          label: "直接透過 localhost 與各自埠號溝通，並可共享掛載的 Volume",
          outcome: "correct",
          reply:
            "精準。Pod 就像一棟宿舍，裡面的容器共用門牌（Pod IP）與內線（localhost），所以 Sidecar 模式才能零網路跳點協作。",
          decodesTerms: ["worker-node", "kubelet"],
        },
        {
          id: "opt-pod-public",
          label: "必須繞道外網 DNS 才能互相呼叫",
          outcome: "wrong",
          reply:
            "同一 Pod 內的容器共用同一個 Network Namespace，不需要繞外部網路，直接走 localhost 即可。",
        },
      ],
    },
    steps: [
      {
        id: "pod-inspect",
        label: "檢查 Pod 內部容器清單",
        activeNode: "workers",
        socraticQuestion: "一個 Pod 裡可以同時存在主容器與輔助 Sidecar 容器嗎？",
        output: "$ kubectl describe pod api-pod\nContainers: [app-server :8080, log-sidecar :9100] · IP: 10.244.1.14",
      },
      {
        id: "pod-loopback",
        label: "驗證容器間 localhost 連通",
        activeNode: "both",
        prereqHint: "請先檢查 Pod 內部容器清單。",
        socraticQuestion: "既然共享同一張網卡，主程式呼叫 Sidecar 該用什麼位址？",
        output: "$ kubectl exec api-pod -c app-server -- curl -s localhost:9100/health\nOK（同 Pod 內直接經 localhost 通訊成功）",
      },
      {
        id: "pod-volume",
        label: "確認共享 Volume 掛載",
        activeNode: "control",
        prereqHint: "請先驗證容器間連通性。",
        socraticQuestion: "容器重啟時，為什麼需要把共享日誌寫在 Pod Volume？",
        output: "已確認 /var/log/shared 同步寫入並由 log-sidecar 收集，容器機房調試完成。",
      },
    ],
  },

  // K8s Stage 7 — 自癒實驗室 (from packs/k8s-campaign/stages/07-replicaset-healing-scale.json)
  自癒實驗室: {
    buildingTitle: "自癒實驗室",
    stageId: "k8s-07-replicaset-healing-scale",
    stageTitle: "ReplicaSet 自癒與彈性伸縮",
    concepts: ["ReplicaSet", "Label Selector", "Self-Healing"],
    dialogue: {
      districtId: "k8s-campaign",
      scholarId: "kai-sre",
      speakerName: "阿凱",
      speakerRole: "系統維運工程師",
      openingPrompt:
        "當你手動刪掉一個正在服務的 Pod，不到兩秒叢集就自動長出一個全新 Pod 補位——背後是誰透過什麼條件認出「副本少了一個」？",
      contextBoardTitle: "ReplicaSet 控制迴圈",
      contextBoardLines: [
        "規格要求：replicas: 3，selector: app=checkout",
        "現況觀測：僅剩 2 個帶有 app=checkout 標籤的 Pod",
      ],
      options: [
        {
          id: "opt-rs-selector",
          label: "ReplicaSet 控制器透過 Label Selector 持續清點副本數，少於期望值立刻補建",
          outcome: "correct",
          reply:
            "完全正確。ReplicaSet 不認 Pod 名稱，而是靠 Label Selector 隨時比對數量，這也是整個自癒能力的基石。",
          decodesTerms: ["control-plane", "kube-scheduler"],
        },
        {
          id: "opt-rs-name",
          label: "靠記住每一個 Pod 的固定名稱逐一點名",
          outcome: "wrong",
          reply:
            "Pod 重建後名稱尾碼每次都會變，所以控制器是透過 Label Selector 來動態清點歸屬。",
        },
      ],
    },
    steps: [
      {
        id: "rs-delete",
        label: "模擬單一 Pod 異常中止",
        activeNode: "workers",
        socraticQuestion: "如果直接刪除一個受 ReplicaSet 管理的 Pod，副本總數會永久變少嗎？",
        output: "$ kubectl delete pod checkout-7d9f\npod deleted · 目前符合標籤 app=checkout 的副本數降為 2/3。",
      },
      {
        id: "rs-heal",
        label: "觀測控制迴圈自動補建",
        activeNode: "control",
        prereqHint: "請先模擬單一 Pod 異常中止。",
        socraticQuestion: "控制平面發現 2 < 3 後，會立刻觸發什麼動作？",
        output: "ReplicaSet 已觸發新 Pod checkout-9k2m 排程至健康節點，副本恢復 3/3。",
      },
      {
        id: "rs-scale",
        label: "彈性擴展副本至 4 個",
        activeNode: "both",
        prereqHint: "請先觀測自動補建完成。",
        socraticQuestion: "流量倍增時，只需修改哪個宣告欄位就能讓叢集自動擴容？",
        output: "$ kubectl scale rs checkout --replicas=4\nREADY 4/4 · 自癒與擴容檢核完成。",
      },
    ],
  },

  // K8s Stage 10 — 閘道橋 (from packs/k8s-campaign/stages/10-service-clusterip-endpoints.json)
  閘道橋: {
    buildingTitle: "閘道橋",
    stageId: "k8s-10-service-clusterip-endpoints",
    stageTitle: "Service 固定入口與 Endpoints 路由",
    concepts: ["Service", "ClusterIP", "Endpoints"],
    dialogue: {
      districtId: "k8s-campaign",
      scholarId: "lin-architect",
      speakerName: "林深",
      speakerRole: "控制平面架構師",
      openingPrompt:
        "既然 Pod 隨時可能被銷毀重建、IP 也會跟著換，那上游微服務該怎麼穩定連到後端，不會每次重啟就斷線？",
      contextBoardTitle: "動態 Pod IP 與穩定 Service",
      contextBoardLines: [
        "Pod 舊 IP 10.244.1.14 消失，新 Pod 拿到 10.244.2.29",
        "Service 提供固定虛擬 ClusterIP 10.96.10.5，背後自動維護 Endpoints 清單",
      ],
      options: [
        {
          id: "opt-svc-endpoints",
          label: "連向固定虛擬入口 Service，由它依 Label Selector 動態維護健康 Endpoints 清單",
          outcome: "correct",
          reply:
            "精準。Service 把「穩定入口」與「可拋棄實例」徹底解耦，上游永遠只認服務名稱與 ClusterIP。",
          decodesTerms: ["kube-apiserver", "kubelet"],
          grantsItemId: "blueprint-protocol-slate",
        },
        {
          id: "opt-svc-hardcode",
          label: "把新 Pod 的 IP 手動寫進上游程式碼再重新打包",
          outcome: "wrong",
          reply:
            "在自動自癒的叢集裡 Pod IP 隨時漂移，寫死 IP 會在下一次重建瞬間全面斷線。",
        },
      ],
    },
    steps: [
      {
        id: "svc-check",
        label: "檢視 Service 與 Endpoints 對應",
        activeNode: "control",
        socraticQuestion: "Service 怎麼知道目前有哪些健康 Pod 可以收流量？",
        output: "$ kubectl get endpoints api-svc\nENDPOINTS: 10.244.1.21:8080, 10.244.2.29:8080",
      },
      {
        id: "svc-selector",
        label: "修復錯誤的 Label Selector",
        activeNode: "both",
        prereqHint: "請先檢視 Endpoints 對應表。",
        socraticQuestion: "如果 Endpoints 清單是空的，第一個該核對哪兩邊的標籤？",
        output: "已將 Service selector 對齊 app=api-gateway，健康 Pod 立即註冊進 Endpoints。",
      },
      {
        id: "svc-probe",
        label: "驗證 ClusterIP 負載均衡轉發",
        activeNode: "workers",
        prereqHint: "請先修復 Label Selector。",
        socraticQuestion: "對單一 ClusterIP 發送多次請求時，流量會如何分配？",
        output: "連續探測 10 次皆回 200 OK，請求均勻分流至兩台工作節點。",
      },
    ],
  },
};

export const DISTRICT_REVIEW_CARDS: Record<string, ReviewCardDef[]> = {
  "k8s-campaign": [
    {
      id: "rev-apiserver",
      districtId: "k8s-campaign",
      term: "kube-apiserver 與 etcd 分工",
      question: "為什麼開發者透過 kubectl 下指令時，不能繞過 kube-apiserver 直接修改 etcd？",
      answer: "kube-apiserver 是叢集唯一對外入口，負責身分驗證、權限授權與格式檢查；繞過它會破壞狀態一致性與安全邊界。",
      stabilityDays: 4.2,
      retrievability: 0.72,
    },
    {
      id: "rev-endpoints",
      districtId: "k8s-campaign",
      term: "Service 與 Endpoints",
      question: "當 Service 的 Endpoints 清單為空、流量全部逾時，第一時間最該檢查什麼？",
      answer: "比對 Service 的 Label Selector 是否與目標 Pod 的 Labels 完全一致，以及 Pod 的 Readiness Probe 是否通過。",
      stabilityDays: 2.8,
      retrievability: 0.64,
    },
    {
      id: "rev-cordon",
      districtId: "k8s-campaign",
      term: "故障節點隔離順序",
      question: "工作節點心跳逾時時，為何要先 cordon 隔離，再觸發 rollout restart 遷移工作？",
      answer: "若未先標記不可排程，kube-scheduler 可能把剛重建的新 Pod 再次派回同一台異常節點。",
      stabilityDays: 6.5,
      retrievability: 0.81,
    },
  ],
  "robotics-control": [
    {
      id: "rev-pid-d",
      districtId: "robotics-control",
      term: "微分阻尼（D 項）",
      question: "調高比例增益導致機械臂劇烈來回過衝震盪，為何補上微分項能穩定收斂？",
      answer: "微分項與關節速度成反比，等效於加上虛擬阻尼器，能在接近目標前提前吸收多餘動能。",
      stabilityDays: 3.4,
      retrievability: 0.69,
    },
    {
      id: "rev-materials-i",
      districtId: "robotics-control",
      term: "連桿截面慣性矩",
      question: "相同重量下，為什麼機器人長連桿偏好使用中空圓管而非實心圓棒？",
      answer: "把材料分布在遠離中心軸的外壁能大幅提高截面慣性矩 I，抗彎剛度高出數倍且慣量更低。",
      stabilityDays: 5.0,
      retrievability: 0.76,
    },
  ],
  "kuberay-campaign": [
    {
      id: "rev-ray-ports",
      districtId: "kuberay-campaign",
      term: "RayCluster 核心埠",
      question: "RayCluster 的 GCS 與 Dashboard 分別監聽哪兩個標準埠？",
      answer: "6379 為 GCS（Global Control Service），8265 為 Dashboard 觀測介面。",
      stabilityDays: 3.1,
      retrievability: 0.67,
    },
  ],
  "medical-imaging": [
    {
      id: "rev-hu-window",
      districtId: "medical-imaging",
      term: "腦實質窗位與骨窗位",
      question: "為什麼檢視早期腦實質水腫不能停留在骨窗位？",
      answer: "骨窗位窗寬極大，會把腦灰白質間僅數十 HU 的細微密度差異全部壓縮成無法分辨的暗灰。",
      stabilityDays: 4.5,
      retrievability: 0.74,
    },
  ],
};

export const DISTRICT_TRIPLE_LOCKS: Record<string, TripleLockItem[]> = {
  "k8s-campaign": [
    {
      id: "lock-1",
      left: "kubectl",
      right: "kube-apiserver",
      options: ["送出驗證請求至唯一入口", "直接啟動本機容器", "持久化寫入磁碟快照"],
      correctIndex: 0,
    },
    {
      id: "lock-2",
      left: "kube-apiserver",
      right: "etcd",
      options: ["依 CPU 空位挑選工作機", "持久化保存叢集期望狀態", "轉發外部 HTTP 請求"],
      correctIndex: 1,
    },
    {
      id: "lock-3",
      left: "kubelet",
      right: "工作節點容器",
      options: ["決定全域副本數上限", "核發外部憑證", "領取排程指派並在本機啟動"],
      correctIndex: 2,
    },
  ],
  "robotics-control": [
    {
      id: "rlock-1",
      left: "正運動學（FK）",
      right: "末端執行器姿態",
      options: ["由關節角度連乘齊次變換算出", "透過隨機試錯更新策略權重", "量測材料楊氏模數"],
      correctIndex: 0,
    },
    {
      id: "rlock-2",
      left: "重力前饋補償",
      right: "負重靜態垂頭",
      options: ["放大高頻感測雜訊", "提前算出連桿重力力矩予以抵銷", "關閉馬達力矩上限"],
      correctIndex: 1,
    },
    {
      id: "rlock-3",
      left: "域隨機化",
      right: "Sim-to-Real 落差",
      options: ["鎖死單一固定摩擦係數", "略過所有物理碰撞檢查", "隨機擾動摩擦與延遲以強化真機遷移"],
      correctIndex: 2,
    },
  ],
};
