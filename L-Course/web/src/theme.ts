export const darkThemes = {
  shibuya: "澀谷雨夜",
  hacker: "駭客終端",
  amber: "琥珀終端",
  ice: "冰晶藍",
  ultraviolet: "紫外線",
  redalert: "紅色警戒",
  neon: "霓虹夜市",
  hongkong: "香港霓虹",
  synthwave: "落日合成",
  aurora: "極光",
};
export const lightThemes = {
  sakuramatcha: "櫻花抹茶",
  lavender: "薰衣草",
  lemon: "檸檬塔",
  mint: "薄荷",
  blueberry: "藍莓",
  strawberry: "草莓",
  giftbox: "甜點禮盒",
  peachlavender: "蜜桃薰衣草",
  blueberrylemon: "藍莓檸檬",
  caramelpistachio: "焦糖開心果",
};
export const palettes: Record<string, string> = {
  ...darkThemes,
  ...lightThemes,
};
export function readLocal<T>(key: string, fallback: T): T {
  try {
    return (
      JSON.parse(localStorage.getItem("l-course." + key) || "null") ?? fallback
    );
  } catch {
    return fallback;
  }
}
export function writeLocal(key: string, value: unknown) {
  try {
    localStorage.setItem("l-course." + key, JSON.stringify(value));
  } catch {
    /* Storage can be disabled in embedded browsers. */
  }
}
