import { useEffect } from "react";
import type { DataCenterBaySpec, DataCenterNpcSpec } from "./DataCenterScene";
import { DIAGNOSES } from "./diagnosis";
import { getMasterNpc, getMissionsForBay, type DataCenterStageMission } from "./k8sMasteryData";

/** Where the learner is in one incident; kept by the app so a visit to the lecture hall loses nothing. */
export interface DiagnosisState {
  seen: number[];
  phase: "check" | "cause" | "fix" | "done";
  wrongCauses: number[];
  wrongFixes: number[];
  log: string;
}
export const FRESH: DiagnosisState = { seen: [], phase: "check", wrongCauses: [], wrongFixes: [], log: "" };

interface BayMissionDrawerProps {
  bay: DataCenterBaySpec;
  missions?: DataCenterStageMission[];
  npcs?: DataCenterNpcSpec[];
  completedStageIds: string[];
  activeMissionId: string | null;
  masterWalkState: "idle" | "walking" | "arrived";
  arrivedMasterName: string | null;
  progress: Record<string, DiagnosisState>;
  onProgress: (stageId: string, next: DiagnosisState) => void;
  onSelectMission: (stageId: string) => void;
  onCallMaster: (bayId: string, masterId: string) => void;
  onOpenLecture: (topicId: string) => void;
  onCompleteMission: (mission: DataCenterStageMission, score: { right: number; total: number }) => void;
  onClose: () => void;
}

/** 看到對的證據、一次說對原因、一次修好：各一分。 */
const scoreOf = (s: DiagnosisState, key: number) => ({ right: Number(s.seen.includes(key)) + Number(s.wrongCauses.length === 0) + Number(s.wrongFixes.length === 0), total: 3 });

export function BayMissionDrawer({
  bay, missions: customMissions, npcs: customNpcs, completedStageIds, activeMissionId, masterWalkState, arrivedMasterName,
  progress, onProgress, onSelectMission, onCallMaster, onOpenLecture, onCompleteMission, onClose,
}: BayMissionDrawerProps) {
  const missions = customMissions ?? getMissionsForBay(bay.id);
  const current =
    missions.find((m) => m.stageId === activeMissionId) ??
    missions.find((m) => !completedStageIds.includes(m.stageId)) ??
    missions[0];
  const data = current && DIAGNOSES[current.stageId];
  const state = (current && progress[current.stageId]) ?? FRESH;
  const cleared = !!current && completedStageIds.includes(current.stageId);
  const finish = () => { if (current && data) onCompleteMission(current, scoreOf(state, data.checks.findIndex((c) => c.key))); };

  useEffect(() => {
    if (state.phase !== "done" || cleared) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || e.code !== "Space") return;
      e.preventDefault();
      finish();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  if (!current || !data) return null;
  const set = (patch: Partial<DiagnosisState>) => onProgress(current.stageId, { ...state, ...patch });
  const master = customNpcs?.find((n) => n.id === current.masterId) ?? getMasterNpc(current.masterId);

  const title = { check: "先查什麼？", cause: "你判斷是什麼原因？", fix: "怎麼修？", done: "" }[state.phase];
  const options = state.phase === "check"
    ? data.checks.map((c, i) => ({ text: c.label, on: state.seen.includes(i), off: false, pick: () => set({ seen: [...new Set([...state.seen, i])], log: c.output }) }))
    : state.phase === "done" ? [] : data[state.phase === "cause" ? "causes" : "fixes"].map((o, i) => {
      const cause = state.phase === "cause";
      const wrong = cause ? state.wrongCauses : state.wrongFixes;
      return {
        text: o.text, on: false, off: wrong.includes(i),
        pick: () => set(o.ok
          ? { phase: cause ? "fix" : "done", log: o.result }
          : { [cause ? "wrongCauses" : "wrongFixes"]: [...wrong, i], log: o.result }),
      };
    });

  return (
    <aside className="bay-mission-drawer lore-reticle-panel" aria-label={`${bay.code} ${bay.title} 機櫃實戰`}>
      <div className="bay-drawer-head" style={{ borderLeftColor: bay.accentHex }}>
        <h2 className="bay-drawer-title">{bay.code} · {bay.title}</h2>
        <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>×</button>
      </div>

      {missions.length > 1 && (
        <div className="bay-mission-tabs" role="tablist" aria-label="本區實戰關卡">
          {missions.map((m) => (
            <button key={m.stageId} type="button" role="tab" className="sub-pill bay-stage-pill" aria-pressed={m.stageId === current.stageId} onClick={() => onSelectMission(m.stageId)}>
              {completedStageIds.includes(m.stageId) ? "✓ " : ""}{m.title}
            </button>
          ))}
        </div>
      )}

      <div className="junior-cry-box">
        <div className="junior-cry-who">{bay.courseId === "robotics-control" ? "機構實習生" : "菜鳥工程師"} · {current.juniorName}</div>
        <p className="junior-cry-text">「{current.juniorCry}」</p>
      </div>

      {masterWalkState === "walking" && (
        <div className="master-guide-box walking"><strong>{master.name} 正在沿走道走過來…</strong></div>
      )}
      {masterWalkState === "arrived" && (
        <div className="master-guide-box arrived">
          <div className="master-guide-head"><strong>{arrivedMasterName ?? current.masterName}</strong><span>{current.masterTitle}</span></div>
          <p className="master-hint-line">{current.masterSocraticHint}</p>
          <button type="button" className="secondary-btn master-lecture-btn" onClick={() => onOpenLecture(current.lectureTopicId)}>前往數位講堂聽原理解說 →</button>
        </div>
      )}

      {state.log && <div className="bay-terminal-box"><pre className="bay-terminal-out" aria-live="polite">{state.log}</pre></div>}

      {options.length > 0 && (
        <div className="bay-steps-stack" role="group" aria-label={title}>
          <strong className="bay-ask">{title}</strong>
          {options.map((o) => (
            <button key={o.text} type="button" className={`bay-step-btn${o.off ? " is-ruled-out" : ""}`} aria-pressed={o.on} disabled={o.off} onClick={o.pick}>
              <span aria-hidden="true">{o.on ? "✓" : o.off ? "✕" : "○"}</span><span>{o.text}</span>
            </button>
          ))}
        </div>
      )}

      <div className="bay-drawer-footer">
        {state.phase === "done" ? (
          <button type="button" className="primary-btn bay-primary-full" onClick={() => { if (cleared) set(FRESH); else finish(); }}>
            {cleared ? "再查一次" : "修好了，點亮機櫃（空白鍵）"}
          </button>
        ) : state.phase === "check" && state.seen.length > 0 ? (
          <button type="button" className="primary-btn bay-primary-full" onClick={() => set({ phase: "cause" })}>我知道原因了</button>
        ) : masterWalkState !== "arrived" ? (
          <div className="bay-help-row">
            <button type="button" className="secondary-btn" disabled={masterWalkState === "walking"} onClick={() => onCallMaster(bay.id, current.masterId)}>
              {masterWalkState === "walking" ? `${current.masterName} 走過來中…` : `請 ${current.masterName} 過來指導`}
            </button>
            <button type="button" className="secondary-btn" onClick={() => onOpenLecture(current.lectureTopicId)}>前往數位講堂</button>
          </div>
        ) : null}
      </div>
    </aside>
  );
}
