import {
  ArrowLeft,
  BookOpen,
  Box,
  Check,
  ChevronRight,
  CircuitBoard,
  ClipboardList,
  Cpu,
  GitBranch,
  Layers3,
  Map,
  Radio,
  ScanLine,
  Workflow,
} from "lucide-react";
import type { ReactNode } from "react";
import type { Screen, ScreenProps } from "../shared";

export const routes = [
  ["room", "機房", ScanLine],
  ["console", "操作台", CircuitBoard],
  ["dialogue", "對話", Radio],
  ["inventory", "道具庫", Box],
  ["cabinet", "思維閣", Cpu],
  ["manual", "實戰手冊", BookOpen],
  ["rumor", "傳聞板", Workflow],
  ["quests", "任務", ClipboardList],
] as const;
export function Frame({
  p,
  children,
  world = false,
}: {
  p: ScreenProps;
  children: ReactNode;
  world?: boolean;
}) {
  const r = routes.find((r) => r[0] === p.screen)!;
  return (
    <main
      className={
        "lc-lesson " +
        (world ? "ls-world " : "ls-desk ") +
        (p.light ? "ls-light" : "")
      }
      data-view={p.screen}
    >
      <header className="ls-head">
        <div className="ls-brand">
          <button className="ls-icon" onClick={p.back} aria-label="返回">
            <ArrowLeft />
          </button>
          <Layers3 className="ls-accent" />
          <b>K8s 調度特區</b>
          <i /> <span>{r[1]}</span>
        </div>
        <button className="ls-map" onClick={() => p.go("map")}>
          <Map size={18} /> 城區地圖
        </button>
      </header>
      {children}
      <nav className="ls-nav" aria-label="課程工具">
        {routes.map(([id, label, Icon], i) => (
          <button
            title={label}
            key={id}
            aria-current={p.screen === id ? "page" : undefined}
            className={
              (p.screen === id ? "on " : "") + (i === 3 ? "split" : "")
            }
            onClick={() => p.go(id as Screen)}
          >
            <Icon size={17} />
            <span>{label}</span>
          </button>
        ))}
      </nav>
    </main>
  );
}
export function Heading({
  en,
  title,
  desc,
  aside,
}: {
  en: string;
  title: string;
  desc: string;
  aside?: ReactNode;
}) {
  return (
    <div className="ls-heading">
      <div>
        <div className="ls-eyebrow">
          <i />
          {en}
        </div>
        <h1>{title}</h1>
        <p>{desc}</p>
      </div>
      {aside}
    </div>
  );
}
export function Action({
  children,
  onClick,
  disabled = false,
}: {
  children: ReactNode;
  onClick: () => void;
  disabled?: boolean;
}) {
  return (
    <button disabled={disabled} className="ls-action" onClick={onClick}>
      {children}
      <ChevronRight size={18} />
    </button>
  );
}
export function ItemArt({ i }: { i: number }) {
  return (
    <div
      role="img"
      aria-label={itemNames[i]}
      className="ls-art"
      style={{
        backgroundPosition:
          ((i % 4) * 100) / 3 + "% " + Math.floor(i / 4) * 100 + "%",
      }}
    />
  );
}
export const itemNames = [
  "分層思維晶體",
  "因果連結體",
  "節點巡檢藍圖",
  "機房投影圖",
  "架構輔助晶片",
  "記憶凍結盾",
  "蘇格拉底透鏡",
  "專注沙漏",
];
export function Completion({ done }: { done: boolean }) {
  return done ? <Check size={16} /> : <GitBranch size={16} />;
}
