import { useState } from "react";
import type {
  DragPayload,
  FillPayload,
  MoveInteractionPayload,
  SelectPayload,
  SpeakPayload,
  TunePayload,
} from "./types";

interface PrimitiveProps<T> {
  payload: T;
  hintsFaded: boolean;
  onOutcome: (correct: boolean) => void;
}

/** Primitive 1: Select (keyword-decode, variable-intro, spotlight-reading, predict-before-reveal, misconception-bug-hunt) */
export function SelectPrimitive({ payload, hintsFaded, onOutcome }: PrimitiveProps<SelectPayload>) {
  const [picked, setPicked] = useState<number | null>(null);
  const done = picked !== null;
  return (
    <div className="ped-primitive">
      <p className="ped-prompt">{payload.question}</p>
      {!hintsFaded && !done && <p className="ped-hint">{payload.hint}</p>}
      <div className="ped-options">
        {payload.options.map((opt, idx) => {
          const cls = !done
            ? ""
            : idx === payload.answerIndex
              ? " is-ok"
              : picked === idx
                ? " is-bad"
                : "";
          return (
            <button
              key={opt}
              type="button"
              className={`ped-opt-btn${cls}`}
              aria-pressed={picked === idx}
              onClick={() => {
                setPicked(idx);
                onOutcome(idx === payload.answerIndex);
              }}
            >
              <span className="ped-opt-idx">{String.fromCharCode(65 + idx)}.</span>
              <span>{opt}</span>
            </button>
          );
        })}
      </div>
      {done && <p className="ped-explain">{payload.explanation}</p>}
    </div>
  );
}

/** Primitive 2: Drag / Reorder (causal-system-puzzle, fault-triage-triad, evolution-timeline) */
export function DragPrimitive({ payload, hintsFaded, onOutcome }: PrimitiveProps<DragPayload>) {
  const [items, setItems] = useState<string[]>(payload.initialOrder);
  const [dragIdx, setDragIdx] = useState<number | null>(null);
  const [status, setStatus] = useState<"idle" | "ok" | "bad">("idle");

  const move = (from: number, to: number) => {
    if (to < 0 || to >= items.length || from === to) return;
    setItems((prev) => {
      const next = [...prev];
      const [item] = next.splice(from, 1);
      next.splice(to, 0, item);
      return next;
    });
    setStatus("idle");
  };

  const check = () => {
    const ok = items.every((item, i) => item === payload.correctOrder[i]);
    setStatus(ok ? "ok" : "bad");
    onOutcome(ok);
  };

  return (
    <div className="ped-primitive">
      <p className="ped-prompt">{payload.prompt}</p>
      {!hintsFaded && status === "idle" && <p className="ped-hint">{payload.hint}</p>}
      <ul className="ped-drag-list">
        {items.map((item, idx) => (
          <li
            key={item}
            draggable
            className={`ped-drag-item${status === "ok" ? " is-ok" : status === "bad" ? " is-bad" : ""}`}
            onDragStart={() => setDragIdx(idx)}
            onDragOver={(e) => e.preventDefault()}
            onDrop={() => {
              if (dragIdx !== null) move(dragIdx, idx);
              setDragIdx(null);
            }}
          >
            <span className="ped-drag-text">{item}</span>
            <span className="ped-drag-btns">
              <button type="button" aria-label="上移" disabled={idx === 0} onClick={() => move(idx, idx - 1)}>↑</button>
              <button type="button" aria-label="下移" disabled={idx === items.length - 1} onClick={() => move(idx, idx + 1)}>↓</button>
            </span>
          </li>
        ))}
      </ul>
      <div className="ped-actions">
        <button type="button" className="ped-submit-btn" onClick={check}>確認順序</button>
      </div>
      {status !== "idle" && (
        <p className="ped-explain">{status === "ok" ? `✓ ${payload.explanation}` : "順序還差一點，再調整看看。"}</p>
      )}
    </div>
  );
}

/** Primitive 3: Fill (stepwise-derivation with 1-line-at-a-time reveal + faded-worked-example I Do->We Do->You Do) */
export function FillPrimitive({ payload, hintsFaded, onOutcome }: PrimitiveProps<FillPayload>) {
  const [val, setVal] = useState("");
  const [status, setStatus] = useState<"idle" | "ok" | "bad">("idle");
  const [shownLines, setShownLines] = useState(1);
  const [fadeIdx, setFadeIdx] = useState(0);

  const check = () => {
    const clean = val.trim().toLowerCase();
    const ok =
      clean.length >= 2 &&
      payload.acceptedAnswers.some(
        (ans) => ans.toLowerCase().includes(clean) || clean.includes(ans.toLowerCase()),
      );
    setStatus(ok ? "ok" : "bad");
    onOutcome(ok);
  };

  const totalDerive = payload.derivationLines?.length ?? 0;
  const activeFade = payload.fadedSteps?.[fadeIdx];

  return (
    <div className="ped-primitive">
      {payload.derivationLines && totalDerive > 0 && (
        <div className="ped-derive-box">
          {payload.derivationLines.slice(0, shownLines).map((line, i) => (
            <div key={line} className={`ped-derive-line${i === shownLines - 1 ? " is-new" : ""}`}>
              {line}
            </div>
          ))}
          {shownLines < totalDerive && (
            <button
              type="button"
              className="ped-swap-btn"
              onClick={() => setShownLines((n) => Math.min(totalDerive, n + 1))}
            >
              顯示下一行推導（{shownLines}/{totalDerive}）
            </button>
          )}
        </div>
      )}
      {payload.fadedSteps && payload.fadedSteps.length > 0 && (
        <div className="ped-fade-tabs">
          {payload.fadedSteps.map((st, idx) => (
            <button
              key={st.stage}
              type="button"
              className={`ped-stage-pill${idx === fadeIdx ? " is-active" : ""}`}
              onClick={() => setFadeIdx(idx)}
            >
              {st.stage === "I Do" ? "示範階段" : st.stage === "We Do" ? "引導階段" : "獨立完成"}
            </button>
          ))}
          {activeFade && <p className="ped-hint">{activeFade.text}</p>}
        </div>
      )}
      <p className="ped-prompt">
        {payload.templateBefore}
        <input
          type="text"
          className="ped-fill-input"
          value={val}
          placeholder={payload.placeholder}
          onChange={(e) => {
            setVal(e.target.value);
            setStatus("idle");
          }}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") check();
          }}
        />
        {payload.templateAfter}
      </p>
      {!hintsFaded && status !== "ok" && <p className="ped-hint">{payload.hint}</p>}
      <div className="ped-actions">
        <button type="button" className="ped-submit-btn" disabled={!val.trim()} onClick={check}>檢查填空</button>
      </div>
      {status !== "idle" && (
        <p className="ped-explain">{status === "ok" ? `✓ ${payload.explanation}` : "再核對一下核心專有名詞。"}</p>
      )}
    </div>
  );
}

/** Primitive 4: Tune (living-equation-tune, controlled-ab-experiment with A/B baseline comparison) */
export function TunePrimitive({ payload, hintsFaded, onOutcome }: PrimitiveProps<TunePayload>) {
  const [val, setVal] = useState(payload.initialValue);
  const [checked, setChecked] = useState<"idle" | "ok" | "bad">("idle");
  const inRange = val >= payload.targetMin && val <= payload.targetMax;
  const base = payload.baselineValue;

  return (
    <div className="ped-primitive">
      <p className="ped-prompt">{payload.prompt}</p>
      {!hintsFaded && checked === "idle" && <p className="ped-hint">{payload.hint}</p>}
      {base !== undefined && (
        <div className="ped-ab-grid">
          <div className="ped-ab-card">
            <span>對照組（固定基線）</span>
            <strong>{base.toFixed(2)}{payload.unit}</strong>
          </div>
          <div className="ped-ab-card is-exp">
            <span>實驗組（差值 {val - base >= 0 ? "+" : ""}{(val - base).toFixed(2)}）</span>
            <strong>{val.toFixed(2)}{payload.unit}</strong>
          </div>
        </div>
      )}
      <div className="ped-tune-row">
        <label className="ped-tune-label">
          <span>{payload.paramLabel}</span>
          <strong>{val.toFixed(2)}{payload.unit}</strong>
        </label>
        <input
          type="range"
          min={payload.min}
          max={payload.max}
          step={payload.step}
          value={val}
          onChange={(e) => {
            setVal(Number(e.target.value));
            setChecked("idle");
          }}
        />
      </div>
      <div className="ped-actions">
        <button
          type="button"
          className="ped-submit-btn"
          onClick={() => {
            setChecked(inRange ? "ok" : "bad");
            onOutcome(inRange);
          }}
        >
          鎖定觀察
        </button>
      </div>
      {checked !== "idle" && (
        <p className="ped-explain">
          {checked === "ok"
            ? `✓ ${payload.explanation}`
            : `目前 ${val.toFixed(2)} 尚未進入目標穩定帶（${payload.targetMin}–${payload.targetMax}）。`}
        </p>
      )}
    </div>
  );
}

/** Primitive 5: Speak / Express (architecture-tradeoff-debate, feynman-teachback) */
export function SpeakPrimitive({ payload, hintsFaded, onOutcome }: PrimitiveProps<SpeakPayload>) {
  const [text, setText] = useState("");
  const [done, setDone] = useState(false);

  const submit = () => {
    const ok = text.trim().length >= 8;
    setDone(true);
    onOutcome(ok);
  };

  return (
    <div className="ped-primitive">
      <p className="ped-prompt">{payload.prompt}</p>
      {!hintsFaded && (
        <ul className="ped-speak-points">
          {payload.keyPoints.map((pt) => (
            <li key={pt}>{pt}</li>
          ))}
        </ul>
      )}
      <textarea
        className="ped-speak-box"
        rows={3}
        value={text}
        placeholder="用自己的話簡短說出核心因果與取捨…"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => e.stopPropagation()}
      />
      <div className="ped-actions">
        <button type="button" className="ped-submit-btn" disabled={text.trim().length < 4} onClick={submit}>
          送出表達
        </button>
      </div>
      {done && <p className="ped-explain">✓ {payload.explanation}</p>}
    </div>
  );
}

export function PedagogyPrimitiveView({
  payload,
  hintsFaded,
  onOutcome,
}: PrimitiveProps<MoveInteractionPayload>) {
  switch (payload.kind) {
    case "select":
      return <SelectPrimitive payload={payload} hintsFaded={hintsFaded} onOutcome={onOutcome} />;
    case "drag":
      return <DragPrimitive payload={payload} hintsFaded={hintsFaded} onOutcome={onOutcome} />;
    case "fill":
      return <FillPrimitive payload={payload} hintsFaded={hintsFaded} onOutcome={onOutcome} />;
    case "tune":
      return <TunePrimitive payload={payload} hintsFaded={hintsFaded} onOutcome={onOutcome} />;
    case "speak":
      return <SpeakPrimitive payload={payload} hintsFaded={hintsFaded} onOutcome={onOutcome} />;
  }
}
