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

export interface QuestStep {
  id: string;
  label: string;
  done: boolean;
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
    id: "medical-clinician",
    name: "臨床影像白袍",
    role: "醫學影像 / 切片判讀",
    image: "/art-assets/outfits/outfit-medical-clinician.png",
    accentHex: "#2DD4BF",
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
  "medical-imaging": {
    districtId: "medical-imaging",
    scholarId: "dr-shen",
    speakerName: "沈醫師",
    speakerRole: "神經影像指導醫師",
    openingPrompt:
      "打開腦部 CT 軸位切片時，為什麼第一步一定要先確認灰階窗寬與窗位，而不是直接盯著亮點下診斷？",
    contextBoardTitle: "CT 灰階判讀紀律",
    contextBoardLines: [
      "腦實質窗位：突顯灰白質細微密度差異與早期水腫",
      "骨窗位：檢視顱骨骨折線，但會讓腦實質幾乎全黑",
    ],
    options: [
      {
        id: "opt-windowing",
        label: "不同組織的亨氏單位（HU）差距極大，選錯窗位會讓關鍵病灶完全隱形",
        outcome: "correct",
        reply:
          "正確。選對腦實質窗位、對照左右對稱解剖結構，再鎖定異常區域，才不會漏看早期變化。",
        decodesTerms: ["hu-window", "symmetry-check"],
        grantsItemId: "artifact-prism-core",
      },
      {
        id: "opt-ai-guess",
        label: "不用看窗位，直接相信模型給出的單一機率分數就好",
        outcome: "wrong",
        reply:
          "臨床判讀絕不能盲信黑箱分數，最終判斷必須建立在你自己看清灰白質解剖邊界之上。",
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
  "medical-imaging": [
    {
      termId: "hu-window",
      title: "亨氏單位與窗寬窗位（HU Windowing）",
      summary: "將數千級 X 光衰減值映射至人眼可辨的 256 階灰階，依目標組織切換腦窗／肺窗／骨窗。",
      keyRelation: "閱片第一步，選錯窗位會直接掩蓋低對比病灶。",
      unlockedByDefault: true,
    },
    {
      termId: "symmetry-check",
      title: "雙側解剖對稱檢核",
      summary: "利用大腦左右半球天然對稱性，快速定位局部密度異常、腦溝變淺或中線偏移。",
      keyRelation: "建立穩健判讀習慣，降低視覺盲區誤判。",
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
  "medical-imaging": [
    {
      id: "bridge-ct-physics",
      topic: "斷層重建假影速查（金屬與射束硬化）",
      whyNow: "判讀時能一眼辨識金屬假影，不把影像雜訊誤當病灶。",
      essence: [
        "高密度金屬植體會吸收大量低能射線，在切片上拉出放射狀亮暗條紋。",
        "判讀前先確認是否為假影延伸，再評估腦實質真實密度變化。",
      ],
    },
  ],
};

export function buildDistrictQuests(
  districtId: string,
  talkedToMentor: boolean,
  inspectedCount: number,
  stageCleared: boolean,
): QuestDef[] {
  if (districtId === "robotics-control") {
    return [
      {
        id: "q-rob-main-01",
        districtId,
        kind: "main",
        title: "建立機器人控制直覺框架",
        location: "關節自由度站",
        rewardItemId: "artifact-synapse-cube",
        steps: [
          { id: "s1", label: "檢查關節自由度站內的控制設備", done: inspectedCount > 0 },
          { id: "s2", label: "與導師周衡釐清阻尼與負重問題", done: talkedToMentor },
          { id: "s3", label: "在操作台完成閉迴路調校並接通光纖", done: stageCleared },
        ],
      },
      {
        id: "q-rob-side-rl",
        districtId,
        kind: "side",
        title: "強化學習模擬艙：跨越 Sim-to-Real",
        location: "分岔校區側翼 · 強化學習艙",
        rewardItemId: "blueprint-module-chip",
        steps: [
          { id: "sr1", label: "前往分岔校區強化學習艙啟動模擬任務", done: false },
        ],
      },
    ];
  }

  if (districtId === "medical-imaging") {
    return [
      {
        id: "q-med-main-01",
        districtId,
        kind: "main",
        title: "腦部 CT 軸位切片初判",
        location: "斷層閱片館",
        rewardItemId: "artifact-prism-core",
        steps: [
          { id: "m1", label: "與沈醫師確認亨氏單位與窗位原則", done: talkedToMentor },
          { id: "m2", label: "在影像閱片台完成解剖對照與病灶建檔", done: stageCleared },
        ],
      },
    ];
  }

  return [
    {
      id: "q-k8s-main-01",
      districtId,
      kind: "main",
      title: "Kubernetes 控制平面架構",
      location: districtId === "kuberay-campaign" ? "主節點港塔" : "調度塔",
      rewardItemId: "artifact-prism-core",
      steps: [
        { id: "k1", label: "與導師林深釐清控制平面職責", done: talkedToMentor },
        { id: "k2", label: "檢查左側控制中樞與右側異常節點機櫃", done: inspectedCount > 0 },
        { id: "k3", label: "在中央全息操作台排查並恢復叢集光纖供電", done: stageCleared },
      ],
    },
    {
      id: "q-k8s-alert-01",
      districtId,
      kind: "alert",
      title: "複習即將遺忘概念：kube-apiserver 與 etcd",
      location: "實戰手冊",
      rewardItemId: "blueprint-protocol-slate",
      steps: [
        { id: "a1", label: "在對話中指出唯一入口與持久化儲存的分工", done: talkedToMentor },
      ],
    },
  ];
}
