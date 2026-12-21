import { useEffect, useState } from "react";
import {
  ITEM_CATALOG,
  ITEM_CATEGORIES,
  PROFESSION_OUTFITS,
  type CatalogItem,
  type FarBridgeCard,
  type ItemCategory,
  type ManualEntry,
  type NpcDialogueScenario,
  type NpcOption,
  type QuestDef,
  type QuestStepAction,
} from "./rpgData";

/* =========================================================================
 * 1. Quest Log Panel (任務日誌 — 即時連動講堂、機房、工廠與複習真實進度)
 * ========================================================================= */
interface QuestPanelProps {
  quests: QuestDef[];
  onClose: () => void;
  onExecuteAction: (action: QuestStepAction) => void;
}

export function QuestPanel({
  quests,
  onClose,
  onExecuteAction,
}: QuestPanelProps) {
  const [filter, setFilter] = useState<"main" | "other">("main");
  const filtered = quests.filter((q) => (filter === "main" ? q.kind === "main" : q.kind !== "main"));
  const activeQuest = filtered[0] ?? quests[0];

  const doneCount = activeQuest ? activeQuest.steps.filter((s) => s.done).length : 0;
  const totalCount = activeQuest ? activeQuest.steps.length : 0;
  const nextPending = activeQuest?.steps.find((s) => !s.done && s.action) ?? null;

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <aside className="rpg-panel quest-panel" aria-label="任務日誌">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">任務日誌</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        <div className="underline-tabs">
          <button
            type="button"
            className="underline-tab"
            aria-pressed={filter === "main"}
            onClick={() => setFilter("main")}
          >
            主線進度
          </button>
          <button
            type="button"
            className="underline-tab"
            aria-pressed={filter === "other"}
            onClick={() => setFilter("other")}
          >
            支線與複習
          </button>
        </div>

        {activeQuest ? (
          <div className="quest-body">
            <div className="quest-head-row">
              <h3 className="quest-title">{activeQuest.title}</h3>
              <span className="quest-progress-pill">
                {doneCount} / {totalCount}
              </span>
            </div>
            <div className="quest-loc">路線：{activeQuest.location}</div>

            <ul className="quest-steps">
              {activeQuest.steps.map((s) => (
                <li key={s.id} className={s.done ? "quest-step done" : "quest-step"}>
                  {s.action ? (
                    <button
                      type="button"
                      className="quest-step-btn"
                      onClick={() => onExecuteAction(s.action!)}
                    >
                      <span className="quest-mark" aria-hidden="true">
                        {s.done ? "✓" : "○"}
                      </span>
                      <span className="quest-step-label">{s.label}</span>
                      <span className="quest-step-go" aria-hidden="true">
                        {s.done ? "重訪" : "前往 →"}
                      </span>
                    </button>
                  ) : (
                    <>
                      <span className="quest-mark" aria-hidden="true">
                        {s.done ? "✓" : "○"}
                      </span>
                      <span>{s.label}</span>
                    </>
                  )}
                </li>
              ))}
            </ul>

            {nextPending?.action ? (
              <div className="quest-actions">
                <button
                  type="button"
                  className="primary-btn"
                  onClick={() => onExecuteAction(nextPending.action!)}
                >
                  {nextPending.action.ctaLabel} →
                </button>
              </div>
            ) : (
              <div className="quest-done-note">此階段目標皆已完成</div>
            )}
          </div>
        ) : (
          <p className="rpg-empty">本特區目前沒有其他支線或記憶警報。</p>
        )}
      </aside>
    </>
  );
}

/* =========================================================================
 * 2. Inventory + Thought Cabinet + Profession Wardrobe Panel (背包)
 * ========================================================================= */
interface InventoryPanelProps {
  ownedItemIds: string[];
  equippedCyberware: boolean;
  thoughtSlots: Array<string | null>;
  internalizeProgress: Record<string, number>;
  equippedOutfitId: string;
  socraticCount: number;
  onToggleCyberware: () => void;
  onUseSocraticLens: () => void;
  onAssignThoughtSlot: (slotIdx: number, itemId: string | null) => void;
  onSelectOutfit: (outfitId: string) => void;
  onClose: () => void;
}

export function InventoryPanel({
  ownedItemIds,
  equippedCyberware,
  thoughtSlots,
  internalizeProgress,
  equippedOutfitId,
  socraticCount,
  onToggleCyberware,
  onUseSocraticLens,
  onAssignThoughtSlot,
  onSelectOutfit,
  onClose,
}: InventoryPanelProps) {
  const [section, setSection] = useState<"bag" | "thoughts" | "outfits">("bag");
  const [category, setCategory] = useState<ItemCategory>("artifact");

  const ownedItems = ITEM_CATALOG.filter((item) => ownedItemIds.includes(item.id));
  const categoryItems = ownedItems.filter((item) => item.category === category);
  const [selectedId, setSelectedId] = useState<string>(categoryItems[0]?.id ?? ownedItems[0]?.id ?? "");

  const selectedItem: CatalogItem | null =
    categoryItems.find((i) => i.id === selectedId) ?? categoryItems[0] ?? null;

  const ownedArtifacts = ownedItems.filter((i) => i.category === "artifact");

  const isSelectedArtifactSlotted = selectedItem ? thoughtSlots.includes(selectedItem.id) : false;
  const firstFreeThoughtIdx = thoughtSlots.findIndex((s) => s === null);

  const handleQuickSlotArtifact = (itemId: string) => {
    if (thoughtSlots.includes(itemId)) {
      setSection("thoughts");
      return;
    }
    if (firstFreeThoughtIdx >= 0) {
      onAssignThoughtSlot(firstFreeThoughtIdx, itemId);
    }
    setSection("thoughts");
  };

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal vault-modal" role="dialog" aria-modal="true" aria-label="背包">
        <div className="rpg-panel-head">
          <div className="rpg-panel-title">背包</div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        {/* Clean underlined primary tabs — zero double-brick stacking */}
        <div className="underline-tabs">
          <button
            type="button"
            className="underline-tab"
            aria-pressed={section === "bag"}
            onClick={() => setSection("bag")}
          >
            道具庫
          </button>
          <button
            type="button"
            className="underline-tab"
            aria-pressed={section === "thoughts"}
            onClick={() => setSection("thoughts")}
          >
            思維閣
          </button>
          <button
            type="button"
            className="underline-tab"
            aria-pressed={section === "outfits"}
            onClick={() => setSection("outfits")}
          >
            職業服裝
          </button>
        </div>

        {section === "bag" && (
          <div className="vault-body">
            <div className="sub-pills">
              {ITEM_CATEGORIES.map((c) => (
                <button
                  key={c.id}
                  type="button"
                  className="sub-pill"
                  aria-pressed={category === c.id}
                  onClick={() => {
                    setCategory(c.id);
                    const first = ownedItems.find((i) => i.category === c.id);
                    if (first) setSelectedId(first.id);
                  }}
                >
                  {c.label}
                </button>
              ))}
            </div>

            <div className="vault-split">
              <div className="vault-grid">
                {categoryItems.length > 0 ? (
                  categoryItems.map((item) => (
                    <button
                      key={item.id}
                      type="button"
                      className="vault-slot"
                      aria-pressed={selectedItem?.id === item.id}
                      onClick={() => setSelectedId(item.id)}
                    >
                      <img src={item.image} alt={item.name} className="vault-thumb" />
                      <span className="vault-slot-name">{item.name}</span>
                    </button>
                  ))
                ) : (
                  <div className="rpg-empty">此分類尚未取得道具，完成對話或實作即可收藏。</div>
                )}
              </div>

              {selectedItem && (
                <div className="vault-detail">
                  <img src={selectedItem.image} alt={selectedItem.name} className="vault-hero-img" />
                  <h3 className="vault-detail-title">{selectedItem.name}</h3>
                  <p className="vault-detail-desc">{selectedItem.summary}</p>
                  <p className="vault-detail-effect">{selectedItem.effect}</p>

                  {selectedItem.category === "artifact" && (
                    <div className="vault-detail-action">
                      <button
                        type="button"
                        className="primary-btn"
                        onClick={() => handleQuickSlotArtifact(selectedItem.id)}
                      >
                        {isSelectedArtifactSlotted ? "前往思維閣查看進度" : "放入思維閣"}
                      </button>
                    </div>
                  )}

                  {selectedItem.category === "cyberware" && (
                    <div className="vault-detail-action">
                      <div className="mode-pill">
                        {equippedCyberware ? "目前：已啟用輔助義體" : "目前：裸考模式（通關計入精通認證）"}
                      </div>
                      <button type="button" className="primary-btn" onClick={onToggleCyberware}>
                        {equippedCyberware ? "卸下義體・切換裸考" : "裝備義體・開啟提示"}
                      </button>
                    </div>
                  )}

                  {selectedItem.id === "consumable-socratic-lens" && (
                    <div className="vault-detail-action">
                      <div className="mode-pill">剩餘次數：{socraticCount} 次</div>
                      <button
                        type="button"
                        className="primary-btn"
                        disabled={socraticCount <= 0}
                        onClick={onUseSocraticLens}
                      >
                        啟動蘇格拉底追問
                      </button>
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>
        )}

        {section === "thoughts" && (
          <div className="thoughts-grid">
            {thoughtSlots.map((equippedId, idx) => {
              const item = ownedArtifacts.find((a) => a.id === equippedId) ?? null;
              const prog = item ? internalizeProgress[item.id] ?? 1 : 0;
              const target = item?.internalizeTarget ?? 3;
              return (
                <div key={idx} className="thought-card">
                  <div className="thought-head">
                    <span className="thought-slot-label">思維插槽 {idx + 1}</span>
                    {item && (
                      <button
                        type="button"
                        className="text-link-btn"
                        onClick={() => onAssignThoughtSlot(idx, null)}
                      >
                        卸下
                      </button>
                    )}
                  </div>
                  {item ? (
                    <div className="thought-filled">
                      <img src={item.image} alt={item.name} className="thought-img" />
                      <div>
                        <div className="thought-name">{item.name}</div>
                        <div className="thought-prog">
                          {prog >= target ? "已完成內化" : `內化進度：${prog} / ${target} 次裸考實戰`}
                        </div>
                        <p className="thought-effect">{item.effect}</p>
                      </div>
                    </div>
                  ) : (
                    <div className="thought-empty">
                      <p>空白插槽</p>
                      <div className="thought-pick-row">
                        {ownedArtifacts
                          .filter((a) => !thoughtSlots.includes(a.id))
                          .map((a) => (
                            <button
                              key={a.id}
                              type="button"
                              className="secondary-btn"
                              onClick={() => onAssignThoughtSlot(idx, a.id)}
                            >
                              放入「{a.name}」
                            </button>
                          ))}
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {section === "outfits" && (
          <div className="outfits-grid">
            {PROFESSION_OUTFITS.map((o) => {
              const active = equippedOutfitId === o.id;
              return (
                <button
                  key={o.id}
                  type="button"
                  className="outfit-card"
                  aria-pressed={active}
                  onClick={() => onSelectOutfit(o.id)}
                >
                  <img src={o.image} alt={o.name} className="outfit-img" />
                  <div className="outfit-name">{o.name}</div>
                  <div className="outfit-role">{o.role}</div>
                  {active && <span className="outfit-active-badge">穿著中</span>}
                </button>
              );
            })}
          </div>
        )}
      </section>
    </>
  );
}

/* =========================================================================
 * 3. Tunic-Style Field Manual (實戰手冊 — 單層平整雙頁、零套娃、零英文 slug、零說教廢話)
 * ========================================================================= */
interface ManualPanelProps {
  districtTitle: string;
  darkMode: boolean;
  entries: ManualEntry[];
  decodedTermIds: string[];
  farBridges: FarBridgeCard[];
  marginNote: string;
  onChangeMarginNote: (text: string) => void;
  onClose: () => void;
}

export function ManualPanel({
  districtTitle,
  darkMode,
  entries,
  decodedTermIds,
  farBridges,
  marginNote,
  onChangeMarginNote,
  onClose,
}: ManualPanelProps) {
  const decodedCount = entries.filter((e) => e.unlockedByDefault || decodedTermIds.includes(e.termId)).length;
  const pageBg = darkMode
    ? "/art-assets/overlays/manual-page-dark-grid.png"
    : "/art-assets/overlays/manual-page-light-grid.png";

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal manual-modal" role="dialog" aria-modal="true" aria-label="實戰手冊">
        <div className="rpg-panel-head">
          <div className="manual-title-wrap">
            <span className="rpg-panel-title">實戰手冊 · {districtTitle}</span>
            <span className="manual-count">{decodedCount} / {entries.length}</span>
          </div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        <div className="manual-spread" style={{ backgroundImage: `url(${pageBg})` }}>
          {/* Left Page: Clean Decoded Core Concepts + Single-Line Locked Rows */}
          <div className="manual-col">
            <h3 className="manual-page-heading">核心詞彙</h3>
            <div className="manual-entry-list">
              {entries.map((entry) => {
                const unlocked = entry.unlockedByDefault || decodedTermIds.includes(entry.termId);
                if (!unlocked) {
                  return (
                    <div key={entry.termId} className="manual-entry-locked-row">
                      <span className="manual-locked-title">{entry.title}</span>
                      <span className="manual-locked-tag">{entry.isSide ? "支線 · 未解碼" : "未解碼"}</span>
                    </div>
                  );
                }
                return (
                  <article key={entry.termId} className="manual-entry">
                    <div className="manual-entry-head">
                      <strong>{entry.title}</strong>
                      {entry.isSide && <span className="manual-badge">支線</span>}
                    </div>
                    <p className="manual-entry-body">{entry.summary}</p>
                    <div className="manual-entry-rel">關聯：{entry.keyRelation}</div>
                  </article>
                );
              })}
            </div>
          </div>

          {/* Right Page: Foundation Quick Reference + Personal Margin Notes */}
          <div className="manual-col manual-col-right">
            <h3 className="manual-page-heading">基礎速查</h3>
            <div className="manual-bridge-list">
              {farBridges.map((bridge) => (
                <article key={bridge.id} className="bridge-card">
                  <div className="bridge-title">{bridge.topic}</div>
                  <p className="bridge-why">{bridge.whyNow}</p>
                  <ul className="bridge-points">
                    {bridge.essence.map((pt, i) => (
                      <li key={i}>{pt}</li>
                    ))}
                  </ul>
                </article>
              ))}
            </div>

            <div className="margin-note-box">
              <label htmlFor="manual-margin-note" className="margin-note-label">
                個人邊註
              </label>
              <textarea
                id="manual-margin-note"
                className="margin-note-input"
                rows={2}
                value={marginNote}
                onChange={(e) => onChangeMarginNote(e.target.value)}
                placeholder="記下自己的比喻、易錯點或疑問……"
              />
            </div>
          </div>
        </div>
      </section>
    </>
  );
}

/* =========================================================================
 * 4. Constrained-Branch NPC Dialogue Modal (受限分支導師對話 — 狀態保留 + 答對收斂焦點)
 * ========================================================================= */
interface NpcDialogueModalProps {
  scenario: NpcDialogueScenario;
  pickedOptionId: string | null;
  onSelectOption: (opt: NpcOption) => void;
  onClose: () => void;
  onOpenConsole: () => void;
}

export function NpcDialogueModal({
  scenario,
  pickedOptionId,
  onSelectOption,
  onClose,
  onOpenConsole,
}: NpcDialogueModalProps) {
  const [question, setQuestion] = useState("");
  const [scholarAnswer, setScholarAnswer] = useState<string | null>(null);
  const [scholarCitation, setScholarCitation] = useState<{ label: string; url: string } | null>(null);
  const [asking, setAsking] = useState(false);

  const picked = scenario.options.find((o) => o.id === pickedOptionId) ?? null;
  const activeCitation = scholarCitation ?? picked?.citation ?? null;
  const isSolved = picked?.outcome === "correct";

  // Spacebar advances solved NPC dialogue cleanly (Chinese IME safe via e.code)
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || e.code !== "Space") return;
      if (e.target instanceof HTMLElement && e.target.closest("input,textarea,select")) return;
      if (isSolved) {
        e.preventDefault();
        onOpenConsole();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isSolved, onOpenConsole]);

  const handlePick = (opt: NpcOption) => {
    setScholarAnswer(null);
    setScholarCitation(opt.citation ?? null);
    onSelectOption(opt);
  };

  const handleAskScholar = async () => {
    const q = question.trim();
    if (!q || asking) return;
    setAsking(true);
    try {
      const res = await fetch(`/api/scholars/${encodeURIComponent(scenario.scholarId)}/chat`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          nodeId: `${scenario.districtId}-stage-01`,
          userInput: q,
        }),
      });
      if (res.ok) {
        const data = await res.json();
        setScholarAnswer(data.polishedText || data.staticReply || "請回到核心分工原則比對。");
        if (Array.isArray(data.citations) && data.citations.length > 0) {
          const c = data.citations[0];
          setScholarCitation({
            label: `${c.paperTitle ?? "引文原文"} p.${c.page ?? 1}`,
            url: c.readerUrl ?? "#",
          });
        }
      } else {
        setScholarAnswer(`針對「${q}」：請先回到誰負責紀錄狀態、誰負責實際執行這條界線，再對照手冊已解碼詞彙。`);
      }
    } catch {
      setScholarAnswer(`針對「${q}」：請先回到誰負責紀錄狀態、誰負責實際執行這條界線，再對照手冊已解碼詞彙。`);
    } finally {
      setAsking(false);
      setQuestion("");
    }
  };

  return (
    <>
      <div className="panel-scrim" onClick={onClose} aria-hidden="true" />
      <section className="rpg-modal npc-modal" role="dialog" aria-modal="true" aria-label="導師對話">
        <div className="rpg-panel-head">
          <div>
            <div className="npc-speaker-name">{scenario.speakerName}</div>
            <div className="npc-speaker-role">{scenario.speakerRole}</div>
          </div>
          <button type="button" className="icon-close" aria-label="關閉" onClick={onClose}>
            ×
          </button>
        </div>

        {/* Context Board shown while answering; collapses cleanly once solved to keep ONE visual focus! */}
        {!isSolved && (
          <div className="npc-board">
            <div className="npc-board-title">{scenario.contextBoardTitle}</div>
            <ul className="npc-board-lines">
              {scenario.contextBoardLines.map((line, i) => (
                <li key={i}>{line}</li>
              ))}
            </ul>
          </div>
        )}

        {/* Dialogue Body */}
        <div className="npc-speech">
          {isSolved && picked && (
            <div className="npc-confirmed-choice">✓ {picked.label}</div>
          )}
          <p>{scholarAnswer ?? picked?.reply ?? scenario.openingPrompt}</p>
          {activeCitation && (
            <a href={activeCitation.url} target="_blank" rel="noreferrer" className="citation-link">
              核對原文：{activeCitation.label}
            </a>
          )}
        </div>

        {/* Constrained Branches — hide unselected distractors once answered correctly */}
        {!isSolved && (
          <div className="npc-options">
            {scenario.options.map((opt) => (
              <button
                key={opt.id}
                type="button"
                className="npc-option-btn"
                aria-pressed={picked?.id === opt.id}
                data-outcome={picked?.id === opt.id ? opt.outcome : undefined}
                onClick={() => handlePick(opt)}
              >
                {opt.label}
              </button>
            ))}
          </div>
        )}

        {/* Follow-up Input + Single Primary CTA */}
        <div className="npc-footer">
          <div className="npc-ask-row">
            <input
              type="text"
              className="npc-ask-input"
              value={question}
              onChange={(e) => setQuestion(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void handleAskScholar();
              }}
              placeholder={`向${scenario.speakerName}追問`}
            />
            <button type="button" className="secondary-btn" disabled={asking} onClick={() => void handleAskScholar()}>
              {asking ? "查詢中" : "提問"}
            </button>
          </div>

          {isSolved && (
            <button type="button" className="primary-btn" onClick={onOpenConsole}>
              前往實戰操作（空白鍵）
            </button>
          )}
        </div>
      </section>
    </>
  );
}
