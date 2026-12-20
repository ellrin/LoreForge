import { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Backpack,
  BookOpen,
  Boxes,
  Building2,
  ChevronRight,
  ClipboardList,
  Compass,
  FolderOpen,
  GitMerge,
  GraduationCap,
  LayoutDashboard,
  MapPin,
  Moon,
  Network,
  PanelTop,
  ScanLine,
  Settings2,
  SlidersHorizontal,
  Sun,
  TowerControl,
  Waypoints,
  X,
  type LucideIcon,
} from "lucide-react";
import { Buildings, District } from "./Catalog";
import Street from "./Street";
import LiveCatalogue from "./LiveCatalogue";
import { darkThemes, lightThemes, readLocal, writeLocal } from "./theme";
import type { Screen, ScreenProps } from "./shared";

type Props = ScreenProps & { setTheme: (id: string) => void };
const tools: [Screen, string, LucideIcon][] = [
  ["quests", "任務日誌", ClipboardList],
  ["inventory", "道具背包", Backpack],
  ["manual", "實戰手冊", BookOpen],
  ["cabinet", "思維閣", Boxes],
  ["rumor", "傳聞網絡", Network],
  ["analytics", "學習分析", LayoutDashboard],
  ["drawer", "來源抽屜", FolderOpen],
  ["widget", "桌面卡片", PanelTop],
  ["scholar", "學者檔案", GraduationCap],
  ["inbox", "更新審核", GitMerge],
  ["medical", "醫學影像館", ScanLine],
];
function Panel({
  title,
  close,
  children,
}: {
  title: string;
  close: () => void;
  children: React.ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const el = ref.current;
    el?.showModal();
    return () => el?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      className="lc-dialog"
      aria-label={title}
      onCancel={close}
      onClick={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      <div>
        <header>
          <h2>{title}</h2>
          <button className="lc-icon" onClick={close} aria-label="關閉">
            <X />
          </button>
        </header>
        {children}
      </div>
    </dialog>
  );
}
const displays = {
  home: "學院首頁",
  district: "課程特區",
  map: "學院地圖",
  buildings: "建築圖鑑",
};
function Home({ go, progress, light }: Props) {
  return (
    <div className="lc-homebody">
      <div
        className="lc-heroimg"
        style={{
          backgroundImage: "url(./assets/" + (light ? "day" : "map") + ".webp)",
        }}
      />
      <div className="lc-homecopy">
        <h1>數位學院</h1>
        <div className="lc-next">
          <span className="lc-kicker">K8s 調度特區　/　主線 01</span>
          <h2>認識中樞與工作機</h2>
        </div>
        <button className="lc-action" onClick={() => go("street")}>
          {progress.passed ? "重訪調度塔" : "前往調度塔"}
          <ArrowRight />
        </button>
      </div>
      <div className="lc-homefoot">
        {(
          [
            ["map", "學院地圖", "中央樞紐與特區傳送", Compass],
            ["district", "課程特區", "課程與公理依賴樹", Waypoints],
            ["quests", "任務日誌", "主線與今日進度", ClipboardList],
          ] as [Screen, string, string, LucideIcon][]
        ).map(([s, name, sub, Icon]) => (
          <button key={s} onClick={() => go(s)}>
            <Icon />
            <span>
              <strong>{name}</strong>
              <small>{sub}</small>
            </span>
            <ChevronRight />
          </button>
        ))}
      </div>
    </div>
  );
}
const mapPlaces = [
  {
    name: "中央樞紐廣場",
    x: 50,
    y: 44,
    tag: "學院中樞",
    desc: "沿著中央光纖環道，巡覽學院的功能建築。",
    route: "buildings",
    action: "查看建築圖鑑",
    icon: Building2,
  },
  {
    name: "K8s 調度特區",
    x: 18,
    y: 26,
    tag: "已通電",
    desc: "調度塔機房已開放。第一堂試煉從中樞與工作機開始。",
    route: "street",
    action: "傳送至調度塔",
    icon: TowerControl,
  },
  {
    name: "機器人工坊",
    x: 80,
    y: 26,
    tag: "待解鎖",
    desc: "供電線路尚未接通，暫時無法傳送。",
    icon: SlidersHorizontal,
  },
  {
    name: "外環預留地",
    x: 80,
    y: 72,
    tag: "未建置",
    desc: "這個地塊預留給下一座知識特區。",
    icon: MapPin,
  },
] as const;
function AcademyMap({ go, light }: Props) {
  const [place, select] = useState(1),
    [phase, setPhase] = useState(light ? 1 : 3);
  const current = mapPlaces[place];
  const daytime = phase === 0 || phase === 1;
  useEffect(() => setPhase(light ? 1 : 3), [light]);
  return (
    <div className={"lc-mapbody lc-phase-" + phase}>
      <div
        className="lc-mapimg"
        style={{
          backgroundImage:
            "url(./assets/" + (daytime ? "day" : "map") + ".webp)",
        }}
      >
        {mapPlaces.map((p, i) => (
          <button
            key={p.name}
            style={{ left: p.x + "%", top: p.y + "%" }}
            className={"lc-pin " + (i === place ? "selected" : "")}
            onClick={() => select(i)}
            aria-label={p.name}
            aria-pressed={i === place}
          >
            <p.icon />
            <span>{p.name}</span>
          </button>
        ))}
      </div>
      <div className="lc-maptitle">
        <h1>學院地圖</h1>
      </div>
      <div className="lc-maplight lc-segment" aria-label="學院時段">
        {["清晨", "白晝", "黃昏", "雨夜"].map((p, i) => (
          <button
            key={p}
            aria-pressed={phase === i}
            onClick={() => setPhase(i)}
          >
            {p}
          </button>
        ))}
      </div>
      <div className="lc-mapcard lc-glass">
        <small className="lc-kicker">
          <span className="lc-dot" />
          {current.tag}
        </small>
        <h2>{current.name}</h2>
        <p>{current.desc}</p>
        {"route" in current && (
          <button className="lc-action" onClick={() => go(current.route)}>
            {current.action}
            <ArrowRight />
          </button>
        )}
      </div>
      <button
        className="lc-mapgallery lc-glass"
        onClick={() => go("buildings")}
      >
        <Boxes />
        建築圖鑑
      </button>
    </div>
  );
}
export default function Shell(props: Props) {
  const { screen, go, back, light, theme, setTheme } = props;
  const [panel, setPanel] = useState<"settings" | "tools" | null>(null);
  const [live, setLive] = useState(
    () => readLocal<boolean>("liveCatalogue", false) === true,
  );
  const switchCatalogue = (value: boolean) => {
    setLive(value);
    writeLocal("liveCatalogue", value);
  };
  const close = () => setPanel(null);
  const travel = (s: Screen) => {
    close();
    go(s);
  };
  const prefs = () => setPanel("settings");
  const flip = () => setTheme(light ? "shibuya" : "sakuramatcha");
  return (
    <main className={"lc-shell lc-" + screen}>
      {screen === "street" ? (
        <Street {...props} blocked={!!panel} preferences={prefs} />
      ) : (
        <>
          <header className="lc-topbar">
            <button onClick={() => go("home")} className="lc-brand">
              <img src="./logo.svg" alt="" />
              L-Course
            </button>
            <div className="lc-crumb">
              <span>/</span>
              {displays[screen as keyof typeof displays]}
            </div>
            <nav aria-label="學院導覽">
              <button onClick={() => setPanel("tools")}>
                <Boxes /> <span>學院工具</span>
              </button>
              <button
                onClick={flip}
                aria-label={light ? "切換深色" : "切換淺色"}
              >
                {light ? <Moon /> : <Sun />}
              </button>
              <button onClick={prefs} aria-label="外觀設定">
                <Settings2 />
              </button>
            </nav>
          </header>
          {screen === "home" ? (
            <Home {...props} />
          ) : screen === "map" ? (
            <AcademyMap {...props} />
          ) : screen === "district" ? (
            live ? (
              <LiveCatalogue go={go} offline={() => switchCatalogue(false)} />
            ) : (
              <District {...props} />
            )
          ) : (
            <Buildings {...props} />
          )}
          {screen !== "home" && (
            <button onClick={back} className="lc-back" aria-label="返回上一頁">
              <ArrowLeft />
            </button>
          )}
        </>
      )}
      {panel === "settings" && (
        <Panel title="外觀設定" close={close}>
          <div className="lc-picker">
            <label htmlFor="lc-palette">學院主題</label>
            <select
              id="lc-palette"
              value={theme}
              onChange={(e) => setTheme(e.target.value)}
            >
              {[
                [darkThemes, "深色"],
                [lightThemes, "淺色"],
              ].map(([group, name]) => (
                <optgroup key={String(name)} label={String(name)}>
                  {Object.entries(group).map(([id, title]) => (
                    <option key={id} value={id}>
                      {title}
                    </option>
                  ))}
                </optgroup>
              ))}
            </select>
            <div className="lc-segment">
              <button aria-pressed={!light} onClick={() => setTheme("shibuya")}>
                <Moon />
                深色
              </button>
              <button
                aria-pressed={light}
                onClick={() => setTheme("sakuramatcha")}
              >
                <Sun />
                淺色
              </button>
            </div>
            <label className="lc-settingline">
              <input
                type="checkbox"
                checked={live}
                onChange={(e) => switchCatalogue(e.target.checked)}
              />
              使用本機課程目錄
            </label>
            {live && (
              <button
                className="lc-secondary"
                onClick={() => travel("district")}
              >
                讀取本機課程目錄
                <ChevronRight />
              </button>
            )}
            <button className="lc-secondary" onClick={() => setPanel("tools")}>
              <Boxes />
              開啟學院工具
              <ChevronRight />
            </button>
            <button className="lc-secondary" onClick={() => travel("home")}>
              <Compass />
              返回學院首頁
              <ChevronRight />
            </button>
          </div>
        </Panel>
      )}
      {panel === "tools" && (
        <Panel title="學院工具" close={close}>
          <div className="lc-toolslist">
            {tools.map(([s, title, Icon]) => (
              <button key={s} onClick={() => travel(s)}>
                <Icon />
                {title}
                <ChevronRight />
              </button>
            ))}
          </div>
        </Panel>
      )}
    </main>
  );
}
