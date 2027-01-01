import { canvasMap, skybridge } from "../materials";
import { panorama } from "./commonsPrints";
import { view, line, disc } from "./prints";

export function landscape(key: string) {
  switch (key) {
    case "glass-skybridge":
      return skybridge();
    case "foundry-courtyard":
      return view("engineering-lab");
    case "palm-boulevard":
      return view("lecture-hall");
    case "sunlit-garden":
      return view("observation-lab");
    case "warm-campus-lawn":
      return panorama("home-base");
    case "arcade-lantern-lane":
      return panorama("immersion-street");
    case "cypress-cloister":
      return panorama("seminar-salon");
    case "colonnade-plaza":
      return panorama("generic-seminar");
  }
  return canvasMap(2048, 512, (c) => {
    const pale = "#d6d7c9",
      steel = "#688193",
      green = "#79967e",
      sand = "#c8af85",
      blue = "#8da9b6";
    const rect = (color: string, x: number, y: number, w: number, h: number) => {
      c.fillStyle = color;
      c.fillRect(x, y, w, h);
    };
    const sky = c.createLinearGradient(0, 0, 0, 512);
    sky.addColorStop(0, "#80a4c1");
    sky.addColorStop(0.73, "#e9e4cb");
    sky.addColorStop(1, blue);
    c.fillStyle = sky;
    c.fillRect(0, 0, 2048, 512);
    rect("#adb6aa", 0, 377, 2048, 135);
    for (let i = 0; i < 70; i++) disc(c, (i * 131) % 2048, 353 + 20 * Math.cos(i), 44 + (i % 29), "#94a89a");
    for (let j = -6; j <= 6; j++) line(c, pale, 3, 1024 + j * 50, 377, 1024 + j * 220, 512);
    const farm = key === "experimental-farm";
    switch (key) {
      case "bridge-truss-yard":
      case "gantry-skyline":
        const bridge = key === "bridge-truss-yard",
          y = bridge ? 186 : 66;
        for (let x = 0; x < 2048; x += 400) {
          rect(bridge ? steel : sand, x, y, 26, 250);
          if (!bridge) {
            rect(sand, x + 372, y, 28, 343);
            line(c, steel, 6, x + 212, y, x + 212, 258, x + 236, 258);
          }
        }
        for (const h of [y, y + 92]) rect(steel, 0, h, 2048, 16);
        for (let x = 0; x < 2048; x += 100) line(c, steel, 11, x, y + 94, x + 50, y, x + 100, y + 94);
        break;
      case "piping-terrace":
        for (let i = 0; i < 12; i++) {
          const x = i * 185;
          for (const w of [40, 24, 6])
            line(
              c,
              w === 40 ? steel : w === 24 ? blue : pale,
              w,
              x,
              420,
              x,
              96 + (i % 3) * 60,
              x + 106,
              96 + (i % 3) * 60,
              x + 106,
              340,
            );
          rect(steel, x - 28, 272, 56, 14);
        }
        break;
      case "observatory-sky":
        for (const x of [410, 1110, 1770]) {
          disc(c, x, 290, 167, pale);
          rect(steel, x - 180, 289, 360, 122);
          line(c, blue, 32, x, 290, x, 123);
          line(c, steel, 34, x, 219, x + 160, 76);
        }
        break;
      case "bamboo-courtyard":
      case "botanical-east":
      case "south-promenade":
      case "royal-palm-axis":
        const palm = key === "royal-palm-axis",
          bamboo = key === "bamboo-courtyard";
        if (palm) {
          rect(pale, 916, 210, 216, 148);
          disc(c, 1024, 214, 74, sand);
        }
        for (let i = bamboo ? 44 : 12; i >= 0; i--)
          for (const s of [-1, 1]) {
            const k = 1 / (1 + i * 0.24),
              x = 1024 + s * (bamboo ? i * 24 : palm ? k * 905 : 140 + k * 750),
              h = bamboo ? -5 : 300 - 206 * k;
            line(c, "#897e65", bamboo ? 10 : 22 * k, x, 370 + 140 * k, x, h);
            for (let n = -5; n <= 5; n++) {
              if (bamboo) line(c, green, 10, x, 200 + n * 42, x + 62 * Math.sin(n + i), 161 + n * 42);
              else if (palm) {
                c.lineWidth = 17 * k;
                c.strokeStyle = green;
                c.beginPath();
                c.moveTo(x, h);
                c.quadraticCurveTo(x + n * 38 * k, h - 101 * k, x + n * 49 * k, h + (n * n * 5 - 42) * k);
                c.stroke();
              } else disc(c, x + n * 23 * k, h + 50 * Math.cos(n) * k, 88 * k, n % 2 ? green : "#93a773");
            }
          }
        if (key === "botanical-east")
          for (let i = 0; i < 260; i++)
            disc(c, (i * 189) % 2048, 425 + 64 * Math.sin(i), 12 + (i % 25), [green, sand, "#b98e83"][i % 3]);
        break;
      case "greenhouse-court":
      case "experimental-farm":
        for (let x = 0; x < 2048; x += 320) {
          const base = farm ? 275 : 176;
          rect("#95bcbc", x, base, 320, 378 - base);
          line(c, pale, 10, x, 378, x, base, x + 160, base - 95, x + 320, base, x + 320, 378);
          for (let j = 0; j < 8; j++) rect(pale, x + j * 40, base, 5, 378 - base);
        }
        if (farm)
          for (let i = -14; i < 15; i++)
            line(c, i % 2 ? green : "#99b36c", 66, 1024 + i * 73, 375, 1024 + i * 173, 535);
        break;
      case "antenna-terrace":
        for (let x = 128; x < 2100; x += 340) {
          line(c, steel, 12, x, 396, x, 92);
          for (let i = -3; i <= 3; i++) line(c, steel, 8, x - 68 + i * 19, 113 + i * 9, x + 68 + i * 19, 113 + i * 9);
          c.beginPath();
          c.arc(x, 201, 88, 0.52, 3.66);
          c.fillStyle = pale;
          c.fill();
          line(c, steel, 6, x, 251, x + 80, 136);
        }
        break;
      default:
        const clean = key === "cleanroom-atrium",
          slats = key === "cooling-louvers",
          clinic = key === "clinical-courtyard",
          plaza = key === "clean-plaza";
        for (let i = 0; i < 9; i++) {
          const x = i * 242,
            y = plaza ? 206 + (i % 3) * 44 : clinic ? 122 : 36 + (i % 3) * 28;
          rect(slats ? steel : pale, x, y, 236, 380 - y);
          if (slats) for (let j = y + 18; j < 380; j += 21) rect(blue, x, j, 236, 10);
          else
            for (let j = y + 17; j < 350; j += 78)
              for (let n = 0; n < 4; n++)
                rect(clean ? "#e8cd8c" : clinic ? "#a9c6c6" : blue, x + 9 + n * 56, j, 52, plaza ? 31 : 64);
          if (clinic && i % 3 === 1) {
            rect(green, x + 92, y - 58, 48, 48);
            rect(pale, x + 110, y - 51, 12, 34);
            rect(pale, x + 99, y - 40, 34, 12);
          }
        }
    }
    rect("#b5c4c938", 0, 0, 2048, 512);
  });
}
