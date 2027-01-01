import { useEffect, useState } from "react";
import { api, approveCurriculumV2, completeLessonV2, messageOf } from "../api";
import type { LessonV2Content } from "../lessonAdapter";
import { PEDAGOGY_MOVES } from "./engine";
import type { PedagogyMoveId } from "./types";

interface TocKeyword {
  id: string;
  term: string;
  summary: string;
}

interface TocSection {
  id: string;
  title: string;
  summary: string;
  keywordIds: string[];
}

interface TocChapter {
  id: string;
  title: string;
  goal: string;
  sections: TocSection[];
}

interface TocBridge {
  bridgeId: string;
  topicZh: string;
  whyNeededNow: string;
  onePageEssence: string[];
}

interface TocLesson {
  id: string;
  title: string;
  mode: string;
  movePrimary: PedagogyMoveId;
  moveFallback: PedagogyMoveId;
  facilityId: string;
  status: "skeleton" | "queued" | "generating" | "ready" | "failed";
}

interface TocCourse {
  id: string;
  title: string;
  mode: "spiral" | "textbook";
  prereqCourseIds: string[];
  bridgePages: TocBridge[];
  keywords: TocKeyword[];
  chapters: TocChapter[];
  lessons: TocLesson[];
}

interface TocProgram {
  id: string;
  title: string;
  domain: string;
  goal: string;
  isLargeDomain: boolean;
  courses: TocCourse[];
}

interface WindowJob {
  lessonId: string;
  status: "skeleton" | "queued" | "generating" | "ready" | "failed";
}

interface WindowState {
  completedLessons: string[];
  jobs: WindowJob[];
}

interface CatalogEntry {
  program: TocProgram;
  approved: boolean;
  window: WindowState | null;
  report: {
    passed: boolean;
    coverage: {
      totalSections: number;
      coveredSections: number;
      totalKeywords: number;
      coveredKeywords: number;
      fullCoverage: boolean;
    };
  };
}

const FACILITY_LABEL_ZH: Record<string, string> = {
  "digital-lecture-hall": "綜合講堂",
  "supercompute-datacenter": "超級運算機房",
  "robotics-foundry": "Physical AI 館",
  "dept-csie": "資工館",
  "dept-me": "機械館",
  "dept-math": "數學館",
  "dept-ee": "電機館",
  "central-library": "總圖書館",
};

const MODE_LABEL_ZH: Record<string, string> = {
  concept: "概念",
  reading: "精讀",
  lab: "實驗",
  build: "組裝",
  debug: "排錯",
  debate: "辯論",
  review: "複習",
};

export interface MasterTocPanelProps {
  /** Optional initial program domain or id to highlight (e.g. "k8s", "kuberay", "physical-ai") */
  initialDomain?: string;
  onClose?: () => void;
  /** Called when the learner clicks a ready lesson to open it directly on the chalkboard */
  onOpenLesson?: (lesson: LessonV2Content) => void;
}

/**
 * Textbook-grade Master TOC + Sub-course Prerequisite Tree + Live Phase 2 Sliding Window Panel.
 * Displays Kubernetes, KubeRay, Physical AI (4-subcourse DAG), and any orally created Programs
 * with live 1–3 pre-generation and k+2 background expansion status.
 */
export function MasterTocPanel({ initialDomain, onClose, onOpenLesson }: MasterTocPanelProps) {
  const [entries, setEntries] = useState<CatalogEntry[]>([]);
  const [selectedId, setSelectedId] = useState<string>("");
  const [busyId, setBusyId] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const loadCatalog = async (keepId?: string) => {
    try {
      const res = await api<{ programs: CatalogEntry[] }>("/api/curriculum/v2/catalog");
      setEntries(res.programs);
      if (keepId && res.programs.some((e) => e.program.id === keepId)) {
        setSelectedId(keepId);
      } else if (!selectedId && res.programs.length > 0) {
        const hint = (initialDomain ?? "").toLowerCase();
        const hit =
          res.programs.find(
            (e) =>
              hint &&
              (e.program.id.includes(hint) ||
                e.program.domain.includes(hint) ||
                (hint.includes("robotics") && e.program.id.includes("physical-ai"))),
          ) ?? res.programs[0];
        setSelectedId(hit.program.id);
      }
    } catch (e) {
      setNotice(`讀取總目錄失敗：${messageOf(e)}`);
    }
  };

  useEffect(() => {
    void loadCatalog();
  }, []);

  const active = entries.find((e) => e.program.id === selectedId) ?? entries[0] ?? null;

  const jobStatusOf = (entry: CatalogEntry, lessonId: string): string => {
    if (entry.window?.completedLessons.includes(lessonId)) return "completed";
    const j = entry.window?.jobs.find((x) => x.lessonId === lessonId);
    return j?.status ?? "skeleton";
  };

  const handleApprove = async (entry: CatalogEntry) => {
    setBusyId(entry.program.id);
    setNotice(null);
    try {
      const res = await approveCurriculumV2(entry.program, true);
      setNotice(`已啟動「${entry.program.title}」滑動視窗，預先生成第 1–${res.queued.length} 課。`);
      await loadCatalog(entry.program.id);
    } catch (e) {
      setNotice(messageOf(e));
    } finally {
      setBusyId(null);
    }
  };

  const handleOpenLesson = async (programId: string, lessonId: string) => {
    setBusyId(lessonId);
    setNotice(null);
    try {
      const res = await api<{ lesson: LessonV2Content }>(
        `/api/curriculum/v2/${encodeURIComponent(programId)}/lessons/${encodeURIComponent(lessonId)}`,
      );
      onOpenLesson?.(res.lesson);
      onClose?.();
    } catch (e) {
      setNotice(messageOf(e));
    } finally {
      setBusyId(null);
    }
  };

  const handleCompleteLesson = async (programId: string, lessonId: string) => {
    setBusyId(lessonId);
    setNotice(null);
    try {
      const res = await completeLessonV2(programId, lessonId, { minutes: 15, immediate: true });
      setNotice(
        res.queuedNext.length > 0
          ? `已完成本課，滑動視窗已自動補生至 k+2（新增 ${res.queuedNext.length} 課）。`
          : "已完成本課，後續課次皆已預先就緒。",
      );
      await loadCatalog(programId);
    } catch (e) {
      setNotice(messageOf(e));
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="toc-overlay" role="dialog" aria-label="教科書級課程總目錄與滑動視窗">
      <div className="toc-drawer">
        <header className="toc-head">
          <div>
            <h2>課程總目錄與漸進滑動視窗</h2>
            <p className="toc-sub">分層骨架覆蓋檢核 · 開局預生 1–3 課 · 完 k 課背景自動補生至 k+2 課</p>
          </div>
          {onClose && (
            <button type="button" className="zen-top-btn" onClick={onClose}>
              關閉
            </button>
          )}
        </header>

        <nav className="toc-tabs" aria-label="切換學程">
          {entries.map((entry) => (
            <button
              key={entry.program.id}
              type="button"
              className={`toc-tab${entry.program.id === active?.program.id ? " is-active" : ""}`}
              onClick={() => {
                setSelectedId(entry.program.id);
                setNotice(null);
              }}
            >
              {entry.program.title}
            </button>
          ))}
        </nav>

        {notice && <p className="toc-notice" role="status">{notice}</p>}

        {active && (
          <div className="toc-body">
            <div className="toc-summary-bar">
              <div className="toc-summary-meta">
                <strong>{active.program.title}</strong>
                <span>{active.program.goal}</span>
                <div className="toc-badges">
                  <span className="toc-badge">
                    子課程 {active.program.courses.length} 門
                  </span>
                  <span className="toc-badge">
                    章節覆蓋 {active.report.coverage.coveredSections}/{active.report.coverage.totalSections}
                  </span>
                  <span className="toc-badge">
                    關鍵詞覆蓋 {active.report.coverage.coveredKeywords}/{active.report.coverage.totalKeywords}
                  </span>
                  <span className="toc-badge is-ok">
                    {active.approved
                      ? `視窗已就緒 ${active.window?.jobs.filter((j) => j.status === "ready").length ?? 0} 課`
                      : "尚未預生正文"}
                  </span>
                </div>
              </div>
              {!active.approved && (
                <button
                  type="button"
                  className="zen-next-btn"
                  disabled={busyId === active.program.id}
                  onClick={() => void handleApprove(active)}
                >
                  {busyId === active.program.id ? "預生第 1–3 課中…" : "確認骨架 · 預生第 1–3 課"}
                </button>
              )}
            </div>

            <div className="toc-course-list">
              {active.program.courses.map((course) => {
                const prereqTitles = course.prereqCourseIds.map(
                  (pid) => active.program.courses.find((c) => c.id === pid)?.title ?? pid,
                );
                return (
                  <section key={course.id} className="toc-course-card">
                    <div className="toc-course-head">
                      <h3>{course.title}</h3>
                      <span className="toc-mode-pill">
                        {course.mode === "spiral" ? "螺旋課型" : "教科書課型"}
                      </span>
                    </div>
                    {prereqTitles.length > 0 && (
                      <p className="toc-prereq">先修子課程：{prereqTitles.join(" ＋ ")}</p>
                    )}
                    {course.bridgePages.length > 0 && (
                      <div className="toc-bridge-box">
                        {course.bridgePages.map((b) => (
                          <div key={b.bridgeId}>
                            <strong>一頁橋接｜{b.topicZh}</strong>：{b.whyNeededNow}
                          </div>
                        ))}
                      </div>
                    )}

                    <div className="toc-chapters">
                      {course.chapters.map((ch) => (
                        <div key={ch.id} className="toc-chapter">
                          <strong>{ch.title}</strong>
                          <ul>
                            {ch.sections.map((s) => (
                              <li key={s.id}>
                                {s.title} — <span>{s.summary}</span>
                              </li>
                            ))}
                          </ul>
                        </div>
                      ))}
                    </div>

                    <div className="toc-lessons">
                      {course.lessons.map((lesson, idx) => {
                        const st = jobStatusOf(active, lesson.id);
                        const stLabel =
                          st === "completed"
                            ? "已完成"
                            : st === "ready"
                              ? "已就緒"
                              : st === "generating" || st === "queued"
                                ? "預生中"
                                : "骨架待排";
                        return (
                          <div key={lesson.id} className={`toc-lesson-row is-${st}`}>
                            <div className="toc-lesson-info">
                              <span className="toc-lesson-idx">{String(idx + 1).padStart(2, "0")}</span>
                              <div>
                                <strong>{lesson.title}</strong>
                                <div className="toc-lesson-meta">
                                  <span>{MODE_LABEL_ZH[lesson.mode] ?? lesson.mode}</span>
                                  <span>主招：{PEDAGOGY_MOVES[lesson.movePrimary]?.labelZh ?? lesson.movePrimary}</span>
                                  <span>備招：{PEDAGOGY_MOVES[lesson.moveFallback]?.labelZh ?? lesson.moveFallback}</span>
                                  <span>場館：{FACILITY_LABEL_ZH[lesson.facilityId] ?? lesson.facilityId}</span>
                                </div>
                              </div>
                            </div>
                            <div className="toc-lesson-actions">
                              <span className={`toc-status-pill is-${st}`}>{stLabel}</span>
                              {onOpenLesson && (
                                <button
                                  type="button"
                                  className="ped-swap-btn"
                                  disabled={busyId === lesson.id}
                                  onClick={() => void handleOpenLesson(active.program.id, lesson.id)}
                                >
                                  上這堂課
                                </button>
                              )}
                              {active.approved && st !== "completed" && (
                                <button
                                  type="button"
                                  className="ped-submit-btn"
                                  disabled={busyId === lesson.id}
                                  onClick={() => void handleCompleteLesson(active.program.id, lesson.id)}
                                >
                                  完成（補 k+2）
                                </button>
                              )}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  </section>
                );
              })}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
