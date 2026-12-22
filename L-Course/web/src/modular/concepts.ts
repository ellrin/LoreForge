import { campus } from "./campus";
import type { DocSeminarLesson } from "./lectureSeminars";

export type QuestionKind = "what" | "relation" | "apply";
export interface ConceptQuestion { kind: QuestionKind; question: string; answer: string }
export interface ConceptCard {
  term: string;
  summary: string;
  questions: ConceptQuestion[];
  source: string;
  buildingId: string;
}

type QA = [question: string, answer: string];
/** 名稱、一句話、三種問法：它是什麼 / 和誰有關 / 換個情境會怎樣。 */
export type Def = [term: string, summary: string, what: QA, relation: QA, apply: QA];

/** What finishing a stage or a lecture teaches. The review asks these back when L-Brain says they are due. */
const TAUGHT: Record<string, Def[]> = {
  ...campus.taught,
  "rob-01-brain-rl-jax": [
    ["Domain Randomization", "訓練時故意讓模擬世界每次都不一樣，逼策略學會適應。",
      ["為什麼模擬器裡走得很順，上真機卻打滑？", "模擬的摩擦、延遲、重量都是固定的理想值；策略只學會了那一個世界，真實地板落在它沒見過的範圍。"],
      ["它和「建一個更準的模擬器」，解決的是同一個問題嗎？", "是同一個落差（sim-to-real gap），做法相反：一個把模型弄準，一個讓策略對不準也不在意。兩者常一起用。"],
      ["把摩擦係數的範圍隨機到極端大，一定更好嗎？", "不一定。範圍太寬會讓策略過度保守，走得慢又費力；範圍應該涵蓋真實可能的變化，並用真機資料修正。"]],
  ],
  "rob-02-brain-fuzzy-pid": [
    ["模糊控制", "用「有點大、差不多」這種平滑的程度來調整增益，取代硬門檻。",
      ["隸屬函數為什麼要互相重疊？", "讓一個輸入同時屬於相鄰兩類、各占一部分，輸出才會連續變化，不會在門檻上突然跳動。"],
      ["模糊規則和 PID 是二選一嗎？", "不是。常見做法是讓模糊規則依誤差和誤差變化率即時調整 PID 的 Kp、Kd。"],
      ["手臂快到目標、速度卻還很快，規則該把 Kd 調高還是調低？", "調高，加大煞車。誤差大、速度慢的時候才把阻尼放低讓它加速。"]],
  ],
  "rob-03-heart-motor-energy": [
    ["銅損 I²R", "馬達線圈的發熱和電流平方成正比。",
      ["電流變成 2 倍，線圈發熱變成幾倍？", "4 倍，因為 P = I²R。"],
      ["減速比和銅損有什麼關係？", "同樣的關節力矩，減速比越大，馬達需要的力矩越小，電流跟著變小，發熱以平方下降；代價是反射慣量變大、速度變低。"],
      ["規格寫峰值 45 Nm，讓它一直出 40 Nm 可以嗎？", "通常不行。峰值只撐得了幾秒，長時間輸出要看連續力矩，那是由散熱決定的。"]],
  ],
  "rob-04-joints-gear-load": [
    ["遠端慣量", "放在肢體末端的重量，轉動起來特別吃力。",
      ["為什麼要把肘部馬達搬到肩膀附近？", "轉動慣量和距離平方成正比，重量離轉軸越近，肩關節加速和支撐所需的力矩越小。"],
      ["行星減速和諧波減速各換到了什麼？", "諧波幾乎沒有背隙、精度高，但怕衝擊；行星耐衝擊、容易反向驅動，但有背隙。腿常用行星，精密手臂常用諧波。"],
      ["把手臂改成實心鋼棒來減少下垂，會怎樣？", "剛度提高，但自重增加更多，肩關節要先花力矩撐住手臂自己，能抬的重量反而變少。"]],
  ],
  "rob-05-locomotion-materials-fluid": [
    ["截面慣性矩", "材料離中心越遠，越能抵抗彎曲。",
      ["同樣重量，空心管為什麼比實心棒耐彎？", "彎曲時中心幾乎不受力，把材料移到外圍能大幅提高截面慣性矩 I，應力 σ = My/I 就下降。"],
      ["截面慣性矩和轉動慣量是同一件事嗎？", "不是。前者描述截面抗彎，單位是長度的四次方；後者描述質量抵抗轉動，單位是質量乘長度平方。"],
      ["管壁一直做薄、外徑一直加大，會一直變好嗎？", "不會。壁太薄會先局部挫曲（凹陷），那時抗彎公式就不適用了。"]],
    ["阻力功率 v³", "速度變兩倍，克服流體阻力的功率要八倍。",
      ["為什麼功率是速度的三次方，而不是平方？", "阻力和 v² 成正比，功率等於力乘速度，所以再多一個 v。"],
      ["降低阻力係數 Cd 和加大電池，哪個比較治本？", "降低 Cd 直接減少每一秒的耗能；加大電池增加重量，速度越高越得不償失。"],
      ["同一段路用兩倍速度飛完，只看阻力，總能量變成幾倍？", "4 倍。功率 8 倍，但時間只有一半。"]],
  ],
  // ── 講堂 ──
  "doc-paper-robotics-control-survey": [
    ["ZMP", "讓地面反力的作用點留在腳掌範圍內，機器人就不會翻。",
      ["ZMP 步行為什麼總是彎著膝蓋慢慢走？", "它假設腳掌平貼地面、重心高度固定，才能把動力學化簡成線性倒單擺，因此不能騰空，也不敢大動作。"],
      ["從 ZMP 到 MPC，最大的改變是什麼？", "從「事先規劃好、每一刻都要穩」變成「每一刻重新預測未來一小段，允許暫時不穩」，因此能跑跳、被推也能救回來。"],
      ["機器人單腳跳起、雙腳都離地時，還能用 ZMP 判斷穩定嗎？", "不能。沒有接觸就沒有支撐範圍，ZMP 沒有定義。"]],
    ["MPC 與 RL 的取捨", "MPC 靠模型即時求解，RL 把計算搬到訓練時。",
      ["MPC 每一次控制迴圈在做什麼？", "用動力學模型預測未來一小段時間，解出滿足摩擦等限制的最佳接觸力，只執行第一步，然後重來。"],
      ["RL 策略接手步態之後，為什麼底層還留著 1 kHz 的 PD？", "策略大約每 20 毫秒才更新一次目標；中間的衝擊和誤差要靠高頻 PD 即時吸收。"],
      ["任務需要保證「絕不超過某個接觸力」，你會先考慮哪一種？", "MPC，因為限制可以直接寫進最佳化問題；RL 只能用獎勵鼓勵，沒有保證，除非外加安全層。"]],
  ],
  "math-robotics-pid": [
    ["微分阻尼 Kd", "出力和速度方向相反，在到達目標前先煞車。",
      ["只加大 Kp 為什麼會來回震盪？", "Kp 像彈簧，到達目標時關節還帶著速度，沒有東西把動能吃掉，就會衝過頭再被拉回來。"],
      ["Kp、Ki、Kd 各自看誤差的哪一面？", "Kp 看現在的誤差，Ki 看累積下來的誤差，Kd 看誤差變化得多快。"],
      ["感測器雜訊很大時，把 Kd 調得很高會怎樣？", "微分會放大高頻雜訊，馬達抖動發燙。要先濾波，或改用速度估測。"]],
  ],
  "math-robotics-fuzzy": [
    ["解模糊化", "把多條模糊規則的結論合成一個實際的輸出。",
      ["重心法怎麼得到最後的輸出？", "把各規則輸出的集合依成立程度截切後合併，取整塊面積的重心。"],
      ["為什麼輸出會是平滑的？", "輸入改變時各規則的成立程度是漸變的，重心也跟著慢慢移動，不會跳。"],
      ["規則越多越好嗎？", "不是。輸入一多，規則數會相乘暴增，也很難檢查互相矛盾；通常只留兩三個輸入。"]],
  ],
  "math-robotics-dynamics": [
    ["重力前饋 g(q)", "先算出撐住自己需要的力矩，直接加上去。",
      ["有了 PID，為什麼還要重力前饋？", "PID 要先有誤差才會出力；前饋不必等手臂下垂就先抵銷重力，回授只需處理剩下的小誤差。"],
      ["前饋和積分項都能消除靜態下垂，差在哪裡？", "積分要時間累積，換姿勢又要重來；前饋依當下姿勢立刻算出，但要有準確的模型。"],
      ["手上多了一個模型不知道的 2 公斤重物，前饋還夠嗎？", "不夠，差額會變成穩態誤差，要靠小幅積分補上，或重新估計負載。"]],
  ],
  "math-k8s-hpa": [
    ["HPA 擴容公式", "副本數 = ⌈目前副本數 × 目前用量 ÷ 目標用量⌉。",
      ["4 個副本、CPU 用量 90%、目標 60%，HPA 會擴到幾個？", "⌈4 × 90 ÷ 60⌉ = 6 個。"],
      ["為什麼無條件進位，不四捨五入？", "少算一個副本會讓每個都超過目標用量；寧可多一點餘裕。"],
      ["沒有設定 requests 的 Deployment，可以用 CPU 百分比做 HPA 嗎？", "不行。百分比是相對於 requests 算出來的，沒有分母就算不出來。"]],
  ],
  "math-llm-attention": [
    ["縮放點積注意力", "用 Q 和 K 的相似度決定要從哪些 V 拿多少資訊。",
      ["為什麼要除以 √d_k？", "維度越高，點積的數值散得越開，softmax 會變得只選一個，梯度幾乎消失；除以 √d_k 把尺度拉回來。"],
      ["它取代了 RNN 的哪個弱點？", "RNN 要一步一步傳，遠處的資訊會淡掉，也不能平行；注意力讓每個位置直接看到所有位置。"],
      ["序列長度變成兩倍，注意力矩陣的大小變成幾倍？", "4 倍，因為每個位置都要和每個位置比對。這就是長上下文昂貴的原因。"]],
  ],
  "math-focal-loss": [
    ["Focal Loss", "把已經有把握的樣本權重壓低，讓訓練專心在難的樣本。",
      ["(1 − p_t)^γ 這一項做了什麼？", "模型越有把握（p_t 接近 1），這一項越接近 0，那個樣本的損失就幾乎不算。"],
      ["它和「給少數類別加權重」解決的是同一件事嗎？", "不完全是。類別權重處理數量不平衡；Focal Loss 處理難易不平衡，兩者常一起用。"],
      ["標註有很多錯誤時，把 γ 調大可能有什麼副作用？", "標錯的樣本永遠「很難」，會得到最大的注意力，模型反而去學錯的標籤。"]],
  ],
  "math-materials-beam": [
    ["彎曲應力 σ = My/I", "離中心軸越遠，受的拉壓越大。",
      ["梁彎曲時，哪裡的應力最大、哪裡是零？", "最外側最大，中性軸上是零。"],
      ["外徑加倍的實心圓棒，抗彎的 I 變成幾倍？", "16 倍，因為 I 和直徑四次方成正比；重量只變 4 倍。"],
      ["腿管最常在哪裡斷？你會怎麼加強？", "通常在彎矩最大又有開孔或轉角的地方，因為應力集中；加大圓角、把孔移到中性軸附近，比整根加厚有效。"]],
  ],
  "math-fluid-drag": [
    ["流體阻力", "阻力和速度平方、迎風面積、阻力係數成正比。",
      ["½ρv²C_dA 裡，設計者最能改變的是哪兩項？", "外形決定的 C_d 和迎風面積 A；空氣密度改不了，速度是任務要求。"],
      ["阻力和功率差在哪裡？", "阻力是力，和 v² 成正比；克服它要的功率再乘一次速度，和 v³ 成正比。"],
      ["在水裡和空氣中用同樣速度前進，阻力差多少量級？", "約 800 倍，因為水的密度大約是空氣的 800 倍。所以水下載具都很慢、很流線。"]],
  ],
};

/** 講堂的同一堂課有幾個代號。 */
export function lectureKey(id: string): string {
  if (id === "math-transformer-attention") return "math-llm-attention";
  if (/^(doc|flow)-k8s-(01|control)/.test(id)) return "doc-k8s-01";
  if (/^doc-kr-01/.test(id)) return "doc-kr-01";
  return id;
}

export function conceptsOf(id: string, buildingId: string, kind: "lecture" | "stage"): ConceptCard[] {
  const source = kind === "lecture" ? `lore-crs://lecture/${encodeURIComponent(id)}` : "";
  return (TAUGHT[kind === "lecture" ? lectureKey(id) : id] ?? []).map(([term, summary, what, relation, apply]) => ({
    term, summary, source, buildingId,
    questions: ([["what", what], ["relation", relation], ["apply", apply]] as const)
      .map(([k, [question, answer]]) => ({ kind: k, question, answer })),
  }));
}

/** A document lecture without its own cards: its quiz is what comes back for review. */
export function conceptsOfLesson(lesson: DocSeminarLesson, buildingId: string): ConceptCard[] {
  const own = conceptsOf(lesson.id, buildingId, "lecture");
  if (own.length > 0) return own;
  const kinds: QuestionKind[] = ["what", "relation", "apply"];
  const questions = lesson.quizzes.slice(0, 3).map((q, i) => ({
    kind: kinds[i], question: q.question, answer: `${q.options[q.answer] ?? ""}。${q.explanation}`,
  }));
  if (questions.length === 0) return [];
  return [{ term: lesson.title, summary: lesson.summary, questions, buildingId, source: `lore-crs://lecture/${encodeURIComponent(lesson.id)}` }];
}
