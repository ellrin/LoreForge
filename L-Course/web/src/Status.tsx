import { useEffect, useState } from "react";
import { Bell, Settings2 } from "lucide-react";
import type { ScreenProps } from "./shared";
function Clock() {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 15000);
    return () => clearInterval(id);
  }, []);
  return (
    <time>
      {now.toLocaleTimeString("zh-TW", {
        hour: "2-digit",
        minute: "2-digit",
        hour12: false,
      })}
    </time>
  );
}
export default function Status({
  preferences,
  go,
  progress,
}: {
  preferences: () => void;
  go: ScreenProps["go"];
  progress: ScreenProps["progress"];
}) {
  const filled = [
    "seenControl",
    "seenWorker",
    "passed",
    "blueprint",
    "master",
    "linked",
  ].filter((key) => progress[key]).length;
  return (
    <div className="lc-status lc-glass">
      <span className="lc-clock">
        <svg
          className="lc-progressclock"
          viewBox="0 0 36 36"
          fill="none"
          role="img"
          aria-label={"學習進度 " + filled + " / 6"}
        >
          <circle
            cx="18"
            cy="18"
            r="15"
            stroke="var(--line-strong)"
            strokeWidth="3"
            pathLength="60"
            strokeDasharray="8.5 1.5"
          />
          {Array.from({ length: filled }, (_, i) => (
            <circle
              key={i}
              cx="18"
              cy="18"
              r="15"
              stroke="var(--accent-2)"
              strokeWidth="3"
              pathLength="60"
              strokeDasharray="8.5 51.5"
              transform={"rotate(" + (-90 + 60 * i) + " 18 18)"}
            />
          ))}
          <path d="M18 9v9l6 3" stroke="currentColor" strokeLinecap="round" />
        </svg>
        <Clock />
      </span>
      <i />
      <button onClick={() => go("inbox")} aria-label="通知收件匣">
        <Bell />
      </button>
      <button onClick={preferences} aria-label="外觀設定">
        <Settings2 />
      </button>
    </div>
  );
}
