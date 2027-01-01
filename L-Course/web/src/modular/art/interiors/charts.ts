import { canvasMap, label, topology } from "../materials";
import { lesson } from "./commonsPrints";
import { chart, disc, line } from "./prints";

const ink = "#132e40",
  paper = "#ecede1",
  gold = "#f8c57b",
  mint = "#86d8bc",
  blue = "#8acbee";
type Pen = CanvasRenderingContext2D;
// Diagrammatic axial views, also used at the reading station.
export function slice(c: Pen, x: number, y: number, chest: boolean) {
  c.save();
  c.translate(x, y);
  function oval(x: number, y: number, w: number, h: number, col: string, a = 0) {
    c.beginPath();
    c.ellipse(x, y, w, h, a, 0, 7);
    c.fillStyle = col;
    c.fill();
  }
  oval(0, 0, chest ? 218 : 172, chest ? 159 : 201, "#d2d9df");
  oval(0, 0, chest ? 208 : 158, chest ? 149 : 187, "#737f8a");
  for (const s of [-1, 1]) {
    if (chest) {
      oval(94 * s, -8, 76, 112, "#1a2936", s * 0.27);
      for (let i = -3; i <= 3; i++) line(c, "#8d9aa7", 5, 57 * s, -12, s * (115 + 34 * Math.cos(i)), i * 26);
      for (let i = -2; i <= 2; i++) oval(s * (191 - 14 * i * i), i * 45, 11, 15, paper);
    } else {
      oval(75 * s, 0, 71, 170, "#adb9c3");
      for (let i = -5; i <= 5; i++) oval(s * (118 - i * i * 2.4), i * 28, 33, 7, "#717f89", s * i * 0.16);
      oval(28 * s, 7, 13, 51, "#374858", s * -0.26);
      oval(39 * s, 47, 22, 13, "#374858", s * 0.6);
    }
  }
  if (chest) {
    oval(11, -36, 57, 60, "#aab3bb");
    disc(c, 0, 106, 26, paper);
    disc(c, 0, 106, 12, "#78818d");
  }
  c.restore();
}

export function teachingChart(key: string, id: string) {
  switch (key) {
    case "distributed-dag-topology":
      return topology();
    case "gear-kinematics-cutaway":
      return chart("engineering-lab");
    case "chalkboard-derivation-wall":
      return chart("lecture-hall");
    case "developmental-stages-chart":
      return chart("observation-lab");
    case "study-pinboard-map":
    case "syntax-pragmatics-board":
    case "dialectic-argument-map":
    case "precedent-tree-chart":
      return lesson(id);
  }
  return canvasMap(3072, 672, (c) => {
    const rect = (col: string, x: number, y: number, w: number, h: number) => {
      c.fillStyle = col;
      c.fillRect(x, y, w, h);
    };
    const text = (s: string, x: number, y: number, size = 60, color = paper) => label(c, s, x, y, size, color);
    const stroke = (...p: number[]) => line(c, mint, 9, ...p);
    function plot(x: number, w: number, col: string, f: (t: number) => number) {
      const pts = [];
      for (let i = 0; i <= 160; i++) pts.push(x + (w * i) / 160, f(i / 160));
      line(c, col, 8, ...pts);
    }
    function title(a: string, b: string) {
      text(a, 768, 91, 81);
      text(b, 2304, 91, 81);
    }
    function axes(x: number) {
      line(c, blue, 5, x, 188, x, 524, x + 1180, 524);
    }
    function matrix(items: string[]) {
      items.forEach((s, i) => {
        const x = 1780 + (i % 2) * 530,
          y = 207 + Math.floor(i / 2) * 170;
        rect(i === 1 || i === 2 ? "#235465" : "#27665f", x, y, 516, 155);
        text(s, x + 258, y + 78, 60);
      });
    }
    const palette: Record<string, string> = {
      "dept-chem": "#224443",
      "dept-che": "#183f48",
      "dept-agri": "#254734",
      "dept-ls": "#184338",
      "dept-mse": "#283954",
      "dept-phys": "#151f36",
      "dept-med": "#142637",
      "dept-math": "#25294b",
      "dept-econ": "#46313a",
      "dept-mgmt": "#243644",
      "central-library": "#183636",
      "robotics-foundry": "#3b3735",
    };
    rect(palette[id] ?? ink, 0, 0, 3072, 672);
    line(c, "#486777", 4, 1536, 55, 1536, 621);
    c.lineJoin = "round";
    switch (key) {
      case "truss-stress-diagram":
        title("桁架節點受力", "簡支梁跨中載重・彎矩圖");
        for (let i = 0; i < 4; i++) {
          const x = 168 + i * 300;
          stroke(x, 464, x + 150, 278, x + 300, 464);
        }
        stroke(168, 464, 1368, 464);
        line(c, blue, 8, 318, 278, 1218, 278);
        for (const x of [168, 1368]) text("▲", x, 501);
        text("P ↓", 768, 390, 76, gold);
        text("支承反力　各為 P / 2", 768, 597);
        stroke(1730, 492, 2878, 492);
        line(c, gold, 10, 1730, 492, 2304, 231, 2878, 492);
        text("最大彎矩　M = PL / 4", 2304, 597);
        break;
      case "distillation-flowsheet":
        title("分餾塔・氣液逆流", "物料與能量平衡");
        c.strokeStyle = blue;
        c.lineWidth = 10;
        c.beginPath();
        c.roundRect(530, 172, 312, 394, 83);
        c.stroke();
        for (let i = 0; i < 5; i++) stroke(548, 246 + 58 * i, 821, 246 + 58 * i);
        stroke(154, 373, 530, 373);
        text("進料 F →", 325, 309);
        for (const s of [-1, 1]) {
          const y = 368 + s * 196;
          line(c, gold, 8, 686, y, 1110, y, 1110, y - s * 104, 842, y - s * 104);
          disc(c, 1110, y, 41, gold);
          text(s < 0 ? "冷凝" : "再沸", 1295, y);
        }
        text("塔頂餾出 D　・　塔底排出 B", 2304, 247);
        text("F = D + B", 2304, 393, 92, mint);
        text("熱傳率　Q = UA ΔTₗₘ", 2304, 552, 66, gold);
        break;
      case "phase-diagram-wall":
        title("二元合金・共晶相圖", "晶面繞射峰");
        axes(173);
        stroke(173, 202, 851, 416, 1353, 253);
        line(c, gold, 7, 173, 416, 1353, 416);
        text("液相", 815, 245);
        text("α + β", 783, 473);
        text("溫度 ↑　　　組成 →", 753, 600);
        axes(1720);
        plot(
          1720,
          1180,
          gold,
          (t) =>
            509 - [0.18, 0.42, 0.72, 0.86].reduce((v, p, i) => v + (298 - i * 57) * Math.exp(-6500 * (t - p) ** 2), 0),
        );
        text("2d sin θ = nλ　　　繞射角 2θ →", 2304, 600);
        break;
      case "maxwell-feynman-wall":
        title("馬克士威方程組・真空", "同頻波疊加");
        text("∇ · E = ρ / ε₀　　 ∇ · B = 0", 758, 244, 74, mint);
        text("∇ × E = −∂B / ∂t", 758, 397, 74);
        text("∇ × B = μ₀J + μ₀ε₀ ∂E / ∂t", 758, 550, 74, gold);
        for (const i of [0, 1, 2])
          plot(
            1690,
            1226,
            [mint, blue, gold][i],
            (t) => 377 - 96 * (i === 2 ? Math.sin(t * 21) + Math.sin(t * 21 + 1) : Math.sin(t * 21 + i)),
          );
        text("相位差 Δφ = 1 rad", 2304, 613);
        break;
      case "periodic-orbital-chart":
        title("元素週期表・前三週期", "氫分子軌域");
        ["H      He", "Li Be B C N O F Ne", "Na Mg Al Si P S Cl Ar"].forEach((row, j) => {
          const items = row.split(" ");
          items.forEach((a, i) => {
            if (!a) return;
            const x = 142 + (a === "He" ? 7 : i) * 159;
            rect(i < 2 && a !== "He" ? "#316670" : "#38526a", x, 198 + j * 126, 151, 118);
            text(a, x + 75, 257 + j * 126);
          });
        });
        text("第 1、2 族　　　第 13 至 18 族", 768, 621, 51);
        for (const s of [-1, 1]) {
          const x = 2304 + s * 328;
          disc(c, x - 115, 349, 130, mint);
          disc(c, x + 115, 349, 130, s > 0 ? gold : mint);
          if (s > 0) rect(ink, x - 12, 207, 24, 280);
          for (const t of [-1, 1]) disc(c, x + t * 112, 349, 13, ink);
          text(s < 0 ? "成鍵 σ1s" : "反鍵 σ*1s", x, 580);
        }
        break;
      case "riemann-surface-formulas":
        title("平方根的黎曼曲面", "微積分與線性代數");
        for (let j = 0; j < 15; j++)
          for (const s of [-1, 1]) {
            const r = 40 + j * 32,
              pts = [];
            for (let i = 0; i <= 120; i++) {
              const t = (i * Math.PI) / 60;
              pts.push(768 + r * Math.cos(t), 367 + 95 * s - 30 * t + 95 + r * 0.15 * Math.sin(t));
            }
            line(c, s > 0 ? gold : mint, 4, ...pts);
          }
        text("w² = z", 768, 614);
        text("∫ₐᵇ f′(x) dx = f(b) − f(a)", 2304, 248, 77, mint);
        text("特徵向量　Av = λv", 2304, 399, 76);
        text("det(A − λI) = 0", 2304, 555, 78, gold);
        break;
      case "wafer-lithography-map":
        title("矽晶圓與光罩", "光阻曝光・製程剖面");
        disc(c, 448, 385, 220, blue);
        for (let i = -4; i <= 4; i++)
          for (let j = -4; j <= 4; j++) if (i * i + j * j < 19) rect("#2c5378", 427 + 46 * i, 364 + 46 * j, 42, 42);
        for (let i = 0; i < 6; i++)
          for (let j = 0; j < 5; j++) rect((i + j) % 3 ? mint : ink, 859 + i * 79, 205 + j * 74, 66, 61);
        for (let i = 0; i < 5; i++) {
          rect(paper, 1728 + i * 234, 275, 120, 34);
          text("↓", 1904 + i * 234, 256, 89, gold);
        }
        ["光阻", "氧化層", "矽基板"].forEach((a, i) => {
          rect([gold, blue, mint][i], 1728, 353 + i * 87, 1150, 81);
          text(a, 2304, 393 + i * 87, 53, ink);
        });
        break;
      case "cluster-topology-wall":
        title("葉脊式網路", "GPU 平行運算叢集");
        for (const x of [405, 1131])
          for (let j = 0; j < 4; j++) {
            const u = 216 + j * 368;
            line(c, blue, 7, x, 237, u, 427);
            rect(mint, u - 101, 409, 202, 46);
            rect(gold, x - 127, 209, 254, 57);
          }
        text("脊交換器　→　葉交換器", 768, 577);
        for (let j = 0; j < 4; j++)
          for (let i = 0; i < 8; i++) rect(i % 2 ? blue : mint, 1740 + 143 * i, 188 + 83 * j, 127, 68);
        text("4 節點 × 8 張加速卡", 2304, 589);
        break;
      case "sim2real-kinematics-wall":
        title("四足步態・關節運動學", "模擬到實機・閉迴路");
        rect(blue, 338, 224, 812, 113);
        for (const x of [432, 1030])
          for (const s of [-1, 1]) {
            const u = x + 122 * s;
            stroke(x, 299, u, 420, x + s * 66, 530);
            disc(c, u, 420, 26, gold);
          }
        text("足端速度　v = J(q) q̇", 768, 610);
        text("目標 → 控制器 → 馬達 → 關節", 2304, 254, 65);
        line(c, mint, 9, 2820, 310, 2820, 465, 1830, 465, 1830, 310);
        text("↑", 1830, 330);
        rect(ink, 2054, 401, 500, 126);
        text("感測回授", 2304, 465, 64, gold);
        break;
      case "bode-circuit-schematic":
        title("低通濾波器・波德幅度圖", "電阻電容電路");
        axes(163);
        plot(163, 1180, gold, (t) => 226 + 65 * Math.log10(1 + 10 ** (4 * t - 2)));
        text("增益（分貝）　　對數頻率 →", 760, 609);
        stroke(1720, 260, 1910, 260, 1950, 208, 2020, 312, 2090, 208, 2160, 312, 2230, 208, 2270, 260, 2860, 260);
        stroke(2510, 260, 2510, 365);
        stroke(2390, 365, 2630, 365);
        stroke(2390, 399, 2630, 399);
        stroke(2510, 399, 2510, 498, 1720, 498);
        text("R", 2083, 391);
        text("C", 2720, 381);
        text("截止頻率　f = 1 / (2πRC)", 2304, 601);
        break;
      case "knowledge-index-wall":
        title("館藏分類・中文圖書分類法", "跨領域檢索");
        ["100　哲學類", "300　科學類", "400　應用科學類", "500　社會科學類", "800　語言文學類", "900　藝術類"].forEach(
          (v, i) => text(v, 398 + (i % 2) * 730, 239 + Math.floor(i / 2) * 147, 63, i % 2 ? mint : paper),
        );
        text("主題詞 → 館藏記錄 → 索書號", 2304, 261);
        text("分類號 ＋ 作者號", 2304, 404, 78, gold);
        text("架位 → 原文與參考文獻", 2304, 551);
        break;
      case "dna-pathway-diagram":
        title("DNA 雙螺旋", "細胞訊號傳遞");
        for (let i = 0; i < 40; i++) {
          const y = 153 * Math.cos(i * 0.32);
          line(c, blue, 6, 158 + i * 31, 378 - y, 158 + i * 31, 378 + y);
        }
        for (const s of [-1, 1]) plot(158, 1209, s > 0 ? mint : gold, (t) => 378 + s * 153 * Math.cos(t * 12.48));
        text("鹼基配對　A–T　G–C", 768, 609);
        text("配體 → 受體 → 訊號轉導", 2304, 261, 72, mint);
        text("Ras → Raf → MEK → ERK", 2304, 409, 71, gold);
        text("轉錄因子活化 → 基因表現", 2304, 554);
        break;
      case "anatomical-imaging-wall":
        title("DICOM 軸向切片示意", "流行曲線・依發病日統計");
        slice(c, 439, 361, false);
        slice(c, 1090, 361, true);
        text("腦部", 439, 609);
        text("胸腔", 1090, 609);
        axes(1710);
        [1, 2, 4, 7, 11, 12, 9, 6, 4, 2, 1].forEach((n, i) =>
          rect(i === 5 ? gold : blue, 1731 + i * 104, 518 - n * 27, 98, n * 27),
        );
        text("病例數 ↑　　　　發病日 →", 2304, 605);
        break;
      case "strategy-matrix-board":
        title("營運分析・訂單與產能", "企業策略矩陣");
        axes(166);
        for (let i = 0; i < 10; i++) rect(blue, 202 + i * 114, 421 - i * 19, 75, 101 + i * 19);
        line(c, gold, 10, 172, 294, 1342, 294);
        text("訂單量", 514, 606, 58, blue);
        text("產能上限", 1010, 606, 58, gold);
        matrix(["優勢｜技術", "劣勢｜成本", "機會｜新市場", "威脅｜替代品"]);
        break;
      case "equilibrium-curves-wall":
        title("市場供需均衡", "賽局報酬・囚徒困境");
        axes(175);
        stroke(219, 483, 1317, 215);
        line(c, gold, 10, 219, 215, 1317, 483);
        disc(c, 768, 349, 20, paper);
        text("均衡", 768, 253, 51);
        text("價格 ↑　　需求 ↘　供給 ↗　　數量 →", 769, 604, 52);
        matrix(["3，3", "0，5", "5，0", "1，1"]);
        text("列與欄依序為合作、背叛", 2304, 608, 54);
        break;
      case "ecosystem-sensor-chart":
        title("溫室環境感測", "作物生長曲線");
        axes(170);
        axes(1710);
        for (const s of [-1, 1]) plot(170, 1180, s > 0 ? mint : gold, (t) => 351 + s * 106 * Math.cos(t * 12));
        plot(1710, 1180, mint, (t) => 506 - 290 / (1 + Math.exp(10 - 20 * t)));
        text("氣溫", 568, 606, 58, gold);
        text("相對濕度", 955, 606, 58, mint);
        text("株高 ↑　　　　栽培天數 →", 2304, 606);
        break;
      default:
        throw Error(key);
    }
  });
}
