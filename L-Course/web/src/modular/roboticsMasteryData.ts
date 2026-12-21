import type { DataCenterBaySpec, DataCenterNpcSpec } from "./DataCenterScene";
import type { DataCenterStageMission } from "./k8sMasteryData";

/**
 * Phase 2 — Robotics Full-Stack Foundry (機器人全端工廠)
 * 4 Shared Macro-Facility Sub-Units matching the user's exact 4-pillar Robotics roadmap:
 *   Bay 1: 大腦（RL / JAX / 世界模型 / 特化模型 / 模糊控制）
 *   Bay 2: 心臟（馬達驅動 / 能量物理 / 功率熱保護）
 *   Bay 3: 關節（行星減速 / 承重機構 / 機械設計）
 *   Bay 4: 行動（材料力學 / 流體力學 / 足式步態動力學）
 */
export const ROBOTICS_BAYS: DataCenterBaySpec[] = [
  {
    id: "bay-r1-brain",
    code: "1 號工位",
    title: "大腦中控與 RL 模擬區",
    courseId: "robotics-control",
    gridX: 5,
    gridZ: 5,
    accentHex: "#38BDF8",
    status: "alert",
    rackStyle: "gpu",
    masterNpcId: "master-tedrake",
  },
  {
    id: "bay-r2-heart",
    code: "2 號工位",
    title: "心臟馬達與能源測功台",
    courseId: "robotics-control",
    gridX: 11,
    gridZ: 5,
    accentHex: "#F59E0B",
    status: "lit",
    rackStyle: "control",
    masterNpcId: "master-hutter",
  },
  {
    id: "bay-r3-joints",
    code: "3 號工位",
    title: "關節承重與機構工坊",
    courseId: "robotics-control",
    gridX: 5,
    gridZ: 11,
    accentHex: "#2DD4BF",
    status: "lit",
    rackStyle: "worker",
    masterNpcId: "master-hutter",
  },
  {
    id: "bay-r4-locomotion",
    code: "4 號工位",
    title: "四足步態與動力學測試場",
    courseId: "robotics-control",
    gridX: 11,
    gridZ: 11,
    accentHex: "#A3FF12",
    status: "lit",
    rackStyle: "network",
    masterNpcId: "master-tedrake",
  },
];

export const ROBOTICS_NPCS: DataCenterNpcSpec[] = [
  {
    id: "rob-intern-lin",
    name: "林澄 · 機構實習生",
    role: "junior",
    homeGridX: 6.8,
    homeGridZ: 6.4,
    bayId: "bay-r1-brain",
    appearance: {
      age: "Young adult",
      jacket: "Bomber",
      trousers: "Cargo",
      hair: "Crop",
      hairColour: "#25211E",
      fabric: "#334E5C",
      bottom: "#1B222C",
      accent: "#F59E0B",
      glasses: "None",
      bag: "Rucksack",
    },
  },
  {
    id: "master-tedrake",
    name: "Russ Tedrake",
    role: "master",
    homeGridX: 8.0,
    homeGridZ: 6.0,
    bayId: "bay-r1-brain",
    appearance: {
      age: "Middle-aged",
      jacket: "Overcoat",
      trousers: "Tapered",
      hair: "Sweep",
      hairColour: "#5A4B3C",
      fabric: "#223447",
      bottom: "#171E29",
      accent: "#38BDF8",
      glasses: "Square",
      bag: "Satchel",
    },
  },
  {
    id: "master-hutter",
    name: "Marco Hutter",
    role: "master",
    homeGridX: 9.2,
    homeGridZ: 8.8,
    bayId: "bay-r2-heart",
    appearance: {
      age: "Adult",
      jacket: "Trench",
      trousers: "Cargo",
      hair: "Undercut",
      hairColour: "#3B3026",
      fabric: "#263B36",
      bottom: "#182026",
      accent: "#2DD4BF",
      glasses: "None",
      bag: "None",
    },
  },
  {
    id: "senior-haoyu",
    name: "浩宇 · 資深機電工程師",
    role: "senior",
    homeGridX: 7.4,
    homeGridZ: 10.6,
    bayId: "bay-r4-locomotion",
    appearance: {
      age: "Adult",
      jacket: "Bomber",
      trousers: "Pleated",
      hair: "Sweep",
      hairColour: "#1E222B",
      fabric: "#363A48",
      bottom: "#1A1E26",
      accent: "#A3FF12",
      glasses: "Round",
      bag: "None",
    },
  },
];

export const ROBOTICS_MISSIONS: DataCenterStageMission[] = [
  // ============== Bay 1: 大腦（RL / JAX / 世界模型 / 模糊控制）==============
  {
    stageId: "rob-01-brain-rl-jax",
    bayId: "bay-r1-brain",
    order: 1,
    title: "01. 大腦中控：JAX 平行強化學習與世界模型",
    concepts: ["Reinforcement Learning", "JAX Vectorized Sim", "World Model", "Sim-to-Real"],
    juniorName: "林澄",
    juniorCry: "我們的四足機器人在模擬器走得超順，但一放到真實地板就打滑跌倒！是不是模擬訓練次數還不夠？",
    masterId: "master-tedrake",
    masterName: "Russ Tedrake",
    masterTitle: "機器人控制理論與動力學教授",
    masterSocraticHint: "不是跑得不夠久，而是模擬器世界「太乾淨、太理想」了。若想讓特化控制策略抗干擾，該在 JAX 平行環境裡隨機化哪些物理參數？",
    masterExplanation: "Domain Randomization 透過在 JAX GPU 裡同時平行模擬數千種摩擦係數、馬達延遲與負載偏差，逼出能泛化到真實世界的強韌策略；世界模型則負責提前預判接觸碰撞。",
    lectureTopicId: "flow-robotics-control-loop",
    decodesTerms: ["rl-policy", "world-model", "sim2real"],
    steps: [
      {
        id: "r01-jax",
        label: "1. 啟動 JAX 4096 平行環境與摩擦隨機化",
        activeNode: "control",
        socraticQuestion: "為什麼用 JAX 在 GPU 上同時跑數千環境，能加速 Sim-to-Real 收斂？",
        output: "$ jax-sim --envs=4096 --friction-range=0.35..1.15 --latency-ms=8..22\n平行訓練 4096 組物理變異場景，策略對打滑干擾的存活率從 24% 升至 94%。",
      },
      {
        id: "r01-world",
        label: "2. 疊加世界模型預判下一步接觸力",
        activeNode: "both",
        prereqHint: "請先開啟 JAX 平行域隨機化訓練。",
        socraticQuestion: "單靠反應式策略為何在突發階梯前會踩空？世界模型提供什麼優勢？",
        output: "世界模型前瞻預測 0.3s 接觸衝量，提前調整足端落點軌跡。",
      },
      {
        id: "r01-deploy",
        label: "3. 匯出特化低延遲控制權重至機載中控台",
        activeNode: "workers",
        prereqHint: "請先啟用世界模型接觸預判。",
        socraticQuestion: "機載即時控制迴圈通常跑在 200–500 Hz，推論必須壓在幾毫秒內？",
        output: "已量化特化模型至 0.8 ms 推論延遲（500 Hz 閉迴路鎖定），真機濕地測試 0 跌倒！",
      },
    ],
  },
  {
    stageId: "rob-02-brain-fuzzy-pid",
    bayId: "bay-r1-brain",
    order: 2,
    title: "02. 模糊理論與自適應 PID 阻尼調節",
    concepts: ["Fuzzy Logic", "Membership Function", "Defuzzification", "PID Damping"],
    juniorName: "林澄",
    juniorCry: "機械臂空手移動時很穩，但一抓起未知重量的工具就狂抖；如果我把阻尼寫死，空手又變超慢！",
    masterId: "master-tedrake",
    masterName: "Russ Tedrake",
    masterTitle: "機器人控制理論與動力學教授",
    masterSocraticHint: "當負載未知、系統呈現非線性時，固定一組 Kp/Kd 永遠顧此失彼。試試看用模糊邏輯規則，依「誤差大小」與「誤差變化率」即時微調增益。",
    masterExplanation: "模糊控制器把連續感測值映射成「偏大／適中／偏小」隸屬度，透過專家規則庫推理並用重心法解模糊，平滑調整 PID 的 Kp 與 Kd。",
    lectureTopicId: "math-robotics-fuzzy",
    decodesTerms: ["fuzzy-logic", "pid-damping"],
    steps: [
      {
        id: "r02-mf",
        label: "1. 建立誤差 e 與誤差速率 de/dt 的模糊隸屬函數",
        activeNode: "control",
        socraticQuestion: "為什麼三角形／梯形模糊集合能避免硬門檻切換造成馬達抽搐？",
        output: "已建立 5 階模糊集合 [NB, NS, ZE, PS, PB]，相鄰區間平滑重疊無跳變。",
      },
      {
        id: "r02-rule",
        label: "2. 載入規則：誤差小且速度大時自動抬高阻尼 Kd",
        activeNode: "both",
        prereqHint: "請先建立模糊隸屬函數。",
        socraticQuestion: "手臂快到目標點但慣性很大時，模糊規則應該提高還是降低微分阻尼 Kd？",
        output: "重心法解模糊（Centroid）已接線：接近目標點自動補阻尼，超調從 28% 降至 2.4%！",
      },
    ],
  },

  // ============== Bay 2: 心臟（馬達與能源物理）==============
  {
    stageId: "rob-03-heart-motor-energy",
    bayId: "bay-r2-heart",
    order: 3,
    title: "03. 心臟驅動：馬達力矩常數、焦耳熱與能量預算",
    concepts: ["Torque Constant Kt", "Copper Loss I²R", "Peak vs Continuous Torque", "Battery C-Rate"],
    juniorName: "林澄",
    juniorCry: "這顆關節無刷馬達才蹲起 3 分鐘就燙到觸發過熱斷電！明明力矩規格寫能撐到 45 Nm 啊！",
    masterId: "master-hutter",
    masterName: "Marco Hutter",
    masterTitle: "足式機器人與高爆發驅動大師",
    masterSocraticHint: "記住馬達物理的黃金公式：力矩 τ = Kt·I，但發熱功率 P_loss = I²·R 是跟電流「平方」成正比！你剛剛是用峰值力矩當連續力矩操它。",
    masterExplanation: "馬達銅損隨電流平方暴增。設計機器人「心臟」時，必須區分瞬時峰值力矩與連續散熱力矩，並用減速比把高轉速低電流換算成高力矩，同時規劃電池放電倍率與再生制動。",
    lectureTopicId: "math-robotics-dynamics",
    decodesTerms: ["torque-constant", "copper-loss"],
    steps: [
      {
        id: "r03-heat",
        label: "1. 量測相電流與繞組焦耳熱功率 I²R",
        activeNode: "workers",
        socraticQuestion: "當馬達輸出電流變成原本的 2 倍，線圈發熱功率會變成幾倍？",
        output: "$ dyno-probe --motor=knee-BLDC\nI = 38A · R = 0.18Ω -> 銅損高達 260W（超過散熱極限 110W）！",
      },
      {
        id: "r03-ratio",
        label: "2. 改配 9:1 準直驅減速比降低相電流",
        activeNode: "both",
        prereqHint: "請先量測繞組發熱功率定位熱失控根因。",
        socraticQuestion: "透過 9:1 行星減速放大力矩後，產生相同關節力矩所需的電流會怎麼變化？",
        output: "相電流由 38A 降至 14A，繞組發熱驟降 86%（降至 35W），仍保有反向可驅動衝擊吸收能力！",
      },
      {
        id: "r03-regen",
        label: "3. 啟用下坡再生制動回饋電池組",
        activeNode: "control",
        prereqHint: "請先完成減速比與電流最佳化。",
        socraticQuestion: "腿部落地緩衝時馬達被迫反轉，能量可以導向哪裡延長續航？",
        output: "已啟用 FOC 雙向回充，電池續航提升 19%，馬達繞組穩定維持 58°C！",
      },
    ],
  },

  // ============== Bay 3: 關節（行星減速與承重機構）==============
  {
    stageId: "rob-04-joints-gear-load",
    bayId: "bay-r3-joints",
    order: 4,
    title: "04. 關節工坊：行星減速、背隙與力臂承重設計",
    concepts: ["Planetary Gearbox", "Harmonic Drive", "Backlash", "Static Load Torque"],
    juniorName: "林澄",
    juniorCry: "手臂伸直抓 5 公斤重物時，肩關節齒輪發出異音且末端下垂 2 公分，我是不是該把整根手臂加厚成實心鐵棒？",
    masterId: "master-hutter",
    masterName: "Marco Hutter",
    masterTitle: "足式機器人與高爆發驅動大師",
    masterSocraticHint: "千萬別改成實心鐵棒！肩關節要扛的是「負重 + 手臂自身重量」乘上力臂長度；把手臂做太重反而先把自己壓垮。改用中空薄壁管並把重馬達盡量移近軀幹！",
    masterExplanation: "關節設計的核心是「降低遠端慣量（Distal Inertia）」：將馬達集中在肩髖近端，透過連桿／皮帶傳動，並依據工況在行星減速（抗衝擊、可反驅）與諧波減速（零背隙、高剛性）間取捨。",
    lectureTopicId: "math-materials-beam",
    decodesTerms: ["planetary-gear", "distal-inertia"],
    steps: [
      {
        id: "r04-moment",
        label: "1. 計算肩關節總靜態彎矩 τ = m·g·L",
        activeNode: "control",
        socraticQuestion: "手臂長度加倍時，肩關節需要承受的重力矩會如何改變？",
        output: "$ joint-calc --payload=5kg --arm=0.65m\n總力矩需求 54 Nm（其中手臂自重就吃掉 41%！）",
      },
      {
        id: "r04-relocate",
        label: "2. 將肘部馬達移近肩部並採平行連桿傳動",
        activeNode: "both",
        prereqHint: "請先拆解肩關節力矩組成。",
        socraticQuestion: "把沉重的肘部馬達移回肩軸附近，對遠端轉動慣量有什麼好處？",
        output: "遠端轉動慣量下降 52%，肩部峰值需求力矩降至 36 Nm，機構異音消除！",
      },
    ],
  },

  // ============== Bay 4: 行動（材料力學 / 流體力學 / 步態動力學）==============
  {
    stageId: "rob-05-locomotion-materials-fluid",
    bayId: "bay-r4-locomotion",
    order: 5,
    title: "05. 行動力學：材料抗彎截面與流體阻力功率分析",
    concepts: ["Bending Stress My/I", "Hollow Tube Stiffness", "Fluid Drag ½ρv²CdA", "Cubic Power"],
    juniorName: "林澄",
    juniorCry: "4 號測試場要驗收兩件事：輕量化腿管落地不能彎曲斷裂，還有無人巡檢載具提速 2 倍後為何電量掉 8 倍？",
    masterId: "master-tedrake",
    masterName: "Russ Tedrake",
    masterTitle: "機器人控制理論與動力學教授",
    masterSocraticHint: "把兩條物理定律搬上白板就秒懂：材料抗彎看截面慣性矩 I（材料放越外圍越耐彎，所以中空管完勝實心棒）；流體阻力功率是速度的三次方 P ∝ v³！",
    masterExplanation: "實心圓軸中央受力接近零卻徒增重量，中空鋁合金／碳纖管能在減重 50% 下保留近 90% 抗彎剛度；而在空氣或水中高速移動時，阻力與速度平方成正比、功率與速度立方成正比，流線整流罩（降低 Cd）比硬塞更大電池更有效。",
    lectureTopicId: "math-fluid-drag",
    decodesTerms: ["bending-stress", "fluid-drag"],
    steps: [
      {
        id: "r05-beam",
        label: "1. 用空心薄壁碳纖管替換實心鋁棒驗證抗彎安全係數",
        activeNode: "workers",
        socraticQuestion: "相同重量下，空心大直徑管和實心細棒哪一個抗彎截面慣性矩 I 更大？",
        output: "外徑 36mm / 內徑 30mm 空心管：重量減少 48%，最大彎曲應力 σ = My/I 反而下降 61%（安全係數 3.4×）！",
      },
      {
        id: "r05-drag",
        label: "2. 流線外殼將阻力係數 Cd 由 0.82 降至 0.28",
        activeNode: "both",
        prereqHint: "請先完成結構抗彎驗證。",
        socraticQuestion: "當巡航速度提升 2 倍，流體阻力功率 P = ½ρv³CdA 會暴增幾倍？",
        output: "流線整流罩導入完成：相同高速巡航下阻力功率下降 66%，4 號行動測試場全數通過！",
      },
    ],
  },
];

export function getRoboticsMissionsForBay(bayId: string): DataCenterStageMission[] {
  return ROBOTICS_MISSIONS.filter((m) => m.bayId === bayId).sort((a, b) => a.order - b.order);
}

export function getRoboticsMasterNpc(masterId: string): DataCenterNpcSpec {
  return (
    ROBOTICS_NPCS.find((n) => n.id === masterId) ??
    ROBOTICS_NPCS.find((n) => n.role === "master")!
  );
}
