import { useEffect } from "react";
import type { DataCenterBaySpec, DataCenterNpcSpec } from "./DataCenterScene";
import { getMasterNpc, getMissionsForBay, type DataCenterStageMission } from "./k8sMasteryData";

interface BayMissionDrawerProps {
  bay: DataCenterBaySpec;
  missions?: DataCenterStageMission[];
  npcs?: DataCenterNpcSpec[];
  completedStageIds: string[];
  activeMissionId: string | null;
  masterWalkState: "idle" | "walking" | "arrived";
  arrivedMasterName: string | null;
  stepProgressByStage: Record<string, number>;
  terminalLogByStage: Record<string, string>;
  onUpdateStageProgress: (stageId: string, nextStepCount: number, terminalLog: string) => void;
  onSelectMission: (stageId: string) => void;
  onCallMaster: (bayId: string, masterId: string) => void;
  onOpenLecture: (topicId: string) => void;
  onCompleteMission: (mission: DataCenterStageMission) => void;
  onClose: () => void;
}

export function BayMissionDrawer({
  bay,
  missions: customMissions,
  npcs: customNpcs,
  completedStageIds,
  activeMissionId,
  masterWalkState,
  arrivedMasterName,
  stepProgressByStage,
  terminalLogByStage,
  onUpdateStageProgress,
  onSelectMission,
  onCallMaster,
  onOpenLecture,
  onCompleteMission,
  onClose,
}: BayMissionDrawerProps) {
  const missions = customMissions ?? getMissionsForBay(bay.id);
  const current =
    missions.find((m) => m.stageId === activeMissionId) ??
    missions.find((m) => !completedStageIds.includes(m.stageId)) ??
    missions[0];

  if (!current) return null;

  const isDone = completedStageIds.includes(current.stageId);
  const completedSteps = isDone ? current.steps.length : (stepProgressByStage[current.stageId] ?? 0);
  const terminalText =
    terminalLogByStage[current.stageId] ??
    `$ status --bay ${bay.code}  # 點選下方排查步驟執行`;
  const master =
    customNpcs?.find((n) => n.id === current.masterId) ??
    getMasterNpc(current.masterId);

  const handleStep = (idx: number) => {
    const step = current.steps[idx];
    if (idx < completedSteps) {
      onUpdateStageProgress(current.stageId, completedSteps, step.output);
      return;
    }
    if (idx > completedSteps) {
      onUpdateStageProgress(
        current.stageId,
        completedSteps,
        step.prereqHint ?? "請先完成前一個排查步驟。",
      );
      return;
    }
    onUpdateStageProgress(current.stageId, idx + 1, step.output);
  };

  // Spacebar (IME-safe via e.code) advances the next troubleshooting step or verifies completion
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || e.code !== "Space") return;
      if (e.target instanceof HTMLElement && e.target.closest("input,textarea,select")) return;
      e.preventDefault();
      if (document.activeElement instanceof HTMLElement && document.activeElement.tagName === "BUTTON") {
        document.activeElement.blur();
      }
      if (completedSteps < current.steps.length) {
        handleStep(completedSteps);
      } else {
        onCompleteMission(current);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [current, completedSteps]);

  return (
    <aside className="bay-mission-drawer lore-reticle-panel" aria-label={`${bay.code} ${bay.title} 機櫃實戰`}>
      <div className="bay-drawer-head" style={{ borderLeftColor: bay.accentHex }}>
        <div>
          <h2 className="bay-drawer-title">
            {bay.code} · {bay.title}
          </h2>
        </div>
        <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
          ×
        </button>
      </div>

      {/* Compact Stage Selector inside this Bay */}
      {missions.length > 1 && (
        <div className="bay-mission-tabs" role="tablist" aria-label="本區實戰關卡">
          {missions.map((m) => {
            const done = completedStageIds.includes(m.stageId);
            return (
              <button
                key={m.stageId}
                type="button"
                role="tab"
                className="sub-pill bay-stage-pill"
                aria-pressed={m.stageId === current.stageId}
                onClick={() => onSelectMission(m.stageId)}
              >
                {done ? "✓ " : ""}
                {m.title}
              </button>
            );
          })}
        </div>
      )}

      {/* Junior Engineer Incident Cry (Real-world mission trigger) */}
      <div className="junior-cry-box">
        <div className="junior-cry-who">
          {bay.courseId === "robotics-control" ? "機構實習生" : "菜鳥工程師"} · {current.juniorName}
        </div>
        <p className="junior-cry-text">「{current.juniorCry}」</p>
      </div>

      {/* Master Walk-Over Guidance Card (Compact so troubleshooting steps stay 100% visible!) */}
      {masterWalkState === "walking" && (
        <div className="master-guide-box walking">
          <strong>{master.name} 正在沿走道走過來…</strong>
        </div>
      )}
      {masterWalkState === "arrived" && (
        <div className="master-guide-box arrived">
          <div className="master-guide-head">
            <strong>{arrivedMasterName ?? current.masterName}</strong>
            <span>{current.masterTitle}</span>
          </div>
          <p className="master-hint-line">{current.masterSocraticHint}</p>
          <button
            type="button"
            className="secondary-btn master-lecture-btn"
            onClick={() => onOpenLecture(current.lectureTopicId)}
          >
            前往數位講堂聽原理解說 →
          </button>
        </div>
      )}

      {/* Hands-on Cluster Terminal */}
      <div className="bay-terminal-box">
        <pre className="bay-terminal-out">{terminalText}</pre>
      </div>

      <div className="bay-steps-stack" role="group" aria-label="叢集排查步驟">
        {current.steps.map((st, idx) => (
          <button
            key={st.id}
            type="button"
            className="bay-step-btn"
            aria-pressed={idx < completedSteps}
            onClick={() => handleStep(idx)}
          >
            <span>{idx < completedSteps ? "✓" : "○"}</span>
            <span>{st.label}</span>
          </button>
        ))}
      </div>

      {/* Footer: Solo Fix Completion OR Call Master Over in 3D (NO duplicate lecture button once master arrived!) */}
      <div className="bay-drawer-footer">
        {completedSteps >= current.steps.length ? (
          <button
            type="button"
            className="primary-btn bay-primary-full"
            onClick={() => onCompleteMission(current)}
          >
            {isDone ? "已完成修復 · 再次演練（空白鍵）" : "驗證修復並點亮機櫃綠燈（空白鍵）"}
          </button>
        ) : masterWalkState !== "arrived" ? (
          <div className="bay-help-row">
            <button
              type="button"
              className="secondary-btn"
              disabled={masterWalkState === "walking"}
              onClick={() => onCallMaster(bay.id, current.masterId)}
            >
              {masterWalkState === "walking"
                ? `${current.masterName} 走過來中…`
                : `呼叫 ${current.masterName} 過來指導`}
            </button>
            <button
              type="button"
              className="secondary-btn"
              onClick={() => onOpenLecture(current.lectureTopicId)}
            >
              前往數位講堂
            </button>
          </div>
        ) : null}
      </div>
    </aside>
  );
}
