import { useEffect, useRef, useState } from "react";
import type { DistrictBlueprint, FixtureAnchor, LayoutPreset } from "../../../contracts/types";
import { DISTRICT_OPTIONS, fetchDistrictBlueprint } from "./blueprintData";
import { ModularWorldScene } from "./ModularWorldScene";

interface TacticalStep {
  id: string;
  label: string;
  activeNode: "control" | "workers" | "both";
  prereqHint?: string;
  output: string;
}

const SYSTEMS_STEPS: TacticalStep[] = [
  {
    id: "inspect",
    label: "檢查節點狀態",
    activeNode: "both",
    output: "$ kubectl get nodes\ncontrol-plane   Ready\nworker-01       Ready\nworker-02       NotReady（心跳逾時）",
  },
  {
    id: "cordon",
    label: "隔離故障節點",
    activeNode: "workers",
    prereqHint: "請先檢查節點狀態，確認哪一台節點失聯再執行隔離。",
    output: "$ kubectl cordon worker-02\nworker-02 已標記為不可排程，新工作將避開故障機櫃。",
  },
  {
    id: "reschedule",
    label: "重新調度工作負載",
    activeNode: "control",
    prereqHint: "請先隔離故障節點，避免排程器把負載再次送回異常主機。",
    output: "$ kubectl rollout restart deploy/api-gateway\n控制平面已將工作負載遷移至 worker-01，叢集恢復穩定，相鄰建築光纖已接通。",
  },
];

const MEDICAL_STEPS: TacticalStep[] = [
  {
    id: "window",
    label: "調整腦實質灰階窗位",
    activeNode: "control",
    output: "已套用標準軸位腦實質窗位，灰白質解剖邊界清晰可辨。",
  },
  {
    id: "compare",
    label: "對照正常解剖結構",
    activeNode: "both",
    prereqHint: "請先調整灰階窗位，讓解剖邊界對比清楚後再進行左右對照。",
    output: "左右腦室大致對稱，右側深部可見局部訊號密度異常。",
  },
  {
    id: "roi",
    label: "鎖定病灶範圍並建檔",
    activeNode: "workers",
    prereqHint: "請先完成左右解剖對照，確認異常位置後再鎖定病灶。",
    output: "已完成病灶區域標記與紀錄，相鄰解剖對照室已解鎖供電。",
  },
];

interface EarnedItem {
  id: string;
  name: string;
  image: string;
  note: string;
}

declare global {
  interface Window {
    __MODULAR_WORLD__?: {
      teleport: (gx: number, gz: number, yaw?: number, distance?: number, pitch?: number) => void;
      setLayout: (layout: LayoutPreset) => void;
      setDistrict: (id: string) => void;
      setTheme: (dark: boolean) => void;
      openDrawer: (open: boolean) => void;
      selectFixtureByRole: (role: string) => void;
      openConsole: (open: boolean) => void;
      completeStageForTest: () => void;
      openInventory: (open: boolean) => void;
      getState: () => unknown;
    };
  }
}

export function ModularApp() {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const sceneRef = useRef<ModularWorldScene | null>(null);

  const [districtId, setDistrictId] = useState("k8s-campaign");
  const [layout, setLayout] = useState<LayoutPreset>("linear-avenue");
  const [darkMode, setDarkMode] = useState(true);

  const [blueprint, setBlueprint] = useState<DistrictBlueprint | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [inventoryOpen, setInventoryOpen] = useState(false);
  const [buildingTitle, setBuildingTitle] = useState<string | null>(null);
  const [selectedFixture, setSelectedFixture] = useState<FixtureAnchor | null>(null);
  const [selectedAccent, setSelectedAccent] = useState<string | null>(null);

  // Interactive Stage 1 Crisis State
  const [consoleOpen, setConsoleOpen] = useState(false);
  const [completedStepIdx, setCompletedStepIdx] = useState(0); // 0..3
  const [terminalText, setTerminalText] = useState<string>("點擊下方指令依序排查叢集異常。");
  const [stageCleared, setStageCleared] = useState(false);
  const [pendingReward, setPendingReward] = useState<EarnedItem | null>(null);
  const [earnedItems, setEarnedItems] = useState<EarnedItem[]>([]);

  const isMedical = districtId === "medical-imaging";
  const steps = isMedical ? MEDICAL_STEPS : SYSTEMS_STEPS;

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = darkMode ? "ice" : "blueberry";
    root.dataset.mode = darkMode ? "dark" : "light";
    sceneRef.current?.applyTheme(darkMode);
  }, [darkMode]);

  useEffect(() => {
    sceneRef.current?.setInputEnabled(!consoleOpen);
  }, [consoleOpen]);

  useEffect(() => {
    setCompletedStepIdx(0);
    setTerminalText(isMedical ? "點擊下方步驟依序完成切片判讀。" : "點擊下方指令依序排查叢集異常。");
    setStageCleared(false);
    setPendingReward(null);
    sceneRef.current?.setStageCleared(false);
  }, [districtId, isMedical]);

  useEffect(() => {
    if (!hostRef.current) return;
    const world = new ModularWorldScene(hostRef.current, {
      onLocationChange: (title) => setBuildingTitle(title),
      onSelectFixture: (fixture, accent) => {
        setSelectedFixture(fixture);
        setSelectedAccent(accent);
      },
    });
    sceneRef.current = world;
    world.applyTheme(darkMode);
    return () => {
      world.dispose();
      sceneRef.current = null;
    };
  }, []);

  useEffect(() => {
    let alive = true;
    fetchDistrictBlueprint(districtId, layout).then(({ blueprint: bp }) => {
      if (!alive) return;
      setBlueprint(bp);
      sceneRef.current?.loadBlueprint(bp);
    });
    return () => {
      alive = false;
    };
  }, [districtId, layout]);

  const finishStage = () => {
    setCompletedStepIdx(steps.length);
    setStageCleared(true);
    setConsoleOpen(false);
    sceneRef.current?.setStageCleared(true);
    const reward: EarnedItem = {
      id: "artifact-prism-core",
      name: "思維核心結晶",
      image: "/art-assets/items/artifact-prism-core.png",
      note: isMedical ? "完成首次影像判讀，已接通相鄰對照室電力。" : "修復節點排程危機，街道光纖已點亮下一棟建築。",
    };
    setPendingReward(reward);
  };

  const handleStepClick = (idx: number) => {
    const step = steps[idx];
    if (idx < completedStepIdx) {
      setTerminalText(step.output);
      return;
    }
    if (idx > completedStepIdx) {
      setTerminalText(step.prereqHint ?? "請先完成前一個排查步驟。");
      return;
    }
    setTerminalText(step.output);
    setCompletedStepIdx(idx + 1);
  };

  const claimReward = () => {
    if (!pendingReward) return;
    setEarnedItems((prev) => (prev.some((i) => i.id === pendingReward.id) ? prev : [...prev, pendingReward]));
    setPendingReward(null);
  };

  useEffect(() => {
    window.__MODULAR_WORLD__ = {
      teleport: (gx, gz, yaw, dist, pitch) => sceneRef.current?.teleportForTest(gx, gz, yaw, dist, pitch),
      setLayout: (l) => setLayout(l),
      setDistrict: (id) => setDistrictId(id),
      setTheme: (d) => setDarkMode(d),
      openDrawer: (o) => {
        setDrawerOpen(o);
        if (o) setInventoryOpen(false);
      },
      selectFixtureByRole: (role) => {
        const f = blueprint?.buildings[0]?.fixtures.find((x) => x.role === role) ?? blueprint?.buildings[0]?.fixtures[0] ?? null;
        sceneRef.current?.selectFixtureById(f?.id ?? null);
      },
      openConsole: (o) => setConsoleOpen(o),
      completeStageForTest: () => finishStage(),
      openInventory: (o) => {
        setInventoryOpen(o);
        if (o) setDrawerOpen(false);
      },
      getState: () => ({
        districtId,
        layout,
        buildingTitle,
        stageCleared,
        earnedCount: earnedItems.length,
        validation: blueprint?.validation,
        world: sceneRef.current?.getDebugState(),
      }),
    };
  }, [blueprint, districtId, layout, buildingTitle, stageCleared, earnedItems.length]);

  const fixtureDescription = (() => {
    if (!selectedFixture) return "";
    if (!isMedical && selectedFixture.role === "worker-cluster") {
      return stageCleared
        ? "兩座工作節點皆已恢復穩定，正承接控制平面派發的工作負載。"
        : "右側第二座工作節點正在發出異常閃爍，可前往中央全息操作台排查。";
    }
    return selectedFixture.summaryZh;
  })();

  const activeNode = completedStepIdx > 0 ? steps[Math.min(completedStepIdx - 1, steps.length - 1)].activeNode : null;

  return (
    <main className="modular-stage">
      <div className="modular-canvas-host" ref={hostRef} aria-label="模組化數位學院 3D 場景" />

      {/* Top-left: pure hairline HUD readout (non-clickable) */}
      <header className="hud-location" role="status" aria-live="polite">
        <span className="hud-loc-primary">{blueprint?.title ?? "容器調度特區"}</span>
        {buildingTitle && (
          <>
            <span className="hud-sep">·</span>
            <span className="hud-loc-sub">{buildingTitle}</span>
          </>
        )}
      </header>

      {/* Top-right: concise, high-contrast actions; Inventory reveals ONLY once an item is earned (UX-07) */}
      <div className="hud-top-actions">
        {earnedItems.length > 0 && (
          <button
            type="button"
            className="hud-btn"
            aria-expanded={inventoryOpen}
            onClick={() => {
              setInventoryOpen((v) => !v);
              setDrawerOpen(false);
            }}
          >
            背包
          </button>
        )}
        <button
          type="button"
          className="hud-btn"
          aria-expanded={drawerOpen}
          onClick={() => {
            setDrawerOpen((v) => !v);
            setInventoryOpen(false);
          }}
        >
          切換場景
        </button>
        <button
          type="button"
          className="hud-btn"
          onClick={() => setDarkMode((v) => !v)}
        >
          {darkMode ? "切換淺色" : "切換深色"}
        </button>
      </div>

      {/* Compact Scene Switcher Drawer */}
      {drawerOpen && blueprint && (
        <aside className="kit-drawer" aria-label="切換課程與街區排法">
          <div className="kit-drawer-close-row">
            <span className="kit-label">課程特區</span>
            <button type="button" className="icon-close" aria-label="關閉" onClick={() => setDrawerOpen(false)}>
              ×
            </button>
          </div>
          <div className="seg-row">
            {DISTRICT_OPTIONS.map((d) => (
              <button
                key={d.id}
                type="button"
                className="seg-btn"
                aria-pressed={districtId === d.id}
                onClick={() => setDistrictId(d.id)}
              >
                {d.id === "k8s-campaign" ? "K8s" : d.id === "kuberay-campaign" ? "KubeRay" : "醫學影像"}
              </button>
            ))}
          </div>

          <div className="kit-group">
            <span className="kit-label">街區排法</span>
            <div className="seg-row">
              {(
                [
                  ["linear-avenue", "直街"],
                  ["central-plaza", "廣場"],
                  ["branching-campus", "分叉"],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  className="seg-btn"
                  aria-pressed={layout === id}
                  onClick={() => setLayout(id)}
                >
                  {label}
                </button>
              ))}
            </div>
          </div>
        </aside>
      )}

      {/* Collectible Inventory Drawer (uses Astra 6.3 Pack B transparent renders) */}
      {inventoryOpen && earnedItems.length > 0 && (
        <aside className="kit-drawer inventory-drawer" aria-label="隨身背包">
          <div className="kit-drawer-close-row">
            <span className="kit-label">已收藏道具</span>
            <button type="button" className="icon-close" aria-label="關閉" onClick={() => setInventoryOpen(false)}>
              ×
            </button>
          </div>
          {earnedItems.map((item) => (
            <div className="inv-item-card" key={item.id}>
              <img className="inv-item-img" src={item.image} alt={item.name} />
              <div className="inv-item-meta">
                <strong>{item.name}</strong>
                <span>{item.note}</span>
              </div>
            </div>
          ))}
        </aside>
      )}

      {/* Quiet bottom-right inspection card — color-matched to selected 3D fixture */}
      {selectedFixture && !consoleOpen && !pendingReward && (
        <section
          className="fixture-card"
          aria-label={selectedFixture.title}
          style={selectedAccent ? { borderLeftColor: selectedAccent } : undefined}
        >
          <div className="fixture-card-head">
            <h2 className="fixture-title">{selectedFixture.title}</h2>
            <button
              type="button"
              className="icon-close"
              aria-label="關閉"
              onClick={() => sceneRef.current?.selectFixtureById(null)}
            >
              ×
            </button>
          </div>
          <p className="fixture-desc">{fixtureDescription}</p>
          {selectedFixture.role === "holo-console" && (
            <button
              type="button"
              className="fixture-action"
              onClick={() => setConsoleOpen(true)}
            >
              開啟操作台
            </button>
          )}
        </section>
      )}

      {/* Post-Clear Collectible Reward Card (Pack B transparent item art + live city power-up!) */}
      {pendingReward && !consoleOpen && (
        <section className="reward-card" aria-label="獲得道具">
          <img className="reward-img" src={pendingReward.image} alt={pendingReward.name} />
          <div className="reward-body">
            <h2 className="fixture-title">{pendingReward.name}</h2>
            <p className="fixture-desc">{pendingReward.note}</p>
            <button type="button" className="fixture-action" onClick={claimReward}>
              收進背包
            </button>
          </div>
        </section>
      )}

      {/* Playable 3-Step Tactical Dispatch / Medical Slice Console */}
      {consoleOpen && (
        <section className="console-sheet" aria-label="全息操作台">
          <div className="console-head">
            <h2>{buildingTitle ? `${buildingTitle} · 全息操作台` : "全息操作台"}</h2>
            <button
              type="button"
              className="icon-close"
              aria-label="關閉操作台"
              onClick={() => setConsoleOpen(false)}
            >
              ×
            </button>
          </div>

          <div className="console-grid">
            <div className="console-diagram">
              {isMedical ? (
                <div className="medical-viewer">
                  <img
                    src="/art-assets/overlays/holo-overlay-medical-phantom.png"
                    alt="教學用腦部軸位切片示意"
                    className="medical-slice-img"
                  />
                </div>
              ) : (
                <div className="console-diagram-row">
                  <div className={`diag-box${activeNode === "control" || activeNode === "both" ? " active" : ""}`}>
                    控制平面
                  </div>
                  <span>→</span>
                  <div className="diag-workers">
                    <div className={`diag-box${activeNode === "workers" || activeNode === "both" ? " active" : ""}`}>
                      工作節點 1
                    </div>
                    <div
                      className={`diag-box${
                        completedStepIdx >= 3 ? " recovered" : completedStepIdx >= 1 ? " fault" : ""
                      }`}
                    >
                      {completedStepIdx >= 3 ? "工作節點 2（已恢復）" : completedStepIdx >= 2 ? "工作節點 2（已隔離）" : "工作節點 2（異常）"}
                    </div>
                  </div>
                </div>
              )}
            </div>

            <div className="console-term">
              <pre className="console-output">{terminalText}</pre>
            </div>
          </div>

          <div className="console-footer">
            <div className="hand-cards" role="group" aria-label="排查指令">
              {steps.map((step, idx) => (
                <button
                  key={step.id}
                  type="button"
                  className="hand-card"
                  aria-pressed={idx < completedStepIdx}
                  onClick={() => handleStepClick(idx)}
                >
                  {step.label}
                </button>
              ))}
            </div>

            {completedStepIdx >= steps.length && (
              <button type="button" className="fixture-action" onClick={finishStage}>
                完成並接通光纖
              </button>
            )}
          </div>
        </section>
      )}
    </main>
  );
}
