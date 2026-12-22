import { campus } from "./campus";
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
  ...campus.dialogues,
  "robotics-control": {
    districtId: "robotics-control",
    scholarId: "gait-mentor",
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
};

export const DISTRICT_MANUAL_ENTRIES: Record<string, ManualEntry[]> = {
  ...campus.manual,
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
};

export const DISTRICT_FAR_BRIDGES: Record<string, FarBridgeCard[]> = {
  ...campus.bridges,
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
};
