import { useEffect, useMemo, useRef, useState } from "react";
import type { DistrictOption } from "./blueprintData";
import { LAB } from "./frontier";

interface CourseSwitcherProps {
  districts: DistrictOption[];
  activeDistrict: DistrictOption;
  onSelect: (district: DistrictOption) => void;
}

const COLLEGE_ORDER = [
  "電機資訊學院",
  "工學院與 Physical AI",
  "理學院",
  "生醫與農學院",
  "文學院與語文",
  "法社與管理學院",
  "跨域與自選",
] as const;

type CollegeLabel = (typeof COLLEGE_ORDER)[number];

function collegeOf(d: DistrictOption): CollegeLabel {
  if (d.id === LAB) return "跨域與自選";
  const text = `${d.id} ${d.title} ${d.topicSummary ?? ""} ${d.domain ?? ""}`.toLowerCase();
  if (/k8s|kubernetes|kuberay|ray|llm|gpu|cluster|csie|資工|電機|光電|半導體|systems|ai-cluster/.test(text)) {
    return "電機資訊學院";
  }
  if (/robot|physical|mech|control|kinemat|material|civil|chem-eng|機械|土木|化工|材料|控制|機器人/.test(text)) {
    return "工學院與 Physical AI";
  }
  if (/math|phys|chem|psy|child-dev|微積分|線性代數|數學|物理|化學|心理|兒童發展|science/.test(text)) {
    return "理學院";
  }
  if (/bio|med|health|agri|生科|醫學|公衛|農學|生醫/.test(text)) {
    return "生醫與農學院";
  }
  if (/japan|lang|phil|humanit|日語|日文|語言|文學|哲學|存在主義|後人類/.test(text)) {
    return "文學院與語文";
  }
  if (/law|mgmt|econ|social|法律|管理|經濟|社會|商學/.test(text)) {
    return "法社與管理學院";
  }
  return "跨域與自選";
}

/** Compact college-grouped course switcher designed to stay clean from 3 to 30+ courses. */
export function CourseSwitcher({ districts, activeDistrict, onSelect }: CourseSwitcherProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const rootRef = useRef<HTMLDivElement | null>(null);

  const activeCollege = collegeOf(activeDistrict);

  const groups = useMemo(() => {
    const q = query.trim().toLowerCase();
    const map = new Map<CollegeLabel, DistrictOption[]>();
    for (const d of districts) {
      const col = collegeOf(d);
      if (q && !`${d.title} ${d.shortTitle} ${col}`.toLowerCase().includes(q)) continue;
      const list = map.get(col) ?? [];
      list.push(d);
      map.set(col, list);
    }
    return COLLEGE_ORDER.filter((c) => map.has(c)).map((college) => ({
      college,
      items: map.get(college)!,
    }));
  }, [districts, query]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) setOpen(false);
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open]);

  const toggleOpen = () => {
    setOpen((prev) => {
      const next = !prev;
      if (next) {
        setQuery("");
        if (districts.length > 10) {
          const initial: Record<string, boolean> = {};
          for (const col of COLLEGE_ORDER) initial[col] = col !== activeCollege;
          setCollapsed(initial);
        } else {
          setCollapsed({});
        }
      }
      return next;
    });
  };

  return (
    <div className="course-switcher" ref={rootRef}>
      <button
        type="button"
        className="course-switcher-trigger"
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={toggleOpen}
        title="依學院切換主線課程"
      >
        <span className="course-switcher-dot" style={{ backgroundColor: activeDistrict.accent || "var(--accent-text)" }} />
        <span className="hud-loc-sub">{activeDistrict.title}</span>
        <span className="course-switcher-caret" aria-hidden="true">{open ? "▴" : "▾"}</span>
      </button>

      {open && (
        <div className="course-switcher-menu" role="listbox" aria-label="依學院切換課程">
          {districts.length >= 6 && (
            <input
              type="search"
              className="course-switcher-search"
              placeholder="搜尋課程或學院…"
              value={query}
              autoFocus
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => e.stopPropagation()}
            />
          )}
          <div className="course-switcher-groups">
            {groups.length === 0 ? (
              <div className="course-switcher-empty">找不到符合的課程</div>
            ) : (
              groups.map(({ college, items }) => {
                const isCollapsed = !query.trim() && Boolean(collapsed[college]);
                return (
                  <section key={college} className="course-switcher-group">
                    <button
                      type="button"
                      className="course-switcher-college"
                      aria-expanded={!isCollapsed}
                      onClick={() => setCollapsed((prev) => ({ ...prev, [college]: !isCollapsed }))}
                    >
                      <span>{college}</span>
                      <span className="course-switcher-count">
                        {items.length} {isCollapsed ? "▸" : "▾"}
                      </span>
                    </button>
                    {!isCollapsed && (
                      <ul className="course-switcher-list">
                        {items.map((d) => {
                          const active = d.id === activeDistrict.id;
                          return (
                            <li key={d.id}>
                              <button
                                type="button"
                                role="option"
                                aria-selected={active}
                                className={`course-switcher-item${active ? " is-active" : ""}`}
                                onClick={() => {
                                  setOpen(false);
                                  if (!active) onSelect(d);
                                }}
                              >
                                <span
                                  className="course-switcher-dot"
                                  style={{ backgroundColor: d.accent || "var(--accent-text)" }}
                                />
                                <span className="course-switcher-title">{d.title}</span>
                                {active && <span className="course-switcher-check" aria-hidden="true">✓</span>}
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    )}
                  </section>
                );
              })
            )}
          </div>
        </div>
      )}
    </div>
  );
}
