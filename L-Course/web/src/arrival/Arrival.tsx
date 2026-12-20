import { useEffect, useRef, useState } from "react";
import {
  AudioLines,
  Backpack,
  Bell,
  BookOpen,
  Clock3,
  Dice3,
  Map,
  MapPin,
  MessageSquareMore,
  Mouse,
  NotebookText,
  Settings2,
  UserRoundPen,
  Volume2,
  VolumeX,
  X,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { readLocal, writeLocal } from "../theme";
import Walk from "./Walk";
import { loadCast, type Cast, type Look } from "./cast";
import "./arrival.css";

const options = [
  ["map", "地圖", Map],
  ["quests", "日誌", NotebookText],
  ["inventory", "背包", Backpack],
  ["manual", "手冊", BookOpen],
] as const;
const roles = ["我的角色", "同行者"];
const storageKeys = ["street.player", "street.companion"];
const broadcast = "調度塔正在巡檢。機房左手邊的機櫃又發出警報了。";
type Company = { cast: Cast; looks: [Look, Look] };

function Time() {
  const [now, setNow] = useState(new Date());
  useEffect(() => {
    const id = window.setInterval(() => setNow(new Date()), 15000);
    return () => clearInterval(id);
  }, []);
  return (
    <time>
      {now.toLocaleTimeString("zh-TW", {
        hour: "2-digit",
        minute: "2-digit",
        hourCycle: "h23",
      })}
    </time>
  );
}
function Fitting({
  company,
  close,
  apply,
}: {
  company: Company;
  close: () => void;
  apply: (i: number, look: Look, finish: boolean) => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [index, select] = useState(0);
  const drafts = useRef<Array<Look | undefined>>([]);
  const Editor = company.cast.Editor!;
  useEffect(() => {
    const node = ref.current!;
    node.showModal();
    return () => node.close();
  }, []);
  return (
    <dialog
      className="fitting"
      ref={ref}
      onCancel={close}
      aria-label="角色外觀"
    >
      <div className="fitting-bar">
        {roles.map((role, i) => (
          <button
            type="button"
            key={role}
            aria-pressed={i === index}
            onClick={() => select(i)}
          >
            {role}
          </button>
        ))}
        <button type="button" aria-label="關閉角色外觀" onClick={close}>
          <X />
        </button>
      </div>
      <Editor
        key={index}
        look={company.looks[index]}
        characterName={roles[index]}
        draft={drafts.current[index]}
        onDraft={(v) => {
          drafts.current[index] = v;
        }}
        save={(value) => {
          drafts.current[index] = undefined;
          const other = 1 - index,
            next = drafts.current[other];
          const changed =
            !!next &&
            Object.keys({ ...next, ...company.looks[other] }).some(
              (k) => next[k] !== company.looks[other][k],
            );
          apply(index, value, !changed);
          if (changed) select(other);
        }}
      />
    </dialog>
  );
}

export default function Arrival({
  progress,
  preferences,
  go,
  blocked,
}: ScreenProps & { preferences: () => void; blocked?: boolean }) {
  const [company, setCompany] = useState<Company>();
  const [unavailable, fail] = useState(false);
  const [panel, show] = useState<"radio" | "bot" | "studio" | null>(null);
  const [heard, hear] = useState(false);
  const [moving, setMoving] = useState(false);
  const [speaking, speak] = useState(false);
  const [warning, warn] = useState("");
  useEffect(() => {
    let live = true;
    loadCast()
      .then((cast) => {
        if (live)
          setCompany({
            cast,
            looks: [
              cast.restore(readLocal(storageKeys[0], null), false),
              cast.restore(readLocal(storageKeys[1], null), true),
            ],
          });
      })
      .catch(() => {
        if (live) fail(true);
      });
    return () => {
      live = false;
    };
  }, []);
  function apply(i: number, value: Look, finish: boolean) {
    const looks = company!.looks.slice() as [Look, Look];
    looks[i] = value;
    writeLocal(storageKeys[i], value);
    warn(
      JSON.stringify(readLocal(storageKeys[i], null)) === JSON.stringify(value)
        ? ""
        : "此瀏覽器無法儲存外觀，僅在本次有效。",
    );
    setCompany({ cast: company!.cast, looks });
    if (finish) show(null);
  }
  function talk() {
    hear(true);
    show(panel === "bot" ? null : "bot");
  }
  useEffect(() => {
    if (blocked || panel === "studio") return;
    function key(e: KeyboardEvent) {
      if (e.ctrlKey || e.altKey || e.metaKey || e.repeat) return;
      if (e.key === "Escape") show(null);
      else if (e.code === "KeyE" && !moving && panel !== "radio") talk();
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [panel, blocked, moving]);
  useEffect(() => {
    if (panel !== "radio") return;
    return () => {
      window.speechSynthesis?.cancel();
      speak(false);
    };
  }, [panel]);
  function read() {
    if (speaking) {
      window.speechSynthesis.cancel();
      speak(false);
      return;
    }
    const sound = new SpeechSynthesisUtterance(broadcast);
    sound.lang = "zh-TW";
    sound.onend = sound.onerror = () => speak(false);
    window.speechSynthesis.speak(sound);
    speak(true);
  }
  return (
    <div className="arrival">
      <div className="stage">
        <div className="alarm" aria-hidden="true" />
        <h1 className="sign">
          <svg aria-hidden="true" viewBox="0 0 32 32">
            <path d="m16 2 13 7-13 7L3 9zM3 15.5l13 7 13-7M3 22l13 7 13-7" />
            <path
              fill="currentColor"
              stroke="none"
              d="m16 6 5.5 3-5.5 3-5.5-3z"
            />
          </svg>
          調度塔
        </h1>
        {company && !unavailable && (
          <Walk
            {...company}
            enter={() => go("room")}
            paused={!!blocked || panel === "studio"}
            onError={() => fail(true)}
            onMove={(m) => {
              setMoving(m);
              if (m) {
                hear(true);
                show(null);
              }
            }}
          />
        )}
        {unavailable && (
          <div className="flat">
            無法載入 3D 角色{" "}
            <button onClick={() => go("room")}>前往機房</button>
          </div>
        )}
        <button className="door-fallback" onClick={() => go("room")}>
          走進機房
        </button>
        <header className="glass">
          <button onClick={() => go("district")}>
            <MapPin />
            <strong>K8s 調度特區</strong>
          </button>
          <span className="energy">
            <Dice3 />
            精力 {3 - [0, 1, 2].filter((i) => progress["focus" + i]).length}
          </span>
        </header>
        <aside className="glass">
          <Clock3 className="clock" />
          <Time />
          {company?.cast.Editor && !unavailable && (
            <button
              title="角色外觀"
              aria-label="角色外觀"
              onClick={() => show("studio")}
            >
              <UserRoundPen />
            </button>
          )}
          <button aria-label="通知收件匣" onClick={() => go("inbox")}>
            <Bell />
          </button>
          <button aria-label="外觀設定" onClick={preferences}>
            <Settings2 />
          </button>
        </aside>
        <button
          className="bot"
          onClick={talk}
          aria-label="和巡檢機交談"
          aria-expanded={panel === "bot"}
        >
          <img src={new URL("./patrol-01.svg", import.meta.url).href} alt="" />
        </button>
        {!moving && panel !== "radio" && (
          <button
            className={"voice" + (heard && !panel ? " compact" : "")}
            onClick={talk}
            aria-expanded={panel === "bot"}
          >
            <span className="speaker">
              <MessageSquareMore />
              巡檢機 <kbd>{panel === "bot" ? "Esc 收起" : "E 交談"}</kbd>
            </span>
            {panel === "bot" ? (
              <span>
                十台都得跑一趟。
                <br />
                塔裡有辦法一次看完嗎？
              </span>
            ) : (
              !heard && (
                <span>
                  塔裡的二號機又亮紅燈了？
                  <br />
                  我才剛巡過啊。
                </span>
              )
            )}
          </button>
        )}
        <footer>
          <div className="move">
            <kbd>WASD</kbd>移動 <Mouse />
            點地前往
          </div>
          <div className="shortcuts glass">
            {options.map(([id, name, Icon]) => (
              <button key={id} onClick={() => go(id)}>
                <Icon />
                {name}
              </button>
            ))}
          </div>
          <button
            className="radio"
            onClick={() => show(panel === "radio" ? null : "radio")}
            aria-expanded={panel === "radio"}
          >
            <AudioLines />
            學院電台
          </button>
        </footer>
        {panel === "radio" && (
          <section className="bulletin glass">
            <p>{broadcast}</p>
            {"speechSynthesis" in window && (
              <button onClick={read}>
                {speaking ? <VolumeX /> : <Volume2 />}
                {speaking ? "停止朗讀" : "朗讀播報"}
              </button>
            )}
          </section>
        )}
        {warning && (
          <p className="flat" role="status">
            {warning}
          </p>
        )}
      </div>
      {panel === "studio" && company && (
        <Fitting company={company} close={() => show(null)} apply={apply} />
      )}
    </div>
  );
}
