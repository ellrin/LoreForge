import type { ReactNode } from "react";
import { ArrowLeft, ChevronRight, Radio } from "lucide-react";
import type { ScreenProps } from "../shared";

export const asset = (file: string) =>
  `${import.meta.env.BASE_URL}assets/${file}.webp`;
export function Frame({
  back,
  location,
  children,
  scene = false,
}: {
  back: ScreenProps["back"];
  location: string;
  children: ReactNode;
  scene?: boolean;
}) {
  return (
    <main className={"lf-tools " + (scene ? "tool-scene" : "")}>
      {scene && <img className="tool-city" src={asset("street")} alt="" />}
      <header className="tool-bar">
        <button onClick={back} className="tool-back" aria-label="返回上一頁">
          <ArrowLeft size={18} /> 返回
        </button>
        <span className="tool-bread">
          <img src={import.meta.env.BASE_URL + "logo.svg"} alt="" />
          數位學院 <ChevronRight size={14} /> <b>{location}</b>
        </span>
        <span className="tool-demo">
          <Radio size={15} /> 本機示範
        </span>
      </header>
      {children}
    </main>
  );
}

export function Heading({
  eyebrow,
  title,
  children,
  aside,
}: {
  eyebrow: string;
  title: string;
  children: ReactNode;
  aside?: ReactNode;
}) {
  return (
    <div className="tool-heading">
      <div>
        <div className="tool-kicker">{eyebrow}</div>
        <h1>{title}</h1>
        <p>{children}</p>
      </div>
      {aside}
    </div>
  );
}
