import { campus } from "./campus";
/** 機房與工廠的實戰：看症狀 → 自己選要查什麼 → 判斷原因 → 動手修。選錯會看到那樣做的後果，不扣分。 */
export interface DiagnosisOption { text: string; ok?: boolean; result: string }
export interface Diagnosis {
  /** 想先查什麼；`key` 是真正指出原因的那一項。 */
  checks: Array<{ label: string; output: string; key?: boolean }>;
  causes: DiagnosisOption[];
  fixes: DiagnosisOption[];
}

export const DIAGNOSES: Record<string, Diagnosis> = {
  ...campus.diagnoses,
  "rob-01-brain-rl-jax": {
    checks: [
      { label: "看模擬器的地板設定", key: true, output: "friction: 0.90（固定）\nmotor_latency: 0 ms\npayload: 0 kg\n4096 個環境，全部一樣" },
      { label: "看訓練曲線", output: "獎勵在第 600 回合後持平\n再訓練 3000 回合沒有進步" },
      { label: "量真實地板的摩擦", output: "磁磚乾：0.62   磁磚濕：0.38" },
    ],
    causes: [
      { text: "訓練得不夠久", result: "獎勵早就持平：在那個世界裡，它已經學到頂了。" },
      { text: "只在一種地板上練過，沒看過會滑的", ok: true, result: "對。真實的摩擦是 0.38 到 0.62，模擬裡永遠是 0.90。" },
      { text: "神經網路太小", result: "模擬裡走得很好，表示容量夠用。換大網路只會把同一個世界背得更熟。" },
    ],
    fixes: [
      { text: "把模擬的摩擦改成 0.62", result: "乾磁磚會走了，一灑水又滑倒。還是只學會一種地板。" },
      { text: "摩擦、延遲、負重都隨機化再訓練", ok: true, result: "$ --friction 0.35..1.15 --latency-ms 8..22\n濕磁磚的存活率從 24% 升到 94%。" },
      { text: "直接在真機上從頭訓練", result: "四天後學會站立，摔壞三條腿。" },
    ],
  },
  "rob-02-brain-fuzzy-pid": {
    checks: [
      { label: "看空手和負重的反應", key: true, output: "空手：0.4 秒到位，不震盪\n負重 2 kg：超調 28%，抖 1.5 秒\nKd 固定 = 4" },
      { label: "看感測器雜訊", output: "編碼器雜訊 0.02°，正常" },
      { label: "把 Kd 固定調高試試", output: "Kd = 12：負重不抖了\n空手要 1.6 秒才到位" },
    ],
    causes: [
      { text: "感測器太吵", result: "雜訊很小，而且空手時完全不抖。" },
      { text: "一組固定的增益，顧不了兩種負載", ok: true, result: "對。調給空手就壓不住負重，調給負重就拖慢空手。" },
      { text: "馬達力氣不夠", result: "力氣不夠會到不了目標；這裡是衝過頭。" },
    ],
    fixes: [
      { text: "誤差小於 0.1 就切換到高 Kd", result: "剛好在 0.1 附近時，增益來回跳動，馬達發出喀喀聲。" },
      { text: "依誤差和速度，平滑調整 Kd", ok: true, result: "接近目標又還很快時自動加大阻尼：超調從 28% 降到 2.4%，空手仍是 0.4 秒。" },
      { text: "把 Kp 調低一半", result: "不抖了，但手臂軟綿綿，重物讓它垂下 3 公分。" },
    ],
  },
  "rob-03-heart-motor-energy": {
    checks: [
      { label: "量蹲起時的電流", key: true, output: "I = 38 A   R = 0.18 Ω\nI²R = 260 W   （散熱極限 110 W）" },
      { label: "查力矩規格", output: "峰值 45 Nm（最多 3 秒）\n連續 16 Nm" },
      { label: "量電池電壓", output: "47.8 V，正常" },
    ],
    causes: [
      { text: "電池供電不足", result: "電壓正常。電壓太低會沒力，不會過熱。" },
      { text: "把峰值力矩當成連續力矩在用", ok: true, result: "對。發熱跟電流平方走，三分鐘的 38 A 遠超過散熱能力。" },
      { text: "馬達品質不良", result: "它撐了三分鐘才斷電，表現和規格一致。" },
    ],
    fixes: [
      { text: "把過熱保護關掉", result: "又撐了 40 秒，然後線圈的絕緣漆燒了。" },
      { text: "加 9:1 減速，讓電流降下來", ok: true, result: "38 A → 14 A，發熱從 260 W 降到 35 W，穩定在 58°C。" },
      { text: "換一顆更大的同款馬達", result: "不熱了，但腿重了 1.2 公斤，髖關節開始過熱。" },
    ],
  },
  "rob-04-joints-gear-load": {
    checks: [
      { label: "算肩關節要出多少力矩", key: true, output: "重物 5 kg × 0.65 m → 32 Nm\n手臂自重 → 22 Nm（占 41%）\n合計 54 Nm" },
      { label: "看重量分布", output: "肘部馬達 1.9 kg，離肩軸 0.33 m\n手臂管 1.1 kg" },
      { label: "查減速機背隙", output: "0.1°，換算到末端約 1 mm" },
    ],
    causes: [
      { text: "減速機背隙太大", result: "背隙只解釋得了 1 mm，下垂是 2 公分。" },
      { text: "手臂自己太重，肩膀先被自己拖累", ok: true, result: "對。四成的力矩花在撐自己，尤其是掛在中間的肘部馬達。" },
      { text: "手臂管太細被壓彎", result: "管子的變形不到 2 mm，主要是關節撐不住。" },
    ],
    fixes: [
      { text: "換成實心鋼棒", result: "手臂變成 6 公斤，還沒抓東西，肩關節就到極限了。" },
      { text: "把肘部馬達移到肩膀旁，用連桿傳動", ok: true, result: "遠端慣量降低 52%，肩部只需要 36 Nm，異音消失。" },
      { text: "肩部馬達加大一倍", result: "抬得起來了，但重量往上傳：現在換腰部過載。" },
    ],
  },
  "rob-05-locomotion-materials-fluid": {
    checks: [
      { label: "量兩種速度的耗電", key: true, output: "10 m/s：120 W\n20 m/s：960 W   （8 倍）" },
      { label: "看外形的阻力係數", output: "Cd = 0.82，前方是平的方盒\nA = 0.04 m²" },
      { label: "看腿管的截面", output: "實心鋁棒 Ø26 mm\n中心部分幾乎不受力" },
    ],
    causes: [
      { text: "高速時馬達效率變差", result: "效率會掉一點，但不會剛好是 8 倍。" },
      { text: "克服阻力的功率跟速度三次方走", ok: true, result: "對。2³ = 8，量到的數字完全吻合。" },
      { text: "電池老化", result: "慢速時的續航和新的一樣。" },
    ],
    fixes: [
      { text: "電池加大一倍", result: "重量多了 3 公斤，升力和阻力都變大，續航只多 20%。" },
      { text: "加流線外殼，腿管改成空心", ok: true, result: "Cd 0.82 → 0.28，阻力功率少 66%。\n空心管輕了 48%，最大彎曲應力反而更低。" },
      { text: "把腿管加粗成更大的實心棒", result: "不會彎了，但每一步都要多抬 1.4 公斤。" },
    ],
  },
};
