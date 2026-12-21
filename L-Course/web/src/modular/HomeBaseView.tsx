import { useState } from "react";
import { CAMPUS_FACILITIES } from "./facilityRegistry";
import { PROFESSION_OUTFITS } from "./rpgData";

interface HomeBaseViewProps {
  darkMode: boolean;
  equippedOutfitId: string;
  completedStageCount: number;
  totalStageCount: number;
  dueReviewCount: number;
  onSelectOutfit: (id: string) => void;
  onOpenReview: () => void;
  onOpenManual: () => void;
  onOpenInventory: () => void;
  onGoDataCenter: () => void;
  onGoRobotics: () => void;
  onGoLecture: () => void;
  onGoMap: () => void;
  onToggleTheme: () => void;
}

export function HomeBaseView({
  darkMode,
  equippedOutfitId,
  completedStageCount,
  totalStageCount,
  dueReviewCount,
  onSelectOutfit,
  onOpenReview,
  onOpenManual,
  onOpenInventory,
  onGoDataCenter,
  onGoRobotics,
  onGoLecture,
  onGoMap,
  onToggleTheme,
}: HomeBaseViewProps) {
  const [tab, setTab] = useState<"desk" | "wardrobe" | "campus">("desk");

  return (
    <main className="academy-screen homebase-screen" aria-label="主角的家">
      <header className="academy-topbar">
        <div className="map-head-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onGoMap}>
            ← 學院地圖
          </button>
          <h1 className="map-page-title">主角的家</h1>
        </div>

        <div className="map-head-right">
          <button type="button" className="hud-btn" onClick={onGoDataCenter}>
            前往運算機房
          </button>
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onGoLecture}>
            前往數位講堂
          </button>
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onToggleTheme}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>
      </header>

      <div className="homebase-content">
        <div className="underline-tabs" role="tablist">
          <button type="button" role="tab" className="underline-tab" aria-pressed={tab === "desk"} onClick={() => setTab("desk")}>
            學習書桌
          </button>
          <button type="button" role="tab" className="underline-tab" aria-pressed={tab === "wardrobe"} onClick={() => setTab("wardrobe")}>
            職業衣櫃
          </button>
          <button type="button" role="tab" className="underline-tab" aria-pressed={tab === "campus"} onClick={() => setTab("campus")}>
            學院設施導覽
          </button>
        </div>

        {tab === "desk" && (
          <div className="homebase-grid">
            <section className="homebase-card">
              <h2>今日實戰與複習</h2>
              <div className="home-metrics homebase-metrics">
                <div className="home-metric">
                  <span className="home-metric-label">K8s 機房進度</span>
                  <strong className="home-metric-value">
                    {completedStageCount} / {totalStageCount}
                  </strong>
                </div>
                <div className="home-metric">
                  <span className="home-metric-label">今日待複習</span>
                  <strong className="home-metric-value">{dueReviewCount}</strong>
                </div>
              </div>
              <div className="homebase-btn-row">
                <button type="button" className="primary-btn" onClick={onGoDataCenter}>
                  進入超級運算機房
                </button>
                <button type="button" className="secondary-btn" onClick={onOpenReview}>
                  開始複習與 L-Chron 排程
                </button>
              </div>
            </section>

            <section className="homebase-card">
              <h2>隨身道具與筆記</h2>
              <div className="homebase-btn-row">
                <button type="button" className="secondary-btn" onClick={onOpenManual}>
                  翻開實戰手冊
                </button>
                <button type="button" className="secondary-btn" onClick={onOpenInventory}>
                  整理背包與思維閣
                </button>
                <button type="button" className="secondary-btn" onClick={onGoLecture}>
                  開啟數位講堂白板
                </button>
              </div>
            </section>
          </div>
        )}

        {tab === "wardrobe" && (
          <div className="wardrobe-grid">
            {PROFESSION_OUTFITS.map((outfit) => (
              <button
                key={outfit.id}
                type="button"
                className="wardrobe-card"
                aria-pressed={equippedOutfitId === outfit.id}
                onClick={() => onSelectOutfit(outfit.id)}
              >
                <img src={outfit.image} alt={outfit.name} className="wardrobe-img" />
                <strong>{outfit.name}</strong>
                <span>{outfit.role}</span>
              </button>
            ))}
          </div>
        )}

        {tab === "campus" && (
          <div className="facility-catalog-grid">
            {CAMPUS_FACILITIES.filter((fac) => fac.id !== "home-base").map((fac) => {
              const canEnter =
                fac.status === "active" &&
                (fac.id === "supercompute-datacenter" ||
                  fac.id === "digital-lecture-hall" ||
                  fac.id === "robotics-foundry");
              const handleEnter = () => {
                if (fac.id === "supercompute-datacenter") onGoDataCenter();
                else if (fac.id === "robotics-foundry") onGoRobotics();
                else if (fac.id === "digital-lecture-hall") onGoLecture();
              };
              return canEnter ? (
                <button
                  key={fac.id}
                  type="button"
                  className="facility-card facility-card-btn"
                  onClick={handleEnter}
                >
                  <div className="facility-card-head">
                    <h3>{fac.title}</h3>
                    <span className="facility-phase-tag active">前往 →</span>
                  </div>
                  <p className="facility-card-desc">{fac.summary}</p>
                  {fac.residentNpcs.length > 0 && (
                    <div className="facility-npc-line">
                      常駐：{fac.residentNpcs.map((n) => n.name).join(" · ")}
                    </div>
                  )}
                </button>
              ) : (
                <article key={fac.id} className="facility-card">
                  <div className="facility-card-head">
                    <h3>{fac.title}</h3>
                    <span className="facility-phase-tag">籌建中</span>
                  </div>
                  <p className="facility-card-desc">{fac.summary}</p>
                  {fac.residentNpcs.length > 0 && (
                    <div className="facility-npc-line">
                      預定常駐：{fac.residentNpcs.map((n) => n.name).join(" · ")}
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </div>
    </main>
  );
}
