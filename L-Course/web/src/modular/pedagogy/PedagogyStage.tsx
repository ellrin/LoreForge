import { useMemo, useState } from "react";
import {
  ALL_PEDAGOGY_MOVE_IDS,
  PEDAGOGY_MOVES,
  buildMovePayload,
  nextAdaptiveState,
} from "./engine";
import { PedagogyPrimitiveView } from "./primitives";
import {
  INITIAL_ADAPTIVE_STATE,
  type AdaptiveScaffoldState,
  type PedagogyBeatSpec,
  type PedagogyMoveId,
} from "./types";

interface PedagogyStageProps {
  beat: PedagogyBeatSpec;
  /** Optional takeaway/keywords so manually switching to any of the 14 moves stays grounded */
  takeaway?: string;
  keywords?: string[];
  onAttempt?: (moveId: string, correct: boolean) => void;
}

/**
 * Constructive pedagogy move runner:
 * - Drives all 14 moves via the 5 shared primitives (select / drag / fill / tune / speak).
 * - One-click「換個方式」swaps cleanly between movePrimary and moveFallback.
 * - Clean 14-move selector lets learners try any constructive move directly on the lecture board.
 * - Adaptive scaffolding: 2 consecutive wrong answers auto-reveal worked example;
 *   2 consecutive correct answers auto-fade hints.
 */
export function PedagogyStage({ beat, takeaway, keywords, onAttempt }: PedagogyStageProps) {
  const [useFallback, setUseFallback] = useState(false);
  const [customMove, setCustomMove] = useState<PedagogyMoveId | null>(null);
  const [scaffold, setScaffold] = useState<AdaptiveScaffoldState>(INITIAL_ADAPTIVE_STATE);

  const activeMoveId: PedagogyMoveId = customMove ?? (useFallback ? beat.moveFallback : beat.movePrimary);
  const meta = PEDAGOGY_MOVES[activeMoveId];

  const payload = useMemo(() => {
    if (!customMove) return useFallback ? beat.fallbackPayload : beat.primaryPayload;
    if (customMove === beat.movePrimary) return beat.primaryPayload;
    if (customMove === beat.moveFallback) return beat.fallbackPayload;
    return buildMovePayload(
      customMove,
      beat.heading,
      takeaway || beat.workedExample,
      keywords?.length ? keywords : [beat.heading],
    );
  }, [customMove, useFallback, beat, takeaway, keywords]);

  const swapTargetId =
    customMove !== null
      ? PEDAGOGY_MOVES[customMove].defaultFallback
      : useFallback
        ? beat.movePrimary
        : beat.moveFallback;

  return (
    <section className="ped-stage" aria-label={`建構式演練：${meta.labelZh}`} data-move-id={activeMoveId}>
      <header className="ped-stage-head">
        <div className="ped-stage-meta">
          <select
            className="ped-move-select"
            aria-label="切換 14 種教學招式"
            value={activeMoveId}
            onChange={(e) => {
              setCustomMove(e.target.value as PedagogyMoveId);
              setUseFallback(false);
            }}
          >
            {ALL_PEDAGOGY_MOVE_IDS.map((id) => (
              <option key={id} value={id}>
                {PEDAGOGY_MOVES[id].labelZh}
              </option>
            ))}
          </select>
          {scaffold.hintsFaded && <span className="ped-fade-badge">提示已撤除</span>}
        </div>
        <button
          type="button"
          className="ped-swap-btn"
          onClick={() => {
            if (customMove !== null) {
              setCustomMove(PEDAGOGY_MOVES[customMove].defaultFallback);
            } else {
              setUseFallback((v) => !v);
            }
          }}
        >
          換個方式（{PEDAGOGY_MOVES[swapTargetId].labelZh}）
        </button>
      </header>

      <PedagogyPrimitiveView
        key={`${beat.id}-${activeMoveId}`}
        payload={payload}
        hintsFaded={scaffold.hintsFaded}
        onOutcome={(correct) => {
          setScaffold((prev) => nextAdaptiveState(prev, correct));
          onAttempt?.(activeMoveId, correct);
        }}
      />

      {scaffold.showWorkedExample && (
        <aside className="ped-worked-example" role="status">
          <strong>退回完整示範</strong>
          <p>{beat.workedExample}</p>
        </aside>
      )}
    </section>
  );
}
