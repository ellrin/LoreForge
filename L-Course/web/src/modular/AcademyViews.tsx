import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { LayoutPreset } from "../../../contracts/types";
import {
  HEX_RADIUS,
  computeCityBridges,
  computeFrontierHexes,
  computeWorldBounds,
  hexKey,
  hexPolygonPoints,
  hexToPixel,
  stagePinsForHex,
  type HexCoord,
} from "./academyMapLayout";
import { COURSE_TEMPLATES, type DistrictOption } from "./blueprintData";
import { DistrictLandmarkSkyline, HubSpireLandmark } from "./DistrictLandmarks";
import type { TemplateRoomKind } from "./objectiveResolver";
import { COURSE_REQUIRED_TAGS, matchFacilitiesForCourse, type FacilityTag } from "./facilityRegistry";
import type { Road } from "./useWorld";
import { invokeEcho } from "./api";
import type { ChronPlanResult } from "./ReviewPanel";

export interface MapCameraState {
  panX: number;
  panY: number;
  zoom: number;
}

const LAYOUT_LABELS: Record<LayoutPreset, string> = {
  "linear-avenue": "直街",
  "central-plaza": "廣場",
  "branching-campus": "分叉",
};

interface HomeViewProps {
  darkMode: boolean;
  districts: DistrictOption[];
  activeDistrict: DistrictOption | null;
  dueReviewCount: number;
  clearedDistrictCount: number;
  onEnterMap: () => void;
  nextStep: string | null;
  onContinue: () => void;
  onOpenReview?: () => void;
  onOpenSettings?: () => void;
  onToggleTheme: () => void;
}

export function HomeView({
  darkMode,
  districts,
  activeDistrict,
  dueReviewCount,
  clearedDistrictCount,
  onEnterMap,
  nextStep,
  onContinue,
  onOpenReview,
  onOpenSettings,
  onToggleTheme,
}: HomeViewProps) {
  return (
    <main className="academy-screen home-screen">
      {/* Unified 20-Theme Architectural Academy Elevation Blueprint — 100% CSS theme tokens, zero split light/dark seam */}
      <svg
        className="home-blueprint-art"
        viewBox="0 0 1440 900"
        preserveAspectRatio="xMidYMid slice"
        aria-hidden="true"
      >
        <defs>
          <radialGradient id="home-accent-glow" cx="72%" cy="46%" r="48%">
            <stop offset="0%" stopColor="var(--accent)" stopOpacity={darkMode ? "0.14" : "0.12"} />
            <stop offset="100%" stopColor="var(--accent)" stopOpacity="0" />
          </radialGradient>
          <radialGradient id="home-accent2-glow" cx="54%" cy="68%" r="40%">
            <stop offset="0%" stopColor="var(--accent-2)" stopOpacity={darkMode ? "0.12" : "0.10"} />
            <stop offset="100%" stopColor="var(--accent-2)" stopOpacity="0" />
          </radialGradient>
          <radialGradient id="home-accent3-glow" cx="22%" cy="28%" r="36%">
            <stop offset="0%" stopColor="var(--accent-3)" stopOpacity={darkMode ? "0.08" : "0.09"} />
            <stop offset="100%" stopColor="var(--accent-3)" stopOpacity="0" />
          </radialGradient>
        </defs>

        <rect width="1440" height="900" fill="url(#home-accent3-glow)" />
        <rect width="1440" height="900" fill="url(#home-accent-glow)" />
        <rect width="1440" height="900" fill="url(#home-accent2-glow)" />

        {/* Isometric Campus Promenade Architectural Elevation — derived exclusively from LoreForge theme tokens */}
        <g transform="translate(1010, 485)" fill="none" strokeLinecap="round" strokeLinejoin="round">
          {/* Subtle architectural ground datum grid */}
          <g stroke="var(--line-strong)" strokeWidth="0.9" opacity={darkMode ? "0.34" : "0.42"}>
            {[-200, -100, 0, 100, 200].map((v) => (
              <g key={v}>
                <line x1={v - 250} y1={v * 0.52 + 130} x2={v + 250} y2={v * 0.52 - 130} />
                <line x1={v - 250} y1={-v * 0.52 - 130} x2={v + 250} y2={-v * 0.52 + 130} />
              </g>
            ))}
          </g>

          {/* Subtle arterial optical pathways linking the 4 halls */}
          <path d="M 0,22 C -65,12 -115,-22 -148,-48" stroke="var(--accent-text)" strokeWidth="1.6" opacity="0.65" />
          <path d="M 0,22 C 0,-42 0,-84 0,-118" stroke="var(--accent-text)" strokeWidth="1.6" opacity="0.62" />
          <path d="M 0,22 C 65,12 115,-18 156,-42" stroke="var(--accent-2-text)" strokeWidth="1.6" opacity="0.65" />
          <path d="M 0,22 C -68,54 -112,72 -146,84" stroke="var(--accent-3-text)" strokeWidth="1.5" opacity="0.65" />

          {/* Single clean architectural plaza ring */}
          <ellipse cx="0" cy="22" rx="58" ry="29" fill="var(--panel)" fillOpacity="0.58" stroke="var(--accent-text)" strokeWidth="1.3" opacity="0.72" />

          {/* North: Dual-Blackboard Lecture Hall Pavilion */}
          <g transform="translate(0, -138)">
            <polygon points="-78,12 0,52 78,12 0,-28" fill="var(--surface)" stroke="var(--line-strong)" strokeWidth="1.2" />
            <polygon points="-78,12 0,52 0,18 -78,-22" fill="var(--panel)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="0,52 78,12 78,-22 0,18" fill="var(--bg)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="-78,-22 0,18 78,-22 0,-62" fill="var(--surface)" stroke="var(--accent-text)" strokeWidth="1.4" opacity="0.94" />
            <line x1="-54" y1="-22" x2="54" y2="-22" stroke="var(--accent-text)" strokeWidth="1.1" opacity="0.78" />
            <line x1="0" y1="-62" x2="0" y2="18" stroke="var(--line-strong)" strokeWidth="1" opacity="0.7" />
          </g>

          {/* West: Supercompute Data Center Rack Tower */}
          <g transform="translate(-168, -56)">
            <polygon points="-66,10 0,44 66,10 0,-24" fill="var(--surface)" stroke="var(--line-strong)" strokeWidth="1.2" />
            <polygon points="-66,10 0,44 0,-26 -66,-60" fill="var(--panel)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="0,44 66,10 66,-60 0,-26" fill="var(--bg)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="-66,-60 0,-26 66,-60 0,-94" fill="var(--surface)" stroke="var(--accent-text)" strokeWidth="1.4" />
            <line x1="-48" y1="-34" x2="-14" y2="-16" stroke="var(--accent-text)" strokeWidth="1.3" opacity="0.82" />
            <line x1="-48" y1="-22" x2="-14" y2="-4" stroke="var(--accent-text)" strokeWidth="1.3" opacity="0.65" />
            <line x1="-48" y1="-10" x2="-14" y2="8" stroke="var(--accent-text)" strokeWidth="1.3" opacity="0.5" />
          </g>

          {/* East: Robotics Full-Stack Foundry Portal Gantry */}
          <g transform="translate(170, -48)">
            <polygon points="-68,12 0,46 68,12 0,-22" fill="var(--surface)" stroke="var(--line-strong)" strokeWidth="1.2" />
            <polygon points="-68,12 0,46 0,-18 -68,-52" fill="var(--panel)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="0,46 68,12 68,-52 0,-18" fill="var(--bg)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="-68,-52 0,-18 68,-52 0,-86" fill="var(--surface)" stroke="var(--accent-2-text)" strokeWidth="1.4" />
            <line x1="-38" y1="-67" x2="30" y2="-33" stroke="var(--accent-2-text)" strokeWidth="1.4" opacity="0.82" />
            <line x1="-14" y1="-79" x2="54" y2="-45" stroke="var(--accent-2-text)" strokeWidth="1.1" opacity="0.62" />
          </g>

          {/* Southwest: Warm Human Home Studio Pavilion */}
          <g transform="translate(-164, 92)">
            <polygon points="-56,8 0,36 56,8 0,-20" fill="var(--surface)" stroke="var(--line-strong)" strokeWidth="1.1" />
            <polygon points="-56,8 0,36 0,-6 -56,-34" fill="var(--panel)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="0,36 56,8 56,-34 0,-6" fill="var(--bg)" stroke="var(--line-strong)" strokeWidth="1" />
            <polygon points="-56,-34 0,-6 56,-34 0,-62" fill="var(--surface)" stroke="var(--accent-3-text)" strokeWidth="1.5" />
            <polygon points="10,20 42,4 42,-16 10,0" fill="var(--accent-3-soft)" stroke="var(--accent-3-text)" strokeWidth="1" />
          </g>
        </g>
      </svg>

      <header className="academy-topbar">
        <div className="academy-brand-mark">LoreCourse</div>
        <div className="map-head-right">
          {onOpenSettings && (
            <button type="button" className="hud-btn hud-btn-quiet" onClick={onOpenSettings}>
              遊戲設定
            </button>
          )}
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onToggleTheme}>
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>
      </header>

      <section className="home-hero">
        <h1 className="home-title">數位學院</h1>

        <div className="home-cta-row">
          {activeDistrict && (
            <button type="button" className="primary-btn home-primary-btn" onClick={onContinue}>繼續今天的學習</button>
          )}
          <button type="button" className={activeDistrict ? "secondary-btn home-secondary-btn" : "primary-btn home-primary-btn"} onClick={onEnterMap}>
            進入學院地圖
          </button>
        </div>
        {activeDistrict && nextStep && <p className="home-next">{activeDistrict.title} · {nextStep}</p>}

        <div className="home-metrics-glass lore-reticle-panel" aria-label="學習現況">
          <div className="home-metric">
            <span className="home-metric-label">課程特區</span>
            <strong className="home-metric-value">{districts.length}</strong>
          </div>
          {dueReviewCount > 0 && onOpenReview ? (
            <button type="button" className="home-metric home-metric-btn" onClick={onOpenReview}>
              <span className="home-metric-label">今日待複習 →</span>
              <strong className="home-metric-value warm">{dueReviewCount}</strong>
            </button>
          ) : (
            <div className="home-metric">
              <span className="home-metric-label">今日待複習</span>
              <strong className="home-metric-value">{dueReviewCount}</strong>
            </div>
          )}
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
  selectedDistrictId: string;
  /** Courses that share a card in L-Brain. */
  roads: Road[];
  chronPlanByDistrict: Record<string, ChronPlanResult | null>;
  clearedByDistrict: Record<string, boolean>;
  statusBanner: string | null;
  savedCamera: MapCameraState | null;
  focusCoord: HexCoord | null;
  onCameraChange: (cam: MapCameraState) => void;
  onClearFocusCoord: () => void;
  onDismissBanner: () => void;
  onBackHome: () => void;
  onSelectDistrict: (id: string) => void;
  onEnterDistrict: (district: DistrictOption) => void;
  onOpenCreate: (targetHex?: HexCoord) => void;
  onRequestLook: (district: DistrictOption) => void;
  onRequestDelete: (district: DistrictOption) => void;
  onOpenSettings?: () => void;
  onToggleTheme: () => void;
}

const MIN_ZOOM = 0.42;
const MAX_ZOOM = 1.85;
const DRAG_DEADZONE_PX = 6;

export function WorldMapView({
  darkMode,
  districts,
  selectedDistrictId,
  roads,
  chronPlanByDistrict,
  clearedByDistrict,
  statusBanner,
  savedCamera,
  focusCoord,
  onCameraChange,
  onClearFocusCoord,
  onDismissBanner,
  onBackHome,
  onSelectDistrict,
  onEnterDistrict,
  onOpenCreate,
  onRequestLook,
  onRequestDelete,
  onOpenSettings,
  onToggleTheme,
}: WorldMapViewProps) {
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const moreMenuRef = useRef<HTMLDivElement | null>(null);
  const [viewport, setViewport] = useState<{ w: number; h: number }>({ w: 1080, h: 820 });
  const [hoveredFrontierKey, setHoveredFrontierKey] = useState<string | null>(null);
  const [manageMenuOpen, setManageMenuOpen] = useState(false);
  const [isDragging, setIsDragging] = useState(false);

  const frontiers = useMemo(() => computeFrontierHexes(districts, 2), [districts]);
  const bridges = useMemo(() => computeCityBridges(districts, frontiers), [districts, frontiers]);
  const bounds = useMemo(() => computeWorldBounds(districts, frontiers), [districts, frontiers]);

  const computeFitCamera = useCallback(
    (vpW: number, vpH: number): MapCameraState => {
      const safeW = Math.max(320, vpW);
      const safeH = Math.max(320, vpH);
      // 18% comfortable breathing margin so 2 courses occupy ~60% focal center and 20 courses fit cleanly!
      const fitZoom = Math.min(
        (safeW * 0.82) / bounds.width,
        (safeH * 0.82) / bounds.height,
      );
      const zoom = Math.max(MIN_ZOOM, Math.min(1.18, fitZoom));
      return {
        panX: safeW / 2 - bounds.cx * zoom,
        panY: safeH / 2 - bounds.cy * zoom,
        zoom,
      };
    },
    [bounds],
  );

  const [camera, setCamera] = useState<MapCameraState>(() => savedCamera ?? computeFitCamera(1080, 820));
  const [semanticMode, setSemanticMode] = useState<"macro" | "normal" | "closeup">(() =>
    (savedCamera?.zoom ?? 1) < 0.72 ? "macro" : (savedCamera?.zoom ?? 1) > 1.35 ? "closeup" : "normal",
  );
  const initializedRef = useRef(Boolean(savedCamera));

  // Track left map canvas dimensions accurately (excluding the 348px right inspector!)
  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const updateSize = () => {
      const rect = el.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        setViewport({ w: rect.width, h: rect.height });
        if (!initializedRef.current) {
          initializedRef.current = true;
          const next = computeFitCamera(rect.width, rect.height);
          setCamera(next);
          onCameraChange(next);
        }
      }
    };
    updateSize();
    const ro = new ResizeObserver(updateSize);
    ro.observe(el);
    return () => ro.disconnect();
  }, [computeFitCamera, onCameraChange]);

  // Close management dropdown when switching selected district, pressing Escape, or clicking outside
  useEffect(() => {
    setManageMenuOpen(false);
  }, [selectedDistrictId]);

  useEffect(() => {
    if (!manageMenuOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setManageMenuOpen(false);
      }
    };
    const onDown = (e: PointerEvent) => {
      if (moreMenuRef.current && !moreMenuRef.current.contains(e.target as Node)) {
        setManageMenuOpen(false);
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown, true);
    };
  }, [manageMenuOpen]);

  // Smoothly focus newly constructed territory hex
  useEffect(() => {
    if (!focusCoord) return;
    const [wx, wy] = hexToPixel(focusCoord);
    setCamera((prev) => {
      const targetZoom = Math.max(0.76, Math.min(1.1, prev.zoom));
      const next: MapCameraState = {
        panX: viewport.w / 2 - wx * targetZoom,
        panY: viewport.h / 2 - wy * targetZoom,
        zoom: targetZoom,
      };
      onCameraChange(next);
      return next;
    });
    onClearFocusCoord();
  }, [focusCoord, viewport.w, viewport.h, onCameraChange, onClearFocusCoord]);

  // Hysteresis Semantic Zoom: <0.72 macro, >0.78 normal, >1.35 closeup (prevents flicker at threshold!)
  useEffect(() => {
    setSemanticMode((prev) => {
      if (camera.zoom < 0.72) return "macro";
      if (camera.zoom > 1.35) return "closeup";
      if (prev === "macro" && camera.zoom <= 0.78) return "macro";
      if (prev === "closeup" && camera.zoom >= 1.28) return "closeup";
      return "normal";
    });
  }, [camera.zoom]);

  const clampCamera = useCallback(
    (cam: MapCameraState): MapCameraState => {
      const zoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, cam.zoom));
      const pad = HEX_RADIUS * 1.5;
      const worldCenterX = (viewport.w / 2 - cam.panX) / zoom;
      const worldCenterY = (viewport.h / 2 - cam.panY) / zoom;
      const clampedX = Math.max(bounds.minX - pad, Math.min(bounds.maxX + pad, worldCenterX));
      const clampedY = Math.max(bounds.minY - pad, Math.min(bounds.maxY + pad, worldCenterY));
      return {
        panX: viewport.w / 2 - clampedX * zoom,
        panY: viewport.h / 2 - clampedY * zoom,
        zoom,
      };
    },
    [bounds, viewport.w, viewport.h],
  );

  const commitCamera = useCallback(
    (next: MapCameraState) => {
      const safe = clampCamera(next);
      setCamera(safe);
      onCameraChange(safe);
    },
    [clampCamera, onCameraChange],
  );

  const handleFitOverview = useCallback(() => {
    const next = computeFitCamera(viewport.w, viewport.h);
    setCamera(next);
    onCameraChange(next);
  }, [computeFitCamera, viewport.w, viewport.h, onCameraChange]);

  const zoomAtPoint = useCallback(
    (clientX: number, clientY: number, factor: number) => {
      const rect = wrapRef.current?.getBoundingClientRect();
      if (!rect) return;
      const sx = clientX - rect.left;
      const sy = clientY - rect.top;
      setCamera((prev) => {
        const nextZoom = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, prev.zoom * factor));
        const wx = (sx - prev.panX) / prev.zoom;
        const wy = (sy - prev.panY) / prev.zoom;
        const safe = clampCamera({
          panX: sx - wx * nextZoom,
          panY: sy - wy * nextZoom,
          zoom: nextZoom,
        });
        onCameraChange(safe);
        return safe;
      });
    },
    [clampCamera, onCameraChange],
  );

  // 6px drag deadzone arbitration: dragging pans smoothly & completely swallows click on release!
  const dragRef = useRef<{
    active: boolean;
    startX: number;
    startY: number;
    origPanX: number;
    origPanY: number;
    moved: boolean;
  }>({ active: false, startX: 0, startY: 0, origPanX: 0, origPanY: 0, moved: false });
  const suppressNextClickRef = useRef(false);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest(".map-zoom-bar")) return;
    dragRef.current = {
      active: true,
      startX: e.clientX,
      startY: e.clientY,
      origPanX: camera.panX,
      origPanY: camera.panY,
      moved: false,
    };
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const d = dragRef.current;
    if (!d.active) return;
    const dx = e.clientX - d.startX;
    const dy = e.clientY - d.startY;
    if (!d.moved && Math.hypot(dx, dy) >= DRAG_DEADZONE_PX) {
      d.moved = true;
      setIsDragging(true);
    }
    if (d.moved) {
      commitCamera({
        panX: d.origPanX + dx,
        panY: d.origPanY + dy,
        zoom: camera.zoom,
      });
    }
  };

  const handlePointerUp = () => {
    const d = dragRef.current;
    if (!d.active) return;
    if (d.moved) {
      suppressNextClickRef.current = true;
      window.setTimeout(() => {
        suppressNextClickRef.current = false;
      }, 60);
    }
    d.active = false;
    setIsDragging(false);
  };

  const handleWheel = (e: React.WheelEvent<HTMLDivElement>) => {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.12 : 0.89;
    zoomAtPoint(e.clientX, e.clientY, factor);
  };

  const selectedDistrict =
    districts.find((d) => d.id === selectedDistrictId) ?? districts[0] ?? null;
  const selectedChron = selectedDistrict ? chronPlanByDistrict[selectedDistrict.id] : null;
  const selectedCleared = selectedDistrict ? Boolean(clearedByDistrict[selectedDistrict.id]) : false;

  // Four-tier luminance palette — Dark Night City & Warm Ivory Architectural Cartography (NOT cold hospital white!)
  const waterBg = "var(--bg)";
  const contourStroke = "var(--line)";
  const landmassFill = "var(--panel)";
  const landmassStroke = "var(--line-strong)";
  const bridgeBase = "var(--line-strong)";
  const frontierStroke = "var(--muted)";

  // Screen-space fixed font compensation (keeps labels >= 14px regardless of zoom!)
  const invZoom = 1 / camera.zoom;

  const selectedTopicTokens = useMemo(() => {
    if (!selectedDistrict) return [];
    const raw =
      selectedDistrict.topicSummary ||
      selectedDistrict.buildings
        .map((b) => b.topic || b.title)
        .slice(0, 4)
        .join(" · ");
    return raw
      .split("·")
      .map((t) => t.trim())
      .filter(Boolean);
  }, [selectedDistrict]);

  return (
    <main className="academy-screen map-screen">
      <header className="academy-topbar">
        <div className="map-head-left">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={onBackHome}>
            ← 主畫面
          </button>
          <h1 className="map-page-title">學院地圖</h1>
        </div>

        <div className="map-head-right">
          <button type="button" className="hud-btn hud-btn-quiet" onClick={() => onOpenCreate()}>
            ＋ 新增
          </button>
          {onOpenSettings && (
            <button type="button" className="hud-btn hud-btn-quiet" onClick={onOpenSettings}>
              遊戲設定
            </button>
          )}
          <button
            type="button"
            className="hud-btn hud-btn-quiet"
            onClick={(e) => {
              e.currentTarget.blur();
              onToggleTheme();
            }}
          >
            {darkMode ? "切換淺色" : "切換深色"}
          </button>
        </div>
      </header>

      {statusBanner && (
        <div className="map-banner-wrap">
          <div className="map-status-banner" role="status">
            <span>{statusBanner}</span>
            <button type="button" className="icon-close" aria-label="關閉提示" onClick={onDismissBanner}>
              ×
            </button>
          </div>
        </div>
      )}

      <div className="worldmap-layout">
        {/* Infinite Pan/Zoom Continuous Cyber-City Tactical Map */}
        <section
          ref={wrapRef}
          className={`worldmap-canvas-wrap${isDragging ? " dragging" : ""}`}
          aria-label="數位學院互動城市地圖"
          style={{ background: waterBg }}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerLeave={handlePointerUp}
          onWheel={handleWheel}
        >
          <svg className="worldmap-svg" width="100%" height="100%">
            <defs>
              {/* Tier 0: Architectural Cartographic Grid & Elevation Contours (<=8% contrast, zero glow) */}
              <pattern
                id="city-topo-pattern"
                width="180"
                height="180"
                patternUnits="userSpaceOnUse"
                patternTransform={`translate(${camera.panX} ${camera.panY}) scale(${camera.zoom})`}
              >
                <line x1="0" y1="90" x2="180" y2="90" stroke={contourStroke} strokeWidth="0.8" />
                <line x1="90" y1="0" x2="90" y2="180" stroke={contourStroke} strokeWidth="0.8" />
                <path
                  d="M 0 180 L 180 0"
                  fill="none"
                  stroke={contourStroke}
                  strokeWidth="0.6"
                  strokeDasharray="4 12"
                />
              </pattern>
            </defs>

            <rect x="0" y="0" width="100%" height="100%" fill="url(#city-topo-pattern)" opacity="0.72" />

            <g transform={`translate(${camera.panX} ${camera.panY}) scale(${camera.zoom})`}>
              {/* Tier 0.5: Soft coastal terrain shelf embracing all claimed city territories */}
              <g fill="none" stroke={contourStroke} strokeWidth="1.2" opacity="0.85">
                {districts.map((d) => {
                  const [cx, cy] = hexToPixel(d.hexCoord ?? [-1, 0]);
                  return (
                    <polygon
                      key={`shelf-${d.id}`}
                      points={hexPolygonPoints(cx, cy, HEX_RADIUS * 1.04)}
                      strokeDasharray="5 7"
                    />
                  );
                })}
              </g>

              {/* Tier 1: Knowledge-Aware Arterial Expressways & Real Prerequisite Bridges */}
              <g fill="none" strokeLinecap="round">
                {bridges.map((edge) => {
                  const [x1, y1] = hexToPixel(edge.from);
                  const [x2, y2] = hexToPixel(edge.to);
                  const activeDist =
                    selectedDistrict &&
                    (edge.fromDistrictId === selectedDistrict.id || edge.toDistrictId === selectedDistrict.id);
                  if (edge.isFrontier && semanticMode === "macro") return null;
                  return (
                    <line
                      key={edge.id}
                      x1={x1}
                      y1={y1}
                      x2={x2}
                      y2={y2}
                      stroke={edge.isFrontier ? frontierStroke : activeDist ? selectedDistrict.accent : bridgeBase}
                      strokeWidth={edge.isFrontier ? 1.4 : activeDist ? 4.5 : 3.5}
                      strokeDasharray={edge.isFrontier ? "5 7" : undefined}
                      strokeOpacity={edge.isFrontier ? 0.3 : activeDist ? 0.88 : 0.65}
                    />
                  );
                })}
              </g>

              {/* 同一張 L-Brain 卡在兩門課都出現：一條路 */}
              <g fill="none" strokeLinecap="round">
                {roads.map((road) => {
                  const a = districts.find((d) => d.id === road.from)?.hexCoord;
                  const b = districts.find((d) => d.id === road.to)?.hexCoord;
                  if (!a || !b) return null;
                  const [x1, y1] = hexToPixel(a), [x2, y2] = hexToPixel(b);
                  const mx = (x1 + x2) / 2 - (y2 - y1) * 0.18, my = (y1 + y2) / 2 + (x2 - x1) * 0.18;
                  return (
                    <path key={`road-${road.from}-${road.to}`} d={`M ${x1} ${y1} Q ${mx} ${my} ${x2} ${y2}`} stroke="var(--accent-text)" strokeWidth="3" strokeOpacity="0.8">
                      <title>{road.terms.join("、")}</title>
                    </path>
                  );
                })}
              </g>

              {/* Tier 1: Central Academy Core Spire (0,0) — Clearly identified landmark, click resets full overview! */}
              <g
                className="map-hub-node"
                role="button"
                tabIndex={0}
                aria-label="學院中樞 · 重置全覽"
                onClick={() => {
                  if (suppressNextClickRef.current) return;
                  handleFitOverview();
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    handleFitOverview();
                  }
                }}
              >
                <polygon
                  points={hexPolygonPoints(0, 0, HEX_RADIUS * 0.68)}
                  fill={landmassFill}
                  stroke={landmassStroke}
                  strokeWidth="1.5"
                />
                <HubSpireLandmark darkMode={darkMode} />
                <g transform={`translate(0, 56) scale(${invZoom})`}>
                  <text x="0" y="4" textAnchor="middle" className="map-hub-caption">
                    學院中樞
                  </text>
                </g>
              </g>

              {/* Tier 2 (Dimmer): Up to 2 Frontier Expansion Hexes — low-contrast dashed outline + subtle '+' */}
              {semanticMode !== "macro" &&
                frontiers.map((coord) => {
                  const key = hexKey(coord);
                  const [cx, cy] = hexToPixel(coord);
                  const isHovered = hoveredFrontierKey === key;
                  return (
                    <g
                      key={`frontier-${key}`}
                      data-frontier-hex={key}
                      className="map-sector-node map-sector-frontier"
                      role="button"
                      tabIndex={0}
                      aria-label="新增"
                      onMouseEnter={() => setHoveredFrontierKey(key)}
                      onMouseLeave={() => setHoveredFrontierKey((cur) => (cur === key ? null : cur))}
                      onFocus={() => setHoveredFrontierKey(key)}
                      onBlur={() => setHoveredFrontierKey((cur) => (cur === key ? null : cur))}
                      onClick={() => {
                        if (suppressNextClickRef.current) return;
                        onOpenCreate(coord);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          onOpenCreate(coord);
                        }
                      }}
                    >
                      <polygon
                        points={hexPolygonPoints(cx, cy, HEX_RADIUS * 0.84)}
                        fill={landmassFill}
                        fillOpacity={isHovered ? 0.65 : 0.22}
                        stroke={isHovered ? (darkMode ? "#38BDF8" : "#2563EB") : frontierStroke}
                        strokeWidth={isHovered ? "1.6" : "1.0"}
                        strokeDasharray="6 7"
                        strokeOpacity={isHovered ? 0.85 : 0.24}
                      />
                      <g transform={`translate(${cx} ${cy}) scale(${invZoom})`}>
                        <text
                          x="0"
                          y={isHovered ? -6 : 5}
                          textAnchor="middle"
                          className={`map-frontier-plus${isHovered ? " hovered" : ""}`}
                        >
                          +
                        </text>
                        {isHovered && (
                          <text x="0" y="16" textAnchor="middle" className="map-frontier-hover-label">
                            新增
                          </text>
                        )}
                      </g>
                    </g>
                  );
                })}

              {/* Tier 2 & Tier 3: Claimed District Territories with Unique 2.5D Landmarks & Zero-Overlap Nameplates */}
              {districts.map((d) => {
                const coord = d.hexCoord ?? [-1, 0];
                const [cx, cy] = hexToPixel(coord);
                const isSelected = Boolean(selectedDistrict && d.id === selectedDistrict.id);
                const cleared = Boolean(clearedByDistrict[d.id]);
                const hasAlert = !cleared && d.buildings.some((b) => b.powerState === "alert");
                const pins = stagePinsForHex(cx, cy, d.buildings.length);
                const labelText = d.shortTitle;
                const plateHalfW = Math.max(48, Math.min(68, labelText.length * 6.8 + 14));

                return (
                  <g
                    key={d.id}
                    data-district-id={d.id}
                    data-hex-coord={hexKey(coord)}
                    className={`map-sector-node${isSelected ? " selected" : ""}`}
                    role="button"
                    tabIndex={0}
                    aria-label={`${d.title}（${d.buildings.length} 個主題關卡）`}
                    aria-pressed={isSelected}
                    onClick={() => {
                      if (suppressNextClickRef.current) return;
                      onSelectDistrict(d.id);
                    }}
                    onDoubleClick={() => {
                      if (suppressNextClickRef.current) return;
                      onEnterDistrict(d);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        onEnterDistrict(d);
                      } else if (e.key === " ") {
                        e.preventDefault();
                        onSelectDistrict(d.id);
                      }
                    }}
                  >
                    {/* Raised city territory landmass */}
                    <polygon
                      points={hexPolygonPoints(cx, cy, HEX_RADIUS * 0.9)}
                      fill={landmassFill}
                      stroke={landmassStroke}
                      strokeWidth="1.2"
                    />
                    {/* District color wash + Tier 3 crisp selection border */}
                    <polygon
                      points={hexPolygonPoints(cx, cy, HEX_RADIUS * 0.9)}
                      fill={d.accent}
                      fillOpacity={isSelected ? (darkMode ? 0.14 : 0.14) : darkMode ? 0.06 : 0.07}
                      stroke={d.accent}
                      strokeWidth={isSelected ? "2.6" : "1.3"}
                      strokeOpacity={isSelected ? 0.95 : 0.48}
                    />

                    {/* Unique 2.5D Isometric Architectural Landmark Skyline per Subject Domain! */}
                    {semanticMode !== "macro" && (
                      <DistrictLandmarkSkyline
                        districtId={d.id}
                        domain={d.domain}
                        cx={cx}
                        cy={cy - 4}
                        accent={d.accent}
                        darkMode={darkMode}
                        selected={isSelected}
                      />
                    )}

                    {/* Shape-Coded Stage Nodes arranged cleanly around upper/flank perimeter (M01: never color-only!) */}
                    {semanticMode !== "macro" && (
                      <g>
                        {d.buildings.map((b, bIdx) => {
                          const [px, py] = pins[bIdx] ?? [cx, cy - 60];
                          const state = cleared ? "cleared" : b.powerState;
                          const dotFill =
                            state === "cleared"
                              ? "#34D399"
                              : state === "alert"
                                ? "#FF7183"
                                : state === "lit"
                                  ? d.accent
                                  : darkMode
                                    ? "#52657D"
                                    : "#8E9AA8";
                          return (
                            <g key={b.id}>
                              {state === "cleared" ? (
                                <>
                                  <rect
                                    x={px - 6}
                                    y={py - 6}
                                    width="12"
                                    height="12"
                                    rx="3"
                                    fill={dotFill}
                                  />
                                  <path
                                    d={`M ${px - 3.2} ${py + 0.2} L ${px - 0.8} ${py + 2.6} L ${px + 3.4} ${py - 2.4}`}
                                    fill="none"
                                    stroke={darkMode ? "#06151C" : "#FFFFFF"}
                                    strokeWidth="1.9"
                                    strokeLinecap="round"
                                    strokeLinejoin="round"
                                  />
                                </>
                              ) : state === "alert" ? (
                                <>
                                  <circle
                                    cx={px}
                                    cy={py}
                                    r="6"
                                    fill={darkMode ? "#1E0F16" : "#FFF1F3"}
                                    stroke={dotFill}
                                    strokeWidth="2"
                                  />
                                  <circle cx={px} cy={py} r="2.2" fill={dotFill} />
                                </>
                              ) : state === "lit" ? (
                                <rect
                                  x={px - 5.5}
                                  y={py - 5.5}
                                  width="11"
                                  height="11"
                                  rx="2.5"
                                  fill={darkMode ? "#0A141E" : "#FAF8F3"}
                                  stroke={dotFill}
                                  strokeWidth="2"
                                />
                              ) : (
                                <rect
                                  x={px - 4.5}
                                  y={py - 4.5}
                                  width="9"
                                  height="9"
                                  rx="2"
                                  fill="none"
                                  stroke={dotFill}
                                  strokeWidth="1.4"
                                  strokeOpacity="0.68"
                                />
                              )}
                              {semanticMode === "closeup" && isSelected && (
                                <g transform={`translate(${px} ${py + 14}) scale(${invZoom})`}>
                                  <text x="0" y="4" textAnchor="middle" className="map-stage-closeup-label">
                                    {b.title}
                                  </text>
                                </g>
                              )}
                            </g>
                          );
                        })}
                      </g>
                    )}

                    {/* Bottom-Edge Grounded Territory Nameplate (100% inside hex boundary, ZERO border collision!) */}
                    <g
                      transform={`translate(${cx} ${semanticMode === "macro" ? cy : cy + 68}) scale(${invZoom})`}
                    >
                      <rect
                        x={-plateHalfW}
                        y="-16"
                        width={plateHalfW * 2}
                        height="32"
                        rx="6"
                        fill={darkMode ? "rgba(10, 16, 26, 0.92)" : "rgba(250, 248, 243, 0.96)"}
                        stroke={isSelected ? d.accent : landmassStroke}
                        strokeWidth={isSelected ? "1.6" : "1"}
                      />
                      <text
                        x={hasAlert && semanticMode === "macro" ? -6 : 0}
                        y="5"
                        textAnchor="middle"
                        className={`map-sector-title${isSelected ? " selected" : ""}`}
                      >
                        {labelText}
                      </text>
                      {hasAlert && semanticMode === "macro" && (
                        <circle cx={plateHalfW - 12} cy="0" r="4.5" fill="#EF4444" />
                      )}
                    </g>
                  </g>
                );
              })}
            </g>
          </svg>

          {/* Ultra-minimal Zoom Controls (<1.5% area, zero abstract icons, zero English fluff) */}
          <div className="map-zoom-bar" role="group" aria-label="地圖縮放">
            <button
              type="button"
              className="map-zoom-btn"
              aria-label="放大"
              onClick={() => {
                const rect = wrapRef.current?.getBoundingClientRect();
                if (rect) zoomAtPoint(rect.left + rect.width / 2, rect.top + rect.height / 2, 1.24);
              }}
            >
              +
            </button>
            <button
              type="button"
              className="map-zoom-btn"
              aria-label="縮小"
              onClick={() => {
                const rect = wrapRef.current?.getBoundingClientRect();
                if (rect) zoomAtPoint(rect.left + rect.width / 2, rect.top + rect.height / 2, 0.8);
              }}
            >
              −
            </button>
            <button
              type="button"
              className="map-zoom-btn map-zoom-fit"
              onClick={handleFitOverview}
            >
              全覽
            </button>
          </div>
        </section>

        {/* Right Docked Lore Frosted-Glass Explorer (M04: accent reflection + segmented progress!) */}
        <aside
          className="worldmap-inspector"
          aria-label="特區詳情"
          style={
            selectedDistrict
              ? ({ "--inspector-accent": selectedDistrict.accent } as React.CSSProperties)
              : undefined
          }
        >
          {selectedDistrict ? (
            <>
              <div
                className="inspector-head"
                style={{ borderLeftColor: selectedDistrict.accent }}
              >
                <div className="inspector-title-row">
                  <h2 className="inspector-title">{selectedDistrict.title}</h2>
                  <div className="inspector-more-wrap" ref={moreMenuRef}>
                    <button
                      type="button"
                      className="inspector-more-btn"
                      aria-label="管理特區"
                      aria-expanded={manageMenuOpen}
                      onClick={() => setManageMenuOpen((v) => !v)}
                    >
                      ⋯
                    </button>
                    {manageMenuOpen && (
                      <div className="inspector-more-menu" role="menu">
                        <button
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            setManageMenuOpen(false);
                            onRequestLook(selectedDistrict);
                          }}
                        >
                          換個樣子
                        </button>
                        <button
                          type="button"
                          role="menuitem"
                          className="inspector-menu-danger"
                          onClick={() => {
                            setManageMenuOpen(false);
                            onRequestDelete(selectedDistrict);
                          }}
                        >
                          刪除特區
                        </button>
                      </div>
                    )}
                  </div>
                </div>

                <div className="inspector-topic-tokens" aria-label="涵蓋主題">
                  {selectedTopicTokens.map((tok, i) => (
                    <span key={i} className="inspector-topic-token">
                      {tok}
                    </span>
                  ))}
                </div>

                <div className="inspector-meta-stack">
                  <div className="inspector-meta-line">
                    {(() => {
                      const clearedCnt = selectedCleared
                        ? selectedDistrict.buildings.length
                        : selectedDistrict.buildings.filter((b) => b.powerState === "cleared").length;
                      return `已通關 ${clearedCnt} / ${selectedDistrict.buildings.length} 關`;
                    })()}
                  </div>
                  <div className="inspector-seg-progress" aria-hidden="true">
                    {selectedDistrict.buildings.map((b) => {
                      const st = selectedCleared ? "cleared" : b.powerState;
                      return (
                        <span
                          key={b.id}
                          className={`inspector-seg-cell state-${st}`}
                          style={st === "lit" ? { background: selectedDistrict.accent } : undefined}
                        />
                      );
                    })}
                  </div>
                  {selectedChron && (
                    <div className="inspector-chron-line">
                      L-Chron 學習排程
                      {selectedChron.targetDeadline ? ` · 目標 ${selectedChron.targetDeadline}` : " · 自訂節奏"}
                    </div>
                  )}
                </div>
              </div>

              <div className="inspector-section">
                <div className="inspector-section-label">學習主題關卡</div>
                <ul className="inspector-building-list">
                  {selectedDistrict.buildings.map((b, idx) => {
                    const effectiveState = selectedCleared ? "cleared" : b.powerState;
                    const stateText =
                      effectiveState === "cleared"
                        ? "已通關"
                        : effectiveState === "alert"
                          ? "待複習"
                          : effectiveState === "lit"
                            ? "已開放"
                            : "待解鎖";
                    return (
                      <li key={b.id} className="inspector-building-row">
                        <span className="inspector-b-left">
                          <span
                            className={`power-glyph power-${effectiveState}`}
                            style={
                              effectiveState === "lit"
                                ? { borderColor: selectedDistrict.accent }
                                : undefined
                            }
                            aria-hidden="true"
                          >
                            {effectiveState === "cleared" ? "✓" : ""}
                          </span>
                          <span className="inspector-b-name">
                            {idx + 1}. {b.topic ?? b.title}
                          </span>
                        </span>
                        <span className={`inspector-b-state state-${effectiveState}`}>
                          {stateText}
                        </span>
                      </li>
                    );
                  })}
                </ul>
              </div>

              <div className="inspector-footer">
                <button
                  type="button"
                  className="primary-btn inspector-enter-btn"
                  onClick={() => onEnterDistrict(selectedDistrict)}
                >
                  進入特區
                </button>
              </div>
            </>
          ) : (
            <div className="inspector-empty">
              <h2>尚未建立課程特區</h2>
              
              <button type="button" className="primary-btn" onClick={() => onOpenCreate()}>
                ＋ 新增
              </button>
            </div>
          )}
        </aside>
      </div>
    </main>
  );
}

interface CreateCourseModalProps {
  existingIds: string[];
  targetHex?: HexCoord | null;
  onCreate: (district: DistrictOption, syncChron: boolean, deadline: string | null) => Promise<void>;
  onClose: () => void;
}

const ROOM_OPTIONS: Array<{ kind: TemplateRoomKind; title: string; tags: FacilityTag[] }> = [
  { kind: "generic-seminar", title: "通用研討館", tags: ["theory", "flow-diagram"] },
  { kind: "observation-lab", title: "觀察實驗館", tags: ["psychology", "cognitive", "social"] },
  { kind: "immersion-street", title: "情境街區", tags: ["language", "japanese", "roleplay"] },
  { kind: "seminar-salon", title: "思辨沙龍", tags: ["philosophy", "debate"] },
];

export function CreateCourseModal({ existingIds, targetHex, onCreate, onClose }: CreateCourseModalProps) {
  const defaultTemplate =
    COURSE_TEMPLATES.find((t) => !existingIds.includes(t.id)) ?? COURSE_TEMPLATES[0];

  const [selectedTemplateId, setSelectedTemplateId] = useState<string>(defaultTemplate.id);
  const [customRoom, setCustomRoom] = useState(ROOM_OPTIONS[0]);
  const [title, setTitle] = useState<string>(defaultTemplate.title);
  const [layout, setLayout] = useState<LayoutPreset>(defaultTemplate.defaultLayout);
  const [stagesText, setStagesText] = useState<string>(
    defaultTemplate.buildings.map((b) => b.topic ?? b.title).join("\n"),
  );
  const [syncChron, setSyncChron] = useState<boolean>(true);
  const [deadline, setDeadline] = useState<string>("");
  const [submitting, setSubmitting] = useState<boolean>(false);

  const applyTemplate = (tplId: string) => {
    setSelectedTemplateId(tplId);
    if (tplId === "custom") {
      setTitle("");
      setLayout("linear-avenue");
      setStagesText("基礎名詞與概念\n核心原理與架構\n動手實作演練\n常見故障排查");
      return;
    }
    const found = COURSE_TEMPLATES.find((t) => t.id === tplId);
    if (!found) return;
    setTitle(found.title);
    setLayout(found.defaultLayout);
    setStagesText(found.buildings.map((b) => b.topic ?? b.title).join("\n"));
  };

  const parsedStageNames = stagesText
    .split(/[\n,，、]+/)
    .map((s) => s.trim())
    .filter(Boolean)
    .slice(0, 6);

  const requiredTags = COURSE_REQUIRED_TAGS[selectedTemplateId] ?? customRoom.tags;
  const room = selectedTemplateId === "custom" ? customRoom :
    ROOM_OPTIONS.slice(1).find(option => option.tags.some(tag => requiredTags.includes(tag)));
  const facilityMatch = useMemo(() => matchFacilitiesForCourse(requiredTags, true), [requiredTags]);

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
      shortTitle: cleanTitle.slice(0, 8),
      topicSummary: tpl ? tpl.topicSummary : parsedStageNames.slice(0, 4).join(" · "),
      domain: tpl ? tpl.domain : "custom",
      defaultLayout: layout,
      accent: tpl ? tpl.accent : "#38BDF8",
      hexCoord: targetHex ?? undefined,
      manifest: {
        requiredTags,
        templateKind: room?.kind,
        facilityTitle:
          facilityMatch.recommendedNewFacilityTitle ??
          (selectedTemplateId === "custom" && room?.kind === "generic-seminar"
            ? `${cleanTitle.slice(0, 8)} 研討館`
            : room?.title) ??
          tpl?.title,
        residentNpcName: facilityMatch.recommendedNpcs[0],
      },
      buildings: parsedStageNames.map((name, idx) => ({
        id: `${newId}-b${idx + 1}`,
        stageId: tpl?.buildings[idx]?.stageId ?? `${newId}-stage-${idx + 1}`,
        title: tpl?.buildings[idx]?.title ?? name.slice(0, 12),
        topic: name,
        // Real initial state: Stage 1 is open, rest are locked — NEVER fake red '待複習' on a brand-new course!
        powerState: idx === 0 ? "lit" : "dim",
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

        {selectedTemplateId === "custom" && (
          <div className="form-field">
            <span className="form-label">空間範本</span>
            <div className="seg-row four-col room-options" role="group" aria-label="空間範本">
              {ROOM_OPTIONS.map(option => (
                <button key={option.kind} type="button" className="seg-btn"
                  aria-pressed={customRoom.kind === option.kind} onClick={() => setCustomRoom(option)}>
                  {option.title}
                </button>
              ))}
            </div>
          </div>
        )}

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
          <span className="form-label">學習主題關卡清單（每行一關，最多 6 關）</span>
          <textarea
            className="text-area"
            rows={6}
            style={{ minHeight: "152px" }}
            value={stagesText}
            onChange={(e) => setStagesText(e.target.value)}
          />
        </label>

        <div className="tag-match-box" aria-label="場館與導師配置">
          <div className="tag-match-title">場館與導師配置</div>
          {facilityMatch.reusedFacilities.length > 0 && (
            <div>
              共用現有場館：{facilityMatch.reusedFacilities.map((r) => r.facility.title).join("、")}
            </div>
          )}
          {facilityMatch.missingTags.length > 0 && (
            <div>將規劃專屬場館：{facilityMatch.recommendedNewFacilityTitle}</div>
          )}
          {facilityMatch.recommendedNpcs.length > 0 && (
            <div>指導大師：{facilityMatch.recommendedNpcs.join("、")}</div>
          )}
        </div>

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
  studyHint?: string;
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
  studyHint,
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
      ? `「${buildingTitle}」已排查完成，可以前往下一棟建築。`
      : talkedToMentor
        ? `觀念釐清好了，直接點中央的全息操作台把指令依序驗證完成。`
        : `導師就在操作台旁，可以直接點他討論，或點兩側機櫃。`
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

        <p className="echo-tip-text">{studyHint ?? tip}</p>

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
            {dueReviewCount > 0 ? `複習 ${dueReviewCount} 個概念` : "學習分析"}
          </button>
          <button
            type="button"
            className="secondary-btn"
            onClick={() => {
              void invokeEcho({ launch: true });
              onClose();
            }}
          >
            開啟 L-Echo
          </button>
        </div>
      </section>
    </>
  );
}
