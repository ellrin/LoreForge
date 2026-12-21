export type ItemCategory = "artifact" | "blueprint" | "cyberware" | "consumable";

export interface CatalogItem {
  id: string;
  name: string;
  category: ItemCategory;
  image: string;
  summary: string;
  effect: string;
  ownedByDefault?: boolean;
  internalizeTarget?: number;
}

export interface ProfessionOutfit {
  id: string;
  name: string;
  role: string;
  image: string;
  accentHex: string;
}

export interface QuestStepAction {
  kind: "lecture" | "datacenter-bay" | "robotics-bay" | "template-station" | "review";
  targetId: string;
  ctaLabel: string;
}

export interface QuestStep {
  id: string;
  label: string;
  done: boolean;
  action?: QuestStepAction;
}

export interface QuestDef {
  id: string;
  districtId: string;
  kind: "main" | "side" | "alert";
  title: string;
  location: string;
  rewardItemId: string;
  steps: QuestStep[];
}

export interface NpcOption {
  id: string;
  label: string;
  outcome: "correct" | "partial" | "wrong";
  reply: string;
  decodesTerms?: string[];
  grantsItemId?: string;
  citation?: { label: string; url: string };
}

export interface NpcDialogueScenario {
  districtId: string;
  scholarId: string;
  speakerName: string;
  speakerRole: string;
  openingPrompt: string;
  contextBoardTitle: string;
  contextBoardLines: string[];
  options: NpcOption[];
}

export interface ManualEntry {
  termId: string;
  title: string;
  isSide?: boolean;
  summary: string;
  keyRelation: string;
  unlockedByDefault?: boolean;
}

export interface FarBridgeCard {
  id: string;
  topic: string;
  whyNow: string;
  essence: string[];
}

export const ITEM_CATEGORIES: Array<{ id: ItemCategory; label: string }> = [
  { id: "artifact", label: "思維神器" },
  { id: "blueprint", label: "實戰藍圖" },
  { id: "cyberware", label: "認知義體" },
  { id: "consumable", label: "消耗品" },
];

export const ITEM_CATALOG: CatalogItem[] = [
  {
    id: "artifact-prism-core",
    name: "控制平面稜鏡核",
    category: "artifact",
    image: "/art-assets/items/artifact-prism-core.png",
    summary: "把十台伺服器的混亂狀態收束為單一宣告目標。",
    effect: "放入思維閣內化後，遇見多機架構題自動凸顯控制與執行邊界。",
    internalizeTarget: 3,
  },
  {
    id: "artifact-axiom-ring",
    name: "因果依賴公理環",
    category: "artifact",
    image: "/art-assets/items/artifact-axiom-ring.png",
    summary: "記錄詞彙之間不可倒置的推導順序。",
    effect: "內化完成後，答錯前置概念時會精準指向最早遺漏的上游名詞。",
    ownedByDefault: true,
    internalizeTarget: 3,
  },
  {
    id: "artifact-synapse-cube",
    name: "閉迴路阻尼方塊",
    category: "artifact",
    image: "/art-assets/items/artifact-synapse-cube.png",
    summary: "將誤差、阻尼與重力補償封裝成直覺手感。",
    effect: "適用於控制工程與動態系統，協助判讀超調與振盪來源。",
    internalizeTarget: 3,
  },
  {
    id: "blueprint-holo-scroll",
    name: "指令流全息卷軸",
    category: "blueprint",
    image: "/art-assets/items/blueprint-holo-scroll.png",
    summary: "kubectl → apiserver → etcd → scheduler → kubelet 完整路徑圖。",
    effect: "隨時可在手冊參照，作為從零建置叢集的標準檢核表。",
    ownedByDefault: true,
  },
  {
    id: "blueprint-protocol-slate",
    name: "零停機切換協議板",
    category: "blueprint",
    image: "/art-assets/items/blueprint-protocol-slate.png",
    summary: "紀錄節點隔離與工作負載遷移的安全順序。",
    effect: "提醒「先隔離、再遷移」，避免排程器把負載再次派送至異常機櫃。",
  },
  {
    id: "blueprint-module-chip",
    name: "域隨機化參數晶片",
    category: "blueprint",
    image: "/art-assets/items/blueprint-module-chip.png",
    summary: "涵蓋摩擦、品質與馬達延遲區間的標準 Sim-to-Real 配置。",
    effect: "完成機器人控制支線後解鎖，可供後續控制實作套用。",
  },
  {
    id: "cyberware-optic-visor",
    name: "架構邊界目鏡",
    category: "cyberware",
    image: "/art-assets/items/cyberware-optic-visor.png",
    summary: "在操作台即時標記控制平面與工作節點對應位置。",
    effect: "開啟義體可輔助入門練習；切換為「裸考」通關才計入精通認證。",
    ownedByDefault: true,
  },
  {
    id: "cyberware-neural-deck",
    name: "語意引文連結器",
    category: "cyberware",
    image: "/art-assets/items/cyberware-neural-deck.png",
    summary: "與論文學者辯論時，自動對齊文獻頁碼與實驗數據。",
    effect: "協助核對引文真實性，防止背誦無根據結論。",
    ownedByDefault: true,
  },
  {
    id: "consumable-socratic-lens",
    name: "蘇格拉底透鏡",
    category: "consumable",
    image: "/art-assets/items/consumable-socratic-lens.png",
    summary: "用一句關鍵追問點破盲點，絕不直接劇透答案。",
    effect: "在操作台卡關時使用，獲得當前步驟的引導追問。",
    ownedByDefault: true,
  },
  {
    id: "consumable-freeze-shield",
    name: "記憶凍結護盾",
    category: "consumable",
    image: "/art-assets/items/consumable-freeze-shield.png",
    summary: "忙碌日暫時穩定即將遺忘的建築供電狀態。",
    effect: "保護連續學習節奏不被突發行程中斷。",
    ownedByDefault: true,
  },
];

export const PROFESSION_OUTFITS: ProfessionOutfit[] = [
  {
    id: "academy-cadet",
    name: "學院見習制服",
    role: "通用起始裝束",
    image: "/art-assets/outfits/outfit-academy-cadet.png",
    accentHex: "#38BDF8",
  },
  {
    id: "systems-architect",
    name: "系統架構師大衣",
    role: "容器調度 / 分散式架構",
    image: "/art-assets/outfits/outfit-systems-architect.png",
    accentHex: "#A3FF12",
  },
  {
    id: "ops-engineer",
    name: "機房維運工裝",
    role: "排錯實戰 / 現場調度",
    image: "/art-assets/outfits/outfit-ops-engineer.png",
    accentHex: "#F59E0B",
  },
  {
    id: "lab-researcher",
    name: "控制實驗室袍",
    role: "機器人控制 / 模擬遷移",
    image: "/art-assets/outfits/outfit-lab-researcher.png",
    accentHex: "#FB923C",
  },
  {
    id: "academic-scholar",
    name: "論文辯論學袍",
    role: "前沿研討 / 學者答辯",
    image: "/art-assets/outfits/outfit-academic-scholar.png",
    accentHex: "#C084FC",
  },
  {
    id: "design-craftsman",
    name: "設計工藝夾克",
    role: "介面美學 / 空間設計",
    image: "/art-assets/outfits/outfit-design-craftsman.png",
    accentHex: "#F472B6",
  },
  {
    id: "language-fellow",
    name: "語言共學風衣",
    role: "情境對話 / 語用實戰",
    image: "/art-assets/outfits/outfit-language-fellow.png",
    accentHex: "#60A5FA",
  },
];

export const DISTRICT_DIALOGUES: Record<string, NpcDialogueScenario> = {
  "k8s-campaign": {
    districtId: "k8s-campaign",
    scholarId: "lin-architect",
    speakerName: "林深",
    speakerRole: "控制平面架構師",
    openingPrompt:
      "先別急著動手修節點。半夜三點有十台伺服器同時在跑服務，其中一台程式中止、另一台負載飆高——在 Kubernetes 裡，你該先對哪個角色下達指令？",
    contextBoardTitle: "多機維運現況",
    contextBoardLines: [
      "node-01  運行中（正常承接流量）",
      "node-02  程式異常中止（需要立刻補救）",
      "node-03  負載偏高（不應再塞入新程式）",
      "問題：工程師用 kubectl 送出的請求，第一步由誰統一驗證並寫入狀態？",
    ],
    options: [
      {
        id: "opt-apiserver",
        label: "送到控制平面的 kube-apiserver，驗證後寫入 etcd 再交給排程元件",
        outcome: "correct",
        reply:
          "完全正確。所有 kubectl 指令都不直接碰工作節點，而是經過唯一入口 kube-apiserver 驗證並記進 etcd，再由 kube-scheduler 挑選空閒節點、交給節點上的 kubelet 啟動程式。手冊中的核心詞彙已解碼。",
        decodesTerms: ["control-plane", "kube-apiserver", "etcd", "kube-scheduler", "kubelet"],
        grantsItemId: "blueprint-protocol-slate",
        citation: {
          label: "Kubernetes 控制平面調度架構 p.12",
          url: "http://127.0.0.1:7890/open?sha=k8s-arch-v1&page=12",
        },
      },
      {
        id: "opt-direct-worker",
        label: "直接連線到故障的 node-02，讓那台機器上的 kubelet 自己決定怎麼搬家",
        outcome: "wrong",
        reply:
          "單一台工作節點上的 kubelet 看不到其他九台機器的負載全貌，也沒辦法替整個叢集寫入全域狀態。試著回到「誰負責決策、誰負責執行」這條界線再想一次。",
        decodesTerms: ["worker-node"],
      },
      {
        id: "opt-etcd-direct",
        label: "直接手動修改 etcd 資料庫，跳過中間層比較快",
        outcome: "partial",
        reply:
          "你記住了狀態最後保存在 etcd，但實務上絕不讓開發者繞過總入口直接改寫 etcd，否則會失去權限驗證與格式檢查。負責擋在最前面統一把關的是哪個元件？",
        decodesTerms: ["etcd"],
      },
    ],
  },
  "robotics-control": {
    districtId: "robotics-control",
    scholarId: "hutter-mentor",
    speakerName: "周衡",
    speakerRole: "機器人控制導師",
    openingPrompt:
      "當機械臂調大 PID 比例增益後開始劇烈來回震盪，最直接該補上哪一項控制力？",
    contextBoardTitle: "控制迴路階躍響應",
    contextBoardLines: [
      "現象：調高比例增益後，末端反覆衝過目標角度並劇烈來回擺盪",
      "提示：需要一項與「運動速度方向」相反的力量來吸收多餘動能",
    ],
    options: [
      {
        id: "opt-damping",
        label: "加入微分阻尼（D 項）抑制速度變化，並確認關節是否存在重力偏置",
        outcome: "correct",
        reply:
          "精準。微分項相當於替關節加上虛擬阻尼器，能有效吸收過衝與震盪；負重改變造成垂頭時，下一棟動力學工坊就會帶你加上重力前饋補償。手冊已解碼對應詞彙。",
        decodesTerms: ["pid-damping", "gravity-comp", "sim2real"],
        grantsItemId: "artifact-synapse-cube",
        citation: {
          label: "Springer Handbook of Robotics · Ch.6 p.142",
          url: "http://127.0.0.1:7890/open?sha=siciliano-2016&page=142",
        },
      },
      {
        id: "opt-materials-first",
        label: "先停下來花三個月把整本材料力學推導完，再回來調馬達",
        outcome: "wrong",
        reply:
          "還沒建立控制迴路直覺就鑽進完整材料力學，反而會拖垮學習節奏。手冊裡已有材料力學一頁速查足夠應付現階段負重與剛度問題。",
      },
      {
        id: "opt-rl-only",
        label: "直接丟進強化學習跑一百萬次，不需要懂任何運動學與阻尼",
        outcome: "partial",
        reply:
          "強化學習確實能學出靈活步態，但不懂剛體約束與阻尼直覺，真機落地遇到模擬落差時會完全無從排查。",
        decodesTerms: ["sim2real"],
      },
    ],
  },
  "kuberay-campaign": {
    districtId: "kuberay-campaign",
    scholarId: "ray-captain",
    speakerName: "陳曜",
    speakerRole: "算力港灣領航員",
    openingPrompt:
      "當你送出一份 RayCluster YAML 時，是誰持續比對實際 Pod 與期望規格、在 Worker 掉線時自動補齊？",
    contextBoardTitle: "RayCluster 宣告式調度",
    contextBoardLines: [
      "RayCluster 規格：定義 Head 節點與 Worker 群組期望副本數",
      "五大標準埠：6379 GCS / 8265 Dashboard / 10001 Client / 8000 Serve / 8080 Metrics",
    ],
    options: [
      {
        id: "opt-reconcile",
        label: "KubeRay Operator 的 Reconcile 迴圈持續將現況收斂至期望狀態",
        outcome: "correct",
        reply:
          "沒錯。這就是 Operator Pattern 的核心：把分散式算力維運經驗寫進控制迴圈，任何 Worker 掉線都能自動補齊。",
        decodesTerms: ["control-plane", "kube-apiserver"],
        grantsItemId: "blueprint-protocol-slate",
      },
      {
        id: "opt-manual-pod",
        label: "由 Dashboard 網頁手動點按鈕一台一台啟動",
        outcome: "wrong",
        reply:
          "Dashboard（8265 埠）主要用來觀測叢集與工作進度，真正負責自動補齊與伸縮的是背後的 Operator 控制迴圈。",
      },
    ],
  },
};

export const DISTRICT_MANUAL_ENTRIES: Record<string, ManualEntry[]> = {
  "k8s-campaign": [
    {
      termId: "control-plane",
      title: "控制平面（Control Plane）",
      summary: "整個叢集的大腦，負責接收指令、保存狀態與做出排程決策，不跑一般對外應用。",
      keyRelation: "對應機房左側藍色中樞機櫃，與右側工作節點嚴格分工。",
      unlockedByDefault: true,
    },
    {
      termId: "worker-node",
      title: "工作節點（Worker Node）",
      summary: "提供 CPU 與記憶體算力，實際執行你部署的應用程式容器。",
      keyRelation: "對應機房右側琥珀色機櫃群，故障時需先隔離再遷移負載。",
      unlockedByDefault: true,
    },
    {
      termId: "kube-apiserver",
      title: "總入口（kube-apiserver）",
      summary: "叢集唯一的對外窗口，所有 kubectl 請求與內部元件通訊都必須經過它驗證。",
      keyRelation: "位於 kubectl 與 etcd 之間，防止未驗證的狀態寫入。",
    },
    {
      termId: "etcd",
      title: "狀態資料庫（etcd）",
      summary: "高可用鍵值資料庫，持久化保存整個叢集的期望規格與當前狀態。",
      keyRelation: "只由 kube-apiserver 讀寫，確保叢集重啟後狀態不遺失。",
    },
    {
      termId: "kube-scheduler",
      title: "排程器（kube-scheduler）",
      summary: "持續監看尚未指派節點的新任務，依資源與約束挑選最適合的工作節點。",
      keyRelation: "決策完成後寫回 apiserver，不會直接登入節點啟動程式。",
    },
    {
      termId: "kubelet",
      title: "節點代理（kubelet）",
      summary: "常駐在每台工作節點上的代理人，負責領取指派任務、啟動容器並回報心跳。",
      keyRelation: "心跳逾時時，節點會轉為 NotReady。",
    },
  ],
  "robotics-control": [
    {
      termId: "dof-fk",
      title: "自由度與正運動學（DoF / FK）",
      summary: "已知各關節角度，透過連桿齊次變換依序算出末端執行器的空間位置與姿態。",
      keyRelation: "所有控制迴路的幾何地基，避免座標系混亂。",
      unlockedByDefault: true,
    },
    {
      termId: "pid-damping",
      title: "PID 閉迴路與微分阻尼",
      summary: "P 消除當前誤差、D 抑制速度過衝震盪、I 消除長期穩態殘差。",
      keyRelation: "第一道穩定防線，面對大負重變化需升級為動力學補償。",
    },
    {
      termId: "gravity-comp",
      title: "重力補償與阻抗控制",
      summary: "預先算出連桿重量產生的力矩並前饋抵銷，讓機械臂表現如可控彈簧阻尼系統。",
      keyRelation: "解決不同負重下單純 PID 失靈的痛點。",
    },
    {
      termId: "sim2real",
      title: "Sim-to-Real 與域隨機化",
      isSide: true,
      summary: "在模擬中隨機擾動摩擦、品質與馬達延遲，讓強化學習策略遷移到真機不摔倒。",
      keyRelation: "位於分岔校區側翼「強化學習艙」。",
    },
  ],
  "kuberay-campaign": [
    {
      termId: "control-plane",
      title: "KubeRay Operator 控制迴圈",
      summary: "監聽 RayCluster / RayJob / RayService 自訂資源，自動收斂 Head 與 Worker Pod。",
      keyRelation: "建立在 K8s 控制平面之上，將分散式 AI 算力自動化。",
      unlockedByDefault: true,
    },
    {
      termId: "kube-apiserver",
      title: "RayCluster 五大標準埠",
      summary: "6379（GCS）、8265（Dashboard）、10001（Client）、8000（Serve）、8080（Metrics）。",
      keyRelation: "排查跨節點連線與服務暴露問題時的核心檢查清單。",
    },
  ],
};

export const DISTRICT_FAR_BRIDGES: Record<string, FarBridgeCard[]> = {
  "k8s-campaign": [
    {
      id: "bridge-docker-isolation",
      topic: "容器隔離速查（Linux Namespace / cgroups）",
      whyNow: "解釋為何工作節點上同時跑數十個容器卻互不干擾。",
      essence: [
        "Namespace 負責視線隔離：每個容器只看見自己的程序編號、網路介面與檔案系統。",
        "cgroups 負責資源上限：鎖死 CPU 與記憶體配額，防止單一程式耗盡整台機器。",
      ],
    },
  ],
  "robotics-control": [
    {
      id: "bridge-mechanics-of-materials",
      topic: "材料力學速查（連桿剛度與抗彎）",
      whyNow: "高速加減速與負重會讓機械臂連桿產生彈性微彎，影響末端精度並誘發共振。",
      essence: [
        "楊氏模數 E 決定材料剛度：剛度不足會把控制迴路變成彈簧震盪器。",
        "截面慣性矩 I 決定抗彎效率：中空圓管比同重量實心圓棒抗彎能力高出數倍。",
        "應力集中多發生在關節圓角與螺栓孔，瞬間煞車力矩比靜載更容易造成疲勞。",
      ],
    },
    {
      id: "bridge-linear-algebra-se3",
      topic: "SE(3) 三維剛體變換速查",
      whyNow: "描述多關節姿態轉換並避開歐拉角萬向節鎖死。",
      essence: [
        "4×4 齊次變換矩陣同時封裝旋轉 R 與平移 p，連桿相乘即得末端座標。",
        "雅可比矩陣 J 決定關節速度到末端速度的映射，行列式趨近 0 代表進入奇異點。",
      ],
    },
  ],
  "kuberay-campaign": [
    {
      id: "bridge-plasma-store",
      topic: "共享記憶體零拷貝速查（Plasma Object Store）",
      whyNow: "解釋為何同節點多個 Ray Worker 讀取大型張量幾乎沒有序列化開銷。",
      essence: [
        "不可變物件透過記憶體映射（mmap）在同節點共享，省去反覆複製。",
        "跨節點傳遞時才透過網路拉取，因此排程器優先把相依任務放同一台機器。",
      ],
    },
  ],
};

export interface AcademyQuestContext {
  districtId: string;
  completedLectureIds: string[];
  completedStageIds: string[];
  dueReviewCount: number;
}

export function buildDistrictQuests(
  districtId: string,
  completedLectureIds: string[] = [],
  completedStageIds: string[] = [],
  dueReviewCount = 0,
): QuestDef[] {
  const hasStage = (...ids: string[]) => ids.some((id) => completedStageIds.includes(id));
  const hasLectureMatch = (pred: (id: string) => boolean) => completedLectureIds.some(pred);

  if (districtId === "robotics-control") {
    const pidDone = hasLectureMatch((id) => id.includes("robotics") || id.includes("pid") || id.includes("paper"));
    return [
      {
        id: "q-rob-main-01",
        districtId,
        kind: "main",
        title: "機器人全端控制與力學",
        location: "數位講堂 → 機器人全端工廠 1–4 號工位",
        rewardItemId: "artifact-synapse-cube",
        steps: [
          {
            id: "r-lec",
            label: "數位講堂 · 向 Russ Tedrake 學習關節 PID 與微分阻尼",
            done: pidDone,
            action: { kind: "lecture", targetId: "math-robotics-pid", ctaLabel: "前往數位講堂上課" },
          },
          {
            id: "r-b1",
            label: "1 號工位 · 調校大腦中控與 JAX 平行強化學習",
            done: hasStage("rob-01-brain-rl-jax", "rob-02-brain-fuzzy-pid"),
            action: { kind: "robotics-bay", targetId: "bay-r1-brain", ctaLabel: "前往 1 號工位" },
          },
          {
            id: "r-b2",
            label: "2 號工位 · 排查心臟馬達焦耳熱與能量預算",
            done: hasStage("rob-03-heart-motor-energy"),
            action: { kind: "robotics-bay", targetId: "bay-r2-heart", ctaLabel: "前往 2 號工位" },
          },
          {
            id: "r-b3",
            label: "3 號工位 · 校準行星減速關節承重與背隙",
            done: hasStage("rob-04-joints-gear-load"),
            action: { kind: "robotics-bay", targetId: "bay-r3-joints", ctaLabel: "前往 3 號工位" },
          },
          {
            id: "r-b4",
            label: "4 號工位 · 驗證材料抗彎與四足步態動力學",
            done: hasStage("rob-05-locomotion-materials-fluid"),
            action: { kind: "robotics-bay", targetId: "bay-r4-locomotion", ctaLabel: "前往 4 號工位" },
          },
        ],
      },
      {
        id: "q-rob-side-01",
        districtId,
        kind: "side",
        title: "前沿論文精讀與記憶複習",
        location: "數位講堂 · 複習抽屜",
        rewardItemId: "blueprint-module-chip",
        steps: [
          {
            id: "r-paper",
            label: "數位講堂 · 精讀 Sim-to-Real 足式控制綜述論文",
            done: hasLectureMatch((id) => id.includes("paper-robotics")),
            action: { kind: "lecture", targetId: "doc-paper-robotics-control", ctaLabel: "開啟論文精讀" },
          },
          {
            id: "r-rev",
            label: dueReviewCount > 0 ? `複習到期記憶卡（尚餘 ${dueReviewCount} 張）` : "今日到期記憶卡皆已複習完成",
            done: dueReviewCount === 0,
            action: { kind: "review", targetId: "review", ctaLabel: "開啟複習抽屜" },
          },
        ],
      },
    ];
  }

  if (districtId === "kuberay-campaign") {
    const krLecDone = hasLectureMatch((id) => id.includes("kr") || id.includes("kuberay"));
    return [
      {
        id: "q-kr-main-01",
        districtId,
        kind: "main",
        title: "KubeRay Operator 與分散式 GPU 算力",
        location: "數位講堂 → 超級運算機房 E 區",
        rewardItemId: "artifact-prism-core",
        steps: [
          {
            id: "kr-lec",
            label: "數位講堂 · 向 Ion Stoica 精讀 CRD 與 Operator 控制迴圈",
            done: krLecDone,
            action: { kind: "lecture", targetId: "doc-kr-01", ctaLabel: "前往數位講堂聽課" },
          },
          {
            id: "kr-bay",
            label: "E 區 · 排查 RayCluster 五大標準埠與 GPU 工作節點",
            done: hasStage("ray-01-operator-cluster"),
            action: { kind: "datacenter-bay", targetId: "bay-e-kuberay", ctaLabel: "前往 E 區算力區" },
          },
        ],
      },
      {
        id: "q-kr-side-01",
        districtId,
        kind: "alert",
        title: "自動擴容推導與記憶鞏固",
        location: "數位講堂 · 複習抽屜",
        rewardItemId: "blueprint-protocol-slate",
        steps: [
          {
            id: "kr-hpa",
            label: "數位講堂 · 推導 HPA 自動擴容副本數公式",
            done: hasLectureMatch((id) => id === "math-k8s-hpa"),
            action: { kind: "lecture", targetId: "math-k8s-hpa", ctaLabel: "推導 HPA 公式" },
          },
          {
            id: "kr-rev",
            label: dueReviewCount > 0 ? `複習到期記憶卡（尚餘 ${dueReviewCount} 張）` : "今日到期記憶卡皆已複習完成",
            done: dueReviewCount === 0,
            action: { kind: "review", targetId: "review", ctaLabel: "開啟複習抽屜" },
          },
        ],
      },
    ];
  }

  const k8sLecDone = hasLectureMatch((id) => id.includes("k8s") && !id.includes("hpa"));
  return [
    {
      id: "q-k8s-main-01",
      districtId,
      kind: "main",
      title: "Kubernetes 控制平面與叢集",
      location: "數位講堂 → 超級運算機房 A–D 區",
      rewardItemId: "artifact-prism-core",
      steps: [
        {
          id: "k-lec",
          label: "數位講堂 · 向 Kelsey Hightower 精讀控制平面架構",
          done: k8sLecDone,
          action: { kind: "lecture", targetId: "doc-k8s-01", ctaLabel: "前往數位講堂聽課" },
        },
        {
          id: "k-a",
          label: "A 區 · 排查控制平面叢集（01–03 關）",
          done: hasStage("k8s-01-why-k8s-architecture", "k8s-02-yaml-declarative-apply", "k8s-03-kubectl-debug-triangle"),
          action: { kind: "datacenter-bay", targetId: "bay-a-control", ctaLabel: "前往 A 區機櫃" },
        },
        {
          id: "k-b",
          label: "B 區 · 診斷 Pod 隔離與 OOMKilled",
          done: hasStage("k8s-04-pod-anatomy", "k8s-05-pod-resources-oom"),
          action: { kind: "datacenter-bay", targetId: "bay-b-pods", ctaLabel: "前往 B 區機櫃" },
        },
        {
          id: "k-c",
          label: "C 區 · 演練自癒擴縮與滾動升級",
          done: hasStage("k8s-07-replicaset-healing-scale", "k8s-08-deployment-rolling-update"),
          action: { kind: "datacenter-bay", targetId: "bay-c-deploy", ctaLabel: "前往 C 區機櫃" },
        },
        {
          id: "k-d",
          label: "D 區 · 打通 Service 與 CoreDNS 路由",
          done: hasStage("k8s-10-service-clusterip-endpoints", "k8s-12-coredns-microservices"),
          action: { kind: "datacenter-bay", targetId: "bay-d-network", ctaLabel: "前往 D 區機櫃" },
        },
      ],
    },
    {
      id: "q-k8s-alert-01",
      districtId,
      kind: "alert",
      title: "支線排查與遺忘曲線複習",
      location: "超級運算機房 B 區 · 複習抽屜",
      rewardItemId: "blueprint-protocol-slate",
      steps: [
        {
          id: "k-side",
          label: "支線 · B 區排查 Linux Namespace 與 cgroups 底層隔離",
          done: hasStage("side-docker-isolation"),
          action: { kind: "datacenter-bay", targetId: "bay-b-pods", ctaLabel: "前往 B 區支線" },
        },
        {
          id: "k-rev",
          label: dueReviewCount > 0 ? `複習到期記憶卡（尚餘 ${dueReviewCount} 張）` : "今日到期記憶卡皆已複習完成",
          done: dueReviewCount === 0,
          action: { kind: "review", targetId: "review", ctaLabel: "開啟複習抽屜" },
        },
      ],
    },
  ];
}
