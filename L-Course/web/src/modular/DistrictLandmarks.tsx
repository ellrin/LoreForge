interface IsoBlockProps {
  x: number;
  y: number;
  rx: number;
  ry?: number;
  h: number;
  topFill: string;
  leftFill: string;
  rightFill: string;
  stroke: string;
  roofAccent?: string;
}

function IsoBlock({ x, y, rx, ry = rx * 0.52, h, topFill, leftFill, rightFill, stroke, roofAccent }: IsoBlockProps) {
  return (
    <g>
      <polygon
        points={`${x - rx},${y - h} ${x},${y - h + ry} ${x},${y + ry} ${x - rx},${y}`}
        fill={leftFill}
        stroke={stroke}
        strokeWidth="0.9"
        strokeLinejoin="round"
      />
      <polygon
        points={`${x},${y - h + ry} ${x + rx},${y - h} ${x + rx},${y} ${x},${y + ry}`}
        fill={rightFill}
        stroke={stroke}
        strokeWidth="0.9"
        strokeLinejoin="round"
      />
      <polygon
        points={`${x},${y - h - ry} ${x + rx},${y - h} ${x},${y - h + ry} ${x - rx},${y - h}`}
        fill={topFill}
        stroke={roofAccent ?? stroke}
        strokeWidth={roofAccent ? "1.3" : "0.9"}
        strokeLinejoin="round"
      />
      {roofAccent && (
        <line
          x1={x - rx * 0.42}
          y1={y - h}
          x2={x + rx * 0.42}
          y2={y - h}
          stroke={roofAccent}
          strokeWidth="1.8"
          strokeLinecap="round"
        />
      )}
    </g>
  );
}

function palette(darkMode: boolean) {
  return darkMode
    ? {
        top: "#2D425C",
        left: "#1A2B40",
        right: "#101B29",
        stroke: "#3D5878",
        dome: "#243952",
        rib: "#6384AA",
        shadow: "rgba(3, 8, 15, 0.56)",
      }
    : {
        top: "#FCFBF7",
        left: "#DCE3EC",
        right: "#BFCAD8",
        stroke: "#8597AD",
        dome: "#EBF0F6",
        rib: "#5A6F88",
        shadow: "rgba(24, 38, 56, 0.16)",
      };
}

/** Central Academy Core Pavilion at (0,0) — Iconic stepped circular dome sanctuary (distinct from K8s antenna tower!) */
export function HubSpireLandmark({ darkMode }: { darkMode: boolean }) {
  const p = palette(darkMode);
  const accent = darkMode ? "#B6C9DF" : "#3B526E";
  const warmGlow = darkMode ? "#F2BE78" : "#B87538";
  return (
    <g transform="translate(0, 6)">
      {/* Grounding architectural contact shadow */}
      <ellipse cx={0} cy={17} rx={48} ry={22} fill={p.shadow} />
      {/* Wide stepped octagonal sanctuary plinth */}
      <IsoBlock x={0} y={13} rx={44} ry={21} h={8} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
      <IsoBlock x={0} y={4} rx={30} ry={15} h={10} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
      {/* Grand Academy Frosted Glass Rotunda Dome */}
      <ellipse cx={0} cy={-5} rx={24} ry={12} fill={p.left} stroke={p.stroke} strokeWidth="1.1" />
      <path
        d="M -24 -5 C -24 -34, 24 -34, 24 -5 Z"
        fill={p.dome}
        stroke={p.rib}
        strokeWidth="1.4"
      />
      {/* Warm human atrium ring + architectural meridian ribs */}
      <ellipse cx={0} cy={-6} rx={16} ry={6.5} fill="none" stroke={warmGlow} strokeWidth="1.2" opacity="0.72" />
      <path d="M 0 -27 L 0 -5" stroke={accent} strokeWidth="1.15" opacity="0.82" />
      <path d="M -13 -19 Q 0 -30 13 -19" fill="none" stroke={accent} strokeWidth="1.5" strokeLinecap="round" />
      <circle cx={0} cy={-27} r="2.2" fill={warmGlow} />
    </g>
  );
}

/** Distinct 2.5D Architectural City Skyline per Subject Domain (NEVER copy-pasted identical rectangles!) */
export function DistrictLandmarkSkyline({
  districtId,
  domain,
  cx,
  cy,
  accent,
  darkMode,
  selected,
}: {
  districtId: string;
  domain: "systems" | "robotics" | "ai" | "custom";
  cx: number;
  cy: number;
  accent: string;
  darkMode: boolean;
  selected: boolean;
}) {
  const p = palette(darkMode);
  const trim = selected ? accent : undefined;
  const subtleTrim = selected ? accent : p.rib;

  // 1. KubeRay / AI Distributed GPU Compute Matrix & Cooling Harbor
  if (districtId === "kuberay-campaign" || domain === "ai") {
    return (
      <g transform={`translate(${cx}, ${cy + 8})`}>
        <ellipse cx={0} cy={18} rx={56} ry={26} fill={p.shadow} />
        {/* Compute matrix deck */}
        <IsoBlock x={0} y={14} rx={52} ry={24} h={5} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
        {/* 4 Parallel GPU Compute Matrix Pods */}
        <IsoBlock x={-26} y={-4} rx={13} h={20} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={trim} />
        <IsoBlock x={2} y={-14} rx={13} h={24} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={trim} />
        <IsoBlock x={28} y={-2} rx={13} h={20} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={trim} />
        <IsoBlock x={0} y={12} rx={16} h={26} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={accent} />
        {/* High-speed fiber interconnect bridge across compute pods */}
        <polyline
          points="-26,-24 2,-38 28,-22"
          fill="none"
          stroke={subtleTrim}
          strokeWidth="1.6"
          strokeLinecap="round"
        />
      </g>
    );
  }

  // 2. Robotics Control Engineering — Domed Test Arena + Articulated Gantry Crane + Lab Hangar
  if (domain === "robotics") {
    return (
      <g transform={`translate(${cx}, ${cy + 8})`}>
        <ellipse cx={0} cy={18} rx={56} ry={26} fill={p.shadow} />
        {/* Robotics lab platform */}
        <IsoBlock x={0} y={14} rx={52} ry={24} h={5} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
        {/* Actuator Hangar Wing (left) */}
        <IsoBlock x={-30} y={2} rx={14} h={18} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={trim} />
        {/* Overhead Gantry Test Arch (right) */}
        <IsoBlock x={30} y={4} rx={12} h={24} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
        <path
          d="M 18 -14 L 30 -32 L 42 -14"
          fill="none"
          stroke={subtleTrim}
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        {/* Octagonal Domed Robotics Test Arena (center focal landmark) */}
        <ellipse cx={0} cy={4} rx={22} ry={12} fill={p.left} stroke={p.stroke} strokeWidth="1" />
        <path
          d="M -22 4 C -22 -22, 22 -22, 22 4 Z"
          fill={p.dome}
          stroke={selected ? accent : p.stroke}
          strokeWidth={selected ? "1.5" : "1"}
        />
        <path d="M -10 -12 Q 0 -22 10 -12" fill="none" stroke={accent} strokeWidth="1.8" strokeLinecap="round" />
      </g>
    );
  }

  // 3. Kubernetes / Cloud Container Orchestration — Control Dispatch Tower + Container Server Stacks
  if (domain === "systems") {
    return (
      <g transform={`translate(${cx}, ${cy + 10})`}>
        <ellipse cx={0} cy={18} rx={58} ry={27} fill={p.shadow} />
        {/* Data center foundation deck */}
        <IsoBlock x={0} y={14} rx={54} ry={25} h={5} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
        {/* Worker Node Rack Stacks (right & rear) */}
        <IsoBlock x={26} y={-6} rx={12} h={22} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={trim} />
        <IsoBlock x={30} y={10} rx={11} h={18} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
        {/* Ingress Gateway Span (left-front) */}
        <IsoBlock x={-30} y={6} rx={13} h={16} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={trim} />
        {/* Tall Central Control Plane Dispatch Spire */}
        <IsoBlock x={-4} y={-2} rx={16} h={42} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={accent} />
        {/* Spire antenna & skybridge link */}
        <line x1="-4" y1="-44" x2="-4" y2="-58" stroke={accent} strokeWidth="1.8" strokeLinecap="round" />
        <line x1="12" y1="-26" x2="26" y2="-22" stroke={subtleTrim} strokeWidth="1.4" />
      </g>
    );
  }

  // 4. Custom Course — Modular Research Hall + Twin Wings
  return (
    <g transform={`translate(${cx}, ${cy + 10})`}>
      <IsoBlock x={0} y={14} rx={50} ry={23} h={5} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
      <IsoBlock x={-26} y={4} rx={12} h={18} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
      <IsoBlock x={26} y={4} rx={12} h={18} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} />
      <IsoBlock x={0} y={2} rx={16} h={32} topFill={p.top} leftFill={p.left} rightFill={p.right} stroke={p.stroke} roofAccent={accent} />
    </g>
  );
}
