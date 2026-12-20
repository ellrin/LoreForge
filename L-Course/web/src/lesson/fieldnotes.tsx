import { useState } from "react";
import {
  ArrowRight,
  BookOpen,
  Check,
  ChevronLeft,
  ChevronRight,
  GitBranch,
  NotebookPen,
  RotateCcw,
} from "lucide-react";
import type { ScreenProps } from "../shared";
import { Action, Frame, Heading } from "./frame";
const spreads = [
  {
    name: "叢集的分工",
    desc: "一個叢集，兩種角色。",
    left: "控制平面",
    right: "工作節點",
    leftFlag: "seenControl",
    rightFlag: "seenWorker",
    leftInfo:
      "控制平面接受期望狀態。排程器會在可用節點中，為尚未指派的 Pod 選擇位置。",
    rightInfo:
      "節點上的 kubelet 讀取指派給自己的 Pod 規格，協同容器執行環境，讓容器持續運作。",
  },
  {
    name: "觀察與驗證",
    desc: "讓一個推測，成為看得見的證據。",
    left: "節點清冊",
    right: "Pod 的位置",
    leftFlag: "passed",
    rightFlag: "passed",
    leftInfo: "查詢節點可得知哪些機器參與叢集，以及它們目前的就緒狀態。",
    rightInfo:
      "kubectl get pods -o wide 會顯示 NODE 欄位。比對 web-0 所在節點，即可核對調度結果。",
  },
];
function Drafting() {
  return (
    <svg
      viewBox="0 0 340 135"
      role="img"
      aria-label="機櫃工程側視圖"
      className="ls-draft"
    >
      <g fill="none" stroke="currentColor" strokeWidth="1.4">
        {[25, 105, 185].map((x, i) => (
          <g key={x} transform={"translate(" + x + " " + (13 + i * 5) + ")"}>
            <path d="M0 15 31 0 65 11 33 26Z M0 15V83l33 13V26 M33 96l32-15V11" />
            {[0, 1, 2, 3].map((n) => (
              <path key={n} d={"M5 " + (26 + n * 13) + "l22 9m12 -2l20 -9"} />
            ))}
          </g>
        ))}
        <path
          strokeDasharray="3 4"
          d="M12 119h300m-39-92v83m-8-79h38m-38 73h38"
        />
        <path d="M20 113v10m232-10v10" />
      </g>
      <text
        x="281"
        y="70"
        fill="currentColor"
        fontSize="12"
        fontFamily="monospace"
      >
        01:A
      </text>
    </svg>
  );
}
const readNote = (page: number) => {
  try {
    return localStorage.getItem("lc-field-note-" + page) || "";
  } catch {
    return "";
  }
};
export function Manual(p: ScreenProps) {
  const [page, setPage] = useState(0),
    [note, setNote] = useState(() => readNote(0)),
    [saved, setSaved] = useState(false),
    [err, setErr] = useState("");
  const spread = spreads[page];
  function turn() {
    const n = 1 - page;
    setPage(n);
    setNote(readNote(n));
    setSaved(false);
    setErr("");
  }
  function save() {
    try {
      localStorage.setItem("lc-field-note-" + page, note);
      p.mark("manualNote", !!(note.trim() || readNote(1 - page).trim()));
      setSaved(true);
      setErr("");
    } catch {
      setErr("這個瀏覽器無法儲存邊註。");
    }
  }
  return (
    <Frame p={p}>
      <div className="ls-content">
        <Heading
          en="調度特區　／　技術筆記"
          title="實戰手冊"
          desc="翻閱機房筆記。點讀過的詞條會在書頁上逐步顯影。"
          aside={
            <button className="ls-sub" onClick={() => p.go("rumor")}>
              <GitBranch size={16} />
              展開傳聞板
            </button>
          }
        />
        <section className="ls-book">
          <article>
            <div className="ls-folio">KUBERNETES　 /　實地調查筆記</div>
            <div className="ls-chapter">CHAPTER 0{page + 1}</div>
            <h2>{spread.name}</h2>
            <p className="ls-lede">{spread.desc}</p>
            <Drafting />
            <div className="ls-caption">
              圖 {page + 1}.1　調度塔機櫃群・正面與側面
            </div>
            <h3>
              § {page + 1}.1　{spread.left}
            </h3>
            <p>
              {p.progress[spread.leftFlag]
                ? spread.leftInfo
                : "◇ △ ▱　此段筆記尚待解碼。"}
            </p>
            {!p.progress[spread.leftFlag] && (
              <button onClick={() => p.go(page ? "console" : "room")}>
                前往{page ? "操作台" : "機房"} <ArrowRight size={15} />
              </button>
            )}
            <footer>
              調度特區編輯室 <b>{String(page * 2 + 1).padStart(2, "0")}</b>
            </footer>
          </article>
          <article>
            <div className="ls-folio">技術檔案　 /　FIELD REFERENCE</div>
            <h3>
              § {page + 1}.2　{spread.right}
            </h3>
            <p>
              {p.progress[spread.rightFlag]
                ? spread.rightInfo
                : "▱ ◇ △　完成對應的機房練習後，這一段便會解碼。"}
            </p>
            <table>
              <thead>
                <tr>
                  <th>觀察項目</th>
                  <th>現場線索</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>調度決策</td>
                  <td>{p.progress.seenControl ? "控制平面" : "◇ 未解碼"}</td>
                </tr>
                <tr>
                  <td>容器運作</td>
                  <td>{p.progress.seenWorker ? "工作節點" : "◇ 未解碼"}</td>
                </tr>
              </tbody>
            </table>
            <label className="ls-notelabel" htmlFor="ls-note">
              <NotebookPen size={18} />
              我的邊註
            </label>
            <textarea
              id="ls-note"
              maxLength={1200}
              value={note}
              onChange={(e) => {
                setNote(e.target.value);
                setSaved(false);
              }}
              placeholder="用自己的話，記下一個發現…"
            />
            <button onClick={save}>
              {saved ? <Check size={16} /> : <NotebookPen size={16} />}{" "}
              {saved ? "邊註已儲存" : "儲存邊註"}
            </button>
            {err && <small role="status">{err}</small>}
            <footer>
              機房實戰手冊 <b>{String(page * 2 + 2).padStart(2, "0")}</b>
            </footer>
          </article>
        </section>
        <div className="ls-pagination">
          <button disabled={!page} onClick={turn} aria-label="上一組頁面">
            <ChevronLeft />
          </button>
          第 {page * 2 + 1}–{page * 2 + 2} 頁　/　共 4 頁
          <button disabled={page === 1} onClick={turn} aria-label="下一組頁面">
            <ChevronRight />
          </button>
        </div>
      </div>
    </Frame>
  );
}
const sources = ["API server", "排程器", "kubelet"],
  targets = ["指派工作節點", "啟動節點上的 Pod", "接收叢集請求"],
  solution = [2, 0, 1];
export function Rumor(p: ScreenProps) {
  const [links, setLinks] = useState<number[]>(() =>
      p.progress.linked ? [...solution] : [-1, -1, -1],
    ),
    [from, choose] = useState<number | null>(null),
    [msg, setMsg] = useState(""),
    [locked, setLocked] = useState(!!p.progress.linked);
  const count = links.filter((x) => x >= 0).length;
  function connect(a: number | null, b: number) {
    if (a === null || locked) return;
    setLinks((old) => old.map((v, i) => (i === a ? b : v === b ? -1 : v)));
    choose(null);
    setMsg("");
  }
  function validate() {
    if (links.every((v, i) => v === solution[i])) {
      p.mark("linked");
      setLocked(true);
      setMsg("三組關聯吻合，因果鏈已鎖定。");
    } else setMsg("三組關聯尚未同時吻合。回想每個元件負責的階段，再調整連線。");
  }
  return (
    <Frame p={p}>
      <div className="ls-content">
        <Heading
          en="閉卷試煉　／　三重鎖定"
          title="傳聞拓撲板"
          desc="選取左側元件，再點選或拖曳到右側職責。三組關聯必須同時成立。"
          aside={
            <button className="ls-sub" onClick={() => p.go("manual")}>
              <BookOpen size={16} />
              翻閱手冊
            </button>
          }
        />
        <section className="ls-board ls-panel">
          <div className="ls-bar">
            <GitBranch size={18} />
            部署路徑 <small>{locked ? "已鎖定" : count + " / 3 已連線"}</small>
          </div>
          <div className="ls-board-canvas">
            <div className="ls-rum-col">
              {sources.map((s, i) => (
                <button
                  key={s}
                  className={from === i ? "on" : ""}
                  draggable={!locked}
                  onDragStart={(e) => {
                    choose(i);
                    e.dataTransfer.setData("text/plain", String(i));
                  }}
                  disabled={locked}
                  onClick={() => choose(i)}
                >
                  <small>元件 {i + 1}</small>
                  <b>{s}</b>
                  <i />
                </button>
              ))}
            </div>
            <svg
              viewBox="0 0 100 300"
              preserveAspectRatio="none"
              aria-hidden="true"
            >
              {links.map((b, a) =>
                b < 0 ? null : (
                  <path
                    key={a}
                    vectorEffect="non-scaling-stroke"
                    d={
                      "M0 " +
                      (a * 100 + 50) +
                      " C50 " +
                      (a * 100 + 50) +
                      " 50 " +
                      (b * 100 + 50) +
                      " 100 " +
                      (b * 100 + 50)
                    }
                    fill="none"
                    stroke="currentColor"
                    strokeWidth="2"
                  />
                ),
              )}
            </svg>
            <div className="ls-rum-col right">
              {targets.map((s, i) => (
                <button
                  key={s}
                  disabled={locked}
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={(e) => {
                    e.preventDefault();
                    connect(from, i);
                  }}
                  onClick={() => connect(from, i)}
                >
                  <i />
                  <small>職責 {i + 1}</small>
                  <b>{s}</b>
                </button>
              ))}
            </div>
          </div>
        </section>
        <div className="ls-footline">
          <span role="status">
            {msg ||
              (locked
                ? "✓ 三重鎖定完成"
                : from === null
                  ? "選擇一個元件開始連線。"
                  : "選擇「" + sources[from] + "」的職責。")}
          </span>
          <div className="ls-inline">
            <button
              className="ls-sub"
              onClick={() => {
                setLocked(false);
                setLinks([-1, -1, -1]);
                choose(null);
                setMsg("");
              }}
            >
              <RotateCcw size={16} />
              重建
            </button>
            <Action onClick={validate} disabled={count !== 3 || locked}>
              {locked ? "已驗證" : "聯立驗證"}
            </Action>
          </div>
        </div>
      </div>
    </Frame>
  );
}
