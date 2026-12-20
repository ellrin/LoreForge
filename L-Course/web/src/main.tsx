import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useLayoutEffect,
  useState,
} from "react";
import { createRoot } from "react-dom/client";
import "../../../commons/ui/theme.css";
import "./shell.css";
import Shell from "./Shell";
import type { Screen, ScreenProps } from "./shared";
import { palettes, lightThemes, readLocal, writeLocal } from "./theme";

const lessonScreens: Screen[] = [
  "room",
  "console",
  "dialogue",
  "inventory",
  "cabinet",
  "manual",
  "rumor",
  "quests",
];
const toolScreens: Screen[] = [
  "analytics",
  "drawer",
  "widget",
  "scholar",
  "inbox",
  "medical",
];
const screens: Screen[] = [
  "home",
  "district",
  "map",
  "buildings",
  "street",
  ...lessonScreens,
  ...toolScreens,
];
const Lesson = lazy(() => import("./lesson"));
const Tools = lazy(() => import("./tools"));
function currentScreen() {
  const hash = location.hash.slice(1) as Screen;
  return screens.includes(hash) ? hash : "home";
}
function App() {
  const [screen, setScreen] = useState<Screen>(currentScreen);
  const [theme, setTheme] = useState(() => {
    const saved = readLocal("theme", "shibuya");
    return Object.hasOwn(palettes, saved) ? saved : "shibuya";
  });
  const [progress, setProgress] = useState(() =>
    readLocal<Record<string, boolean>>("progress", {}),
  );
  const light = Object.hasOwn(lightThemes, theme);
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.mode = light ? "light" : "dark";
    writeLocal("theme", theme);
  }, [theme, light]);
  useEffect(() => {
    const sync = () => setScreen(currentScreen());
    addEventListener("hashchange", sync);
    addEventListener("popstate", sync);
    return () => {
      removeEventListener("hashchange", sync);
      removeEventListener("popstate", sync);
    };
  }, []);
  const go = useCallback((next: Screen) => {
    if (currentScreen() === next) return;
    history.pushState(
      { academyDepth: (history.state?.academyDepth ?? 0) + 1 },
      "",
      "#" + next,
    );
    setScreen(next);
  }, []);
  const back = useCallback(() => {
    if (history.state?.academyDepth) history.back();
    else go("home");
  }, [go]);
  const mark = useCallback(
    (key: string, done = true) =>
      setProgress((prev) => {
        const next = { ...prev, [key]: done };
        writeLocal("progress", next);
        return next;
      }),
    [],
  );
  const props: ScreenProps = { screen, go, back, progress, mark, theme, light };
  return (
    <Suspense
      fallback={
        <main className="lc-loading" aria-live="polite">
          載入學院中…
        </main>
      }
    >
      {lessonScreens.includes(screen) ? (
        <Lesson {...props} />
      ) : toolScreens.includes(screen) ? (
        <Tools {...props} />
      ) : (
        <Shell {...props} setTheme={setTheme} />
      )}
    </Suspense>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
