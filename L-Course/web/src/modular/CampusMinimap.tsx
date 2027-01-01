import { useMemo } from "react";
import type { CampusBuildingSpec, RoadGraph } from "../../../contracts/types";
import {
  CAMPUS_BUILDINGS,
  CAMPUS_BUILDING_VISUAL_SCALE,
  CAMPUS_PLAYABLE_MAX,
  CAMPUS_PLAYABLE_MIN,
  CAMPUS_ROAD_GRAPH,
  findBuildingSpec,
  type CourseRoadLightingPlan,
} from "./roadGraph";

export interface CampusMinimapProps {
  darkMode: boolean;
  playerX: number;
  playerZ: number;
  playerYaw: number;
  accentHex: string;
  lighting: CourseRoadLightingPlan;
  buildings?: CampusBuildingSpec[];
  roadGraph?: RoadGraph;
  onSelectBuilding?: (buildingId: string) => void;
}

// Synced with the 28m boulevard grid + perimeter promenade (aspect-true so blocks stay square).
const WORLD_MIN_X = CAMPUS_PLAYABLE_MIN[0];
const WORLD_MAX_X = CAMPUS_PLAYABLE_MAX[0];
const WORLD_MIN_Z = CAMPUS_PLAYABLE_MIN[1];
const WORLD_MAX_Z = CAMPUS_PLAYABLE_MAX[1];
const SVG_W = 164;
const PAD = 6;
const SVG_H = Math.round(PAD * 2 + (SVG_W - PAD * 2) * (WORLD_MAX_Z - WORLD_MIN_Z) / (WORLD_MAX_X - WORLD_MIN_X));
const HALL_SCALE = CAMPUS_BUILDING_VISUAL_SCALE * 1.2;

function toSvg(x: number, z: number): [number, number] {
  const nx = (x - WORLD_MIN_X) / (WORLD_MAX_X - WORLD_MIN_X);
  const nz = (z - WORLD_MIN_Z) / (WORLD_MAX_Z - WORLD_MIN_Z);
  return [PAD + nx * (SVG_W - PAD * 2), PAD + nz * (SVG_H - PAD * 2)];
}

/**
 * Compact bottom-left campus minimap (strictly <= 2% viewport area, well inside UX 8% HUD budget).
 * Shows ONLY: 6x4 building grid, active course glowing roads, player position + heading, next target glow.
 */
export function CampusMinimap({
  darkMode,
  playerX,
  playerZ,
  playerYaw,
  accentHex,
  lighting,
  buildings = CAMPUS_BUILDINGS,
  roadGraph = CAMPUS_ROAD_GRAPH,
  onSelectBuilding,
}: CampusMinimapProps) {
  const nodeMap = useMemo(
    () => new Map(roadGraph.nodes.map((n) => [n.id, n])),
    [roadGraph.nodes],
  );
  const courseEdgeSet = useMemo(
    () => new Set(lighting.orderedCourseEdgeIds),
    [lighting.orderedCourseEdgeIds],
  );
  const nextEdgeSet = useMemo(
    () => new Set(lighting.nextStepEdgeIds),
    [lighting.nextStepEdgeIds],
  );
  const routeBuildingSet = useMemo(
    () => new Set(lighting.routeBuildingIds),
    [lighting.routeBuildingIds],
  );

  const [px, pz] = toSvg(
    Math.max(WORLD_MIN_X, Math.min(WORLD_MAX_X, playerX)),
    Math.max(WORLD_MIN_Z, Math.min(WORLD_MAX_Z, playerZ)),
  );
  // playerYaw is Three.js facing angle (0 = +Z south, PI = -Z north)
  const headingDeg = (Math.atan2(Math.sin(playerYaw), -Math.cos(playerYaw)) * 180) / Math.PI;
  const nextSpec = lighting.nextBuildingId ? findBuildingSpec(lighting.nextBuildingId) : null;

  const bg = darkMode ? "rgba(13, 21, 31, 0.72)" : "rgba(244, 248, 252, 0.78)";
  const border = darkMode ? "rgba(148, 186, 214, 0.22)" : "rgba(36, 62, 86, 0.18)";
  const roadBase = darkMode ? "rgba(126, 154, 178, 0.22)" : "rgba(74, 102, 126, 0.22)";
  const idleBldg = darkMode ? "rgba(74, 96, 118, 0.45)" : "rgba(136, 158, 176, 0.48)";
  const routeBldg = darkMode ? "rgba(182, 216, 240, 0.65)" : "rgba(54, 88, 116, 0.62)";
  const textFg = darkMode ? "#e2eef8" : "#1b2e40";

  return (
    <aside
      className="campus-minimap"
      aria-label="大學城小地圖"
      style={{
        position: "fixed",
        left: 14,
        bottom: 14,
        width: 176,
        padding: "6px 6px 5px",
        borderRadius: 12,
        background: bg,
        border: `1px solid ${border}`,
        boxShadow: darkMode
          ? "0 8px 24px rgba(0,0,0,0.38), inset 0 1px 0 rgba(255,255,255,0.08)"
          : "0 8px 20px rgba(20,40,60,0.14), inset 0 1px 0 rgba(255,255,255,0.7)",
        backdropFilter: "blur(12px)",
        WebkitBackdropFilter: "blur(12px)",
        zIndex: 20,
        pointerEvents: "auto",
        userSelect: "none",
      }}
    >
      <svg
        width={SVG_W}
        height={SVG_H}
        viewBox={`0 0 ${SVG_W} ${SVG_H}`}
        style={{ display: "block", width: "100%", height: "auto" }}
      >
        {/* Base 58-segment RoadGraph */}
        {roadGraph.edges.map((edge) => {
          const a = nodeMap.get(edge.fromNodeId);
          const b = nodeMap.get(edge.toNodeId);
          if (!a || !b) return null;
          const [x1, y1] = toSvg(a.x, a.z);
          const [x2, y2] = toSvg(b.x, b.z);
          const isNext = nextEdgeSet.has(edge.id);
          const isCourse = courseEdgeSet.has(edge.id);
          return (
            <line
              key={edge.id}
              x1={x1}
              y1={y1}
              x2={x2}
              y2={y2}
              stroke={isNext ? "#8DEBFF" : isCourse ? accentHex : roadBase}
              strokeWidth={isNext ? 2.6 : isCourse ? 1.8 : 1}
              strokeLinecap="round"
              strokeOpacity={isNext ? 0.98 : isCourse ? 0.85 : 0.75}
            />
          );
        })}

        {/* 6x4 24 Campus Buildings */}
        {buildings.map((b) => {
          const [cx, cy] = toSvg(b.worldCenter[0], b.worldCenter[1]);
          const bw = (b.footprint[0] * HALL_SCALE / (WORLD_MAX_X - WORLD_MIN_X)) * (SVG_W - PAD * 2);
          const bh = (b.footprint[1] * HALL_SCALE / (WORLD_MAX_Z - WORLD_MIN_Z)) * (SVG_H - PAD * 2);
          const isTarget = lighting.nextBuildingId === b.id;
          const isInRoute = routeBuildingSet.has(b.id) || isTarget;
          const [, roadY] = toSvg(b.roadApproachWorld[0], b.roadApproachWorld[1]);
          return (
            <g
              key={b.id}
              data-minimap-building={b.id}
              onClick={() => onSelectBuilding?.(b.id)}
              style={{ cursor: onSelectBuilding ? "pointer" : "default" }}
            >
              <title>{b.title}</title>
              {isInRoute && (
                <line
                  x1={cx}
                  y1={cy + bh / 2}
                  x2={cx}
                  y2={roadY}
                  stroke={isTarget ? "#8DEBFF" : accentHex}
                  strokeWidth={isTarget ? 2 : 1.4}
                  strokeLinecap="round"
                  strokeOpacity={isTarget ? 0.98 : 0.8}
                />
              )}
              <rect
                x={cx - bw / 2}
                y={cy - bh / 2}
                width={bw}
                height={bh}
                rx={2}
                fill={isTarget ? accentHex : isInRoute ? routeBldg : idleBldg}
                stroke={isTarget ? "#FFFFFF" : "none"}
                strokeWidth={isTarget ? 1.1 : 0}
              />
              {isTarget && (
                <circle
                  cx={cx}
                  cy={cy}
                  r={4.8}
                  fill="none"
                  stroke="#8DEBFF"
                  strokeWidth={1.3}
                  strokeOpacity={0.9}
                />
              )}
            </g>
          );
        })}

        {/* Player Position & Facing Arrow */}
        <g transform={`translate(${px}, ${pz}) rotate(${headingDeg})`}>
          <polygon
            points="0,-4.6 3.2,3.4 0,1.6 -3.2,3.4"
            fill="#FFFFFF"
            stroke={darkMode ? "#0B1622" : "#1D3549"}
            strokeWidth={0.9}
          />
        </g>
      </svg>

      {nextSpec && (
        <div
          style={{
            marginTop: 3,
            padding: "0 4px",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            fontSize: 12,
            fontWeight: 600,
            color: textFg,
            lineHeight: 1.2,
          }}
        >
          <span
            style={{
              display: "inline-flex",
              alignItems: "center",
              gap: 5,
              overflow: "hidden",
              textOverflow: "ellipsis",
              whiteSpace: "nowrap",
            }}
          >
            <span
              style={{
                width: 7,
                height: 7,
                borderRadius: "50%",
                background: accentHex,
                flexShrink: 0,
              }}
            />
            {nextSpec.shortTitle}
          </span>
        </div>
      )}
    </aside>
  );
}
