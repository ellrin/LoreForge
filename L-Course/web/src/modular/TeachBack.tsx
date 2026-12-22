import { useState } from "react";
import { api, ApiError, messageOf } from "./api";
import { getSpeechRecognitionCtor } from "./DigitalLectureBoard";

interface Props {
  districtId: string;
  topicId: string;
  title: string;
  keyPoints: string[];
  onSelfCheck: (covered: number, total: number) => void;
  onDone: () => void;
}

const listenOnce = (put: (text: string) => void) => {
  const Ctor = getSpeechRecognitionCtor();
  if (!Ctor) return;
  const rec = new Ctor();
  rec.lang = "zh-TW"; rec.interimResults = false; rec.maxAlternatives = 1;
  rec.onresult = (ev) => put(Array.from(ev.results, (r) => r[0]?.transcript ?? "").join(""));
  rec.start();
};

/** 講給 Echo 聽：用自己的話講一遍，對照重點，補一個洞。 */
export function TeachBack({ districtId, topicId, title, keyPoints, onSelfCheck, onDone }: Props) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<{ covered: number[]; question: string } | null>(null);
  /** No model to listen: the learner ticks what they said. */
  const [self, setSelf] = useState<Set<number> | null>(null);

  const send = async () => {
    setBusy(true); setError(null);
    try {
      setResult(await api("/api/teachback", "POST", { districtId, topicId, title, keyPoints, text }));
    } catch (e) {
      if (e instanceof ApiError && (e.status === 503 || e.status === 0)) setSelf(new Set());
      else setError(messageOf(e));
    }
    setBusy(false);
  };

  if (result || self) {
    return (
      <div className="teach-back">
        <p className="teach-echo"><strong>Echo：</strong>{result ? result.question : "我這次沒辦法幫你對，自己勾一下剛剛有講到的。"}</p>
        <ul className="teach-points">
          {keyPoints.map((k, i) => {
            const on = result ? result.covered.includes(i) : self!.has(i);
            return (
              <li key={k} className={on ? "on" : ""}>
                {self ? (
                  <label><input type="checkbox" checked={on} onChange={() => { const s = new Set(self); if (on) s.delete(i); else s.add(i); setSelf(s); }} />{k.split("\n")[0]}</label>
                ) : <><span aria-hidden="true">{on ? "✓" : "○"}</span>{k.split("\n")[0]}</>}
              </li>
            );
          })}
        </ul>
        <div className="zen-after-actions">
          <button type="button" className="zen-top-btn" onClick={() => { setResult(null); setSelf(null); }}>再講一次</button>
          <button type="button" className="zen-next-btn" onClick={() => { if (self) onSelfCheck(self.size, keyPoints.length); onDone(); }}>講完了</button>
        </div>
      </div>
    );
  }
  return (
    <div className="teach-back">
      <p className="teach-echo"><strong>Echo：</strong>我沒去上課，用一分鐘教我「{title}」好嗎？</p>
      <textarea className="text-area" rows={7} value={text} autoFocus onChange={(e) => setText(e.target.value)} placeholder="用自己的話說" aria-label="用自己的話說" />
      {error && <p className="panel-problem" role="alert">{error}</p>}
      <div className="zen-after-actions">
        {getSpeechRecognitionCtor() && <button type="button" className="zen-top-btn" onClick={() => listenOnce((t) => setText((v) => (v ? `${v} ${t}` : t)))}>用說的</button>}
        <button type="button" className="zen-top-btn" onClick={onDone}>這次先不講</button>
        <button type="button" className="zen-next-btn" disabled={busy || text.trim().length < 10} onClick={() => void send()}>{busy ? "Echo 在想" : "講完了"}</button>
      </div>
    </div>
  );
}
