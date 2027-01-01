import { disc } from "./prints";
import { canvasMap, label } from "../materials";

export type Commons = "seminar-salon" | "immersion-street" | "generic-seminar" | "home-base";

const lessons: Record<string, string[]> = {
  "dept-phil": ["倫理思辨　承諾能否破例？", "主張｜應當守信", "理由｜維繫信任", "反例｜緊急救援", "修正｜衡量傷害"],
  "dept-law": ["判例研討　言論自由", "爭點｜限制表意", "目的｜保護名譽", "手段｜有無替代", "衡量｜侵害程度"],
  "home-base": ["我的學習路線", "選定主題", "整理筆記", "同儕討論", "回想與複習"],
  "dept-lang": [
    "街角會話　從點餐到結帳",
    "請給我一杯茶｜お茶をください",
    "內用嗎？｜店内ですか",
    "我要外帶｜持ち帰りで",
    "請結帳｜お会計お願いします",
  ],
};
export function lesson(id: string) {
  const [title, ...items] = lessons[id];
  const home = id === "home-base",
    street = id === "dept-lang",
    law = id === "dept-law";
  return canvasMap(3072, 640, (c) => {
    const ink = home ? "#513829" : "#fff3d7";
    c.fillStyle = home ? "#c49b71" : street ? "#833e32" : law ? "#233955" : "#214742";
    c.fillRect(0, 0, 3072, 640);
    label(c, title, 1536, 122, 130, ink);
    const nodes = items.map((_, i) => [432 + i * 736, home ? 400 + 52 * Math.sin(i * 4) : law && i > 0 ? 466 : 386]);
    c.strokeStyle = home ? "#a03d2c" : "#dfb779";
    c.lineWidth = 12;
    c.beginPath();
    if (law) {
      c.moveTo(432, 386);
      c.lineTo(432, 262);
      c.lineTo(2640, 262);
      for (const [x, y] of nodes.slice(1)) {
        c.moveTo(x, 262);
        c.lineTo(x, y);
      }
    } else if (!street) for (const [x, y] of nodes) c.lineTo(x, y);
    c.stroke();
    items.forEach((item, i) => {
      const [x, y] = nodes[i];
      c.save();
      c.translate(x, y);
      if (home) c.rotate(i % 2 ? 0.05 : -0.06);
      c.fillStyle = home
        ? ["#ffedac", "#cde4d7", "#f7c6ad", "#fff6df"][i]
        : street
          ? "#f6e5c7"
          : i === 2
            ? "#efc6a1"
            : "#e4eadb";
      c.fillRect(-322, -112, 644, 224);
      if (home) {
        c.fillStyle = "#a63828";
        c.beginPath();
        c.arc(0, -92, 14, 0, 7);
        c.fill();
      }
      if (street) {
        const [a, b] = item.split("｜");
        label(c, a, 0, -48, 77, "#64382d");
        label(c, b, 0, 51, 64, "#263c48");
      } else label(c, item, 0, 6, Math.min(100, 592 / item.length), "#19313d");
      c.restore();
    });
  });
}

export function notice(text: string) {
  const lines = text.split("/");
  return canvasMap(960, 600, (c) => {
    c.fillStyle = "#243f42";
    c.fillRect(0, 0, 960, 600);
    c.fillStyle = "#d4ab6d";
    if (lines.length > 1) c.fillRect(58, 188, 844, 5);
    lines.forEach((t, i) =>
      label(
        c,
        t,
        480,
        lines.length === 1 ? 300 : i ? 236 + ((i - 0.5) * 320) / (lines.length - 1) : 104,
        Math.min(834 / t.length, i ? 87 : 116),
        i ? "#eee6cf" : "#ffcf91",
      ),
    );
  });
}

export function panorama(kind: Commons) {
  const garden = kind === "home-base",
    arcade = kind === "seminar-salon",
    street = kind === "immersion-street";
  return canvasMap(3072, 600, (c) => {
    const sky = c.createLinearGradient(0, 0, 0, 470);
    sky.addColorStop(0, garden ? "#95b7c2" : "#8ba3b0");
    sky.addColorStop(1, "#ffe1b4");
    c.fillStyle = sky;
    c.fillRect(0, 0, 3072, 600);
    c.fillStyle = garden ? "#9ead72" : "#cbbdad";
    c.fillRect(0, 408, 3072, 192);
    for (let i = 0; i < 18; i++) {
      const x = i * 182,
        y = 156 + 50 * Math.sin(i * 5);
      c.fillStyle = street ? "#65473b" : "#a49888";
      c.fillRect(x, y, 175, 407 - y);
      for (let j = 0; j < 4; j++) {
        c.fillStyle = street ? "#eac48b" : "#70818a";
        c.fillRect(x + 12 + j * 40, y + 34, 29, 135);
      }
    }
    if (garden) disc(c, 1210, 108, 80, "#ffdfac");
    if (street)
      for (let x = 53; x < 3072; x += 182) {
        c.fillStyle = "#613e32";
        c.fillRect(x - 4, 0, 8, 185);
        disc(c, x, 217, 45, "#d99769");
        disc(c, x, 217, 32, "#f5d294");
      }
    if (!garden && !street)
      for (let i = 0; i < 13; i++) {
        const x = i * 256;
        c.fillStyle = "#ded3bd";
        c.fillRect(x, 65, 256, 54);
        c.fillRect(x, 114, 40, 324);
        c.fillRect(x - 14, 413, 68, 38);
        if (arcade) {
          c.strokeStyle = "#ded3bd";
          c.lineWidth = 45;
          c.beginPath();
          c.arc(x + 148, 222, 119, Math.PI, 2 * Math.PI);
          c.stroke();
        }
      }
    if (!street)
      for (let i = 0; i < 26; i++) {
        const x = (i * 773) % 3072,
          y = 434 + (i % 4) * 18;
        c.fillStyle = "#635547";
        c.fillRect(x - 6, y - 164, 12, 164);
        for (let j = 0; j < 9; j++) {
          c.fillStyle = ["#53725e", "#678364", "#809767"][j % 3];
          c.beginPath();
          c.ellipse(
            x + Math.sin(j * 3) * (arcade ? 10 : 55),
            y - 172 - j * 6,
            arcade ? 28 : 76,
            arcade ? 145 : 73,
            0,
            0,
            7,
          );
          c.fill();
        }
      }
  });
}
