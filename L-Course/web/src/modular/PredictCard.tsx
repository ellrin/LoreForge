import { useRef, useState } from "react";
import { sketchCloseness, type Predict, type PredictSketch } from "./predictions";

const W = 480;
const H = 250;
const PAD = 30;
const px = (x: number) => PAD + x * (W - PAD * 2);
const py = (y: number) => H - PAD - y * (H - PAD * 2);

/** 先猜再看。`answered` 是第一次猜的結果（0–100），之後只看不改。 */
export function PredictCard({ predict, answered, onAnswer }: { predict: Predict; answered: boolean; onAnswer: (closeness: number) => void }) {
  const [picked, setPicked] = useState<number | null>(null);
  return (
    <div className="predict-card" key={predict.id}>
      <strong className="predict-question">{predict.question}</strong>
      {predict.kind === "choice" ? (
        <div className="predict-options">
          {predict.options.map((o, i) => (
            <button key={o} type="button" disabled={answered} aria-pressed={picked === i}
              className={`zen-quiz-opt${answered ? (i === predict.answer ? " correct" : picked === i ? " wrong" : "") : ""}`}
              onClick={() => { setPicked(i); onAnswer(i === predict.answer ? 100 : 0); }}>
              <span className="zen-opt-letter">{String.fromCharCode(65 + i)}.</span><span className="zen-opt-body">{o}</span>
              {answered && i === predict.answer && <span className="zen-opt-mark">✓</span>}
            </button>
          ))}
        </div>
      ) : <Sketch predict={predict} answered={answered} onAnswer={onAnswer} />}
      {answered && <p className="predict-explain" role="status">{predict.explanation}</p>}
    </div>
  );
}

function Sketch({ predict, answered, onAnswer }: { predict: PredictSketch; answered: boolean; onAnswer: (closeness: number) => void }) {
  const svg = useRef<SVGSVGElement | null>(null);
  const [line, setLine] = useState<Array<{ x: number; y: number }>>([]);
  const drawing = useRef(false);
  const at = (e: React.PointerEvent) => {
    const r = svg.current!.getBoundingClientRect();
    const k = Math.min(r.width / W, r.height / H);
    const x = (e.clientX - r.left - (r.width - W * k) / 2) / k;
    const y = (e.clientY - r.top - (r.height - H * k) / 2) / k;
    const clamp = (v: number) => Math.max(0, Math.min(1, v));
    return { x: clamp((x - PAD) / (W - PAD * 2)), y: clamp((H - PAD - y) / (H - PAD * 2)) };
  };
  const path = (p: Array<{ x: number; y: number }>) => p.map((q, i) => `${i ? "L" : "M"}${px(q.x).toFixed(1)} ${py(q.y).toFixed(1)}`).join(" ");
  const truth = Array.from({ length: 121 }, (_, i) => ({ x: i / 120, y: Math.max(0, Math.min(1, predict.truth(i / 120))) }));
  const wide = line.length > 1 && line[line.length - 1].x - line[0].x > 0.5;
  return (
    <>
      <svg ref={svg} className="predict-sketch" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${predict.yLabel}對${predict.xLabel}`}
        onPointerDown={(e) => { if (answered) return; e.currentTarget.setPointerCapture(e.pointerId); drawing.current = true; setLine([at(e)]); }}
        onPointerMove={(e) => {
          if (!drawing.current || answered) return;
          const p = at(e);
          // only forward in time: one value for each x
          setLine((l) => (l.length === 0 || p.x > l[l.length - 1].x + 0.004 ? [...l, p] : l));
        }}
        onPointerUp={() => { drawing.current = false; }}>
        <path className="axis" d={`M${PAD} ${PAD / 2} V${H - PAD} H${W - PAD / 2}`} />
        <text x={W - PAD / 2} y={H - 9} textAnchor="end">{predict.xLabel}</text>
        <text x={PAD + 6} y={PAD / 2 + 9}>{predict.yLabel}</text>
        {predict.guide && <><path className="guide" d={`M${PAD} ${py(predict.guide.y)} H${W - PAD / 2}`} /><text x={W - PAD / 2} y={py(predict.guide.y) - 6} textAnchor="end">{predict.guide.label}</text></>}
        {answered && <path className="truth" d={path(truth)} />}
        {line.length > 1 && <path className="mine" d={path(line)} />}
        {line.length === 0 && !answered && <text className="hint" x={W / 2} y={H / 2} textAnchor="middle">從左到右，畫出你的猜測</text>}
      </svg>
      {!answered && line.length > 1 && (
        <button type="button" className="zen-next-btn predict-check" disabled={!wide} onClick={() => onAnswer(Math.round(sketchCloseness(line, predict.truth) * 100))}>
          {wide ? "對答案" : "畫到右邊"}
        </button>
      )}
    </>
  );
}
