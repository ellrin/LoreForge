import { lazy, Suspense, useEffect, useState } from "react";
import { ArrowRight, Database, RefreshCw, TowerControl } from "lucide-react";
import type { ScreenProps } from "./shared";

const PackReader = lazy(() => import("./lesson/PackReader"));

type District = {
  id: string;
  title: string;
  status: "unlocked" | "locked" | "unbuilt";
  teaserZh: string;
};
type Building = { id: string; title: string; stageId: string };
const record = (v: unknown): v is Record<string, unknown> =>
  !!v && typeof v === "object" && !Array.isArray(v);
function district(v: unknown): v is District {
  return (
    record(v) &&
    typeof v.id === "string" &&
    /^[a-zA-Z0-9_-]+$/.test(v.id) &&
    typeof v.title === "string" &&
    typeof v.teaserZh === "string" &&
    ["unlocked", "locked", "unbuilt"].includes(String(v.status))
  );
}
function building(v: unknown): v is Building {
  return (
    record(v) &&
    typeof v.id === "string" &&
    typeof v.title === "string" &&
    typeof v.stageId === "string"
  );
}
async function json(path: string, signal: AbortSignal): Promise<unknown> {
  const response = await fetch(path, {
    method: "GET",
    cache: "no-store",
    headers: { Accept: "application/json" },
    signal,
  });
  if (!response.ok) throw Error(String(response.status));
  return response.json();
}
export default function LiveCatalogue({
  go,
  offline,
}: Pick<ScreenProps, "go"> & { offline: () => void }) {
  const [entries, setEntries] = useState<District[]>([]),
    [id, select] = useState(""),
    [hub, setHub] = useState("");
  const [stages, setStages] = useState<Building[]>([]),
    [problem, setProblem] = useState(""),
    [reading, setReading] = useState(true),
    [attempt, retry] = useState(0);
  useEffect(() => {
    const abort = new AbortController(),
      timeout = setTimeout(() => abort.abort(), 4500);
    let active = true;
    setProblem("");
    setEntries([]);
    select("");
    setReading(true);
    async function load() {
      const health = await json("/api/health", abort.signal);
      if (!record(health) || health.ok !== true) throw Error("health");
      const data = await json("/api/world", abort.signal);
      if (
        !record(data) ||
        !record(data.world) ||
        data.world.schema !== "lore.course.world/1" ||
        !Array.isArray(data.world.districts) ||
        !data.world.districts.every(district)
      )
        throw Error("world");
      if (!active) return;
      setEntries(data.world.districts);
      select(data.world.districts[0]?.id ?? "");
      setHub(
        record(data.world.hub) && typeof data.world.hub.title === "string"
          ? data.world.hub.title
          : "本機學院",
      );
      setReading(data.world.districts.length > 0);
    }
    load()
      .catch(() => {
        if (active) {
          setProblem("無法讀取本機課程服務。請確認 7910 已啟動。");
          setReading(false);
        }
      })
      .finally(() => clearTimeout(timeout));
    return () => {
      active = false;
      abort.abort();
      clearTimeout(timeout);
    };
  }, [attempt]);
  useEffect(() => {
    if (!id) return;
    const abort = new AbortController(),
      timeout = setTimeout(() => abort.abort(), 4500);
    let active = true;
    setStages([]);
    setProblem("");
    setReading(true);
    json("/api/districts/" + encodeURIComponent(id), abort.signal)
      .then((data) => {
        if (
          !record(data) ||
          data.districtId !== id ||
          !Array.isArray(data.buildings) ||
          !data.buildings.every(building)
        )
          throw Error("district");
        if (active) setStages(data.buildings);
      })
      .catch(() => {
        if (active) setProblem("此特區的章節目錄暫時無法讀取。");
      })
      .finally(() => {
        clearTimeout(timeout);
        if (active) setReading(false);
      });
    return () => {
      active = false;
      abort.abort();
      clearTimeout(timeout);
    };
  }, [id, attempt]);
  const [opened, setOpened] = useState("");
  const current = entries.find((d) => d.id === id);
  return (
    <div className="lc-scroll">
      <div className="lc-content">
        <div className="lc-sectionhead">
          <div>
            <small className="lc-kicker">
              <Database />
              {hub || "本機課程服務"}
            </small>
            <h1>課程特區</h1>
          </div>
          <button className="lc-secondary" onClick={offline}>
            返回離線學院
          </button>
        </div>
        {entries.length > 0 && (
          <div className="lc-directory">
            <div className="lc-districtlist">
              {entries.map((d) => (
                <button
                  key={d.id}
                  className={"lc-dcard " + (id === d.id ? "selected" : "")}
                  aria-pressed={id === d.id}
                  onClick={() => select(d.id)}
                >
                  <TowerControl />
                  <span>
                    <strong>{d.title}</strong>
                    <small>
                      {
                        {
                          unlocked: "已開放",
                          locked: "待解鎖",
                          unbuilt: "未建置",
                        }[d.status]
                      }
                    </small>
                  </span>
                </button>
              ))}
            </div>
            <section className="lc-panel lc-liveinfo">
              <h2>{current?.title}</h2>
              <p>{current?.teaserZh}</p>
              <h3>關卡目錄</h3>
              {stages.length > 0 && (
                <ol>
                  {stages.map((b) => (
                    <li key={b.id}>
                      <button onClick={() => setOpened(b.stageId)}>
                        {b.title}
                        <ArrowRight />
                      </button>
                    </li>
                  ))}
                </ol>
              )}
              {current?.id === "k8s-campaign" && (
                <button className="lc-action" onClick={() => go("street")}>
                  體驗本機示範課
                  <ArrowRight />
                </button>
              )}
            </section>
          </div>
        )}
        {reading && <p role="status">讀取課程中…</p>}
        {!entries.length && !reading && !problem && <p>本機尚無特區。</p>}
        {problem && (
          <div className="lc-liveinfo lc-panel" role="status">
            <p>{problem}</p>
            <button
              className="lc-secondary"
              onClick={() => retry((n) => n + 1)}
            >
              <RefreshCw />
              重新連線
            </button>
          </div>
        )}
        {opened && (
          <Suspense fallback={<p role="status">載入教材…</p>}>
            <PackReader
              districtId={id}
              stageId={opened}
              onClose={() => setOpened("")}
            />
          </Suspense>
        )}
      </div>
    </div>
  );
}
