import { useState } from "react";
import type { LayoutPreset } from "../../../contracts/types";
import { COURSE_TEMPLATES, type DistrictOption } from "./blueprintData";
import type { ChronPlanResult } from "./ReviewLorePanel";

const LAYOUT_LABELS: Record<LayoutPreset, string> = {
  "linear-avenue": "直街",
  "central-plaza": "廣場",
  "branching-campus": "分叉",
};

export async function createChronPlanForDistrict(
  district: DistrictOption,
  targetDeadline: string | null,
): Promise<ChronPlanResult> {
  const stagesPayload = district.buildings.map((b) => ({
    stageId: b.stageId,
    title: b.title,
    concepts: [],
  }));

  try {
    const res = await fetch("/api/lore/chron/create-plan", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        districtId: district.id,
        title: district.title,
        stages: stagesPayload,
        targetDeadline,
        brainDomain: district.id,
      }),
    });
    if (res.ok) {
      const data = await res.json();
      if (data?.plan) {
        return data.plan as ChronPlanResult;
      }
    }
  } catch {
    // Offline / static preview fallback below
  }

  const today = new Date();
  let totalDays = 0;
  if (targetDeadline) {
    const dl = new Date(`${targetDeadline}T00:00:00`);
    totalDays = Math.max(stagesPayload.length, Math.round((dl.getTime() - today.getTime()) / 86400000));
  }
  const reviewBuf =
    targetDeadline && totalDays >= stagesPayload.length + 2 ? Math.max(1, Math.round(totalDays * 0.15)) : 0;
  const usable = Math.max(1, totalDays - reviewBuf);
  const schedule = stagesPayload.map((st, idx) => {
    let suggestedDate: string | null = null;
    if (targetDeadline) {
      const step = Math.max(1, Math.round(((idx + 1) / stagesPayload.length) * usable));
      const d = new Date(today);
      d.setDate(d.getDate() + step);
      suggestedDate = d.toISOString().slice(0, 10);
    }
    return {
      title: `${String(idx + 1).padStart(2, "0")}. ${st.title}`,
      suggestedDate,
      kind: "stage",
    };
  });
  if (targetDeadline) {
    schedule.push({
      title: "總複習與裸考實戰檢核",
      suggestedDate: targetDeadline,
      kind: "review",
    });
  }
  return {
    projectName: `${district.title} 學習計畫`,
    hasDeadline: Boolean(targetDeadline),
    targetDeadline,
    milestoneCount: schedule.length + 1,
    schedule,
  };
}

interface HomeViewProps {
  darkMode: boolean;
  districts: DistrictOption[];
  activeDistrict: DistrictOption | null;
  dueReviewCount: number;
  clearedDistrictCount: number;
  onEnterMap: () => void;
  onContinueDistrict: (id: string) => void;
  onToggleTheme: () => void;
}

export function HomeView({
  darkMode,
  districts,
  activeDistrict,
  dueReviewCount,
  clearedDistrictCount,
  onEnterMap,
  onContinueDistrict,
  onToggleTheme,
}: HomeViewProps) {
  return (
    <main className="academy-screen home-screen">
      <svg className="academy-wire-bg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
        <g stroke="currentColor" strokeWidth="1" fill="none" opacity="0.07">
          <line x1="0" y1="620" x2="1440" y2="620" />
          <line x1="940" y1="0" x2="940" y2="900" />
          <line x1="1180" y1="0" x2="1180" y2="900" />
        </g>
      </svg>

      <header className="academy-topbar">
        <div className="academy-brand-mark">LoreCourse</div>
        <button type="button" className="hud-btn hud-btn-quiet" onClick={onToggleTheme}>
          {darkMode ? "切換淺色" : "切換深色"}
        </button>
      </header>

      <section className="home-hero">
        <h1 className="home-title">數位學院</h1>

        <div className="home-cta-row">
          <button type="button" className="primary-btn home-primary-btn" onClick={onEnterMap}>
            進入學院地圖
          </button>
          {activeDistrict && (
            <button
              type="button"
              className="secondary-btn home-secondary-btn"
              onClick={() => onContinueDistrict(activeDistrict.id)}
            >
              繼續探索 · {activeDistrict.title}
            </button>
          )}
        </div>

        <div className="home-metrics" aria-label="學習現況">
          <div className="home-metric">
            <span className="home-metric-label">課程特區</span>
            <strong className="home-metric-value">{districts.length}</strong>
          </div>
          <div className="home-metric">
            <span className="home-metric-label">今日待複習</span>
            <strong className="home-metric-value">{dueReviewCount}</strong>
          </div>
          <div className="home-metric">
            <span className="home-metric-label">已通關特區</span>
            <strong className="home-metric-value">{clearedDistrictCount}</strong>
          </div>
        </div>
      </section>
    </main>
  );
}

interface WorldMapViewProps {
  darkMode: boolean;
  districts: DistrictOption[];
  chronPlanByDistrict: Record<string, ChronPlanResult | null>;
  clearedByDistrict: Record<string, boolean>;
  statusBanner: string | null;
  onDismissBanner: () => void;
  onBackHome: () => void;
  onEnterDistrict: (district: DistrictOption) => void;
  onChangeDistrictLayout: (id: string, layout: LayoutPreset) => void;
  onOpenCreate: () => void;
  onRequestDelete: (district: DistrictOption) => void;
  onToggleTheme: () => void;
}

export function WorldMapView({
  darkMode,
  districts,
  chronPlanByDistrict,
  clearedByDistrict,
  statusBanner,
  onDismissBanner,
  onBackHome,
  onEnterDistrict,
  onChangeDistrictLayout,
  onOpenCreate,
  onRequestDelete,
  onToggleTheme,
}: WorldMapViewProps) {
  return (
    <main className="academy-screen map-screen">
      <svg className="academy-wire-bg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
        <g stroke="currentColor" strokeWidth="1" fill="none" opacity="0.08">
          <line x1="120" y1="220" x2="1320" y2="220" />
          <line x1="120" y1="480" x2="1320" y2="480" />
          <line x1="120" y1="740" x2="1320" y2="740" />
          <line x1="720" y1="110" x2="720" y2="820" strokeDasharray="4 8" />
        </g>
      </svg>

      <header className="academy-topbar">
        <div className="map-head-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onBackHome}>
            ← 主畫面
          </button>
          <h1 className="map-page-title">學院地圖</h1>
        </div>

        <div className="map-head-right">
          <button type="button" className="primary-btn" onClick={onOpenCreate}>
            + 新增課程特區
          </button>
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onToggleTheme}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>
      </header>

      <div className="map-content">
        {statusBanner && (
          <div className="map-status-banner" role="status">
            <span>{statusBanner}</span>
            <button type="button" className="icon-close" aria-label="關閉提示" onClick={onDismissBanner}>
              ×
            </button>
          </div>
        )}

        {districts.length === 0 ? (
          <div className="map-empty">
            <h2>尚未建立課程特區</h2>
            <p>點擊右上角「+ 新增課程特區」建立第一座學習特區，並同步建立 L-Chron 時間軸。</p>
            <button type="button" className="primary-btn" onClick={onOpenCreate}>
              + 新增課程特區
            </button>
          </div>
        ) : (
          <div className="map-district-grid">
            {districts.map((d) => {
              const chron = chronPlanByDistrict[d.id];
              const cleared = Boolean(clearedByDistrict[d.id]);
              return (
                <article
                  key={d.id}
                  className="district-card"
                  style={{ borderLeftColor: d.accent }}
                >
                  <div className="district-card-head">
                    <div>
                      <h2 className="district-card-title">{d.title}</h2>
                      <div className="district-card-meta">
                        <span>{d.buildings.length} 棟建築</span>
                        {cleared && (
                          <>
                            <span>·</span>
                            <span className="district-meta-ok">已通關</span>
                          </>
                        )}
                        {chron && (
                          <>
                            <span>·</span>
                            <span className="district-meta-chron">
                              已同步 L-Chron{chron.targetDeadline ? `（${chron.targetDeadline}）` : ""}
                            </span>
                          </>
                        )}
                      </div>
                    </div>
                  </div>

                  <p className="district-building-line">
                    {d.buildings.map((b) => b.title).join(" · ")}
                  </p>

                  <div className="district-card-actions">
                    <button
                      type="button"
                      className="secondary-btn map-enter-btn"
                      onClick={() => onEnterDistrict(d)}
                    >
                      進入特區
                    </button>
                    <button
                      type="button"
                      className="danger-ghost-btn"
                      onClick={() => onRequestDelete(d)}
                    >
                      刪除
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </div>
    </main>
  );
}

interface CreateCourseModalProps {
  existingIds: string[];
  onCreate: (district: DistrictOption, syncChron: boolean, deadline: string | null) => Promise<void>;
  onClose: () => void;
}

export function CreateCourseModal({ existingIds, onCreate, onClose }: CreateCourseModalProps) {
  const defaultTemplate =
    COURSE_TEMPLATES.find((t) => !existingIds.includes(t.id)) ?? COURSE_TEMPLATES[0];

  const [selectedTemplateId, setSelectedTemplateId] = useState<string>(defaultTemplate.id);
  const [title, setTitle] = useState<string>(defaultTemplate.title);
  const [layout, setLayout] = useState<LayoutPreset>(defaultTemplate.defaultLayout);
  const [stagesText, setStagesText] = useState<string>(
    defaultTemplate.buildings.map((b) => b.title).join("\n"),
  );
  const [syncChron, setSyncChron] = useState<boolean>(true);
  const [deadline, setDeadline] = useState<string>("");
  const [submitting, setSubmitting] = useState<boolean>(false);

  const applyTemplate = (tplId: string) => {
    setSelectedTemplateId(tplId);
    if (tplId === "custom") {
      setTitle("");
      setLayout("linear-avenue");
      setStagesText("基礎詞彙站\n核心機制館\n實戰操作台\n排錯驗證廳");
      return;
    }
    const found = COURSE_TEMPLATES.find((t) => t.id === tplId);
    if (!found) return;
    setTitle(found.title);
    setLayout(found.defaultLayout);
    setStagesText(found.buildings.map((b) => b.title).join("\n"));
  };

  const parsedStageNames = stagesText
    .split(/[\n,，、]+/)
    .map((s) => s.trim())
    .filter(Boolean)
    .slice(0, 6);

  const canSubmit = title.trim().length > 0 && parsedStageNames.length > 0 && !submitting;

  const handleSubmit = async () => {
    if (!canSubmit) return;
    setSubmitting(true);
    const tpl = COURSE_TEMPLATES.find((t) => t.id === selectedTemplateId);
    let newId =
      tpl && !existingIds.includes(tpl.id)
        ? tpl.id
        : `course-${Date.now().toString(36)}`;
    const cleanTitle = title.trim();
    const district: DistrictOption = {
      id: newId,
      title: cleanTitle,
      shortTitle: cleanTitle.slice(0, 6),
      domain: tpl ? tpl.domain : "custom",
      defaultLayout: layout,
      accent: tpl ? tpl.accent : "#38BDF8",
      buildings: parsedStageNames.map((name, idx) => ({
        id: `${newId}-b${idx + 1}`,
        stageId: tpl?.buildings[idx]?.stageId ?? `${newId}-stage-${idx + 1}`,
        title: name,
        powerState: idx < 2 ? "lit" : idx === parsedStageNames.length - 1 ? "alert" : "dim",
      })),
    };
    await onCreate(district, syncChron, syncChron && deadline.trim() ? deadline.trim() : null);
    setSubmitting(false);
  };

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal create-course-modal" role="dialog" aria-modal="true" aria-label="新增課程特區">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">新增課程特區</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        <div className="form-section">
          <span className="form-label">選擇課程範本</span>
          <div className="sub-pills">
            {COURSE_TEMPLATES.map((tpl) => (
              <button
                key={tpl.id}
                type="button"
                className="sub-pill"
                aria-pressed={selectedTemplateId === tpl.id}
                onClick={() => applyTemplate(tpl.id)}
              >
                {tpl.title}
              </button>
            ))}
            <button
              type="button"
              className="sub-pill"
              aria-pressed={selectedTemplateId === "custom"}
              onClick={() => applyTemplate("custom")}
            >
              自訂課程
            </button>
          </div>
        </div>

        <div className="form-two-col">
          <label className="form-field">
            <span className="form-label">特區名稱</span>
            <input
              type="text"
              className="text-input"
              placeholder="例如：機器人控制特區"
              value={title}
              onChange={(e) => setTitle(e.target.value)}
            />
          </label>

          <div className="form-field">
            <span className="form-label">街區排法</span>
            <div className="seg-row">
              {(["linear-avenue", "central-plaza", "branching-campus"] as const).map((preset) => (
                <button
                  key={preset}
                  type="button"
                  className="seg-btn"
                  aria-pressed={layout === preset}
                  onClick={() => setLayout(preset)}
                >
                  {LAYOUT_LABELS[preset]}
                </button>
              ))}
            </div>
          </div>
        </div>

        <label className="form-field">
          <span className="form-label">建築與關卡清單（每行一棟，最多 6 棟）</span>
          <textarea
            className="text-area"
            rows={6}
            value={stagesText}
            onChange={(e) => setStagesText(e.target.value)}
          />
        </label>

        <div className="chron-sync-box">
          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={syncChron}
              onChange={(e) => setSyncChron(e.target.checked)}
            />
            <span>同步建立 L-Chron 學習時間軸（將以上關卡轉為專案里程碑）</span>
          </label>

          {syncChron && (
            <div className="chron-deadline-row">
              <label htmlFor="create-chron-deadline" className="form-label">
                建議截止日（選填，留空則為無壓力自訂節奏）
              </label>
              <input
                id="create-chron-deadline"
                type="date"
                className="chron-date-input"
                value={deadline}
                onChange={(e) => setDeadline(e.target.value)}
              />
            </div>
          )}
        </div>

        <div className="modal-footer-right">
          <button type="button" className="secondary-btn" onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className="primary-btn"
            disabled={!canSubmit}
            onClick={() => void handleSubmit()}
          >
            {submitting ? "建立中" : syncChron ? "建立特區並同步時間軸" : "建立特區"}
          </button>
        </div>
      </section>
    </>
  );
}

interface DeleteDistrictModalProps {
  district: DistrictOption;
  onConfirmDelete: (id: string) => void;
  onClose: () => void;
}

export function DeleteDistrictModal({ district, onConfirmDelete, onClose }: DeleteDistrictModalProps) {
  const [confirmInput, setConfirmInput] = useState("");
  const matched = confirmInput.trim() === district.title;

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal delete-guard-modal" role="dialog" aria-modal="true" aria-label="確認刪除課程特區">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">確認刪除「{district.title}」</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        <p className="delete-guard-desc">
          此操作會從學院地圖移除「{district.title}」的 3D 特區配置。你在 L-Brain 與 L-Chron 累積的學習紀錄會保留。
        </p>

        <label className="form-field">
          <span className="form-label">請完整輸入「{district.title}」以解除刪除鎖定</span>
          <input
            type="text"
            className="text-input"
            placeholder={district.title}
            value={confirmInput}
            onChange={(e) => setConfirmInput(e.target.value)}
            autoFocus
          />
        </label>

        <div className="modal-footer-right">
          <button type="button" className="secondary-btn" onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className="danger-btn"
            disabled={!matched}
            onClick={() => onConfirmDelete(district.id)}
          >
            確認刪除
          </button>
        </div>
      </section>
    </>
  );
}

interface EchoCompanionModalProps {
  primaryBuildingName: string;
  buildingTitle: string | null;
  dueReviewCount: number;
  talkedToMentor: boolean;
  stageCleared: boolean;
  onWalkIntoBuilding: () => void;
  onOpenReview: () => void;
  onOpenDialogue: () => void;
  onClose: () => void;
}

export function EchoCompanionModal({
  primaryBuildingName,
  buildingTitle,
  dueReviewCount,
  talkedToMentor,
  stageCleared,
  onWalkIntoBuilding,
  onOpenReview,
  onOpenDialogue,
  onClose,
}: EchoCompanionModalProps) {
  const tip = buildingTitle
    ? stageCleared
      ? `「${buildingTitle}」已排查完成，可以前往下一棟建築，或順手複習今日紅警概念。`
      : talkedToMentor
        ? `觀念釐清好了，直接點中央的全息操作台把指令依序驗證完成。`
        : `導師就在操作台旁，可以直接點他討論本館核心架構，或點讀兩側機櫃。`
    : `前方是${primaryBuildingName}，走進去就能找導師開始本區排查。`;

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal echo-modal" role="dialog" aria-modal="true" aria-label="共學夥伴 Echo">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">共學夥伴 · Echo</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        <p className="echo-tip-text">{tip}</p>

        <div className="echo-actions">
          {buildingTitle ? (
            <button type="button" className="primary-btn" onClick={onOpenDialogue}>
              請教本館導師
            </button>
          ) : (
            <button type="button" className="primary-btn" onClick={onWalkIntoBuilding}>
              走進{primaryBuildingName}
            </button>
          )}
          <button type="button" className="secondary-btn" onClick={onOpenReview}>
            {dueReviewCount > 0 ? `今日紅警複習（${dueReviewCount} 題）` : "學習分析與複習"}
          </button>
        </div>
      </section>
    </>
  );
}
