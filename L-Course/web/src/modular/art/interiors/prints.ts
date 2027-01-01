import { canvasMap, label } from "../materials";

export type Studio = "lecture-hall" | "engineering-lab" | "observation-lab";
const ink = "#243e4a", paper = "#e5e1cf", jade = "#357668", amber = "#e8b571";
type Pen = CanvasRenderingContext2D;
export function line(c: Pen, color: string, width: number, ...points: number[]) {
  c.strokeStyle = color;
  c.lineWidth = width;
  c.beginPath();
  for (let i = 0; i < points.length; i += 2) c.lineTo(points[i], points[i + 1]);
  c.stroke();
}
export function disc(c: Pen, x: number, y: number, r: number, color: string) {
  c.fillStyle = color;
  c.beginPath();
  c.arc(x, y, r, 0, Math.PI * 2);
  c.fill();
}

export function chart(kind: Studio) {
  return canvasMap(3072, 768, c => {
    const lecture = kind === "lecture-hall", shop = kind === "engineering-lab";
    c.fillStyle = lecture ? "#183e39" : shop ? "#18364a" : paper;
    c.fillRect(0, 0, 3072, 768);
    c.lineCap = "round";
    if (lecture) {
      for (const x of [1024, 2048]) line(c, "#867865", 16, x, 0, x, 768);
      ["二分搜尋", "梯度下降", "回授控制"].forEach((title, i) => {
        const x = 512 + 1024 * i;
        label(c, title, x, 104, 90, paper);
        label(c, ["T(n) = T(n/2) + 1", "f(x) = x²　 f′(x) = 2x", "e(t) = r(t) − y(t)"][i], x, 245, 67, "#acd8cb");
        if (!i) {
          for (let j = 0; j < 3; j++) for (let k = 0; k < 8; k++) {
            c.fillStyle = k < 8 / 2 ** j ? amber : "#51716b";
            c.fillRect(157 + k * 90, 345 + j * 68, 82, 55);
          }
        } else if (i === 1) {
          line(c, paper, 5, x - 380, 542, x + 380, 542);
          const pts = [];
          for (let t = -320; t <= 320; t += 4) pts.push(x + t, 537 - t * t / 480);
          line(c, amber, 8, ...pts);
          line(c, "#93cadd", 5, x - 310, 354, x - 25, 562);
          disc(c, x - 175, 473, 14, paper);
        } else {
          line(c, paper, 6, x - 390, 405, x + 380, 405);
          line(c, amber, 6, x + 314, 405, x + 314, 544, x - 310, 544, x - 310, 405);
          for (const s of [-1, 1]) {
            c.fillStyle = "#39605b";
            c.fillRect(x + s * 143 - 120, 345, 240, 120);
            label(c, s < 0 ? "控制器" : "系統", x + s * 143, 407, 53, paper);
          }
        }
        label(c, ["比較次數　O(log n)", "xₖ₊₁ = xₖ − η f′(xₖ)", "u(t) = Kₚ e(t)"][i], x, 662, 66, paper);
      });
    } else if (shop) {
      for (let i = 0; i < 3072; i += 48) line(c, "#345164", 2, i, 0, i, 768);
      for (let i = 0; i < 768; i += 48) line(c, "#345164", 2, 0, i, 3072, i);
      label(c, "齒輪傳動與軸承剖面", 828, 124, 103, paper);
      label(c, "轉速比　n₁ / n₂ = Z₂ / Z₁", 832, 343, 81, amber);
      label(c, "主動輪　16 齒　　　從動輪　24 齒", 828, 548, 67, paper);
      for (const [x, n, color] of [[1824, 16, amber], [2304, 24, "#85c5ca"]] as const) {
        const r = n * 12;
        c.save(); c.translate(x, 376);
        if (n === 24) c.rotate(Math.PI / n);
        for (let i = 0; i < n; i++) {
          c.rotate(Math.PI * 2 / n); c.fillStyle = color; c.fillRect(-18, r - 36, 36, 55);
        }
        disc(c, 0, 0, r - 16, color);
        disc(c, 0, 0, r - 50, ink);
        for (let i = 0; i < 6; i++) {
          c.rotate(Math.PI / 3); line(c, color, 31, 0, 0, 0, r - 43);
        }
        disc(c, 0, 0, 83, color); disc(c, 0, 0, 48, ink);
        c.restore();
      }
      for (const s of [-1, 1]) {
        c.fillStyle = "#91b0bd"; c.fillRect(2680, 376 + s * 98 - 30, 328, 60);
        for (let j = 0; j < 4; j++) disc(c, 2716 + j * 84, 376 + s * 160, 31, paper);
        line(c, amber, 21, 2680, 376 + s * 205, 3008, 376 + s * 205);
      }
      label(c, "軸承", 2844, 676, 56, paper);
    } else {
      label(c, "兒童認知與動作發展", 1536, 106, 94, ink);
      line(c, "#a8bfb4", 7, 340, 524, 2732, 524);
      ["視線追蹤", "伸手抓握", "雙手協調", "堆疊積木"].forEach((title, i) => {
        const x = 384 + i * 768;
        disc(c, x, 524, 15, jade);
        label(c, title, x, 646, 78, ink);
        if (!i) {
          line(c, jade, 9, x - 156, 358, x + 152, 358);
          for (const s of [-1, 1]) { disc(c, x + s * 68, 358, 59, "#f6f2e7"); disc(c, x + s * 68 + 23, 346, 25, ink); }
          disc(c, x + 191, 286, 38, "#ba6948");
        } else if (i < 3) {
          disc(c, x, 328, 84, "#c47755");
          for (const s of i === 1 ? [-1] : [-1, 1]) {
            line(c, jade, 65, x + s * 180, 432, x + s * 92, 372);
            line(c, jade, 30, x + s * 93, 376, x + s * 111, 302, x + s * 86, 273);
            line(c, jade, 26, x + s * 94, 383, x + s * 34, 410);
          }
        } else for (let j = 0; j < 3; j++) for (let k = 0; k <= j; k++) {
          c.fillStyle = [jade, "#bd7355", "#d6a252"][j]; c.fillRect(x + (k - j / 2) * 89 - 42, 209 + j * 89, 84, 84);
        }
      });
    }
  });
}

const texts = {
  "lecture-hall": [["演講系列　從曲線到最佳化", "費馬定理　可微函數的內部極值", "f′(x₀) = 0", "幾何觀點　切線與水平軸平行"], ["本週講座時刻表", "週二　演算法與效率", "週四　曲線與極值", "週五　控制系統導論"]],
  "engineering-lab": [["轉動力學", "力矩　τ = r F sin θ", "角加速度　α = τ / I", "轉動動能　E = I ω² / 2"], ["工坊安全與實作排程", "配戴護目鏡　束好長髮", "停機後再量測", "製圖　→　組裝　→　檢測"]],
  "observation-lab": [["發展評估指標", "注視　持續時間與轉移次數", "抓握　單手與雙手的使用", "協調　積木堆疊與手眼配合"], ["研究倫理與實驗預約", "取得同意　尊重退出意願", "紀錄去識別化", "預約登記　請洽研究助理"]],
};
export function board(kind: Studio, entry = false) {
  return canvasMap(1536, 768, c => {
    c.fillStyle = entry ? ink : paper; c.fillRect(0, 0, 1536, 768);
    line(c, entry ? amber : jade, 6, 88, 212, 1448, 212);
    texts[kind][+entry].forEach((t, i) => label(c, t, 768, i ? 202 + i * 149 : 117, i ? 71 : 91, entry ? paper : ink));
  });
}

export function view(kind: Studio) {
  return canvasMap(2048, 512, c => {
    const sky = c.createLinearGradient(0, 0, 0, 512);
    sky.addColorStop(0, "#83aabe"); sky.addColorStop(.62, "#e6ddbf"); sky.addColorStop(1, "#729779");
    c.fillStyle = sky; c.fillRect(0, 0, 2048, 512);
    for (let j = 0; j < 130; j++) disc(c, j * 149 % 2048, 297 + 39 * Math.sin(j), 49 + j % 39, j % 2 ? "#97ac91" : "#849d89");
    if (kind === "engineering-lab") {
      for (let i = 0; i < 9; i++) {
        const x = i * 242;
        c.fillStyle = "#806e62"; c.fillRect(x, 229, 242, 194);
        c.beginPath(); c.moveTo(x, 230); c.lineTo(x + 241, 139); c.lineTo(x + 241, 230); c.fill();
        for (let j = 0; j < 6; j++) { c.fillStyle = "#526977"; c.fillRect(x + j * 39, 250, 33, 96); }
      }
      for (const x of [210, 978, 1750]) line(c, "#b58850", 22, x, 419, x, 80, x + 480, 80, x + 480, 419);
      line(c, "#695e54", 6, 1188, 80, 1188, 267, 1220, 267);
    } else if (kind === "lecture-hall") {
      for (let i = 0; i < 177; i++)line(c, "#c9b79b", 2, 1024, 335, 630 + i * 4.5, 512);
      for (let j = 7; j >= 0; j--) for (const s of [-1, 1]) {
        const k = 1 / (1 + j * .38), x = 1024 + s * 842 * k, y = 337 - 244 * k;
        line(c, "#706958", 25 * k, x, y, x, 334 + 167 * k);
        for (let i = -5; i <= 5; i++) {
          c.strokeStyle = i % 2 ? "#537b60" : "#648c69"; c.lineWidth = 18 * k; c.beginPath(); c.moveTo(x, y);
          c.quadraticCurveTo(x + i * 29 * k, y - 121 * k, x + i * 44 * k, y + (i * i * 4 - 27) * k); c.stroke();
        }
      }
    } else {
      for (let i = 0; i < 19; i++)line(c, "#766850", 16, i * 121, 418, i * 121 + 39, 20);
      for (let j = 0; j < 420; j++)disc(c, j * 173 % 2048, j % 2 ? 474 + 54 * Math.sin(j) : 81 + 63 * Math.sin(j), 22 + j % 47, ["#648866", "#87a36b", "#aebb79"][j % 3]);
    }
  });
}

export function timeline() {
  return canvasMap(768, 432, c => {
    c.fillStyle = ink; c.fillRect(0, 0, 768, 432);
    ["注視", "伸手", "抓握"].forEach((t, i) => {
      label(c, t, 88, 97 + i * 122, 43, paper);
      for (let j = 0; j < 3; j++) { c.fillStyle = [amber, "#80bab0", "#c58576"][i]; c.fillRect(165 + j * 168 + i * 42, 68 + i * 122, 110 - i * 23, 58); }
    });
    line(c, paper, 4, 438, 18, 438, 414);
  });
}

export function seminar(side: number) {
  return canvasMap(512, 832, c => {
    c.fillStyle = side < 0 ? ink : jade;
    c.fillRect(0, 0, 512, 832);
    label(c, "學術演講", 256, 103, 63, paper);
    label(c, side < 0 ? "曲線與極值" : "收斂與誤差", 256, 712, 65, paper);
    line(c, paper, 4, 54, 580, 456, 580);
    const points = [];
    for (let i = 0; i < 390; i++) {
      const x = i / 390;
      const y = side < 0 ? 526 - 1110 * (x - .5) ** 2 : 558 - 352 * Math.exp(-4 * x);
      points.push(61 + i, y);
    }
    line(c, amber, 11, ...points);
    if (side < 0) line(c, paper, 4, 132, 526, 380, 526);
  });
}
