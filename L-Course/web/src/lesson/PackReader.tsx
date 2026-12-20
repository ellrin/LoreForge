import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  BookOpen,
  Check,
  Code2,
  RotateCcw,
  X,
} from "lucide-react";
import "./reader.css";

type ObjectValue = Record<string, unknown>;
const record = (v: unknown): ObjectValue =>
  v !== null && typeof v === "object" && !Array.isArray(v)
    ? (v as ObjectValue)
    : {};
const str = (v: unknown, limit = 12000) =>
  typeof v === "string" ? v.slice(0, limit) : "";
const list = (v: unknown, limit = 128) =>
  Array.isArray(v) ? v.slice(0, limit) : [];
const stringList = (v: unknown) =>
  list(v)
    .map((x) => str(x, 1400))
    .filter(Boolean);
const sectionPath = /^stages\/[A-Za-z0-9][A-Za-z0-9_-]{0,100}\.json$/;
function parseStage(raw: unknown) {
  const d = record(raw),
    manual = record(d.manual),
    diagram = record(d.diagram);
  const title = str(d.title, 240);
  if (!title || !str(d.id)) throw Error("關卡缺少名稱或識別碼。");
  return {
    title,
    summary: str(d.summary),
    reference: str(d.chapterRef, 400),
    objectives: list(d.exitCompetencies)
      .map((x) => str(record(x).statement))
      .filter(Boolean),
    dialogue: list(d.dialogue)
      .map((raw) => {
        const v = record(raw);
        return {
          speaker: str(v.speaker, 80),
          text: str(v.text),
          code: str(v.monitorCode),
        };
      })
      .filter((v) => v.text),
    concepts: list(diagram.nodes)
      .map((raw) => {
        const v = record(raw);
        return {
          id: str(v.id, 120),
          title: str(v.label, 180),
          body: str(v.subLabel, 600),
        };
      })
      .filter((v) => v.id && v.title),
    edges: list(diagram.edges)
      .map((raw) => {
        const v = record(raw);
        return {
          from: str(v.from, 120),
          to: str(v.to, 120),
          verb: str(v.verb, 160),
        };
      })
      .filter((v) => v.from && v.to),
    overview: str(manual.overview),
    code: str(manual.keyCode) || str(d.initialMonitorCode),
    codeTitle: str(manual.keyCodeTitle) || "關卡程式範例",
    cardIds: stringList(d.handCardIds),
    quizzes: list(d.quizzes).flatMap((raw) => {
      const v = record(raw),
        opts = list(v.options, 10),
        options = opts.map((x) => str(x, 1400)),
        answer = v.answer;
      if (
        !str(v.question) ||
        options.length < 2 ||
        options.some((x) => !x) ||
        typeof answer !== "number" ||
        !Number.isInteger(answer) ||
        answer < 0 ||
        answer >= options.length
      )
        return [];
      return [
        {
          question: str(v.question, 1200),
          options,
          answer,
          explanation: str(v.explanation),
        },
      ];
    }),
  };
}
async function fetchJson(url: string, signal: AbortSignal): Promise<unknown> {
  const res = await fetch(url, {
    signal,
    method: "GET",
    mode: "same-origin",
    redirect: "error",
  });
  if (!res.ok) throw Error("暫時無法取得課程檔案。");
  if (!res.body) throw Error("課程檔案沒有內容。");
  const reader = res.body.getReader(),
    decoder = new TextDecoder(),
    limit = 512 * 1024;
  let text = "",
    size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > limit) {
      await reader.cancel();
      throw Error("課程檔案超出可讀取大小。");
    }
    text += decoder.decode(value, { stream: true });
  }
  try {
    return JSON.parse(text + decoder.decode());
  } catch {
    throw Error("課程檔案格式無法讀取。");
  }
}
async function loadStage(
  districtId: string,
  stageId: string,
  signal: AbortSignal,
) {
  if (
    !/^[a-zA-Z0-9_-]{1,80}$/.test(districtId) ||
    !/^[a-zA-Z0-9_-]{1,160}$/.test(stageId)
  )
    throw Error("無法辨識課程位置。");
  const base = "/api/packs/" + districtId + "/",
    manifest = record(await fetchJson(base + "pack.json", signal));
  if (manifest.id !== districtId) throw Error("此特區課程清單不符。");
  const paths = [
    ...new Set(
      list(manifest.stages, 64).filter(
        (p): p is string => typeof p === "string" && sectionPath.test(p),
      ),
    ),
  ];
  // Some packs use identifiers unrelated to filenames. Prefer the canonical suffix, then inspect listed files in order.
  const match = (p: string) => {
    const name = p.slice(7, -5);
    return stageId === name || stageId.endsWith("-" + name);
  };
  paths.sort((a, b) => Number(match(b)) - Number(match(a)));
  for (const path of paths) {
    const data = await fetchJson(base + path, signal);
    if (record(data).id !== stageId) continue;
    const stage = parseStage(data);
    let cards: {
      id: string;
      title: string;
      command: string;
      output: string;
    }[] = [];
    if (manifest.cardsFile === "cards.json" && stage.cardIds.length) {
      try {
        const raw = record(await fetchJson(base + "cards.json", signal));
        cards = list(raw.cards, 256)
          .map((x) => {
            const c = record(x);
            return {
              id: str(c.id, 160),
              title: str(c.title, 240),
              command: str(c.command, 1500),
              output: str(c.monitorCode),
            };
          })
          .filter((c) => stage.cardIds.includes(c.id) && c.title);
      } catch (e) {
        if (signal.aborted) throw e;
      }
    }
    return { ...stage, cards };
  }
  throw Error("課程清單內找不到這一關。");
}
type Stage = Awaited<ReturnType<typeof loadStage>>;
function Material({ stage }: { stage: Stage }) {
  const [tab, setTab] = useState(0),
    [turn, walk] = useState(0),
    [node, setNode] = useState(0),
    [card, setCard] = useState(-1),
    [quiz, changeQuiz] = useState(0),
    [answers, setAnswers] = useState<Record<number, number>>({});
  const speech = stage.dialogue[turn],
    item = stage.concepts[node],
    q = stage.quizzes[quiz],
    choice = answers[quiz];
  return (
    <>
      <div className="lr-title">
        <small>{stage.reference || "關卡教材"}</small>
        <h2 id="lr-title">{stage.title}</h2>
        <p>{stage.summary}</p>
      </div>
      <div className="lr-tabs" aria-label="教材章節">
        {["學習目標", "課程對話", "概念關聯", "程式範例", "自我檢核"].map(
          (s, i) => (
            <button key={s} aria-pressed={i === tab} onClick={() => setTab(i)}>
              {s}
            </button>
          ),
        )}
      </div>
      <section className="lr-pane">
        {tab === 0 ? (
          <>
            <h3>完成這關後，你可以…</h3>
            {stage.objectives.length ? (
              <ol>
                {stage.objectives.map((v, i) => (
                  <li key={i}>{v}</li>
                ))}
              </ol>
            ) : (
              <p>教材未列出獨立目標。</p>
            )}
            <p>{stage.overview}</p>
            <button className="lr-primary" onClick={() => setTab(1)}>
              閱讀課程對話 <ArrowRight size={16} />
            </button>
          </>
        ) : tab === 1 ? (
          speech ? (
            <>
              <div className="lr-between">
                <h3>{speech.speaker || "講師"}</h3>
                <span>
                  第 {turn + 1} / {stage.dialogue.length} 段
                </span>
              </div>
              <blockquote>{speech.text}</blockquote>
              {speech.code && <pre>{speech.code}</pre>}
              <div className="lr-actions">
                <button disabled={turn === 0} onClick={() => walk(turn - 1)}>
                  <ArrowLeft size={15} />
                  上一段
                </button>
                <button
                  disabled={turn === stage.dialogue.length - 1}
                  onClick={() => walk(turn + 1)}
                >
                  下一段
                  <ArrowRight size={15} />
                </button>
              </div>
            </>
          ) : (
            <p>本關未附對話。</p>
          )
        ) : tab === 2 ? (
          item ? (
            <>
              <h3>概念與關聯</h3>
              <div className="lr-chips">
                {stage.concepts.map((v, i) => (
                  <button
                    key={i}
                    aria-pressed={node === i}
                    onClick={() => setNode(i)}
                  >
                    {v.title}
                  </button>
                ))}
              </div>
              <h4>{item.title}</h4>
              <p>{item.body}</p>
              <ul>
                {stage.edges
                  .filter((e) => e.from === item.id || e.to === item.id)
                  .map((e, i) => (
                    <li key={i}>
                      {stage.concepts.find((v) => v.id === e.from)?.title ||
                        e.from}
                      　→ {e.verb} →　
                      {stage.concepts.find((v) => v.id === e.to)?.title || e.to}
                    </li>
                  ))}
              </ul>
            </>
          ) : (
            <p>本關未附概念圖。</p>
          )
        ) : tab === 3 ? (
          <>
            <h3>
              <Code2 size={18} /> 教材程式範例
            </h3>
            <div className="lr-chips">
              {[stage.codeTitle, ...stage.cards.map((v) => v.title)].map(
                (s, i) => (
                  <button
                    key={i}
                    aria-pressed={card === i - 1}
                    onClick={() => setCard(i - 1)}
                  >
                    {s}
                  </button>
                ),
              )}
            </div>
            <pre>
              {card < 0
                ? stage.code || "本關未附程式範例。"
                : stage.cards[card].output || stage.cards[card].command}
            </pre>
          </>
        ) : q ? (
          <>
            <small>
              第 {quiz + 1} 題，共 {stage.quizzes.length} 題
            </small>
            <h3>{q.question}</h3>
            <div className="lr-options">
              {q.options.map((s, i) => (
                <button
                  aria-pressed={choice === i}
                  onClick={() => setAnswers((a) => ({ ...a, [quiz]: i }))}
                  key={i}
                >
                  {String.fromCharCode(65 + i)}　{s}
                </button>
              ))}
            </div>
            {choice !== undefined && (
              <p role="status">
                <Check size={16} />
                {choice === q.answer ? "答對了。" : "再試一次。"}{" "}
                {q.explanation}
              </p>
            )}
            <div className="lr-actions">
              <button disabled={!quiz} onClick={() => changeQuiz(quiz - 1)}>
                上一題
              </button>
              <button
                disabled={quiz === stage.quizzes.length - 1}
                onClick={() => changeQuiz(quiz + 1)}
              >
                下一題
              </button>
            </div>
          </>
        ) : (
          <p>本關未附檢核題。</p>
        )}
      </section>
    </>
  );
}
export default function PackReader({
  districtId,
  stageId,
  onClose,
}: {
  districtId: string;
  stageId: string;
  onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null),
    [stage, setStage] = useState<Stage | null>(null),
    [error, setError] = useState(""),
    [attempt, setAttempt] = useState(0);
  useEffect(() => {
    const d = dialog.current;
    d?.showModal();
    return () => d?.close();
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    let live = true;
    setStage(null);
    setError("");
    const timer = setTimeout(() => controller.abort(), 15000);
    loadStage(districtId, stageId, controller.signal)
      .then((s) => {
        if (live) setStage(s);
      })
      .catch((e) => {
        if (live)
          setError(
            controller.signal.aborted
              ? "課程讀取逾時。"
              : e instanceof Error
                ? e.message
                : "目前無法讀取關卡。",
          );
      })
      .finally(() => clearTimeout(timer));
    return () => {
      live = false;
      clearTimeout(timer);
      controller.abort();
    };
  }, [districtId, stageId, attempt]);
  return (
    <dialog
      ref={dialog}
      className="lc-reader"
      aria-label="關卡教材"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div className="lr-head">
        <span>
          <BookOpen size={18} />
          課程閱讀室
        </span>
        <button onClick={onClose} aria-label="關閉課程閱讀室">
          <X size={20} />
        </button>
      </div>
      {stage ? (
        <Material key={stageId} stage={stage} />
      ) : (
        <section className="lr-pane">
          <h2>{error ? "教材暫時無法開啟" : "正在開啟教材…"}</h2>
          <p role="status">{error}</p>
          {error && (
            <button onClick={() => setAttempt((n) => n + 1)}>
              <RotateCcw size={16} />
              重新讀取
            </button>
          )}
        </section>
      )}
    </dialog>
  );
}
