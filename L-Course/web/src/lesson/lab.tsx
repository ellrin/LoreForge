import { useEffect, useState } from "react";
import {
  ArrowUpRight,
  BookOpen,
  Check,
  ChevronRight,
  Crosshair,
  Mic,
  Pause,
  Plus,
  Radio,
  Server,
  Terminal,
  Volume2,
  X,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { Frame, Action, Heading, ItemArt } from "./frame";

const terms = [
  {
    key: "seenControl",
    en: "Control plane",
    name: "控制平面",
    desc: "控制平面維護整個叢集的狀態。當新 Pod 等待部署，排程器會挑出合適的工作節點。",
    source: "Kubernetes Concepts · Control Plane Components",
  },
  {
    key: "seenWorker",
    en: "Worker node",
    name: "工作節點",
    desc: "工作節點提供實際運算資源。節點上的 kubelet 會透過容器執行環境，讓被指派的 Pod 運作。",
    source: "Kubernetes Concepts · Node Components",
  },
];
export function Room(p: ScreenProps) {
  const [sel, select] = useState<number | null>(null),
    [speech, setSpeech] = useState(""),
    [queue, showQueue] = useState(false);
  const t = sel === null ? null : terms[sel];
  const unread = terms.findIndex((term) => !p.progress[term.key]);
  function inspect(i: number) {
    select(i);
    showQueue(false);
    setSpeech("");
    p.mark(terms[i].key);
  }
  function advance() {
    if (unread >= 0) inspect(unread);
    else p.go("console");
  }
  useEffect(() => () => window.speechSynthesis?.cancel(), []);
  function pronounce() {
    if (!t) return;
    if (!window.speechSynthesis) {
      setSpeech("此瀏覽器無法朗讀");
      return;
    }
    const u = new SpeechSynthesisUtterance(t.en);
    u.lang = "en-US";
    u.onend = () => setSpeech("");
    u.onerror = () => setSpeech("無法朗讀");
    window.speechSynthesis.cancel();
    window.speechSynthesis.speak(u);
    setSpeech("朗讀中");
  }
  return (
    <Frame p={p} world>
      <div className="ls-objective">
        <div className="ls-eyebrow">
          <i />
          主線課程　 /　01
        </div>
        <h1>認識中樞與工作機</h1>
        <p>點讀機櫃，比較兩種設備的職責。</p>
        <strong>
          {terms.filter((t) => p.progress[t.key]).length} / 2　設備已辨識
        </strong>
      </div>
      {terms.map((t, i) => (
        <button
          key={t.key}
          className={"ls-pin p" + i + (sel === i ? " active" : "")}
          onClick={() => inspect(i)}
        >
          <span className="ls-reticle">
            <Crosshair size={24} />
          </span>
          <span>
            <small>{t.en}</small>
            <b>{t.name}</b>
          </span>
          {p.progress[t.key] ? <Check size={16} /> : <Plus size={16} />}
        </button>
      ))}
      {queue ? (
        <aside className="ls-vocab ls-glass">
          <div className="ls-between">
            <h2>本機詞條待審箱</h2>
            <button
              className="ls-icon"
              aria-label="關閉待審箱"
              onClick={() => showQueue(false)}
            >
              <X />
            </button>
          </div>
          {terms.some((term) => p.progress[term.key + "Saved"]) ? (
            terms
              .filter((term) => p.progress[term.key + "Saved"])
              .map((term) => (
                <div className="ls-queue-item" key={term.key}>
                  <div>
                    <b>{term.name}</b>
                    <small>{term.en}</small>
                  </div>
                  <button
                    className="ls-sub"
                    onClick={() => p.mark(term.key + "Saved", false)}
                  >
                    移出
                  </button>
                </div>
              ))
          ) : (
            <p>目前沒有待審詞條。</p>
          )}
        </aside>
      ) : t ? (
        <aside className="ls-vocab ls-glass">
          <div className="ls-between">
            <span className="ls-eyebrow">設備詞條　 /　0{sel! + 1}</span>
            <button
              className="ls-icon"
              aria-label="關閉詞條"
              onClick={() => select(null)}
            >
              <X />
            </button>
          </div>
          <h2>{t.name}</h2>
          <div className="ls-en">
            {t.en}{" "}
            <button
              className="ls-icon"
              onClick={pronounce}
              aria-label={"朗讀 " + t.en}
            >
              <Volume2 size={19} />
            </button>
            {speech}
          </div>
          <p>{t.desc}</p>
          <a
            className="ls-source"
            href={
              "https://kubernetes.io/docs/concepts/overview/components/#" +
              (sel === 0 ? "control-plane-components" : "node-components")
            }
            target="_blank"
            rel="noreferrer"
          >
            {t.source} <ArrowUpRight size={12} />
          </a>
          <div className="ls-line" />
          <button
            className="ls-sub"
            onClick={() =>
              p.progress[t.key + "Saved"]
                ? showQueue(true)
                : p.mark(t.key + "Saved")
            }
          >
            {p.progress[t.key + "Saved"] ? (
              <Check size={16} />
            ) : (
              <Plus size={16} />
            )}{" "}
            {p.progress[t.key + "Saved"] ? "查看本機待審箱" : "收入本機待審箱"}
          </button>{" "}
          <button className="ls-sub" onClick={advance}>
            {unread >= 0 ? "點讀" + terms[unread].name : "前往操作台"}{" "}
            <ChevronRight size={16} />
          </button>
        </aside>
      ) : (
        <div className="ls-room-next">
          <Action onClick={advance}>
            {unread >= 0 ? "點讀" + terms[unread].name : "啟動全息操作台"}
          </Action>
        </div>
      )}
    </Frame>
  );
}
const commands = [
  ["檢視節點", "kubectl get nodes"],
  ["檢視工作負載", "kubectl get pods -o wide"],
  ["讀取節點資訊", "kubectl describe node worker-01"],
  ["檢視服務", "kubectl get services"],
];
const outputs = [
  "NAME            STATUS   ROLES\ncontrol-plane   Ready    control-plane\nworker-01       Ready    worker\nworker-02       Ready    worker",
  "NAME       STATUS    NODE\nweb-0      Running   worker-01",
  "Name: worker-01\nReady: True\nAllocated pods: web-0",
  "NAME         TYPE        PORT\nkubernetes   ClusterIP   443/TCP",
];
export function Topology({ active = 0 }: { active?: number }) {
  return (
    <svg
      className="ls-topology"
      viewBox="0 0 600 270"
      role="img"
      aria-label="控制平面將 Pod 排程到工作節點"
    >
      <defs>
        <pattern
          id="lsGrid"
          width="20"
          height="20"
          patternUnits="userSpaceOnUse"
        >
          <circle cx="1" cy="1" r="1" fill="currentColor" opacity=".16" />
        </pattern>
      </defs>
      <rect width="600" height="270" fill="url(#lsGrid)" />
      <g fill="none" stroke="currentColor" strokeWidth="2">
        <path d="M225 133 H283 Q296 133 296 120 V80 Q296 68 310 68 H388" />
        <path
          d="M225 133 H283 Q296 133 296 146 V184 Q296 197 310 197 H388"
          opacity=".5"
        />
      </g>
      {[
        [52, 99, "控制平面", "CONTROL PLANE"],
        [390, 35, "工作節點 01", "WORKER / 01"],
        [390, 164, "工作節點 02", "WORKER / 02"],
      ].map(([x, y, title, id], i) => (
        <g
          key={id}
          transform={"translate(" + x + " " + y + ")"}
          className={i === active ? "highlight" : ""}
        >
          <rect className="ls-node" width="170" height="65" rx="6" />
          <circle cx="19" cy="21" r="3" fill="currentColor" />
          <text
            x="31"
            y="25"
            fontSize="12"
            letterSpacing="1.5"
            fill="currentColor"
          >
            {id}
          </text>
          <text
            className="ls-node-title"
            x="16"
            y="49"
            fontSize="19"
            fontWeight="650"
          >
            {title}
          </text>
        </g>
      ))}
      <text x="252" y="251" fill="currentColor" fontSize="14">
        排程與指派 →
      </text>
    </svg>
  );
}
export function Console(p: ScreenProps) {
  const [cmd, setCmd] = useState(""),
    [log, setLog] = useState("練習叢集已就緒。\n選擇指令手牌或輸入指令。"),
    [sel, setSel] = useState(-1),
    [ok, setOk] = useState(false),
    [attempts, setAttempts] = useState(0);
  function run(value: string) {
    const id = commands.findIndex((c) => c[1] === value.trim());
    setSel(id);
    setAttempts((n) => n + 1);
    setCmd(value);
    setOk(id === 1);
    if (id === 1) p.mark("passed");
    setLog(
      "$ " +
        value +
        "\n\n" +
        (id < 0
          ? "未支援的示範指令。請從下方手牌選擇。"
          : outputs[id] +
            "\n\n" +
            (id === 1
              ? "✓ 已找到 web-0 所在節點。"
              : "請繼續查詢 Pod 所在的節點。")),
    );
  }
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (
        (e.target as HTMLElement).tagName === "INPUT" ||
        e.altKey ||
        e.ctrlKey ||
        e.metaKey
      )
        return;
      const n = Number(e.key);
      if (n >= 1 && n <= 4) run(commands[n - 1][1]);
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  return (
    <Frame p={p}>
      <div className="ls-content">
        <Heading
          en="主線試煉　／　Pod 定位"
          title="全息操作台"
          desc="找出 web-0 所在的工作節點。選一張手牌，觀察叢集回應。"
          aside={
            <div className="ls-scores" aria-label="本次練習評量">
              {[
                ["正確性", attempts ? (ok ? "通過" : "待驗證") : "待驗證"],
                ["效率", attempts + " 次查詢"],
                [
                  "簡潔度",
                  attempts
                    ? ok && attempts === 1
                      ? "最短路徑"
                      : "可再精簡"
                    : "最短 1 步",
                ],
              ].map(([k, v]) => (
                <div key={k}>
                  <small>{k}</small>
                  <b>{v}</b>
                </div>
              ))}
            </div>
          }
        />
        <div className="ls-console-grid">
          <section className="ls-panel">
            <div className="ls-bar">
              <Server size={17} />
              叢集拓撲 <small>2 個工作節點</small>
            </div>
            <Topology active={sel === 1 || sel === 2 ? 1 : 0} />
          </section>
          <section className="ls-panel ls-terminal">
            <div className="ls-bar">
              <Terminal size={17} />
              終端輸出 <small>本機模擬</small>
            </div>
            <pre aria-live="polite">{log}</pre>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                run(cmd);
              }}
            >
              <span>❯</span>
              <input
                aria-label="模擬指令"
                placeholder="輸入示範指令…"
                value={cmd}
                onChange={(e) => setCmd(e.target.value)}
              />
              <button aria-label="執行指令">
                <ChevronRight size={18} />
              </button>
            </form>
          </section>
        </div>
        <div className="ls-subtitle">
          指令手牌 <small>快捷鍵 1–4</small>
        </div>
        <div className="ls-cards">
          {commands.map(([name, v], i) => (
            <button
              key={name}
              className={sel === i ? "selected" : ""}
              onClick={() => run(v)}
            >
              <span className="ls-between">
                <kbd>0{i + 1}</kbd>
                <Terminal size={20} />
              </span>
              <b>{name}</b>
              <code>{v}</code>
            </button>
          ))}
        </div>
        <div className="ls-footline">
          <span>
            {ok
              ? "✓ 驗證通過 · web-0 位於 worker-01"
              : "目標　／　查出 Pod 與節點的對應關係"}
          </span>
          <Action onClick={() => p.go("dialogue")}>與 Echo 核對觀察</Action>
        </div>
      </div>
    </Frame>
  );
}
const prompt = "如果要部署一個新的 Pod，是誰替它挑選工作節點？";
export function Dialogue(p: ScreenProps) {
  const [line, setLine] = useState(prompt),
    [phase, setPhase] = useState("靜候回答"),
    [answer, setAnswer] = useState(false),
    [spoken, setSpoken] = useState(""),
    [take, setTake] = useState(false),
    [visible, setVisible] = useState(prompt.length);
  const say = (s: string) => {
    window.speechSynthesis?.cancel();
    setLine(s);
    setVisible(0);
    setPhase("講述中");
  };
  useEffect(() => {
    if (phase !== "講述中") return;
    let chars = 0;
    const t = setInterval(() => {
      chars += 1;
      setVisible(chars);
      if (chars >= line.length) {
        clearInterval(t);
        setPhase("靜候回答");
      }
    }, 45);
    return () => clearInterval(t);
  }, [phase, line]);
  function choose(id: number) {
    setAnswer(id === 0);
    if (id === 0) {
      say(
        "對，排程器在控制平面挑選節點。節點上的 kubelet 接手，讓 Pod 依照規格運作。",
      );
      p.mark("answered");
    } else if (id === 1)
      say(
        "kubelet 負責照料自己節點上的 Pod。試著往上找，是哪個元件能看見整個叢集？",
      );
    else
      say(
        "想像一座車站。有人安排月台，有人在月台執行指令。哪一位比較像排程器？",
      );
  }
  return (
    <Frame p={p} world>
      <div className="ls-dialog-portrait">
        <img src="./assets/echo.webp" alt="戴著耳機的共學夥伴 Echo" />
      </div>
      <article className="ls-talk ls-glass">
        <div className="ls-eyebrow">
          <Radio size={16} /> 調度塔　／　課後問答
        </div>
        <h1>
          Echo <span>共學夥伴</span>
        </h1>
        <div className="ls-signal">
          <i />
          {phase}
        </div>
        <blockquote aria-label={line}>
          {phase === "講述中" ? line.slice(0, visible) : line}
        </blockquote>
        {p.progress.focus2 && (
          <p className="ls-passive">
            <Check size={16} />
            分層思維 · 先區分誰決策、誰執行。
          </p>
        )}
        {answer ? (
          <div className="ls-reward">
            <ItemArt i={2} />
            <div>
              <small>主線獎勵　／　實戰藍圖</small>
              <h3>節點巡檢藍圖</h3>
              <button
                className="ls-sub"
                onClick={() => {
                  p.mark("blueprint");
                  setTake(true);
                  if (take || p.progress.blueprint) p.go("inventory");
                }}
              >
                {take || p.progress.blueprint ? "查看道具庫" : "收下藍圖"}{" "}
                <ArrowUpRight size={16} />
              </button>
            </div>
          </div>
        ) : (
          <div className="ls-options">
            {[
              "控制平面的排程器。",
              "工作節點上的 kubelet。",
              "可以給我一個提示嗎？",
            ].map((s, i) => (
              <button onClick={() => choose(i)} key={s}>
                <kbd>0{i + 1}</kbd>
                {s}
                <ChevronRight size={16} />
              </button>
            ))}
          </div>
        )}
        <div className="ls-talk-controls">
          <button
            className="ls-sub"
            onClick={() => {
              if (phase === "聆聽中（模擬）") {
                setPhase("靜候回答");
              } else {
                setPhase("聆聽中（模擬）");
                setSpoken("");
              }
            }}
          >
            {phase === "聆聽中（模擬）" ? (
              <Pause size={16} />
            ) : (
              <Mic size={16} />
            )}{" "}
            {phase === "講述中"
              ? "打斷並回應"
              : phase === "聆聽中（模擬）"
                ? "結束聆聽"
                : "模擬語音回應"}
          </button>
          <button className="ls-sub" onClick={() => p.go("manual")}>
            <BookOpen size={16} />
            手冊 §01
          </button>
        </div>
        {phase === "聆聽中（模擬）" && (
          <form
            className="ls-voice-input"
            onSubmit={(e) => {
              e.preventDefault();
              choose(/排程|scheduler/i.test(spoken) ? 0 : 1);
            }}
          >
            <input
              autoFocus
              value={spoken}
              onChange={(e) => setSpoken(e.target.value)}
              placeholder="輸入模擬逐字稿"
              aria-label="模擬逐字稿"
            />
            <button disabled={!spoken.trim()}>送出</button>
          </form>
        )}
      </article>
    </Frame>
  );
}
