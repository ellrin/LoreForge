import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import {
  AudioLines,
  Backpack,
  BookOpen,
  ChevronsRight,
  ClipboardList,
  Dice5,
  Footprints,
  Map as MapIcon,
  Radio,
  Volume2,
  VolumeX,
} from "lucide-react";
import Status from "./Status";
import type { ScreenProps } from "./shared";
const Roam = lazy(() => import("./Roam"));
const dock = [
  ["map", "地圖", MapIcon],
  ["quests", "任務", ClipboardList],
  ["inventory", "背包", Backpack],
  ["manual", "手冊", BookOpen],
] as const;
function TowerMark() {
  return (
    <svg
      viewBox="0 0 72 72"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M36 4 65 20 36 36 7 20Z M7 33l29 16 29-16M7 46l29 16 29-16M36 36v26" />
      <path d="M7 20v26m58 0V20M20 27v26m32 0V27" opacity=".5" />
      <path d="m36 14 11 6-11 6-11-6Z" fill="currentColor" />
    </svg>
  );
}
export default function Street({
  go,
  progress,
  light,
  preferences,
}: ScreenProps & { preferences: () => void }) {
  const [roam, setRoam] = useState(false),
    [failed, setFailed] = useState(false),
    [near, setNear] = useState(false);
  const [radio, setRadio] = useState(false),
    [speech, setSpeech] = useState(false);
  const radioMessage = progress.passed
    ? "調度塔已恢復供電。可以前往背包查看藍圖。"
    : "塔內機房已開放。請先檢查中樞，再沿走道查看工作機架。";
  const [destination, setDestination] = useState<{
    x: number;
    z: number;
  } | null>(null);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const enter = useCallback(() => go("room"), [go]);
  const fallback = useCallback(() => {
    setRoam(false);
    setFailed(true);
  }, []);
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (
        document.querySelector("dialog[open]") ||
        e.altKey ||
        e.ctrlKey ||
        e.metaKey
      )
        return;
      const k = e.key.toLowerCase();
      if (k === "e" && (!roam || near)) {
        e.preventDefault();
        enter();
        return;
      }
      if (
        roam ||
        ![
          "w",
          "a",
          "s",
          "d",
          "arrowup",
          "arrowdown",
          "arrowright",
          "arrowleft",
        ].includes(k)
      )
        return;
      e.preventDefault();
      if (!failed) {
        const x =
          Number(k === "d" || k === "arrowright") -
          Number(k === "a" || k === "arrowleft");
        const z =
          Number(k === "s" || k === "arrowdown") -
          Number(k === "w" || k === "arrowup");
        setDestination({ x, z: 12 + z });
        setRoam(true);
        return;
      }
      setOffset((p) => ({
        x: Math.max(
          -12,
          Math.min(
            12,
            p.x +
              (["d", "arrowright"].includes(k)
                ? 1
                : ["a", "arrowleft"].includes(k)
                  ? -1
                  : 0),
          ),
        ),
        y: Math.max(
          -8,
          Math.min(
            8,
            p.y +
              (["w", "arrowup"].includes(k)
                ? 1
                : ["s", "arrowdown"].includes(k)
                  ? -1
                  : 0),
          ),
        ),
      }));
    }
    addEventListener("keydown", key);
    return () => removeEventListener("keydown", key);
  }, [enter, roam, near, failed]);
  useEffect(
    () => () => {
      if ("speechSynthesis" in window) window.speechSynthesis.cancel();
    },
    [],
  );
  function broadcast() {
    if (!("speechSynthesis" in window)) return;
    if (speech) {
      window.speechSynthesis.cancel();
      setSpeech(false);
      return;
    }
    const text = new SpeechSynthesisUtterance(radioMessage);
    text.lang = "zh-TW";
    text.onend = text.onerror = () => setSpeech(false);
    setSpeech(true);
    window.speechSynthesis.speak(text);
  }
  return (
    <div className={"lc-stage " + (roam ? "lc-roaming" : "")}>
      <div
        className="lc-streetimage"
        style={{
          transform:
            offset.x || offset.y
              ? "scale(1.1) translate(" +
                -offset.x * 0.35 +
                "%, " +
                offset.y * 0.3 +
                "%)"
              : undefined,
        }}
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          if (!failed) {
            const x = (e.clientX - r.left) / r.width;
            const y = (e.clientY - r.top) / r.height;
            setDestination({
              x: (x - 0.5) * 9.6,
              z: Math.max(-15, Math.min(22, (y - 0.52) * 68 - 15)),
            });
            setRoam(true);
            return;
          }
          setOffset({
            x: (e.clientX / r.width - 0.5) * 22,
            y: (0.5 - e.clientY / r.height) * 16,
          });
        }}
      />
      {roam && (
        <Suspense
          fallback={<div className="lc-roamload lc-glass">載入街區…</div>}
        >
          <Roam
            destination={destination}
            light={light}
            onUnavailable={fallback}
            onNear={setNear}
          />
        </Suspense>
      )}
      {!roam && (
        <>
          <div className="lc-sign">
            <TowerMark />
            <b>調度塔</b>
          </div>
          <button
            className="lc-door"
            onClick={enter}
            aria-label="調度塔機房大門"
          />
        </>
      )}
      <div className="lc-placeblock">
        <button onClick={() => go("district")} className="lc-place lc-glass">
          <img src="./logo.svg" alt="" />
          <b>K8s 調度特區</b>
          <i />
          <Dice5 aria-label="剩餘精力骰" />
          {3 - [0, 1, 2].filter((i) => progress["focus" + i]).length}
        </button>
        <button
          className="lc-goal"
          data-complete={!!progress.passed}
          onClick={() => go("quests")}
        >
          <small>主線 · 第 01 關{progress.passed ? " · 已通關" : ""}</small>
          <b>認識中樞與工作機</b>
        </button>
      </div>
      <Status preferences={preferences} go={go} progress={progress} />
      {(!roam || near) && (
        <div className="lc-entry">
          {!roam && (
            <svg
              viewBox="0 0 220 36"
              aria-hidden="true"
              fill="none"
              stroke="var(--accent)"
            >
              <ellipse cx="110" cy="18" rx="107" ry="12" opacity=".8" />
              <ellipse
                cx="110"
                cy="18"
                rx="96"
                ry="9"
                fill="var(--accent-soft)"
                stroke="none"
              />
              <path d="m97 4 13 8 13-8m-26 10 13 8 13-8" strokeWidth="4" />
            </svg>
          )}
          <button className="lc-action" onClick={enter}>
            <kbd>E</kbd>進入機房
            <ChevronsRight />
          </button>
        </div>
      )}
      <button
        className="lc-walk lc-glass"
        onClick={() => {
          setOffset({ x: 0, y: 0 });
          setDestination(null);
          setRoam(!roam);
          setFailed(false);
        }}
      >
        <Footprints />
        {roam ? "返回塔前" : failed ? "重試 3D 漫步" : "街區漫步"}
      </button>
      {roam && (
        <div className="lc-guide lc-glass">
          WASD 移動 · 點地前往 · 靠近塔門按 E
        </div>
      )}
      {failed && (
        <div className="lc-guide lc-glass" role="status">
          平面街景 · 點地面移動視角
        </div>
      )}
      <nav className="lc-dock lc-glass" aria-label="街區工具">
        {dock.map(([s, title, Icon]) => (
          <button key={s} onClick={() => go(s)}>
            <Icon />
            {title}
          </button>
        ))}
      </nav>
      <div className="lc-radiobox">
        {radio && (
          <section className="lc-broadcast lc-glass">
            <small className="lc-kicker">學院電台</small>
            <p>{radioMessage}</p>
            {"speechSynthesis" in window && (
              <button onClick={broadcast}>
                {speech ? <VolumeX /> : <Volume2 />}
                {speech ? "停止朗讀" : "朗讀播報"}
              </button>
            )}
          </section>
        )}
        <button
          aria-expanded={radio}
          className="lc-radio lc-glass"
          onClick={() => {
            setRadio(!radio);
            if (speech) {
              window.speechSynthesis.cancel();
              setSpeech(false);
            }
          }}
        >
          <AudioLines /> 學院電台 <i />
          {radio ? <Radio /> : <VolumeX />}
        </button>
      </div>
    </div>
  );
}
